//! Pliki i zdjęcia (US-3.4) oraz reakcje (US-3.5).
//!
//! Plik jest dzielony na fragmenty po [`FILE_CHUNK_SIZE`] bajtów. Najpierw
//! wysyłana jest zapowiedź ([`Body::FileOffer`]: nazwa, typ, rozmiar, SHA-256),
//! potem fragmenty ([`Body::FileChunk`]) — każdy to osobna wiadomość Olm,
//! więc każdy jest szyfrowany osobnym kluczem.
//!
//! Treść plików (wysłanych i odebranych) leży w zaszyfrowanej bazie — zwykłe
//! pliki na dysku nie byłyby chronione kluczem z Keystore.
//!
//! Wysyłka jest „okienkowa”: w kolejce czeka najwyżej [`FILE_WINDOW`]
//! fragmentów jednego pliku; kolejne są szyfrowane, gdy poprzednie dotrą.
//! Postęp jest zapisany w bazie, więc przerwany transfer wznawia się od
//! ostatniego potwierdzonego fragmentu.

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use rusqlite::{params, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};
use vodozemac::olm::Session;
use vodozemac::Curve25519PublicKey;

use crate::error::{Error, Result};
use crate::frame::Frame;
use crate::messenger::{random_bytes, Prometh};
use crate::protocol::{Body, Envelope, MessageId};
use crate::types::*;

/// Liczba fragmentów dla pliku o danym rozmiarze.
pub(crate) fn chunk_count(size: u64) -> u64 {
    size.div_ceil(FILE_CHUNK_SIZE as u64)
}

/// Bezpieczna nazwa pliku: bez ścieżek i znaków sterujących, do 255 bajtów.
pub fn sanitize_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut out: String = base
        .chars()
        .map(|c| if c.is_control() { '_' } else { c })
        .collect::<String>()
        .trim()
        .trim_start_matches('.')
        .to_string();
    while out.len() > 255 {
        out.pop();
    }
    if out.is_empty() {
        "plik".into()
    } else {
        out
    }
}

fn sanitize_mime(mime: &str) -> String {
    let m = mime.trim();
    if m.is_empty()
        || m.len() > 100
        || !m.contains('/')
        || !m
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/.+-_;= ".contains(c))
    {
        "application/octet-stream".into()
    } else {
        m.to_ascii_lowercase()
    }
}

/// Dane pliku potrzebne do zbudowania zapowiedzi.
pub(crate) struct FileMeta {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub chunk_count: u32,
    pub sha256: [u8; 32],
}

pub(crate) fn load_file_meta(
    tx: &rusqlite::Connection,
    id: &MessageId,
) -> Result<Option<FileMeta>> {
    Ok(tx
        .query_row(
            "SELECT name, mime, size, chunk_count, sha256 FROM files WHERE message_id = ?1",
            params![&id[..]],
            |r| {
                let sha: Vec<u8> = r.get(4)?;
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    sha,
                ))
            },
        )
        .optional()?
        .map(|(name, mime, size, count, sha)| FileMeta {
            name,
            mime,
            size: size as u64,
            chunk_count: count as u32,
            sha256: sha.as_slice().try_into().unwrap_or([0; 32]),
        }))
}

/// Zapowiedź pliku zaszyfrowana w sesji, dodana do kolejki (numer części -1).
#[allow(clippy::too_many_arguments)]
pub(crate) fn enqueue_offer(
    tx: &Transaction,
    me: Curve25519PublicKey,
    session: &mut Session,
    contact_id: ContactId,
    id: &MessageId,
    meta: &FileMeta,
    caption: &str,
    sent_at: i64,
    reply_to: Option<MessageId>,
    now: i64,
    held: bool,
) -> Result<()> {
    let body = Envelope::new(Body::FileOffer {
        id: *id,
        sent_at,
        name: meta.name.clone(),
        mime: meta.mime.clone(),
        size: meta.size,
        chunk_count: meta.chunk_count,
        sha256: meta.sha256,
        caption: caption.to_owned(),
        reply_to,
    });
    let frame = Frame::olm(me, session.encrypt(body.to_bytes()?)?).encode()?;
    Prometh::enqueue_seq(tx, contact_id, Some(id), &frame, now, held, Some(-1))?;
    tx.execute(
        "UPDATE files SET next_chunk = 0 WHERE message_id = ?1",
        params![&id[..]],
    )?;
    Ok(())
}

