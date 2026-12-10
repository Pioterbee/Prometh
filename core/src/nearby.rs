//! Tryb lokalny bez internetu (US-5.1–5.3, US-2.5) — część niezależna od radia.
//!
//! Telefon w pobliżu ogłasza krótkie **oznaczenie** (8 bajtów), które zmienia
//! się co 15 minut: HMAC-SHA256 z mojego klucza w pobliżu i numeru okresu.
//! Klucz znają tylko moje kontakty (dostają go zaszyfrowaną wiadomością albo
//! w zaproszeniu), więc tylko one rozpoznają mój telefon, a obcy widzą losowe
//! bajty, których nie da się powiązać z wcześniejszymi.
//!
//! Samo łącze (Bluetooth, Wi-Fi) przenosi te same zaszyfrowane ramki co Tor;
//! rdzeń zapamiętuje tylko, którą drogą poszła wiadomość.

use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use crate::error::Result;
use crate::frame::Frame;
use crate::invite::InviteKind;
use crate::messenger::{random_bytes, Prometh};
use crate::protocol::{Body, Envelope, MessageId};
use crate::types::*;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// Mój klucz w pobliżu — tworzony przy pierwszym użyciu.
pub(crate) fn my_key(conn: &Connection) -> Result<[u8; 32]> {
    let stored: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key = 'nearby_key'", [], |r| {
            r.get(0)
        })
        .optional()?;
    if let Some(k) = stored.as_deref().and_then(unhex32) {
        return Ok(k);
    }
    let k: [u8; 32] = random_bytes()?;
    conn.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES ('nearby_key', ?1)",
        params![hex(&k)],
    )?;
    Ok(k)
}

fn hmac_sha256(key: &[u8; 32], msg: &[u8]) -> [u8; 32] {
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..32 {
        ipad[i] ^= key[i];
        opad[i] ^= key[i];
    }
    let inner = Sha256::new()
        .chain_update(ipad)
        .chain_update(msg)
        .finalize();
    Sha256::new()
        .chain_update(opad)
        .chain_update(inner)
        .finalize()
        .into()
}

/// Oznaczenie dla klucza w danym okresie.
pub fn token_for(key: &[u8; 32], epoch: i64) -> [u8; NEARBY_TOKEN_LEN] {
    let mut msg = b"prometh-nearby-v1".to_vec();
    msg.extend_from_slice(&epoch.to_be_bytes());
    let mac = hmac_sha256(key, &msg);
    mac[..NEARBY_TOKEN_LEN].try_into().expect("długość stała")
}

fn epoch(now: i64) -> i64 {
    now.div_euclid(NEARBY_EPOCH_MS)
}

impl Prometh {
    /// Moje bieżące oznaczenie do ogłaszania w pobliżu.
    pub fn nearby_token(&self, now: i64) -> Result<[u8; NEARBY_TOKEN_LEN]> {
        Ok(token_for(&my_key(self.connection())?, epoch(now)))
    }

