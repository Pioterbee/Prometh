//! Duże grupy — do 500 osób (US-8.4).
//!
//! - **Klucze nadawcy (Sender Keys, Megolm).** W grupie większej niż
//!   [`SENDER_KEYS_FROM`] osób wiadomość jest szyfrowana **raz**, sesją
//!   Megolm nadawcy, a ta sama ramka trafia do wszystkich członków. Klucz
//!   sesji każdy członek dostaje od nadawcy raz, zaszyfrowany jego sesją Olm.
//!   Megolm podpisuje każdą wiadomość, więc odbiorca wie, że pisze właściciel
//!   klucza. Gdy ktoś odchodzi albo zostaje usunięty, nadawca zaczyna nową
//!   sesję — odchodzący nie odczyta kolejnych wiadomości.
//! - **Stan grupy w częściach.** Pełna lista 500 członków nie mieści się
//!   w jednej ramce (16 KiB), więc administrator wysyła ją w częściach
//!   [`Body::GroupUpdatePart`]; członek stosuje zmianę, gdy ma wszystkie.
//!   Małe grupy dostają jedną wiadomość jak dotąd (zgodność ze starszymi wersjami).

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use vodozemac::megolm::{
    GroupSession, GroupSessionPickle, InboundGroupSession, InboundGroupSessionPickle,
    MegolmMessage, SessionConfig, SessionKey,
};
use vodozemac::olm::Session;

use crate::error::{Error, Result};
use crate::frame::{Frame, Payload};
use crate::groups::{build_update, Me};
use crate::messenger::Prometh;
use crate::protocol::{Body, Envelope, GroupMemberWire, MessageId};
use crate::types::*;

/// Grupy liczniejsze niż tyle osób szyfrują wiadomości kluczem nadawcy.
/// (Do 50 osób — osobno dla każdego członka, jak w wersji 1.0.)
pub const SENDER_KEYS_FROM: usize = 50;
/// Ile bajtów stanu grupy mieści się w jednej wiadomości (z zapasem na Olm).
const UPDATE_PART_BUDGET: usize = 11_000;
/// Najwięcej części jednego stanu.
const MAX_PARTS: u16 = 64;
/// Po tylu wiadomościach nadawca zaczyna nową sesję Megolm.
const ROTATE_AFTER_MESSAGES: i64 = 1000;

/// Stan grupy jako jedna wiadomość albo — dla dużych grup — kilka części.
pub(crate) fn update_bodies(conn: &Connection, me: &Me, group_id: &GroupId) -> Result<Vec<Body>> {
    let whole = build_update(conn, me, group_id)?;
    if Envelope::new(whole.clone()).to_bytes()?.len() <= UPDATE_PART_BUDGET {
        return Ok(vec![whole]);
    }
    let Body::GroupUpdate {
        group_id,
        version,
        name,
        members,
    } = whole
    else {
        unreachable!("build_update zwraca GroupUpdate");
    };
    let parts = split_members(members)?;
    let count = parts.len() as u16;
    Ok(parts
        .into_iter()
        .enumerate()
        .map(|(i, members)| Body::GroupUpdatePart {
            group_id,
            version,
            name: name.clone(),
            part: i as u16,
            parts: count,
            members,
        })
        .collect())
}

/// Dzieli listę członków na części mieszczące się w jednej ramce.
fn split_members(members: Vec<GroupMemberWire>) -> Result<Vec<Vec<GroupMemberWire>>> {
    let mut parts: Vec<Vec<GroupMemberWire>> = vec![Vec::new()];
    let mut size = 0usize;
    for m in members {
        let len = postcard::to_allocvec(&m)
            .map_err(|e| Error::Encoding(e.to_string()))?
            .len();
        let current = parts.last_mut().expect("co najmniej jedna część");
        if size + len > UPDATE_PART_BUDGET - 200 && !current.is_empty() {
            parts.push(Vec::new());
            size = 0;
        }
        size += len;
        parts.last_mut().expect("co najmniej jedna część").push(m);
    }
    Ok(parts)
}

