//! Skrzynka offline (US-9.1–9.3).
//!
//! Skrzynka to ta sama aplikacja na drugim urządzeniu użytkownika (stary
//! telefon, Raspberry Pi), uruchomiona w trybie „Skrzynka”. Ma własny adres
//! `.onion` i przechowuje **wyłącznie ramki** — te same, zaszyfrowane end-to-end
//! bajty, które nadawca wysłałby wprost do telefonu. Kluczy do ich odczytania
//! nie ma.
//!
//! - **Parowanie (US-9.2):** skrzynka pokazuje kod QR z adresem i jednorazowym
//!   sekretem. Telefon właściciela łączy się, podaje sekret i podpisuje go
//!   swoim kluczem Ed25519 — od tej chwili skrzynka zna klucz właściciela.
//!   Telefon przekazuje adres skrzynki kontaktom (zaszyfrowaną wiadomością).
//! - **Zostawianie:** gdy wysyłka wprost do kontaktu się nie udaje (co najmniej
//!   druga próba) i kontakt ma skrzynkę, nadawca zostawia ramki w skrzynce.
//!   Wiadomość ma status „wysłana” dopiero po potwierdzeniu od odbiorcy.
//! - **Odbiór (US-9.3):** właściciel łączy się przy starcie i co 15 minut,
//!   podpisuje losowe wyzwanie skrzynki i pobiera ramki; każda potwierdzona
//!   ramka znika ze skrzynki. Skrzynka trzyma ramki najwyżej 30 dni.

use rusqlite::{params, OptionalExtension};
use vodozemac::{Ed25519PublicKey, Ed25519Signature};

use crate::error::{Error, Result};
use crate::frame::FRAME_SIZES;
use crate::messenger::{random_bytes, Prometh};
use crate::protocol::{Body, Envelope};
use crate::types::*;

/// Jak długo skrzynka przechowuje ramkę.
pub const MAILBOX_RETENTION_MS: i64 = 30 * 24 * 3600 * 1000;
/// Ile miejsca skrzynka przeznacza na ramki (wszystkich nadawców razem).
pub const MAILBOX_QUOTA_BYTES: i64 = 256 * 1024 * 1024;
/// Ważność kodu parowania.
pub const MAILBOX_PAIRING_TTL_MS: i64 = 10 * 60 * 1000;
/// Przedrostek kodu parowania (kod QR skrzynki).
pub const MAILBOX_CODE_PREFIX: &str = "prometh-skrzynka:";

const SIGN_CONTEXT: &[u8] = b"prometh-skrzynka-v1";
/// Cel podpisu przy parowaniu.
pub const PURPOSE_PAIR: &[u8] = b"pair";
/// Cel podpisu przy pobieraniu.
pub const PURPOSE_FETCH: &[u8] = b"fetch";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

fn valid_onion(onion: &str) -> bool {
    !onion.is_empty()
        && onion.len() <= 128
        && onion.ends_with(".onion")
        && onion
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.')
}

/// Bajty podpisywane przez właściciela.
fn signed_message(purpose: &[u8], challenge: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(SIGN_CONTEXT.len() + purpose.len() + challenge.len() + 2);
    m.extend_from_slice(SIGN_CONTEXT);
    m.push(purpose.len() as u8);
    m.extend_from_slice(purpose);
    m.push(challenge.len() as u8);
    m.extend_from_slice(challenge);
    m
}

/// Odczytuje kod parowania: adres skrzynki i jednorazowy sekret.
pub fn parse_mailbox_code(code: &str) -> Result<(String, [u8; 32])> {
    let bad = || Error::InvalidMessage("to nie jest kod skrzynki Prometh");
    let rest = code
        .trim()
        .strip_prefix(MAILBOX_CODE_PREFIX)
        .ok_or_else(bad)?;
    let (onion, secret) = rest.rsplit_once(':').ok_or_else(bad)?;
    if !valid_onion(onion) {
        return Err(bad());
    }
    Ok((onion.to_string(), unhex32(secret).ok_or_else(bad)?))
}

/// Stan skrzynki do wyświetlenia na jej ekranie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailboxStats {
    /// Liczba przechowywanych ramek.
    pub frames: u32,
    /// Ich łączny rozmiar w bajtach.
    pub bytes: u64,
    /// Kiedy przyszła najstarsza (ms), jeśli jakaś jest.
    pub oldest_at: Option<i64>,
}

