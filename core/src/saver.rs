//! Tryb oszczędzania baterii (US-4.4) — część niezależna od Androida.
//!
//! W trybie oszczędnym telefon łączy się z siecią co ok. 15 minut na krótko.
//! Nadawcy nie wiedzą, kiedy to nastąpi, a ich ponowienia (co 30 s, 2 min,
//! 10 min, potem co 30 min) mogłyby stale trafiać w przerwy. Dlatego po
//! połączeniu telefon wysyła kontaktom, z którymi ostatnio rozmawiał, krótką
//! zaszyfrowaną wiadomość „jestem w sieci” — na nią nadawca od razu wysyła
//! swoją kolejkę.

use rusqlite::params;

use crate::error::Result;
use crate::frame::Frame;
use crate::messenger::Prometh;
use crate::protocol::{Body, Envelope};
use crate::types::*;

impl Prometh {
    /// Daje znać kontaktom z niedawnych rozmów, że jestem w sieci.
    /// Pomija kontakty, do których i tak coś wysyłam (to samo je obudzi).
    /// Zwraca liczbę powiadomionych kontaktów.
    pub fn announce_awake(&mut self, now: i64) -> Result<u32> {
        let targets: Vec<ContactId> = {
            let mut stmt = self.connection().prepare(
                "SELECT c.id FROM contacts c JOIN sessions s ON s.contact_id = c.id
                 WHERE c.state IN (?1, ?2) AND c.reset_nonce IS NULL
                   AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.contact_id = c.id AND o.held = 0)
                   AND max(coalesce(c.last_seen, 0),
                           coalesce((SELECT max(m.sent_at) FROM messages m
                                     WHERE m.contact_id = c.id AND m.kind != 2), 0),
                           coalesce((SELECT max(m.sent_at) FROM messages m
                                     JOIN group_members g ON g.group_id = m.group_id
                                     WHERE g.contact_id = c.id AND m.kind != 2), 0)) >= ?3
                 ORDER BY coalesce(c.last_seen, 0) DESC
                 LIMIT ?4",
            )?;
            let rows = stmt.query_map(
                params![
                    ContactState::Active.to_i64(),
                    ContactState::GroupOnly.to_i64(),
                    now - AWAKE_RECENT_MS,
                    AWAKE_MAX_CONTACTS as i64
                ],
                |r| r.get(0),
            )?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let me = self.account().curve25519_key();
        let pickle_key = *self.pickle_key();
        let mut sealed = Vec::new();
        for id in &targets {
            let mut session = self.load_session(*id)?;
            let message = session.encrypt(Envelope::new(Body::Awake).to_bytes()?)?;
            sealed.push((*id, session, Frame::olm(me, message).encode()?));
        }
        let tx = self.connection_mut().transaction()?;
        for (id, session, frame) in sealed {
            Prometh::save_session(&tx, &pickle_key, id, &session)?;
            Prometh::enqueue(&tx, id, None, &frame, now, false)?;
        }
        tx.commit()?;
        Ok(targets.len() as u32)
    }

    /// Ile ramek czeka na wysłanie (bez wstrzymanych do akceptacji kontaktu).
    /// Telefon w trybie oszczędnym zostaje w sieci, dopóki kolejka nie opustoszeje.
    pub fn outbox_pending(&self) -> Result<u32> {
        let n: i64 =
            self.connection()
                .query_row("SELECT count(*) FROM outbox WHERE held = 0", [], |r| {
                    r.get(0)
                })?;
        Ok(n as u32)
    }
}