    /// Który kontakt ogłasza to oznaczenie? Sprawdza okres bieżący i sąsiednie
    /// (zegary telefonów mogą się różnić). Zablokowani są pomijani.
    pub fn match_nearby_token(&self, token: &[u8], now: i64) -> Result<Option<ContactId>> {
        if token.len() != NEARBY_TOKEN_LEN {
            return Ok(None);
        }
        let mut stmt = self.connection().prepare(
            "SELECT id, nearby_key FROM contacts WHERE nearby_key IS NOT NULL AND state != ?1",
        )?;
        let rows = stmt.query_map(params![ContactState::Blocked.to_i64()], |r| {
            Ok((r.get::<_, ContactId>(0)?, r.get::<_, Vec<u8>>(1)?))
        })?;
        let e = epoch(now);
        for row in rows {
            let (id, key) = row?;
            let Ok(key) = <[u8; 32]>::try_from(key.as_slice()) else {
                continue;
            };
            if (e - 1..=e + 1).any(|x| token_for(&key, x).as_slice() == token) {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// Mój klucz Curve25519 — pierwsza wiadomość na łączu lokalnym.
    pub fn identity_key(&self) -> [u8; 32] {
        self.account().curve25519_key().to_bytes()
    }

    /// Kontakt o tym kluczu Curve25519 (także członek grupy, także zablokowany).
    pub fn contact_by_key(&self, curve25519: &[u8; 32]) -> Result<Option<Contact>> {
        let id: Option<ContactId> = self
            .connection()
            .query_row(
                "SELECT id FROM contacts WHERE curve25519 = ?1",
                params![&curve25519[..]],
                |r| r.get(0),
            )
            .optional()?;
        id.map(|id| self.contact(id)).transpose()
    }

    /// Czy mam ważne, nieużyte zaproszenie — wtedy łącze lokalne przyjmuje
    /// także nieznany telefon (parowanie bez internetu).
    pub fn has_open_invites(&self, now: i64) -> Result<bool> {
        Ok(self.connection().query_row(
            "SELECT EXISTS (SELECT 1 FROM invites WHERE used = 0 AND expires_at >= ?1)",
            params![now],
            |r| r.get(0),
        )?)
    }

    /// Wizytówka do pokazania osobom w pobliżu (US-2.5): zaproszenie typu
    /// „link” ważne 5 minut — dodanie wymaga więc potwierdzenia drugiej strony.
    pub fn nearby_card(&mut self, now: i64) -> Result<String> {
        self.create_invite(InviteKind::Link, NEARBY_CARD_TTL_MS, now)
    }

    /// Ramki gotowe do wysłania jednemu kontaktowi — dla łącza lokalnego.
    /// W odróżnieniu od [`Prometh::due_frames`] pomija odstęp ponawiania:
    /// kontakt jest obok, więc próbujemy od razu.
    pub fn due_frames_for(
        &mut self,
        contact_id: ContactId,
        now: i64,
    ) -> Result<Vec<OutgoingFrame>> {
        self.prepare_due(now)?;
        let mut stmt = self.connection().prepare(
            "SELECT o.id, o.contact_id, c.onion, o.frame FROM outbox o
             JOIN contacts c ON c.id = o.contact_id
             WHERE o.held = 0 AND o.contact_id = ?1
             ORDER BY o.id",
        )?;
        let rows = stmt.query_map(params![contact_id], |r| {
            Ok(OutgoingFrame {
                outbox_id: r.get(0)?,
                contact_id: r.get(1)?,
                onion: r.get(2)?,
                bytes: r.get(3)?,
                mailbox: None,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Ramka dotarła wskazaną drogą — zapamiętujemy ją przy wiadomości (US-5.3).
    pub fn frame_sent_via(&mut self, outbox_id: OutboxId, route: Route, now: i64) -> Result<()> {
        self.connection().execute(
            "UPDATE messages SET route = ?1
             WHERE id = (SELECT message_id FROM outbox WHERE id = ?2) AND outgoing = 1",
            params![route.to_i64(), outbox_id],
        )?;
        self.frame_sent(outbox_id, now)
    }

    /// Odbiór ramki z zapamiętaniem drogi, którą przyszła wiadomość.
    pub fn receive_frame_via(&mut self, bytes: &[u8], route: Route, now: i64) -> Result<Event> {
        let event = self.receive_frame(bytes, now)?;
        let id: Option<&MessageId> = match &event {
            Event::MessageReceived { message_id, .. }
            | Event::GroupMessageReceived { message_id, .. }
            | Event::FileOffered { message_id, .. } => Some(message_id),
            _ => None,
        };
        if let Some(id) = id {
            self.connection().execute(
                "UPDATE messages SET route = ?1 WHERE id = ?2 AND outgoing = 0",
                params![route.to_i64(), &id[..]],
            )?;
        }
        Ok(event)
    }

    /// Wysyła mój klucz w pobliżu kontaktom, które go jeszcze nie mają
    /// (aktywnym i członkom grup — nie obcym prośbom o kontakt).
    pub(crate) fn share_nearby_keys(&mut self, now: i64) -> Result<()> {
        let targets: Vec<ContactId> = {
            let mut stmt = self.connection().prepare(
                "SELECT c.id FROM contacts c JOIN sessions s ON s.contact_id = c.id
                 WHERE c.nearby_sent = 0 AND c.reset_nonce IS NULL AND c.state IN (?1, ?2)",
            )?;
            let rows = stmt.query_map(
                params![
                    ContactState::Active.to_i64(),
                    ContactState::GroupOnly.to_i64()
                ],
                |r| r.get(0),
            )?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if targets.is_empty() {
            return Ok(());
        }
        let key = my_key(self.connection())?;
        let me = self.account().curve25519_key();
        let pickle_key = *self.pickle_key();
        let mut sealed = Vec::new();
        for id in targets {
            let mut session = self.load_session(id)?;
            let message = session.encrypt(Envelope::new(Body::NearbyKey { key }).to_bytes()?)?;
            sealed.push((id, session, Frame::olm(me, message).encode()?));
        }
        let tx = self.connection_mut().transaction()?;
        for (id, session, frame) in sealed {
            Prometh::save_session(&tx, &pickle_key, id, &session)?;
            Prometh::enqueue(&tx, id, None, &frame, now, false)?;
            tx.execute(
                "UPDATE contacts SET nearby_sent = 1 WHERE id = ?1",
                params![id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}