impl Prometh {
    fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .connection()
            .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    fn set_meta(&self, key: &str, value: Option<&str>) -> Result<()> {
        match value {
            Some(v) => self.connection().execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
                params![key, v],
            )?,
            None => self
                .connection()
                .execute("DELETE FROM meta WHERE key = ?1", params![key])?,
        };
        Ok(())
    }

    // ------------------------------------------------------------------
    // Urządzenie w trybie „Skrzynka” (US-9.1)
    // ------------------------------------------------------------------

    /// Włącza albo wyłącza tryb skrzynki (wybierany przy pierwszym uruchomieniu).
    pub fn set_mailbox_mode(&mut self, on: bool) -> Result<()> {
        self.set_meta("mailbox_mode", on.then_some("1"))
    }

    pub fn is_mailbox(&self) -> Result<bool> {
        Ok(self.meta("mailbox_mode")?.as_deref() == Some("1"))
    }

    /// Nowy jednorazowy kod parowania (do kodu QR); wymaga własnego adresu.
    pub fn mailbox_pairing_code(&mut self, now: i64) -> Result<String> {
        if !self.is_mailbox()? {
            return Err(Error::InvalidMessage("to urządzenie nie jest skrzynką"));
        }
        let onion = self.profile()?.onion;
        if !valid_onion(&onion) {
            return Err(Error::InvalidMessage("nieprawidłowy adres onion"));
        }
        let secret: [u8; 32] = random_bytes()?;
        self.set_meta("mailbox_pair_secret", Some(&hex(&secret)))?;
        self.set_meta(
            "mailbox_pair_until",
            Some(&(now + MAILBOX_PAIRING_TTL_MS).to_string()),
        )?;
        Ok(format!("{MAILBOX_CODE_PREFIX}{onion}:{}", hex(&secret)))
    }

    /// Przyjmuje parowanie od telefonu właściciela. `false` — zły albo
    /// wygasły sekret lub zły podpis (nic się nie zmienia).
    pub fn mailbox_accept_pairing(
        &mut self,
        secret: &[u8; 32],
        owner_ed25519: &[u8; 32],
        signature: &[u8],
        now: i64,
    ) -> Result<bool> {
        if !self.is_mailbox()? {
            return Ok(false);
        }
        let expected = self.meta("mailbox_pair_secret")?.and_then(|s| unhex32(&s));
        let until: i64 = self
            .meta("mailbox_pair_until")?
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        // Porównanie w stałym czasie — sekret jest jedynym zabezpieczeniem parowania.
        let matches = expected.is_some_and(|e| {
            e.iter()
                .zip(secret.iter())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                == 0
        });
        if !matches || now > until || !verify(owner_ed25519, PURPOSE_PAIR, secret, signature) {
            return Ok(false);
        }
        let previous = self.meta("mailbox_owner")?;
        let tx = self.connection_mut().transaction()?;
        if previous.as_deref() != Some(hex(owner_ed25519).as_str()) {
            // Nowy właściciel — ramki poprzedniego nie są dla niego.
            tx.execute("DELETE FROM mailbox_frames", [])?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('mailbox_owner', ?1)",
            params![hex(owner_ed25519)],
        )?;
        tx.execute(
            "DELETE FROM meta WHERE key IN ('mailbox_pair_secret', 'mailbox_pair_until')",
            [],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Klucz Ed25519 właściciela (hex), jeśli skrzynka jest sparowana.
    pub fn mailbox_owner(&self) -> Result<Option<String>> {
        self.meta("mailbox_owner")
    }

    /// Losowe wyzwanie do podpisania przez właściciela przy pobieraniu.
    pub fn mailbox_challenge(&self) -> Result<[u8; 32]> {
        random_bytes()
    }

    /// Czy to właściciel podpisał wyzwanie.
    pub fn mailbox_verify_owner(
        &self,
        challenge: &[u8; 32],
        ed25519: &[u8; 32],
        signature: &[u8],
    ) -> Result<bool> {
        let Some(owner) = self.meta("mailbox_owner")?.and_then(|s| unhex32(&s)) else {
            return Ok(false);
        };
        Ok(&owner == ed25519 && verify(ed25519, PURPOSE_FETCH, challenge, signature))
    }

    /// Zostawia ramkę dla właściciela. `false` — skrzynka jej nie przyjęła
    /// (to nie skrzynka, brak właściciela, ramka nie wygląda na ramkę Prometh,
    /// brak miejsca).
    pub fn mailbox_store(&mut self, frame: &[u8], now: i64) -> Result<bool> {
        if !self.is_mailbox()? || self.mailbox_owner()?.is_none() {
            return Ok(false);
        }
        if !FRAME_SIZES.contains(&frame.len()) || !frame.starts_with(b"PM") {
            return Ok(false);
        }
        self.mailbox_purge(now)?;
        let used: i64 = self.connection().query_row(
            "SELECT coalesce(sum(length(frame)), 0) FROM mailbox_frames",
            [],
            |r| r.get(0),
        )?;
        if used + frame.len() as i64 > MAILBOX_QUOTA_BYTES {
            return Ok(false);
        }
        self.connection().execute(
            "INSERT INTO mailbox_frames (received_at, frame) VALUES (?1, ?2)",
            params![now, frame],
        )?;
        Ok(true)
    }

    /// Najstarsze ramki do wydania właścicielowi: (identyfikator, bajty).
    pub fn mailbox_frames(&mut self, now: i64, limit: u32) -> Result<Vec<(i64, Vec<u8>)>> {
        self.mailbox_purge(now)?;
        let mut stmt = self
            .connection()
            .prepare("SELECT id, frame FROM mailbox_frames ORDER BY id LIMIT ?1")?;
        let rows = stmt.query_map(params![limit], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Właściciel potwierdził odbiór ramki — usuwamy ją.
    pub fn mailbox_remove(&mut self, id: i64) -> Result<()> {
        self.connection()
            .execute("DELETE FROM mailbox_frames WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Usuwa ramki starsze niż 30 dni.
    pub fn mailbox_purge(&mut self, now: i64) -> Result<u32> {
        let n = self.connection().execute(
            "DELETE FROM mailbox_frames WHERE received_at < ?1",
            params![now - MAILBOX_RETENTION_MS],
        )?;
        Ok(n as u32)
    }

    pub fn mailbox_stats(&self) -> Result<MailboxStats> {
        Ok(self.connection().query_row(
            "SELECT count(*), coalesce(sum(length(frame)), 0), min(received_at) FROM mailbox_frames",
            [],
            |r| {
                Ok(MailboxStats {
                    frames: r.get::<_, i64>(0)? as u32,
                    bytes: r.get::<_, i64>(1)? as u64,
                    oldest_at: r.get(2)?,
                })
            },
        )?)
    }

    // ------------------------------------------------------------------
    // Telefon właściciela (US-9.2, 9.3)
    // ------------------------------------------------------------------

    /// Podpis właściciela: (mój klucz Ed25519, podpis) — do parowania i pobierania.
    pub fn mailbox_sign(&self, purpose: &[u8], challenge: &[u8]) -> ([u8; 32], Vec<u8>) {
        let ed = self.account().ed25519_key().as_bytes().to_owned();
        let sig = self
            .account()
            .sign(signed_message(purpose, challenge))
            .to_bytes()
            .to_vec();
        (ed, sig)
    }

    /// Ustawia (po udanym parowaniu) albo usuwa adres mojej skrzynki.
    /// Kontakty dostaną zmianę przy najbliższym przeglądzie kolejki.
    pub fn set_my_mailbox(&mut self, onion: Option<&str>) -> Result<()> {
        if let Some(o) = onion {
            if !valid_onion(o) {
                return Err(Error::InvalidMessage("nieprawidłowy adres onion"));
            }
        }
        self.set_meta("my_mailbox", onion)
    }

    /// Adres mojej skrzynki, jeśli jest sparowana.
    pub fn my_mailbox(&self) -> Result<Option<String>> {
        self.meta("my_mailbox")
    }

    /// Adres skrzynki kontaktu (jeśli ją ma).
    pub fn contact_mailbox(&self, contact_id: ContactId) -> Result<Option<String>> {
        Ok(self
            .connection()
            .query_row(
                "SELECT mailbox FROM contacts WHERE id = ?1",
                params![contact_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten())
    }

    /// Ramka została zostawiona w skrzynce odbiorcy: znika z kolejki, ale
    /// wiadomość czeka na potwierdzenie dostarczenia od samego odbiorcy.
    pub fn frame_deposited(&mut self, outbox_id: OutboxId, _now: i64) -> Result<()> {
        let tx = self.connection_mut().transaction()?;
        tx.execute(
            "UPDATE messages SET route = ?1
             WHERE id = (SELECT message_id FROM outbox WHERE id = ?2) AND outgoing = 1",
            params![Route::Mailbox.to_i64(), outbox_id],
        )?;
        tx.execute("DELETE FROM outbox WHERE id = ?1", params![outbox_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Wysyła kontaktom aktualny adres mojej skrzynki (pusty — skrzynka odłączona).
    pub(crate) fn share_mailbox(&mut self, now: i64) -> Result<()> {
        let mine = self.my_mailbox()?.unwrap_or_default();
        let targets: Vec<ContactId> = {
            let mut stmt = self.connection().prepare(
                "SELECT c.id FROM contacts c JOIN sessions s ON s.contact_id = c.id
                 WHERE c.reset_nonce IS NULL AND c.state = ?1
                   AND coalesce(c.mailbox_sent, '') != ?2",
            )?;
            let rows =
                stmt.query_map(params![ContactState::Active.to_i64(), mine], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if targets.is_empty() {
            return Ok(());
        }
        let me = self.account().curve25519_key();
        let pickle_key = *self.pickle_key();
        let mut sealed = Vec::new();
        for id in targets {
            let mut session = self.load_session(id)?;
            let message = session.encrypt(
                Envelope::new(Body::Mailbox {
                    onion: mine.clone(),
                })
                .to_bytes()?,
            )?;
            sealed.push((id, session, crate::frame::Frame::olm(me, message).encode()?));
        }
        let tx = self.connection_mut().transaction()?;
        for (id, session, frame) in sealed {
            Prometh::save_session(&tx, &pickle_key, id, &session)?;
            Prometh::enqueue(&tx, id, None, &frame, now, false)?;
            tx.execute(
                "UPDATE contacts SET mailbox_sent = ?1 WHERE id = ?2",
                params![mine, id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

/// Zapisuje adres skrzynki kontaktu (z wiadomości [`Body::Mailbox`]).
pub(crate) fn receive_mailbox(
    tx: &rusqlite::Transaction,
    contact_id: ContactId,
    onion: &str,
) -> Result<()> {
    let value = if onion.is_empty() {
        None
    } else if valid_onion(onion) {
        Some(onion)
    } else {
        return Ok(()); // błędny adres — ignorujemy
    };
    tx.execute(
        "UPDATE contacts SET mailbox = ?1 WHERE id = ?2",
        params![value, contact_id],
    )?;
    Ok(())
}

fn verify(ed25519: &[u8; 32], purpose: &[u8], challenge: &[u8], signature: &[u8]) -> bool {
    let Ok(key) = Ed25519PublicKey::from_slice(ed25519) else {
        return false;
    };
    let Ok(sig) = Ed25519Signature::from_slice(signature) else {
        return false;
    };
    key.verify(&signed_message(purpose, challenge), &sig)
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_round_trip_and_garbage() {
        let onion = "abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwx.onion";
        let code = format!("{MAILBOX_CODE_PREFIX}{onion}:{}", hex(&[7u8; 32]));
        assert_eq!(
            parse_mailbox_code(&code).unwrap(),
            (onion.to_string(), [7u8; 32])
        );
        for bad in [
            "",
            "prometh-skrzynka:",
            "prometh-skrzynka:x.onion:00",
            "prometh:abc.onion:0707",
            &format!("{MAILBOX_CODE_PREFIX}ABC.onion:{}", hex(&[7u8; 32])),
            &format!("{MAILBOX_CODE_PREFIX}abc.com:{}", hex(&[7u8; 32])),
            &format!("{MAILBOX_CODE_PREFIX}abc.onion:{}zz", &hex(&[7u8; 32])[2..]),
        ] {
            assert!(parse_mailbox_code(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn signed_message_separates_purposes() {
        assert_ne!(
            signed_message(PURPOSE_PAIR, &[1; 32]),
            signed_message(PURPOSE_FETCH, &[1; 32])
        );
    }
}