fn ack_delivered(
    tx: &Transaction,
    me: Curve25519PublicKey,
    session: &mut Session,
    contact_id: ContactId,
    id: &MessageId,
    now: i64,
) -> Result<()> {
    let ack = Envelope::new(Body::Delivered { ids: vec![*id] });
    let frame = Frame::olm(me, session.encrypt(ack.to_bytes()?)?).encode()?;
    Prometh::enqueue(tx, contact_id, None, &frame, now, false)
}

/// Odebrana zapowiedź pliku.
#[allow(clippy::too_many_arguments)]
pub(crate) fn receive_offer(
    tx: &Transaction,
    me: Curve25519PublicKey,
    session: &mut Session,
    contact_id: ContactId,
    id: MessageId,
    sent_at: i64,
    name: String,
    mime: String,
    size: u64,
    count: u32,
    sha256: [u8; 32],
    caption: String,
    reply_to: Option<MessageId>,
    now: i64,
) -> Result<Event> {
    if size == 0
        || size > MAX_FILE_SIZE
        || u64::from(count) != chunk_count(size)
        || caption.chars().count() > MAX_CAPTION_CHARS
    {
        return Ok(Event::Rejected(RejectReason::ProtocolViolation));
    }
    // Zapowiedź powtórzona (np. po odnowieniu sesji nadawcy).
    let existing: Option<(i64, bool)> = tx
        .query_row(
            "SELECT m.contact_id, f.complete FROM messages m JOIN files f ON f.message_id = m.id
             WHERE m.id = ?1",
            params![&id[..]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((owner, complete)) = existing {
        if owner != contact_id {
            return Ok(Event::Rejected(RejectReason::ProtocolViolation));
        }
        if complete {
            // Nadawca nie dostał potwierdzenia — wysyłamy je jeszcze raz.
            ack_delivered(tx, me, session, contact_id, &id, now)?;
        }
        return Ok(Event::Duplicate);
    }
    let inserted = tx.execute(
        "INSERT OR IGNORE INTO messages
           (id, contact_id, outgoing, body, sent_at, received_at, status, reply_to, kind)
         VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, 1)",
        params![
            &id[..],
            contact_id,
            caption,
            sent_at,
            now,
            MessageStatus::Delivered.to_i64(),
            reply_to.as_ref().map(|r| &r[..])
        ],
    )?;
    if inserted == 0 {
        return Ok(Event::Rejected(RejectReason::ProtocolViolation));
    }
    tx.execute(
        "INSERT INTO files (message_id, name, mime, size, chunk_count, sha256)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            &id[..],
            sanitize_file_name(&name),
            sanitize_mime(&mime),
            size as i64,
            i64::from(count),
            &sha256[..]
        ],
    )?;
    Ok(Event::FileOffered {
        contact_id,
        message_id: id,
    })
}