/// Część stanu grupy. Gdy są już wszystkie części tej wersji — zwraca
/// nazwę i pełną listę członków do zastosowania.
#[allow(clippy::too_many_arguments)]
pub(crate) fn receive_update_part(
    tx: &Transaction,
    sender: ContactId,
    group_id: GroupId,
    version: u64,
    name: &str,
    part: u16,
    parts: u16,
    members: &[GroupMemberWire],
) -> Result<Option<(String, Vec<GroupMemberWire>)>> {
    if parts == 0 || parts > MAX_PARTS || part >= parts || version > i64::MAX as u64 {
        return Ok(None);
    }
    let blob = postcard::to_allocvec(members).map_err(|e| Error::Encoding(e.to_string()))?;
    tx.execute(
        "INSERT OR REPLACE INTO group_update_parts
         (group_id, sender, version, part, parts, name, members)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            &group_id[..],
            sender,
            version as i64,
            part,
            parts,
            name,
            blob
        ],
    )?;
    let have: i64 = tx.query_row(
        "SELECT count(*) FROM group_update_parts
         WHERE group_id = ?1 AND sender = ?2 AND version = ?3 AND parts = ?4",
        params![&group_id[..], sender, version as i64, parts],
        |r| r.get(0),
    )?;
    if have < parts as i64 {
        return Ok(None);
    }
    let rows: Vec<(String, Vec<u8>)> = {
        let mut stmt = tx.prepare(
            "SELECT name, members FROM group_update_parts
             WHERE group_id = ?1 AND sender = ?2 AND version = ?3 AND parts = ?4
             ORDER BY part",
        )?;
        let rows = stmt.query_map(params![&group_id[..], sender, version as i64, parts], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    tx.execute(
        "DELETE FROM group_update_parts WHERE group_id = ?1 AND version <= ?2",
        params![&group_id[..], version as i64],
    )?;
    let mut all = Vec::new();
    for (_, blob) in &rows {
        let Ok(mut members) = postcard::from_bytes::<Vec<GroupMemberWire>>(blob) else {
            return Ok(None);
        };
        all.append(&mut members);
    }
    // Nazwa musi być ta sama we wszystkich częściach.
    let name = rows[0].0.clone();
    if rows.iter().any(|(n, _)| *n != name) {
        return Ok(None);
    }
    Ok(Some((name, all)))
}

/// Nowa sesja nadawcy przy następnej wiadomości (ktoś odszedł albo został usunięty).
pub(crate) fn rotate(tx: &Transaction, group_id: &GroupId) -> Result<()> {
    tx.execute(
        "DELETE FROM group_outbound WHERE group_id = ?1",
        params![&group_id[..]],
    )?;
    tx.execute(
        "DELETE FROM group_key_shared WHERE group_id = ?1",
        params![&group_id[..]],
    )?;
    Ok(())
}

/// Po nowej sesji Olm z kontaktem: mógł stracić klucze — wyślemy mu je ponownie.
pub(crate) fn forget_shared_with(tx: &Transaction, contact_id: ContactId) -> Result<()> {
    tx.execute(
        "DELETE FROM group_key_shared WHERE contact_id = ?1",
        params![contact_id],
    )?;
    Ok(())
}

/// Usuwa wszystkie klucze grupy (opuszczenie, usunięcie grupy).
pub(crate) fn forget_group(tx: &Transaction, group_id: &GroupId) -> Result<()> {
    rotate(tx, group_id)?;
    tx.execute(
        "DELETE FROM group_inbound WHERE group_id = ?1",
        params![&group_id[..]],
    )?;
    tx.execute(
        "DELETE FROM group_update_parts WHERE group_id = ?1",
        params![&group_id[..]],
    )?;
    Ok(())
}

/// Klucz sesji Megolm od członka grupy.
pub(crate) fn receive_sender_key(
    tx: &Transaction,
    pickle_key: &[u8; 32],
    sender: ContactId,
    group_id: GroupId,
    key: &[u8],
) -> Result<()> {
    let member: bool = tx
        .query_row(
            "SELECT 1 FROM group_members m JOIN groups g ON g.id = m.group_id
             WHERE m.group_id = ?1 AND m.contact_id = ?2 AND g.left_at IS NULL",
            params![&group_id[..], sender],
            |_| Ok(true),
        )
        .optional()?
        .unwrap_or(false);
    let Ok(key) = SessionKey::from_bytes(key) else {
        return Ok(());
    };
    if !member {
        return Ok(());
    }
    let inbound = InboundGroupSession::new(&key, SessionConfig::version_1());
    tx.execute(
        "INSERT OR REPLACE INTO group_inbound (group_id, contact_id, pickle) VALUES (?1, ?2, ?3)",
        params![&group_id[..], sender, inbound.pickle().encrypt(pickle_key)],
    )?;
    Ok(())
}

/// Szyfruje wiadomość grupową raz, kluczem nadawcy, i dodaje tę samą ramkę
/// do kolejki każdego członka. Członkom bez mojego klucza najpierw go wysyła.
#[allow(clippy::too_many_arguments)]
pub(crate) fn send_with_sender_key(
    tx: &Transaction,
    me: &Me,
    pickle_key: &[u8; 32],
    group_id: &GroupId,
    sessions: &mut HashMap<ContactId, Session>,
    body: Body,
    message_id: &MessageId,
    now: i64,
) -> Result<()> {
    let stored: Option<(String, i64)> = tx
        .query_row(
            "SELECT pickle, messages FROM group_outbound WHERE group_id = ?1",
            params![&group_id[..]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let mut outbound = match stored {
        Some((p, n)) if n < ROTATE_AFTER_MESSAGES => {
            GroupSessionPickle::from_encrypted(&p, pickle_key)
                .map(GroupSession::from_pickle)
                .ok()
        }
        _ => None,
    };
    if outbound.is_none() {
        rotate(tx, group_id)?;
    }
    let mut outbound = outbound
        .take()
        .unwrap_or_else(|| GroupSession::new(SessionConfig::version_1()));

    // Klucz dla członków, którzy go jeszcze nie mają (w kolejce przed wiadomością).
    let key = outbound.session_key().to_bytes();
    let mut ids: Vec<ContactId> = sessions.keys().copied().collect();
    ids.sort_unstable();
    for id in &ids {
        let shared: bool = tx
            .query_row(
                "SELECT 1 FROM group_key_shared WHERE group_id = ?1 AND contact_id = ?2",
                params![&group_id[..], id],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if shared {
            continue;
        }
        let session = sessions.get_mut(id).expect("klucz z mapy");
        let frame = Frame::olm(
            me.curve,
            session.encrypt(
                Envelope::new(Body::GroupSenderKey {
                    group_id: *group_id,
                    key: key.clone(),
                })
                .to_bytes()?,
            )?,
        )
        .encode()?;
        Prometh::save_session(tx, pickle_key, *id, session)?;
        Prometh::enqueue(tx, *id, None, &frame, now, false)?;
        tx.execute(
            "INSERT OR IGNORE INTO group_key_shared (group_id, contact_id) VALUES (?1, ?2)",
            params![&group_id[..], id],
        )?;
    }

    // Jedna wiadomość Megolm — ta sama ramka dla wszystkich.
    let message = outbound.encrypt(Envelope::new(body).to_bytes()?);
    let mut payload = group_id.to_vec();
    payload.extend_from_slice(&message.to_bytes());
    let frame = Frame {
        sender: me.curve,
        payload: Payload::Megolm(payload),
    }
    .encode()?;
    for id in &ids {
        Prometh::enqueue(tx, *id, Some(message_id), &frame, now, false)?;
    }
    tx.execute(
        "INSERT INTO group_outbound (group_id, pickle, created_at, messages) VALUES (?1, ?2, ?3, 1)
         ON CONFLICT(group_id) DO UPDATE SET pickle = ?2, messages = messages + 1",
        params![&group_id[..], outbound.pickle().encrypt(pickle_key), now],
    )?;
    Ok(())
}

impl Prometh {
    /// Ramka Megolm od członka grupy: odszyfrowanie kluczem nadawcy,
    /// potem jak zwykła wiadomość grupowa (z potwierdzeniem jego sesją Olm).
    pub(crate) fn receive_megolm(
        &mut self,
        contact_id: ContactId,
        payload: &[u8],
        hash: &[u8; 32],
        now: i64,
    ) -> Result<Event> {
        if payload.len() <= 16 {
            return Ok(Event::Rejected(RejectReason::Malformed));
        }
        let group_id: GroupId = payload[..16].try_into().expect("16 bajtów");
        let Ok(message) = MegolmMessage::from_bytes(&payload[16..]) else {
            return Ok(Event::Rejected(RejectReason::Malformed));
        };
        let pickle_key = *self.pickle_key();
        let stored: Option<String> = self
            .connection()
            .query_row(
                "SELECT pickle FROM group_inbound WHERE group_id = ?1 AND contact_id = ?2",
                params![&group_id[..], contact_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(mut inbound) = stored.and_then(|p| {
            InboundGroupSessionPickle::from_encrypted(&p, &pickle_key)
                .map(InboundGroupSession::from_pickle)
                .ok()
        }) else {
            return Ok(Event::Rejected(RejectReason::DecryptionFailed));
        };
        let Ok(decrypted) = inbound.decrypt(&message) else {
            return Ok(Event::Rejected(RejectReason::DecryptionFailed));
        };
        let Ok(envelope) = Envelope::from_bytes(&decrypted.plaintext) else {
            return Ok(Event::Rejected(RejectReason::Malformed));
        };
        let Body::GroupText {
            group_id: inner,
            id,
            sent_at,
            text,
            reply_to,
        } = envelope.body
        else {
            return Ok(Event::Rejected(RejectReason::ProtocolViolation));
        };
        if inner != group_id {
            return Ok(Event::Rejected(RejectReason::ProtocolViolation));
        }
        let me = self.me_keys();
        let mut session = self.load_session(contact_id)?;
        let tx = self.connection_mut().transaction()?;
        tx.execute(
            "UPDATE contacts SET last_seen = ?1 WHERE id = ?2",
            params![now, contact_id],
        )?;
        let event = crate::groups::receive_text(
            &tx,
            &me,
            &mut session,
            contact_id,
            group_id,
            id,
            sent_at,
            text,
            reply_to,
            now,
        )?;
        if matches!(event, Event::Rejected(_)) {
            return Ok(event);
        }
        Prometh::save_session(&tx, &pickle_key, contact_id, &session)?;
        tx.execute(
            "UPDATE group_inbound SET pickle = ?1 WHERE group_id = ?2 AND contact_id = ?3",
            params![
                inbound.pickle().encrypt(&pickle_key),
                &group_id[..],
                contact_id
            ],
        )?;
        Prometh::mark_seen(&tx, hash, now)?;
        tx.commit()?;
        Ok(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::MAX_PAYLOAD;

    #[test]
    fn largest_group_update_fits_in_frames() {
        let members: Vec<GroupMemberWire> = (0..MAX_GROUP_MEMBERS)
            .map(|i| GroupMemberWire {
                curve25519: [i as u8; 32],
                ed25519: [(i / 256) as u8; 32],
                onion: format!("{}.onion", "q".repeat(120)),
                name: "ż".repeat(MAX_NAME_CHARS),
                admin: i == 0,
            })
            .collect();
        let parts = split_members(members.clone()).unwrap();
        assert!(parts.len() as u16 <= MAX_PARTS, "{} części", parts.len());
        let joined: Vec<GroupMemberWire> = parts.iter().flatten().cloned().collect();
        assert_eq!(joined, members, "kolejność i komplet zachowane");
        for (i, p) in parts.iter().enumerate() {
            let body = Body::GroupUpdatePart {
                group_id: [7; 16],
                version: u64::MAX / 2,
                name: "ż".repeat(MAX_NAME_CHARS),
                part: i as u16,
                parts: parts.len() as u16,
                members: p.clone(),
            };
            let len = Envelope::new(body).to_bytes().unwrap().len();
            // Zapas na nagłówek i uwierzytelnienie wiadomości Olm (także pre-key).
            assert!(len + 400 < MAX_PAYLOAD, "część {i}: {len} bajtów");
        }
    }
}
