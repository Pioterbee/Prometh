//! Znikające wiadomości (US-7.1).
//!
//! Czas znikania jest ustawieniem rozmowy, wspólnym dla obu stron: zmiana jest
//! wysyłana do kontaktu i odnotowana w rozmowie komunikatem systemowym.
//! Wiadomość zapamiętuje czas obowiązujący w chwili wysłania/odebrania.
//!
//! Odliczanie:
//! - u odbiorcy — od przeczytania,
//! - u nadawcy — od dostarczenia, a jeśli przyjdzie potwierdzenie przeczytania,
//!   od przeczytania (gdy potwierdzenia są wyłączone, nadawca nie zna chwili
//!   przeczytania, więc liczy od dostarczenia).
//!
//! Po upływie czasu wiadomość jest usuwana z bazy (z plikiem i reakcjami;
//! baza ma `secure_delete`). Znikających wiadomości nie ma w kopii zapasowej.

use rusqlite::{params, Transaction};

use crate::error::{Error, Result};
use crate::messenger::{random_bytes, Prometh};
use crate::protocol::{Body, Envelope, MessageId};
use crate::types::*;

/// Czytelny opis czasu znikania.
pub fn describe(seconds: u32) -> &'static str {
    match seconds {
        0 => "wyłączone",
        300 => "5 minut",
        3600 => "1 godzina",
        86_400 => "1 dzień",
        604_800 => "7 dni",
        _ => "inny czas",
    }
}

fn valid(seconds: u32) -> bool {
    seconds == 0 || DISAPPEARING_OPTIONS.contains(&seconds)
}

/// Zapisuje ustawienie i komunikat systemowy w rozmowie.
pub(crate) fn apply(
    tx: &Transaction,
    contact_id: ContactId,
    seconds: u32,
    by_me: bool,
    now: i64,
) -> Result<()> {
    tx.execute(
        "UPDATE contacts SET disappear_secs = ?1 WHERE id = ?2",
        params![seconds, contact_id],
    )?;
    let who = if by_me {
        "Ustawiono"
    } else {
        "Kontakt ustawił"
    };
    let text = if seconds == 0 {
        format!("{who}: wiadomości nie znikają")
    } else {
        format!("{who} znikające wiadomości: {}", describe(seconds))
    };
    let id: MessageId = random_bytes()?;
    tx.execute(
        "INSERT INTO messages (id, contact_id, outgoing, body, sent_at, received_at, status, kind)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, 2)",
        params![
            &id[..],
            contact_id,
            by_me,
            text,
            now,
            MessageStatus::Read.to_i64()
        ],
    )?;
    Ok(())
}

/// Odebrana zmiana ustawienia od kontaktu.
pub(crate) fn receive(
    tx: &Transaction,
    contact_id: ContactId,
    seconds: u32,
    now: i64,
) -> Result<Event> {
    if !valid(seconds) {
        return Ok(Event::Rejected(RejectReason::ProtocolViolation));
    }
    apply(tx, contact_id, seconds, false, now)?;
    Ok(Event::DisappearingChanged {
        contact_id,
        seconds,
    })
}

/// Rozpoczyna odliczanie dla podanych wiadomości (jeśli są znikające).
/// `restart` = licz od nowa (przeczytanie po wcześniejszym dostarczeniu).
pub(crate) fn start_countdown(
    tx: &Transaction,
    ids: &[MessageId],
    now: i64,
    restart: bool,
) -> Result<()> {
    let sql = if restart {
        "UPDATE messages SET expire_at = max(coalesce(expire_at, 0), ?1 + ephemeral_secs * 1000)
         WHERE id = ?2 AND ephemeral_secs IS NOT NULL"
    } else {
        "UPDATE messages SET expire_at = ?1 + ephemeral_secs * 1000
         WHERE id = ?2 AND ephemeral_secs IS NOT NULL AND expire_at IS NULL"
    };
    for id in ids {
        tx.execute(sql, params![now, &id[..]])?;
    }
    Ok(())
}

impl Prometh {
    /// Ustawia czas znikania wiadomości w rozmowie (0 = wyłączone) i powiadamia kontakt.
    pub fn set_disappearing(
        &mut self,
        contact_id: ContactId,
        seconds: u32,
        now: i64,
    ) -> Result<()> {
        if !valid(seconds) {
            return Err(Error::InvalidMessage("niedozwolony czas znikania"));
        }
        if self.contact(contact_id)?.state != ContactState::Active {
            return Err(Error::InvalidContactState("kontakt nie jest aktywny"));
        }
        let mut session = self.load_session(contact_id)?;
        let frame = self.seal(
            &mut session,
            &Envelope::new(Body::SetDisappearing { seconds }),
        )?;
        let pickle_key = *self.pickle_key();
        let tx = self.connection_mut().transaction()?;
        apply(&tx, contact_id, seconds, true, now)?;
        Prometh::save_session(&tx, &pickle_key, contact_id, &session)?;
        Prometh::enqueue(&tx, contact_id, None, &frame, now, false)?;
        tx.commit()?;
        Ok(())
    }

    /// Usuwa wiadomości, których czas minął. Wywoływane przy każdym przejrzeniu
    /// kolejki; aplikacja może wołać częściej, gdy rozmowa jest otwarta.
    /// Zwraca liczbę usuniętych wiadomości.
    pub fn purge_expired(&mut self, now: i64) -> Result<usize> {
        Ok(self.connection().execute(
            "DELETE FROM messages WHERE expire_at IS NOT NULL AND expire_at <= ?1",
            params![now],
        )?)
    }
}