/// Odebrany fragment pliku. Po ostatnim — sprawdzenie SHA-256 i potwierdzenie.
#[allow(clippy::too_many_arguments)]
pub(crate) fn receive_chunk(
    tx: &Transaction,
    me: Curve25519PublicKey,
    session: &mut Session,
    contact_id: ContactId,
    id: MessageId,
    index: u32,
    data: Vec<u8>,
    now: i64,
) -> Result<Event> {
    let file: Option<(i64, i64, bool)> = tx
        .query_row(
            "SELECT f.size, f.chunk_count, f.complete FROM files f JOIN messages m ON m.id = f.message_id
             WHERE f.message_id = ?1 AND m.contact_id = ?2 AND m.outgoing = 0",
            params![&id[..], contact_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((size, count, complete)) = file else {
        return Ok(Event::Rejected(RejectReason::ProtocolViolation));
    };
    if complete {
        return Ok(Event::Duplicate);
    }
    let index = i64::from(index);
    let expected_len = if index == count - 1 {
        size - index * FILE_CHUNK_SIZE as i64
    } else {
        FILE_CHUNK_SIZE as i64
    };
    if index >= count || data.len() as i64 != expected_len {
        return Ok(Event::Rejected(RejectReason::ProtocolViolation));
    }
    let inserted = tx.execute(
        "INSERT OR IGNORE INTO file_chunks (message_id, idx, data) VALUES (?1, ?2, ?3)",
        params![&id[..], index, data],
    )?;
    if inserted == 0 {
        return Ok(Event::Duplicate);
    }
    tx.execute(
        "UPDATE files SET received_chunks = received_chunks + 1 WHERE message_id = ?1",
        params![&id[..]],
    )?;
    let received: i64 = tx.query_row(
        "SELECT received_chunks FROM files WHERE message_id = ?1",
        params![&id[..]],
        |r| r.get(0),
    )?;
    if received < count {
        return Ok(Event::FileProgress {
            contact_id,
            message_id: id,
            received: received as u32,
            total: count as u32,
        });
    }

    // Komplet — sprawdzamy, czy złożony plik ma zapowiedziany skrót.
    let expected: Vec<u8> = tx.query_row(
        "SELECT sha256 FROM files WHERE message_id = ?1",
        params![&id[..]],
        |r| r.get(0),
    )?;
    let mut hasher = Sha256::new();
    {
        let mut stmt =
            tx.prepare("SELECT data FROM file_chunks WHERE message_id = ?1 ORDER BY idx")?;
        let mut rows = stmt.query(params![&id[..]])?;
        while let Some(row) = rows.next()? {
            let chunk: Vec<u8> = row.get(0)?;
            hasher.update(&chunk);
        }
    }
    if hasher.finalize().as_slice() != expected.as_slice() {
        tx.execute(
            "DELETE FROM file_chunks WHERE message_id = ?1",
            params![&id[..]],
        )?;
        tx.execute(
            "UPDATE files SET received_chunks = 0 WHERE message_id = ?1",
            params![&id[..]],
        )?;
        return Ok(Event::Rejected(RejectReason::ProtocolViolation));
    }
    tx.execute(
        "UPDATE files SET complete = 1 WHERE message_id = ?1",
        params![&id[..]],
    )?;
    ack_delivered(tx, me, session, contact_id, &id, now)?;
    Ok(Event::MessageReceived {
        contact_id,
        message_id: id,
    })
}

/// Odebrana reakcja na jedną z wiadomości w tej rozmowie.
pub(crate) fn receive_reaction(
    tx: &Transaction,
    contact_id: ContactId,
    target: MessageId,
    emoji: String,
) -> Result<Event> {
    let belongs: bool = tx
        .query_row(
            "SELECT 1 FROM messages WHERE id = ?1 AND contact_id = ?2",
            params![&target[..], contact_id],
            |_| Ok(true),
        )
        .optional()?
        .unwrap_or(false);
    if !belongs || !(emoji.is_empty() || REACTIONS.contains(&emoji.as_str())) {
        return Ok(Event::Rejected(RejectReason::ProtocolViolation));
    }
    set_reaction(tx, &target, false, &emoji)?;
    Ok(Event::ReactionChanged {
        contact_id,
        message_id: target,
    })
}

fn set_reaction(tx: &Transaction, target: &MessageId, from_me: bool, emoji: &str) -> Result<()> {
    if emoji.is_empty() {
        tx.execute(
            "DELETE FROM reactions WHERE message_id = ?1 AND from_me = ?2",
            params![&target[..], from_me],
        )?;
    } else {
        tx.execute(
            "INSERT OR REPLACE INTO reactions (message_id, from_me, emoji) VALUES (?1, ?2, ?3)",
            params![&target[..], from_me, emoji],
        )?;
    }
    Ok(())
}

impl Prometh {
    /// Wysyła plik z dysku (US-3.4). Aplikacja przekazuje ścieżkę do kopii
    /// roboczej (np. zdjęcia już pozbawionego metadanych EXIF); treść trafia
    /// do zaszyfrowanej bazy, więc kopię roboczą można potem usunąć.
    #[allow(clippy::too_many_arguments)]
    pub fn send_file(
        &mut self,
        contact_id: ContactId,
        path: impl AsRef<Path>,
        name: &str,
        mime: &str,
        caption: &str,
        reply_to: Option<MessageId>,
        now: i64,
    ) -> Result<MessageId> {
        if caption.chars().count() > MAX_CAPTION_CHARS {
            return Err(Error::InvalidMessage("podpis jest za długi"));
        }
        let contact = self.contact(contact_id)?;
        let held = match contact.state {
            ContactState::Active => false,
            ContactState::AwaitingAcceptance => true,
            ContactState::PendingApproval => {
                return Err(Error::InvalidContactState("najpierw zaakceptuj kontakt"))
            }
            ContactState::Blocked | ContactState::GroupOnly => {
                return Err(Error::InvalidContactState(
                    "nie można wysłać pliku do tej osoby",
                ))
            }
        };
        let mut file = File::open(path.as_ref())
            .map_err(|_| Error::InvalidMessage("nie można odczytać pliku"))?;
        let size = file
            .metadata()
            .map_err(|_| Error::InvalidMessage("nie można odczytać pliku"))?
            .len();
        if size == 0 {
            return Err(Error::InvalidMessage("plik jest pusty"));
        }
        if size > MAX_FILE_SIZE {
            return Err(Error::InvalidMessage("plik jest większy niż 100 MB"));
        }

        let id: MessageId = random_bytes()?;
        let count = chunk_count(size);
        let me = self.account().curve25519_key();
        let renewing = contact.renewing_session;
        let mut session = if renewing {
            None
        } else {
            Some(self.load_session(contact_id)?)
        };
        let pickle_key = *self.pickle_key();

        let tx = self.connection_mut().transaction()?;
        tx.execute(
            "INSERT INTO messages (id, contact_id, outgoing, body, sent_at, status, reply_to, kind)
             VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, 1)",
            params![
                &id[..],
                contact_id,
                caption,
                now,
                MessageStatus::Pending.to_i64(),
                reply_to.as_ref().map(|r| &r[..])
            ],
        )?;
        tx.execute(
            "INSERT INTO files (message_id, name, mime, size, chunk_count, sha256, complete)
             VALUES (?1, ?2, ?3, ?4, ?5, x'', 1)",
            params![
                &id[..],
                sanitize_file_name(name),
                sanitize_mime(mime),
                size as i64,
                count as i64
            ],
        )?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; FILE_CHUNK_SIZE];
        let mut written: u64 = 0;
        for idx in 0..count {
            let want = (size - written).min(FILE_CHUNK_SIZE as u64) as usize;
            file.read_exact(&mut buf[..want])
                .map_err(|_| Error::InvalidMessage("plik zmienił się podczas odczytu"))?;
            hasher.update(&buf[..want]);
            tx.execute(
                "INSERT INTO file_chunks (message_id, idx, data) VALUES (?1, ?2, ?3)",
                params![&id[..], idx as i64, &buf[..want]],
            )?;
            written += want as u64;
        }
        let sha: [u8; 32] = hasher.finalize().into();
        tx.execute(
            "UPDATE files SET sha256 = ?1 WHERE message_id = ?2",
            params![&sha[..], &id[..]],
        )?;
        // Podczas odnawiania sesji zapowiedź wyśle się po jego zakończeniu.
        if let Some(session) = session.as_mut() {
            let meta = load_file_meta(&tx, &id)?.expect("właśnie zapisany");
            enqueue_offer(
                &tx, me, session, contact_id, &id, &meta, caption, now, reply_to, now, held,
            )?;
            Prometh::save_session(&tx, &pickle_key, contact_id, session)?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Zapisuje treść pliku z wiadomości do `dest` (do otwarcia lub zapisania).
    pub fn export_file(&self, message_id: &MessageId, dest: impl AsRef<Path>) -> Result<()> {
        let (outgoing, complete): (bool, bool) = self
            .connection()
            .query_row(
                "SELECT m.outgoing, f.complete FROM files f JOIN messages m ON m.id = f.message_id
                 WHERE f.message_id = ?1",
                params![&message_id[..]],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(Error::MessageNotFound)?;
        if !outgoing && !complete {
            return Err(Error::InvalidMessage(
                "plik nie został jeszcze odebrany w całości",
            ));
        }
        let mut out = File::create(dest.as_ref())
            .map_err(|_| Error::InvalidMessage("nie można zapisać pliku"))?;
        let mut stmt = self
            .connection()
            .prepare("SELECT data FROM file_chunks WHERE message_id = ?1 ORDER BY idx")?;
        let mut rows = stmt.query(params![&message_id[..]])?;
        while let Some(row) = rows.next()? {
            let chunk: Vec<u8> = row.get(0)?;
            out.write_all(&chunk)
                .map_err(|_| Error::InvalidMessage("nie można zapisać pliku"))?;
        }
        Ok(())
    }

    /// Dodaje, zmienia lub (pustym tekstem) usuwa moją reakcję (US-3.5).
    pub fn react(
        &mut self,
        contact_id: ContactId,
        target: &MessageId,
        emoji: &str,
        now: i64,
    ) -> Result<()> {
        if !(emoji.is_empty() || REACTIONS.contains(&emoji)) {
            return Err(Error::InvalidMessage("niedozwolona reakcja"));
        }
        if self.contact(contact_id)?.state != ContactState::Active {
            return Err(Error::InvalidContactState("kontakt nie jest aktywny"));
        }
        let belongs: bool = self
            .connection()
            .query_row(
                "SELECT 1 FROM messages WHERE id = ?1 AND contact_id = ?2",
                params![&target[..], contact_id],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if !belongs {
            return Err(Error::MessageNotFound);
        }
        let mut session = self.load_session(contact_id)?;
        let frame = self.seal(
            &mut session,
            &Envelope::new(Body::Reaction {
                target: *target,
                emoji: emoji.to_owned(),
            }),
        )?;
        let pickle_key = *self.pickle_key();
        let tx = self.connection_mut().transaction()?;
        set_reaction(&tx, target, true, emoji)?;
        Prometh::save_session(&tx, &pickle_key, contact_id, &session)?;
        Prometh::enqueue(&tx, contact_id, None, &frame, now, false)?;
        tx.commit()?;
        Ok(())
    }

    /// Szyfruje kolejne fragmenty wysyłanych plików, jeśli jest miejsce w oknie.
    /// Fragmenty idą dopiero po wysłaniu zapowiedzi.
    pub(crate) fn materialize_file_chunks(&mut self, now: i64) -> Result<()> {
        let candidates: Vec<(Vec<u8>, ContactId, i64, i64, i64)> = {
            let mut stmt = self.connection().prepare(
                "SELECT f.message_id, m.contact_id, f.next_chunk, f.chunk_count,
                        (SELECT count(*) FROM outbox o WHERE o.message_id = f.message_id AND o.seq >= 0)
                 FROM files f
                 JOIN messages m ON m.id = f.message_id
                 JOIN contacts c ON c.id = m.contact_id
                 WHERE m.outgoing = 1 AND m.status = ?1 AND f.next_chunk < f.chunk_count
                   AND c.state = ?2 AND c.reset_nonce IS NULL
                   AND NOT EXISTS (SELECT 1 FROM outbox o
                                   WHERE o.message_id = f.message_id AND o.seq = -1)",
            )?;
            let rows = stmt.query_map(
                params![
                    MessageStatus::Pending.to_i64(),
                    ContactState::Active.to_i64()
                ],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let me = self.account().curve25519_key();
        let pickle_key = *self.pickle_key();
        for (id, contact_id, next, count, in_flight) in candidates {
            let n = (FILE_WINDOW - in_flight).min(count - next);
            if n <= 0 {
                continue;
            }
            let Ok(id) = <MessageId>::try_from(id.as_slice()) else {
                continue;
            };
            let mut session = self.load_session(contact_id)?;
            let tx = self.connection_mut().transaction()?;
            for idx in next..next + n {
                let data: Vec<u8> = tx.query_row(
                    "SELECT data FROM file_chunks WHERE message_id = ?1 AND idx = ?2",
                    params![&id[..], idx],
                    |r| r.get(0),
                )?;
                let body = Envelope::new(Body::FileChunk {
                    id,
                    index: idx as u32,
                    data,
                });
                let frame = Frame::olm(me, session.encrypt(body.to_bytes()?)?).encode()?;
                Prometh::enqueue_seq(&tx, contact_id, Some(&id), &frame, now, false, Some(idx))?;
            }
            tx.execute(
                "UPDATE files SET next_chunk = ?1 WHERE message_id = ?2",
                params![next + n, &id[..]],
            )?;
            Prometh::save_session(&tx, &pickle_key, contact_id, &session)?;
            tx.commit()?;
        }
        Ok(())
    }
}
