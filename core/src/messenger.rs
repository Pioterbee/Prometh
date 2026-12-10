//! Główny obiekt rdzenia: [`Prometh`].
//!
//! Rdzeń nie wykonuje żadnych operacji sieciowych. Warstwa transportu
//! (Tor, Bluetooth) pobiera ramki przez [`Prometh::due_frames`], wysyła je
//! i zgłasza wynik, a odebrane bajty przekazuje do [`Prometh::receive_frame`].
//! Czas jest zawsze podawany z zewnątrz (`now`, ms od epoki), co ułatwia testy.
//!
//! Każda zmiana stanu kryptograficznego (konto, sesja) jest zapisywana w tej
//! samej transakcji co skutki wiadomości, żeby awaria w połowie nie
//! rozsynchronizowała ratchetu z historią.

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};
use vodozemac::olm::{Account, AccountPickle, OlmMessage, Session, SessionConfig, SessionPickle};
use vodozemac::{Curve25519PublicKey, Ed25519PublicKey, Ed25519Signature};
use zeroize::Zeroizing;

use crate::disappearing;
use crate::error::{Error, Result};
use crate::files;
use crate::frame::{Frame, Payload};
use crate::groups::{self, Me};
use crate::invite::{Invite, InviteKind};
use crate::protocol::{
    control_signed_message, hello_signed_message, Body, Control, ControlBody, Envelope, MessageId,
};
use crate::safety;
use crate::store;
use crate::types::*;

/// Rdzeń komunikatora dla jednego użytkownika (jednej bazy).
pub struct Prometh {
    conn: Connection,
    account: Account,
    pickle_key: Zeroizing<[u8; 32]>,
}

/// Niedostarczona wiadomość do ponownego zaszyfrowania: id, treść, czas, odpowiedź na, rodzaj.
type PendingRow = (Vec<u8>, String, i64, Option<Vec<u8>>, i64);

fn session_config() -> SessionConfig {
    SessionConfig::version_1()
}

pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b)?;
    Ok(b)
}

pub(crate) fn validate_name(name: &str) -> Result<String> {
    let name = name.trim();
    let chars = name.chars().count();
    if chars == 0 || chars > MAX_NAME_CHARS {
        return Err(Error::InvalidMessage("nazwa musi mieć od 1 do 40 znaków"));
    }
    Ok(name.to_owned())
}

fn backoff_ms(attempts: i64) -> i64 {
    let idx = (attempts.max(1) - 1) as usize;
    RETRY_DELAYS_MS[idx.min(RETRY_DELAYS_MS.len() - 1)]
}

/// Sprawdza powitanie z zaproszenia: zaproszenie musi istnieć, być nieużyte,
/// ważne i pasować do klucza jednorazowego, a podpis wiązać klucz Ed25519
/// z kluczem Curve25519 nadawcy. Zwraca rodzaj zaproszenia i nazwę.
#[allow(clippy::too_many_arguments)]
fn check_hello(
    conn: &Connection,
    sender: Curve25519PublicKey,
    one_time_key: Curve25519PublicKey,
    ed25519: &[u8; 32],
    signature: &[u8],
    onion: &str,
    name: &str,
    invite_secret: &[u8; 16],
    now: i64,
) -> std::result::Result<(InviteKind, String), RejectReason> {
    let invite: Option<(Vec<u8>, i64, i64, bool)> = conn
        .query_row(
            "SELECT one_time_key, kind, expires_at, used FROM invites WHERE secret = ?1",
            params![&invite_secret[..]],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|_| RejectReason::ProtocolViolation)?;
    let Some((otk, kind, expires_at, used)) = invite else {
        return Err(RejectReason::BadHello);
    };
    if otk.as_slice() != one_time_key.as_bytes() {
        return Err(RejectReason::BadHello);
    }
    if used || expires_at < now {
        return Err(RejectReason::InviteExpired);
    }
    let kind = InviteKind::from_u8(kind as u8).ok_or(RejectReason::BadHello)?;
    let ed = Ed25519PublicKey::from_slice(ed25519).map_err(|_| RejectReason::BadHello)?;
    let sig = Ed25519Signature::from_slice(signature).map_err(|_| RejectReason::BadHello)?;
    ed.verify(
        &hello_signed_message(&sender.to_bytes(), ed25519, onion, invite_secret),
        &sig,
    )
    .map_err(|_| RejectReason::BadHello)?;
    let name = validate_name(name).map_err(|_| RejectReason::BadHello)?;
    if onion.is_empty() || onion.len() > 128 {
        return Err(RejectReason::BadHello);
    }
    Ok((kind, name))
}

impl Prometh {
    // ------------------------------------------------------------------
    // Otwieranie i profil
    // ------------------------------------------------------------------

    /// Otwiera bazę (tworzy ją przy pierwszym uruchomieniu) i wczytuje
    /// tożsamość. Przy pierwszym uruchomieniu generuje nowe klucze (US-1.1).
    ///
    /// `db_key` to 32 losowe bajty chronione przez Android Keystore /
    /// iOS Keychain. Zły klucz daje [`Error::WrongDatabaseKey`].
    pub fn open(path: impl AsRef<Path>, db_key: &[u8; 32]) -> Result<Self> {
        Self::open_inner(path.as_ref(), db_key, None)
    }

    /// Tworzy nową bazę z istniejącą tożsamością (przywracanie kopii).
    pub(crate) fn open_with_account(
        path: &Path,
        db_key: &[u8; 32],
        account: Account,
    ) -> Result<Self> {
        Self::open_inner(path, db_key, Some(account))
    }

    pub(crate) fn connection(&self) -> &Connection {
        &self.conn
    }

    pub(crate) fn connection_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub(crate) fn pickle_key(&self) -> &[u8; 32] {
        &self.pickle_key
    }

    pub(crate) fn account(&self) -> &Account {
        &self.account
    }

    pub(crate) fn me_keys(&self) -> Me {
        Me {
            curve: self.account.curve25519_key(),
            ed: self.account.ed25519_key(),
        }
    }

    fn open_inner(path: &Path, db_key: &[u8; 32], with_account: Option<Account>) -> Result<Self> {
        let conn = store::open(path, db_key)?;

        // Pickle konta i sesji szyfrujemy dodatkowo kluczem wyprowadzonym
        // z klucza bazy (obrona w głąb).
        let mut h = Sha256::new();
        h.update(b"prometh-pickle-key-v1");
        h.update(db_key);
        let pickle_key = Zeroizing::new(<[u8; 32]>::from(h.finalize()));

        let stored: Option<String> = conn
            .query_row("SELECT value FROM meta WHERE key = 'account'", [], |r| {
                r.get(0)
            })
            .optional()?;

        let account = match (stored, with_account) {
            (Some(_), Some(_)) => {
                return Err(Error::InvalidBackup("w tym miejscu jest już konto Prometh"))
            }
            (Some(p), None) => {
                Account::from_pickle(AccountPickle::from_encrypted(&p, &pickle_key)?)
            }
            (None, restored) => {
                let account = restored.unwrap_or_default();
                let p = account.pickle().encrypt(&pickle_key);
                conn.execute(
                    "INSERT INTO meta (key, value) VALUES ('account', ?1)",
                    params![p],
                )?;
                account
            }
        };

        Ok(Prometh {
            conn,
            account,
            pickle_key,
        })
    }

    /// Ustawia nazwę wyświetlaną (US-1.2) i adres `.onion` (nadany przez Tor).
    pub fn set_profile(&mut self, name: &str, onion: &str) -> Result<()> {
        let name = validate_name(name)?;
        if onion.is_empty() || onion.len() > 128 {
            return Err(Error::InvalidMessage("nieprawidłowy adres onion"));
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('name', ?1)",
            params![name],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('onion', ?1)",
            params![onion],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Ustawia tylko adres `.onion` — wywoływane przez transport, gdy usługa
    /// Tor wystartuje (adres jest stały, wynika z klucza usługi).
    pub fn set_onion(&mut self, onion: &str) -> Result<()> {
        if onion.is_empty() || onion.len() > 128 {
            return Err(Error::InvalidMessage("nieprawidłowy adres onion"));
        }
        self.conn.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('onion', ?1)",
            params![onion],
        )?;
        Ok(())
    }

    /// Własny profil. Nazwa i adres są puste, dopóki nie wywołano [`Self::set_profile`].
    pub fn profile(&self) -> Result<Profile> {
        Ok(Profile {
            name: self.meta_text("name")?.unwrap_or_default(),
            onion: self.meta_text("onion")?.unwrap_or_default(),
            ed25519: self.account.ed25519_key().to_base64(),
            curve25519: self.account.curve25519_key().to_base64(),
        })
    }

    /// Czy wysyłać i pokazywać potwierdzenia przeczytania (US-3.3). Domyślnie tak.
    pub fn set_read_receipts(&mut self, enabled: bool) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('read_receipts', ?1)",
            params![if enabled { "1" } else { "0" }],
        )?;
        Ok(())
    }

    pub fn read_receipts(&self) -> Result<bool> {
        Ok(self.meta_text("read_receipts")?.as_deref() != Some("0"))
    }

    fn meta_text(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// Przywraca konto z bazy (po odrzuceniu ramki, która zmieniła je w pamięci).
    fn reload_account(&mut self) -> Result<()> {
        let p: String =
            self.conn
                .query_row("SELECT value FROM meta WHERE key = 'account'", [], |r| {
                    r.get(0)
                })?;
        self.account = Account::from_pickle(AccountPickle::from_encrypted(&p, &self.pickle_key)?);
        Ok(())
    }

    // ------------------------------------------------------------------
    // Zaproszenia
    // ------------------------------------------------------------------

    /// Tworzy zaproszenie: kod QR (US-2.1) albo link (US-2.2).
    /// Zwraca tekst do zakodowania w QR lub do udostępnienia jako link.
    pub fn create_invite(&mut self, kind: InviteKind, ttl_ms: i64, now: i64) -> Result<String> {
        if ttl_ms <= 0 || ttl_ms > MAX_INVITE_TTL_MS {
            return Err(Error::InvalidInvite("czas ważności poza zakresem"));
        }
        let profile = self.profile()?;
        if profile.name.is_empty() || profile.onion.is_empty() {
            return Err(Error::InvalidContactState("najpierw ustaw profil"));
        }

        let one_time_key = *self
            .account
            .generate_one_time_keys(1)
            .created
            .first()
            .ok_or_else(|| Error::Crypto("nie wygenerowano klucza".into()))?;
        self.account.mark_keys_as_published();

        let nearby_key = Some(crate::nearby::my_key(&self.conn)?);
        let invite = Invite {
            nearby_key,
            kind,
            ed25519: self.account.ed25519_key(),
            curve25519: self.account.curve25519_key(),
            one_time_key,
            secret: random_bytes()?,
            expires_at_ms: now + ttl_ms,
            onion: profile.onion,
            name: profile.name,
        };
        let text = invite.encode(|m| self.account.sign(m))?;

        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM invites WHERE expires_at < ?1", params![now])?;
        tx.execute(
            "INSERT INTO invites (secret, one_time_key, kind, created_at, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                &invite.secret[..],
                &one_time_key.as_bytes()[..],
                i64::from(invite.kind.to_u8()),
                now,
                invite.expires_at_ms
            ],
        )?;
        let p = self.account.pickle().encrypt(&self.pickle_key);
        tx.execute(
            "UPDATE meta SET value = ?1 WHERE key = 'account'",
            params![p],
        )?;
        tx.commit()?;
        Ok(text)
    }

    /// Przyjmuje cudze zaproszenie (zeskanowany QR lub kliknięty link):
    /// tworzy sesję, dodaje kontakt i kolejkuje powitanie.
    pub fn accept_invite(&mut self, text: &str, now: i64) -> Result<ContactId> {
        let mut invite = Invite::decode(text)?;
        invite.name =
            validate_name(&invite.name).map_err(|_| Error::InvalidInvite("nieprawidłowa nazwa"))?;
        if invite.onion.is_empty() {
            return Err(Error::InvalidInvite("brak adresu onion"));
        }
        if invite.expires_at_ms < now {
            return Err(Error::InviteExpired);
        }
        if invite.curve25519 == self.account.curve25519_key() {
            return Err(Error::OwnInvite);
        }
        // Członek grupy, którego znam tylko z grupy, może zostać kontaktem.
        let group_member = match self.contact_id_by_key(&invite.curve25519)? {
            Some(id) => {
                let c = self.contact(id)?;
                let (ed, _) = self.contact_keys(id)?;
                if c.state != ContactState::GroupOnly || ed != invite.ed25519 {
                    return Err(Error::ContactExists);
                }
                Some(id)
            }
            None => None,
        };
        let profile = self.profile()?;
        if profile.name.is_empty() || profile.onion.is_empty() {
            return Err(Error::InvalidContactState("najpierw ustaw profil"));
        }

        let mut session = self.account.create_outbound_session(
            session_config(),
            invite.curve25519,
            invite.one_time_key,
        )?;

        let my_curve = self.account.curve25519_key().to_bytes();
        let my_ed = *self.account.ed25519_key().as_bytes();
        let signature = self.account.sign(hello_signed_message(
            &my_curve,
            &my_ed,
            &profile.onion,
            &invite.secret,
        ));
        let hello = Envelope::new(Body::Hello {
            ed25519: my_ed,
            signature: signature.to_bytes().to_vec(),
            onion: profile.onion,
            name: profile.name,
            invite_secret: invite.secret,
            nearby_key: Some(crate::nearby::my_key(&self.conn)?),
        });
        let frame = self.seal(&mut session, &hello)?;

        // Kod QR zeskanowany osobiście = klucze sprawdzone na miejscu.
        let verified = invite.kind == InviteKind::Qr;

        let me_keys = self.me_keys();
        let tx = self.conn.transaction()?;
        let contact_id = if let Some(id) = group_member {
            tx.execute(
                "UPDATE contacts SET onion = ?1, name = ?2, state = ?3, verified = verified OR ?4,
                        reset_nonce = NULL, reset_requested_at = NULL,
                        nearby_key = coalesce(?6, nearby_key), nearby_sent = 1
                 WHERE id = ?5",
                params![
                    invite.onion,
                    invite.name,
                    ContactState::AwaitingAcceptance.to_i64(),
                    verified,
                    id,
                    invite.nearby_key.as_ref().map(|k| &k[..])
                ],
            )?;
            id
        } else {
            tx.execute(
                "INSERT INTO contacts (curve25519, ed25519, onion, name, state, verified, created_at,
                                       nearby_key, nearby_sent)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1)",
                params![
                    &invite.curve25519.as_bytes()[..],
                    &invite.ed25519.as_bytes()[..],
                    invite.onion,
                    invite.name,
                    ContactState::AwaitingAcceptance.to_i64(),
                    verified,
                    now,
                    invite.nearby_key.as_ref().map(|k| &k[..])
                ],
            )?;
            tx.last_insert_rowid()
        };
        Self::save_session(&tx, &self.pickle_key, contact_id, &session)?;
        // Powitanie wychodzi od razu, nawet przed akceptacją.
        Self::enqueue(&tx, contact_id, None, &frame, now, false)?;
        if group_member.is_some() {
            // Nowa sesja zastępuje dotychczasową — zaległe wiadomości grupowe od nowa.
            Self::requeue_pending(
                &tx,
                &self.pickle_key,
                &me_keys,
                contact_id,
                &mut session,
                now,
            )?;
        }
        tx.commit()?;
        Ok(contact_id)
    }

    // ------------------------------------------------------------------
    // Kontakty
    // ------------------------------------------------------------------

    fn contact_id_by_key(&self, key: &Curve25519PublicKey) -> Result<Option<ContactId>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM contacts WHERE curve25519 = ?1",
                params![&key.as_bytes()[..]],
                |r| r.get(0),
            )
            .optional()?)
    }

    fn row_to_contact(r: &rusqlite::Row) -> rusqlite::Result<Contact> {
        Ok(Contact {
            id: r.get(0)?,
            name: r.get(1)?,
            local_name: r.get(2)?,
            onion: r.get(3)?,
            state: ContactState::from_i64(r.get(4)?),
            verified: r.get(5)?,
            created_at: r.get(6)?,
            last_seen: r.get(7)?,
            renewing_session: r.get(8)?,
            disappear_secs: r.get(9)?,
        })
    }

    const CONTACT_COLUMNS: &'static str =
        "id, name, local_name, onion, state, verified, created_at, last_seen, reset_nonce IS NOT NULL, disappear_secs";

    /// Wszystkie kontakty, alfabetycznie. Bez członków grup, których nie dodałem.
    pub fn contacts(&self) -> Result<Vec<Contact>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {} FROM contacts WHERE state != ?1
             ORDER BY coalesce(local_name, name) COLLATE NOCASE",
            Self::CONTACT_COLUMNS
        ))?;
        let rows = stmt.query_map(
            params![ContactState::GroupOnly.to_i64()],
            Self::row_to_contact,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn contact(&self, id: ContactId) -> Result<Contact> {
        self.conn
            .query_row(
                &format!(
                    "SELECT {} FROM contacts WHERE id = ?1",
                    Self::CONTACT_COLUMNS
                ),
                params![id],
                Self::row_to_contact,
            )
            .optional()?
            .ok_or(Error::ContactNotFound)
    }

    fn contact_keys(&self, id: ContactId) -> Result<(Ed25519PublicKey, Curve25519PublicKey)> {
        let (ed, curve): (Vec<u8>, Vec<u8>) = self
            .conn
            .query_row(
                "SELECT ed25519, curve25519 FROM contacts WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(Error::ContactNotFound)?;
        let ed: [u8; 32] = ed.try_into().map_err(|_| Error::Encoding("klucz".into()))?;
        let curve: [u8; 32] = curve
            .try_into()
            .map_err(|_| Error::Encoding("klucz".into()))?;
        Ok((
            Ed25519PublicKey::from_slice(&ed).map_err(|e| Error::Crypto(e.to_string()))?,
            Curve25519PublicKey::from_bytes(curve),
        ))
    }

    /// Numer bezpieczeństwa do porównania z kontaktem (US-2.3).
    pub fn safety_number(&self, id: ContactId) -> Result<String> {
        let (ed, curve) = self.contact_keys(id)?;
        let my_ed = self.account.ed25519_key();
        let my_curve = self.account.curve25519_key();
        Ok(safety::safety_number((&my_ed, &my_curve), (&ed, &curve)))
    }

    /// Oznacza kontakt jako zweryfikowany po porównaniu numeru (US-2.3).
    pub fn mark_verified(&mut self, id: ContactId) -> Result<()> {
        self.update_contact("UPDATE contacts SET verified = 1 WHERE id = ?1", id)
    }

    /// Nadaje lokalną nazwę kontaktu albo ją usuwa (`None`) (US-2.6).
    pub fn rename_contact(&mut self, id: ContactId, local_name: Option<&str>) -> Result<()> {
        let local_name = local_name.map(validate_name).transpose()?;
        let n = self.conn.execute(
            "UPDATE contacts SET local_name = ?1 WHERE id = ?2",
            params![local_name, id],
        )?;
        if n == 0 {
            return Err(Error::ContactNotFound);
        }
        Ok(())
    }

    fn update_contact(&mut self, sql: &str, id: ContactId) -> Result<()> {
        if self.conn.execute(sql, params![id])? == 0 {
            return Err(Error::ContactNotFound);
        }
        Ok(())
    }

    /// Akceptuje prośbę o kontakt z linku (US-2.4).
    pub fn approve_contact(&mut self, id: ContactId, now: i64) -> Result<()> {
        if self.contact(id)?.state != ContactState::PendingApproval {
            return Err(Error::InvalidContactState(
                "kontakt nie czeka na akceptację",
            ));
        }
        let mut session = self.load_session(id)?;
        let frame = self.seal(&mut session, &Envelope::new(Body::Accept))?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE contacts SET state = ?1 WHERE id = ?2",
            params![ContactState::Active.to_i64(), id],
        )?;
        Self::save_session(&tx, &self.pickle_key, id, &session)?;
        Self::enqueue(&tx, id, None, &frame, now, false)?;
        tx.commit()?;
        Ok(())
    }

    /// Odrzuca prośbę o kontakt. Nadawca nie dostaje żadnej informacji (US-2.4).
    pub fn reject_contact(&mut self, id: ContactId) -> Result<()> {
        if self.contact(id)?.state != ContactState::PendingApproval {
            return Err(Error::InvalidContactState(
                "kontakt nie czeka na akceptację",
            ));
        }
        self.update_contact("DELETE FROM contacts WHERE id = ?1", id)
    }

    /// Blokuje kontakt: jego ramki są odrzucane bez odszyfrowania (US-7.3).
    pub fn block_contact(&mut self, id: ContactId) -> Result<()> {
        let tx = self.conn.transaction()?;
        let n = tx.execute(
            "UPDATE contacts SET state = ?1 WHERE id = ?2",
            params![ContactState::Blocked.to_i64(), id],
        )?;
        if n == 0 {
            return Err(Error::ContactNotFound);
        }
        tx.execute(
            "UPDATE outbox SET held = 1 WHERE contact_id = ?1",
            params![id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Zdejmuje blokadę.
    pub fn unblock_contact(&mut self, id: ContactId, now: i64) -> Result<()> {
        if self.contact(id)?.state != ContactState::Blocked {
            return Err(Error::InvalidContactState("kontakt nie jest zablokowany"));
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE contacts SET state = ?1 WHERE id = ?2",
            params![ContactState::Active.to_i64(), id],
        )?;
        tx.execute(
            "UPDATE outbox SET held = 0, next_attempt_at = ?1 WHERE contact_id = ?2",
            params![now, id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Usuwa kontakt i sesję szyfrowania. Historia jest usuwana razem z nim,
    /// chyba że `keep_history` — wtedy kontakt zostaje jako zablokowany
    /// archiwum bez sesji (US-2.6).
    pub fn delete_contact(&mut self, id: ContactId, keep_history: bool) -> Result<()> {
        let tx = self.conn.transaction()?;
        let in_groups: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM group_members WHERE contact_id = ?1)
                 OR EXISTS (SELECT 1 FROM messages WHERE contact_id = ?1 AND group_id IS NOT NULL)",
            params![id],
            |r| r.get(0),
        )?;
        if !keep_history && in_groups {
            // Osoba zostaje w moich grupach jako członek „tylko z grupy”:
            // znika rozmowa 1:1, grupy działają dalej.
            let n = tx.execute(
                "UPDATE contacts SET state = ?1, local_name = NULL, disappear_secs = 0 WHERE id = ?2",
                params![ContactState::GroupOnly.to_i64(), id],
            )?;
            if n == 0 {
                return Err(Error::ContactNotFound);
            }
            tx.execute(
                "DELETE FROM outbox WHERE contact_id = ?1 AND message_id IN
                     (SELECT id FROM messages WHERE contact_id = ?1 AND group_id IS NULL)",
                params![id],
            )?;
            tx.execute(
                "DELETE FROM messages WHERE contact_id = ?1 AND group_id IS NULL",
                params![id],
            )?;
            tx.commit()?;
            return Ok(());
        }
        if keep_history {
            let n = tx.execute(
                "UPDATE contacts SET state = ?1 WHERE id = ?2",
                params![ContactState::Blocked.to_i64(), id],
            )?;
            if n == 0 {
                return Err(Error::ContactNotFound);
            }
            tx.execute("DELETE FROM sessions WHERE contact_id = ?1", params![id])?;
            tx.execute("DELETE FROM outbox WHERE contact_id = ?1", params![id])?;
        } else if tx.execute("DELETE FROM contacts WHERE id = ?1", params![id])? == 0 {
            return Err(Error::ContactNotFound);
        }
        tx.commit()?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Sesje i szyfrowanie
    // ------------------------------------------------------------------

    pub(crate) fn load_session(&self, contact_id: ContactId) -> Result<Session> {
        let p: String = self
            .conn
            .query_row(
                "SELECT pickle FROM sessions WHERE contact_id = ?1",
                params![contact_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::InvalidContactState("brak sesji z tym kontaktem"))?;
        Ok(Session::from_pickle(SessionPickle::from_encrypted(
            &p,
            &self.pickle_key,
        )?))
    }

    pub(crate) fn save_session(
        tx: &Transaction,
        pickle_key: &[u8; 32],
        contact_id: ContactId,
        session: &Session,
    ) -> Result<()> {
        let p = session.pickle().encrypt(pickle_key);
        tx.execute(
            "INSERT OR REPLACE INTO sessions (contact_id, pickle) VALUES (?1, ?2)",
            params![contact_id, p],
        )?;
        Ok(())
    }

    /// Szyfruje kopertę i zwraca gotową ramkę.
    pub(crate) fn seal(&self, session: &mut Session, envelope: &Envelope) -> Result<Vec<u8>> {
        let message = session.encrypt(envelope.to_bytes()?)?;
        Frame::olm(self.account.curve25519_key(), message).encode()
    }

    pub(crate) fn enqueue(
        tx: &Transaction,
        contact_id: ContactId,
        message_id: Option<&MessageId>,
        frame: &[u8],
        now: i64,
        held: bool,
    ) -> Result<()> {
        Self::enqueue_seq(tx, contact_id, message_id, frame, now, held, None)
    }

    /// Jak [`Self::enqueue`], z numerem części pliku: -1 = zapowiedź, 0.. = fragment.
    pub(crate) fn enqueue_seq(
        tx: &Transaction,
        contact_id: ContactId,
        message_id: Option<&MessageId>,
        frame: &[u8],
        now: i64,
        held: bool,
        seq: Option<i64>,
    ) -> Result<()> {
        tx.execute(
            "INSERT INTO outbox (contact_id, message_id, frame, created_at, next_attempt_at, held, seq)
             VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6)",
            params![contact_id, message_id.map(|m| &m[..]), frame, now, held, seq],
        )?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Wysyłanie
    // ------------------------------------------------------------------

    /// Szyfruje wiadomość i dodaje ją do kolejki wysyłki (US-3.1, US-4.1).
    /// Gdy kontakt jeszcze nas nie zaakceptował, wiadomość czeka w kolejce.
    pub fn send_text(
        &mut self,
        contact_id: ContactId,
        text: &str,
        reply_to: Option<MessageId>,
        now: i64,
    ) -> Result<MessageId> {
        if text.trim().is_empty() {
            return Err(Error::InvalidMessage("pusta wiadomość"));
        }
        if text.chars().count() > MAX_TEXT_CHARS || text.len() > MAX_TEXT_BYTES {
            return Err(Error::InvalidMessage("wiadomość jest za długa"));
        }
        let contact = self.contact(contact_id)?;
        if contact.renewing_session && contact.state != ContactState::Blocked {
            // Sesja jest odnawiana — zapisujemy wiadomość; zaszyfruje się
            // i wyśle automatycznie, gdy nowa sesja będzie gotowa.
            let id: MessageId = random_bytes()?;
            self.conn.execute(
                "INSERT INTO messages (id, contact_id, outgoing, body, sent_at, status, reply_to)
                 VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6)",
                params![
                    &id[..],
                    contact_id,
                    text,
                    now,
                    MessageStatus::Pending.to_i64(),
                    reply_to.as_ref().map(|r| &r[..])
                ],
            )?;
            return Ok(id);
        }
        let held = match contact.state {
            ContactState::Active => false,
            ContactState::AwaitingAcceptance => true,
            ContactState::PendingApproval => {
                return Err(Error::InvalidContactState("najpierw zaakceptuj kontakt"))
            }
            ContactState::Blocked => {
                return Err(Error::InvalidContactState("kontakt jest zablokowany"))
            }
            ContactState::GroupOnly => {
                return Err(Error::InvalidContactState("to członek grupy, nie kontakt"))
            }
        };

        let id: MessageId = random_bytes()?;
        let mut session = self.load_session(contact_id)?;
        let frame = self.seal(
            &mut session,
            &Envelope::new(Body::Text {
                id,
                sent_at: now,
                text: text.to_owned(),
                reply_to,
            }),
        )?;

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO messages (id, contact_id, outgoing, body, sent_at, status, reply_to)
             VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6)",
            params![
                &id[..],
                contact_id,
                text,
                now,
                MessageStatus::Pending.to_i64(),
                reply_to.as_ref().map(|r| &r[..])
            ],
        )?;
        Self::save_session(&tx, &self.pickle_key, contact_id, &session)?;
        Self::enqueue(&tx, contact_id, Some(&id), &frame, now, held)?;
        tx.commit()?;
        Ok(id)
    }

    /// Oznacza przychodzące wiadomości jako przeczytane i — jeśli włączone —
    /// wysyła potwierdzenie przeczytania (US-3.3).
    pub fn mark_read(&mut self, contact_id: ContactId, ids: &[MessageId], now: i64) -> Result<()> {
        let send_receipt =
            self.read_receipts()? && self.contact(contact_id)?.state == ContactState::Active;
        let mut session = if send_receipt {
            Some(self.load_session(contact_id)?)
        } else {
            None
        };
        let mut changed = Vec::new();
        let tx = self.conn.transaction()?;
        for id in ids {
            let n = tx.execute(
                "UPDATE messages SET status = ?1
                 WHERE id = ?2 AND contact_id = ?3 AND outgoing = 0 AND status != ?1",
                params![MessageStatus::Read.to_i64(), &id[..], contact_id],
            )?;
            if n > 0 {
                changed.push(*id);
            }
        }
        disappearing::start_countdown(&tx, &changed, now, false)?;
        if let (Some(session), false) = (session.as_mut(), changed.is_empty()) {
            let message =
                session.encrypt(Envelope::new(Body::Read { ids: changed }).to_bytes()?)?;
            let frame = Frame::olm(self.account.curve25519_key(), message).encode()?;
            Self::save_session(&tx, &self.pickle_key, contact_id, session)?;
            Self::enqueue(&tx, contact_id, None, &frame, now, false)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Ponawia wiadomość oznaczoną jako nieudana (US-4.1).
    pub fn retry_failed(&mut self, message_id: &MessageId, now: i64) -> Result<()> {
        let group: Option<Option<Vec<u8>>> = self
            .conn
            .query_row(
                "SELECT group_id FROM messages WHERE id = ?1 AND outgoing = 1 AND status = ?2",
                params![&message_id[..], MessageStatus::Failed.to_i64()],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(Some(_)) = group {
            return self.retry_group_message(message_id, now);
        }
        let (contact_id, text, reply_to, status): (ContactId, String, Option<Vec<u8>>, i64) = self
            .conn
            .query_row(
                "SELECT contact_id, body, reply_to, status FROM messages
                 WHERE id = ?1 AND outgoing = 1 AND group_id IS NULL",
                params![&message_id[..]],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?
            .ok_or(Error::MessageNotFound)?;
        if MessageStatus::from_i64(status) != MessageStatus::Failed {
            return Err(Error::InvalidMessage(
                "wiadomość nie jest oznaczona jako nieudana",
            ));
        }
        let held = self.contact(contact_id)?.state != ContactState::Active;
        let reply_to = reply_to.and_then(|r| <MessageId>::try_from(r.as_slice()).ok());

        let mut session = self.load_session(contact_id)?;
        if let Some(meta) = files::load_file_meta(&self.conn, message_id)? {
            // Plik: zapowiedź i fragmenty od nowa.
            let me = self.account.curve25519_key();
            let tx = self.conn.transaction()?;
            tx.execute(
                "DELETE FROM outbox WHERE message_id = ?1",
                params![&message_id[..]],
            )?;
            tx.execute(
                "UPDATE messages SET status = ?1, sent_at = ?2 WHERE id = ?3",
                params![MessageStatus::Pending.to_i64(), now, &message_id[..]],
            )?;
            files::enqueue_offer(
                &tx,
                me,
                &mut session,
                contact_id,
                message_id,
                &meta,
                &text,
                now,
                reply_to,
                now,
                held,
            )?;
            Self::save_session(&tx, &self.pickle_key, contact_id, &session)?;
            tx.commit()?;
            return Ok(());
        }
        let frame = self.seal(
            &mut session,
            &Envelope::new(Body::Text {
                id: *message_id,
                sent_at: now,
                text,
                reply_to,
            }),
        )?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE messages SET status = ?1, sent_at = ?2 WHERE id = ?3",
            params![MessageStatus::Pending.to_i64(), now, &message_id[..]],
        )?;
        Self::save_session(&tx, &self.pickle_key, contact_id, &session)?;
        Self::enqueue(&tx, contact_id, Some(message_id), &frame, now, held)?;
        tx.commit()?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Kolejka wysyłki — interfejs dla warstwy transportu
    // ------------------------------------------------------------------

    /// Ramki gotowe do wysłania teraz, w kolejności nadania.
    /// Najpierw oznacza jako nieudane wiadomości starsze niż 30 dni.
    pub fn due_frames(&mut self, now: i64) -> Result<Vec<OutgoingFrame>> {
        self.prepare_due(now)?;
        let mut stmt = self.conn.prepare(
            "SELECT o.id, o.contact_id, c.onion, o.frame,
                    CASE WHEN o.attempts >= 1 THEN c.mailbox END
             FROM outbox o
             JOIN contacts c ON c.id = o.contact_id
             WHERE o.held = 0 AND o.next_attempt_at <= ?1
             ORDER BY o.id",
        )?;
        let rows = stmt.query_map(params![now], |r| {
            Ok(OutgoingFrame {
                outbox_id: r.get(0)?,
                contact_id: r.get(1)?,
                onion: r.get(2)?,
                bytes: r.get(3)?,
                mailbox: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Porządki przed pobraniem kolejki: wygasłe ramki i wiadomości, ponowienia
    /// próśb o sesję, klucze w pobliżu, kolejne okno fragmentów plików.
    pub(crate) fn prepare_due(&mut self, now: i64) -> Result<()> {
        self.expire_outbox(now)?;
        self.purge_expired(now)?;
        self.retry_stale_renewals(now)?;
        self.share_nearby_keys(now)?;
        self.share_mailbox(now)?;
        self.share_mesh_key(now)?;
        self.materialize_file_chunks(now)
    }

    /// Prośba o odnowienie sesji doszła, ale odpowiedzi brak (np. członek
    /// grupy jeszcze nie wiedział, kim jesteśmy) — ponawiamy ją co jakiś czas.
    fn retry_stale_renewals(&mut self, now: i64) -> Result<()> {
        let stale: Vec<(ContactId, Vec<u8>)> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, reset_nonce FROM contacts c
                 WHERE reset_nonce IS NOT NULL AND state != ?1
                   AND coalesce(reset_requested_at, 0) < ?2
                   AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.contact_id = c.id)",
            )?;
            let rows = stmt.query_map(
                params![ContactState::Blocked.to_i64(), now - RENEWAL_RETRY_MS],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (contact_id, nonce) in stale {
            let Ok(nonce) = <[u8; 16]>::try_from(nonce.as_slice()) else {
                continue;
            };
            let frame = self.control_frame(
                contact_id,
                &ControlBody::ResetRequest {
                    nonce,
                    sent_at: now,
                },
            )?;
            let tx = self.conn.transaction()?;
            tx.execute(
                "UPDATE contacts SET reset_requested_at = ?1 WHERE id = ?2",
                params![now, contact_id],
            )?;
            Self::enqueue(&tx, contact_id, None, &frame, now, false)?;
            tx.commit()?;
        }
        Ok(())
    }

    fn expire_outbox(&mut self, now: i64) -> Result<()> {
        let cutoff = now - OUTBOX_EXPIRY_MS;
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE messages SET status = ?1 WHERE id IN
             (SELECT message_id FROM outbox WHERE created_at < ?2 AND message_id IS NOT NULL)",
            params![MessageStatus::Failed.to_i64(), cutoff],
        )?;
        tx.execute("DELETE FROM outbox WHERE created_at < ?1", params![cutoff])?;
        tx.execute(
            "DELETE FROM seen_frames WHERE seen_at < ?1",
            params![now - 2 * OUTBOX_EXPIRY_MS],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Transport potwierdził, że druga strona odebrała ramkę.
    /// Udane połączenie = kontakt był osiągalny (US-4.2).
    pub fn frame_sent(&mut self, outbox_id: OutboxId, now: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE contacts SET last_seen = ?1
             WHERE id = (SELECT contact_id FROM outbox WHERE id = ?2)",
            params![now, outbox_id],
        )?;
        tx.execute("DELETE FROM outbox WHERE id = ?1", params![outbox_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Nie udało się wysłać ramki — następna próba z rosnącym odstępem.
    pub fn frame_failed(&mut self, outbox_id: OutboxId, now: i64) -> Result<()> {
        let attempts: Option<i64> = self
            .conn
            .query_row(
                "SELECT attempts FROM outbox WHERE id = ?1",
                params![outbox_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(a) = attempts {
            let a = a + 1;
            self.conn.execute(
                "UPDATE outbox SET attempts = ?1, next_attempt_at = ?2 WHERE id = ?3",
                params![a, now + backoff_ms(a), outbox_id],
            )?;
        }
        Ok(())
    }

    /// Kontakt pojawił się online — wysyłamy jego kolejkę od razu (US-4.1).
    pub fn contact_online(&mut self, contact_id: ContactId, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE outbox SET next_attempt_at = ?1 WHERE contact_id = ?2 AND held = 0",
            params![now, contact_id],
        )?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Odbiór
    // ------------------------------------------------------------------

    /// Przetwarza odebraną ramkę. Błędne lub obce ramki nie są błędem —
    /// zwracają [`Event::Rejected`]. `Err` oznacza tylko problem z bazą.
    pub fn receive_frame(&mut self, bytes: &[u8], now: i64) -> Result<Event> {
        let hash: [u8; 32] = Sha256::digest(bytes).into();
        let seen: bool = self
            .conn
            .query_row(
                "SELECT 1 FROM seen_frames WHERE hash = ?1",
                params![&hash[..]],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if seen {
            return Ok(Event::Duplicate);
        }

        let frame = match Frame::decode(bytes) {
            Ok(f) => f,
            Err(_) => return Ok(Event::Rejected(RejectReason::Malformed)),
        };

        match (self.contact_id_by_key(&frame.sender)?, &frame.payload) {
            (Some(contact_id), Payload::Control(c)) => {
                let c = c.clone();
                self.receive_control(contact_id, &c, &hash, now)
            }
            (Some(contact_id), Payload::Olm(_)) => {
                self.receive_from_contact(contact_id, frame, &hash, now)
            }
            (Some(contact_id), Payload::Megolm(p)) => {
                if self.contact(contact_id)?.state == ContactState::Blocked {
                    return Ok(Event::Rejected(RejectReason::Blocked));
                }
                let p = p.clone();
                self.receive_megolm(contact_id, &p, &hash, now)
            }
            (None, _) => self.receive_hello(frame, &hash, now),
        }
    }

    pub(crate) fn mark_seen(tx: &Transaction, hash: &[u8; 32], now: i64) -> Result<()> {
        tx.execute(
            "INSERT OR IGNORE INTO seen_frames (hash, seen_at) VALUES (?1, ?2)",
            params![&hash[..], now],
        )?;
        Ok(())
    }

    /// Pierwsza ramka od nieznanego nadawcy: musi być powitaniem z ważnym zaproszeniem.
    fn receive_hello(&mut self, frame: Frame, hash: &[u8; 32], now: i64) -> Result<Event> {
        let Payload::Olm(OlmMessage::PreKey(prekey)) = &frame.payload else {
            return Ok(Event::Rejected(RejectReason::UnknownSender));
        };
        let created =
            match self
                .account
                .create_inbound_session(session_config(), frame.sender, prekey)
            {
                Ok(c) => c,
                Err(_) => {
                    self.reload_account()?;
                    return Ok(Event::Rejected(RejectReason::UnknownSender));
                }
            };

        match self.accept_hello(&frame, prekey.one_time_key(), created, hash, now) {
            Ok(event) => Ok(event),
            Err(reason) => {
                // Konto w pamięci straciło klucz jednorazowy — cofamy to.
                self.reload_account()?;
                Ok(Event::Rejected(reason))
            }
        }
    }

    fn accept_hello(
        &mut self,
        frame: &Frame,
        one_time_key: Curve25519PublicKey,
        created: vodozemac::olm::InboundCreationResult,
        hash: &[u8; 32],
        now: i64,
    ) -> std::result::Result<Event, RejectReason> {
        let db = |_e: Error| RejectReason::ProtocolViolation;
        let envelope =
            Envelope::from_bytes(&created.plaintext).map_err(|_| RejectReason::Malformed)?;
        let Body::Hello {
            ed25519,
            signature,
            onion,
            name,
            invite_secret,
            nearby_key,
        } = envelope.body
        else {
            return Err(RejectReason::ProtocolViolation);
        };

        let (kind, name) = check_hello(
            &self.conn,
            frame.sender,
            one_time_key,
            &ed25519,
            &signature,
            &onion,
            &name,
            &invite_secret,
            now,
        )?;

        let mut session = created.session;
        let (state, verified) = match kind {
            InviteKind::Qr => (ContactState::Active, true),
            InviteKind::Link => (ContactState::PendingApproval, false),
        };
        // Kod QR: akceptujemy od razu i odsyłamy Accept.
        let accept_frame = if kind == InviteKind::Qr {
            Some(
                self.seal(&mut session, &Envelope::new(Body::Accept))
                    .map_err(db)?,
            )
        } else {
            None
        };

        let pickle_key = self.pickle_key.clone();
        let account_pickle = self.account.pickle().encrypt(&pickle_key);
        let tx = self.conn.transaction().map_err(|e| db(e.into()))?;
        let result = (|| -> Result<ContactId> {
            tx.execute(
                "UPDATE invites SET used = 1 WHERE secret = ?1",
                params![&invite_secret[..]],
            )?;
            tx.execute(
                // Mój klucz w pobliżu był w zaproszeniu, jego — w powitaniu.
                "INSERT INTO contacts (curve25519, ed25519, onion, name, state, verified, created_at,
                                       nearby_key, nearby_sent)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1)",
                params![
                    &frame.sender.as_bytes()[..],
                    &ed25519[..],
                    onion,
                    name,
                    state.to_i64(),
                    verified,
                    now,
                    nearby_key.as_ref().map(|k| &k[..])
                ],
            )?;
            let contact_id = tx.last_insert_rowid();
            Self::save_session(&tx, &pickle_key, contact_id, &session)?;
            tx.execute(
                "UPDATE meta SET value = ?1 WHERE key = 'account'",
                params![account_pickle],
            )?;
            if let Some(f) = &accept_frame {
                Self::enqueue(&tx, contact_id, None, f, now, false)?;
            }
            Self::mark_seen(&tx, hash, now)?;
            Ok(contact_id)
        })();
        let contact_id = result.map_err(db)?;
        tx.commit().map_err(|e| db(e.into()))?;

        Ok(match kind {
            InviteKind::Qr => Event::ContactAdded { contact_id },
            InviteKind::Link => Event::ContactRequest { contact_id },
        })
    }

    fn receive_from_contact(
        &mut self,
        contact_id: ContactId,
        frame: Frame,
        hash: &[u8; 32],
        now: i64,
    ) -> Result<Event> {
        let contact = self.contact(contact_id)?;
        if contact.state == ContactState::Blocked {
            return Ok(Event::Rejected(RejectReason::Blocked));
        }
        let Payload::Olm(message) = &frame.payload else {
            return Ok(Event::Rejected(RejectReason::ProtocolViolation));
        };

        // Najpierw obecna sesja. Jeśli nie pasuje, a to wiadomość pre-key od
        // tego samego klucza tożsamości — kontakt założył nową sesję (np. po
        // przeniesieniu na nowy telefon). 3DH w Olm uwierzytelnia ją kluczem
        // tożsamości kontaktu, więc nikt inny nie może jej podrobić.
        let existing = self.load_session(contact_id).ok();
        let mut replaced = false;
        let (mut session, plaintext) = match existing.map(|mut s| {
            let r = s.decrypt(message);
            (s, r)
        }) {
            Some((s, Ok(p))) => (s, p),
            _ => {
                let OlmMessage::PreKey(prekey) = message else {
                    return Ok(Event::Rejected(RejectReason::DecryptionFailed));
                };
                match self
                    .account
                    .create_inbound_session(session_config(), frame.sender, prekey)
                {
                    Ok(created) => {
                        replaced = true;
                        (created.session, created.plaintext)
                    }
                    Err(_) => {
                        self.reload_account()?;
                        return Ok(Event::Rejected(RejectReason::DecryptionFailed));
                    }
                }
            }
        };
        let envelope = match Envelope::from_bytes(&plaintext) {
            Ok(e) => e,
            Err(_) => {
                if replaced {
                    self.reload_account()?;
                }
                return Ok(Event::Rejected(RejectReason::Malformed));
            }
        };

        let account_pickle = replaced.then(|| self.account.pickle().encrypt(&self.pickle_key));
        let me_keys = self.me_keys();
        let one_time_key = match message {
            OlmMessage::PreKey(p) => Some(p.one_time_key()),
            OlmMessage::Normal(_) => None,
        };
        let mut renew_after = Vec::new();
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE contacts SET last_seen = ?1 WHERE id = ?2",
            params![now, contact_id],
        )?;
        if let Some(p) = &account_pickle {
            tx.execute(
                "UPDATE meta SET value = ?1 WHERE key = 'account'",
                params![p],
            )?;
            // Nowa sesja: wcześniejsze ramki dla tego kontaktu są nie do odczytania
            // — szyfrujemy oczekujące wiadomości od nowa.
            tx.execute(
                "UPDATE contacts SET reset_nonce = NULL, reset_requested_at = NULL WHERE id = ?1",
                params![contact_id],
            )?;
            Self::requeue_pending(
                &tx,
                &self.pickle_key,
                &me_keys,
                contact_id,
                &mut session,
                now,
            )?;
        }

        // Kontakt może pisać dopiero po zaakceptowaniu nas, więc każda
        // uwierzytelniona wiadomość od niego oznacza akceptację — także gdy
        // `Accept` dotrze później niż pierwsza wiadomość.
        let mut state = contact.state;
        // Wiadomości grupowe nie są akceptacją — członek grupy może pisać w grupie
        // także wtedy, gdy nie przyjął jeszcze mojego zaproszenia do kontaktów.
        let implicit_accept = state == ContactState::AwaitingAcceptance
            && matches!(
                envelope.body,
                Body::Accept
                    | Body::Text { .. }
                    | Body::Read { .. }
                    | Body::FileOffer { .. }
                    | Body::FileChunk { .. }
                    | Body::Reaction { .. }
                    | Body::SetDisappearing { .. }
            );
        if implicit_accept {
            tx.execute(
                "UPDATE contacts SET state = ?1 WHERE id = ?2",
                params![ContactState::Active.to_i64(), contact_id],
            )?;
            tx.execute(
                "UPDATE outbox SET held = 0, next_attempt_at = ?1 WHERE contact_id = ?2",
                params![now, contact_id],
            )?;
            state = ContactState::Active;
        }

        let event = match envelope.body {
            Body::Accept => {
                if !implicit_accept {
                    // Powtórzone lub nieoczekiwane Accept — bez skutków.
                    Self::save_session(&tx, &self.pickle_key, contact_id, &session)?;
                    Self::mark_seen(&tx, hash, now)?;
                    tx.commit()?;
                    return Ok(Event::Duplicate);
                }
                Event::ContactAccepted { contact_id }
            }
            Body::Text {
                id,
                sent_at,
                text,
                reply_to,
            } => {
                if state != ContactState::Active || text.chars().count() > MAX_TEXT_CHARS {
                    drop(tx);
                    if replaced {
                        self.reload_account()?;
                    }
                    return Ok(Event::Rejected(RejectReason::ProtocolViolation));
                }
                let inserted = tx.execute(
                    "INSERT OR IGNORE INTO messages
                     (id, contact_id, outgoing, body, sent_at, received_at, status, reply_to)
                     VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        &id[..],
                        contact_id,
                        text,
                        sent_at,
                        now,
                        MessageStatus::Delivered.to_i64(),
                        reply_to.as_ref().map(|r| &r[..])
                    ],
                )?;
                // Potwierdzenie dostarczenia — także dla duplikatu, bo nadawca
                // mógł nie dostać poprzedniego.
                let ack = session
                    .encrypt(Envelope::new(Body::Delivered { ids: vec![id] }).to_bytes()?)?;
                let ack = Frame::olm(self.account.curve25519_key(), ack).encode()?;
                Self::enqueue(&tx, contact_id, None, &ack, now, false)?;
                if inserted == 0 {
                    Event::Duplicate
                } else {
                    Event::MessageReceived {
                        contact_id,
                        message_id: id,
                    }
                }
            }
            Body::Delivered { ids } => {
                disappearing::start_countdown(&tx, &ids, now, false)?;
                for id in &ids {
                    tx.execute(
                        "UPDATE messages SET status = ?1
                         WHERE id = ?2 AND contact_id = ?3 AND outgoing = 1 AND status IN (?4, ?5)",
                        params![
                            MessageStatus::Delivered.to_i64(),
                            &id[..],
                            contact_id,
                            MessageStatus::Pending.to_i64(),
                            MessageStatus::Failed.to_i64()
                        ],
                    )?;
                    // Dotarło — nie ma sensu ponawiać.
                    tx.execute(
                        "DELETE FROM outbox WHERE message_id = ?1 AND contact_id = ?2",
                        params![&id[..], contact_id],
                    )?;
                }
                groups::delivered(&tx, contact_id, &ids)?;
                Event::Delivered { contact_id, ids }
            }
            Body::Read { ids } => {
                // Wyłączone potwierdzenia = nie pokazujemy też cudzych (US-3.3).
                if Self::read_receipts_tx(&tx)? {
                    disappearing::start_countdown(&tx, &ids, now, true)?;
                    for id in &ids {
                        tx.execute(
                            "UPDATE messages SET status = ?1
                             WHERE id = ?2 AND contact_id = ?3 AND outgoing = 1",
                            params![MessageStatus::Read.to_i64(), &id[..], contact_id],
                        )?;
                    }
                }
                Event::Read { contact_id, ids }
            }
            Body::FileOffer {
                id,
                sent_at,
                name,
                mime,
                size,
                chunk_count,
                sha256,
                caption,
                reply_to,
            } if state == ContactState::Active => files::receive_offer(
                &tx,
                self.account.curve25519_key(),
                &mut session,
                contact_id,
                id,
                sent_at,
                name,
                mime,
                size,
                chunk_count,
                sha256,
                caption,
                reply_to,
                now,
            )?,
            Body::FileChunk { id, index, data } if state == ContactState::Active => {
                files::receive_chunk(
                    &tx,
                    self.account.curve25519_key(),
                    &mut session,
                    contact_id,
                    id,
                    index,
                    data,
                    now,
                )?
            }
            Body::Reaction { target, emoji } if state == ContactState::Active => {
                files::receive_reaction(&tx, contact_id, target, emoji)?
            }
            Body::SetDisappearing { seconds } if state == ContactState::Active => {
                disappearing::receive(&tx, contact_id, seconds, now)?
            }
            Body::FileOffer { .. }
            | Body::FileChunk { .. }
            | Body::Reaction { .. }
            | Body::SetDisappearing { .. } => {
                drop(tx);
                if replaced {
                    self.reload_account()?;
                }
                return Ok(Event::Rejected(RejectReason::ProtocolViolation));
            }
            Body::Reset => {
                // Członek grupy zakłada z nami pierwszą sesję — to nie zmiana urządzenia.
                if replaced && state != ContactState::GroupOnly {
                    Event::ContactChangedDevice { contact_id }
                } else {
                    Event::Duplicate
                }
            }
            Body::GroupUpdate {
                group_id,
                version,
                name,
                members,
            } => {
                let outcome = groups::receive_update(
                    &tx, &me_keys, contact_id, group_id, version, name, members, now,
                )?;
                if matches!(outcome.event, Event::Rejected(_)) {
                    drop(tx);
                    if replaced {
                        self.reload_account()?;
                    }
                    return Ok(outcome.event);
                }
                renew_after = outcome.renew;
                outcome.event
            }
            Body::GroupUpdatePart {
                group_id,
                version,
                name,
                part,
                parts,
                members,
            } => {
                match crate::biggroups::receive_update_part(
                    &tx, contact_id, group_id, version, &name, part, parts, &members,
                )? {
                    None => Event::Duplicate,
                    Some((name, members)) => {
                        let outcome = groups::receive_update(
                            &tx, &me_keys, contact_id, group_id, version, name, members, now,
                        )?;
                        renew_after = outcome.renew;
                        match outcome.event {
                            // Odrzucona całość — części już zużyte, nic więcej do zrobienia.
                            Event::Rejected(_) => Event::Duplicate,
                            e => e,
                        }
                    }
                }
            }
            Body::GroupSenderKey { group_id, key } => {
                crate::biggroups::receive_sender_key(
                    &tx,
                    &self.pickle_key,
                    contact_id,
                    group_id,
                    &key,
                )?;
                Event::Duplicate
            }
            Body::GroupText {
                group_id,
                id,
                sent_at,
                text,
                reply_to,
            } => {
                let event = groups::receive_text(
                    &tx,
                    &me_keys,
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
                    drop(tx);
                    if replaced {
                        self.reload_account()?;
                    }
                    return Ok(event);
                }
                event
            }
            Body::Awake => Event::ContactAwake { contact_id },
            Body::Mailbox { onion } => {
                crate::mailbox::receive_mailbox(&tx, contact_id, &onion)?;
                Event::Duplicate
            }
            Body::MeshKey { key, relay } => {
                crate::mesh::receive_mesh_key(&tx, contact_id, &key, relay)?;
                Event::Duplicate
            }
            Body::NearbyKey { key } => {
                tx.execute(
                    "UPDATE contacts SET nearby_key = ?1 WHERE id = ?2",
                    params![&key[..], contact_id],
                )?;
                Event::Duplicate
            }
            Body::GroupLeave { group_id } => {
                groups::receive_leave(&tx, &me_keys, contact_id, group_id, now)?
            }
            Body::Hello {
                ed25519,
                signature,
                onion,
                name,
                invite_secret,
                nearby_key,
            } if replaced && state == ContactState::GroupOnly => {
                // Członek grupy dodaje mnie do kontaktów moim zaproszeniem.
                let checked = one_time_key.ok_or(RejectReason::BadHello).and_then(|otk| {
                    check_hello(
                        &tx,
                        frame.sender,
                        otk,
                        &ed25519,
                        &signature,
                        &onion,
                        &name,
                        &invite_secret,
                        now,
                    )
                });
                let stored_ed = Self::contact_keys_tx(&tx, contact_id)?;
                let (kind, name) = match checked {
                    Ok(v) if stored_ed.as_bytes() == &ed25519 => v,
                    Ok(_) => {
                        drop(tx);
                        self.reload_account()?;
                        return Ok(Event::Rejected(RejectReason::BadHello));
                    }
                    Err(reason) => {
                        drop(tx);
                        self.reload_account()?;
                        return Ok(Event::Rejected(reason));
                    }
                };
                tx.execute(
                    "UPDATE invites SET used = 1 WHERE secret = ?1",
                    params![&invite_secret[..]],
                )?;
                let (new_state, qr) = match kind {
                    InviteKind::Qr => (ContactState::Active, true),
                    InviteKind::Link => (ContactState::PendingApproval, false),
                };
                tx.execute(
                    "UPDATE contacts SET state = ?1, verified = verified OR ?2, onion = ?3, name = ?4,
                            nearby_key = coalesce(?6, nearby_key), nearby_sent = 1
                     WHERE id = ?5",
                    params![
                        new_state.to_i64(),
                        qr,
                        onion,
                        name,
                        contact_id,
                        nearby_key.as_ref().map(|k| &k[..])
                    ],
                )?;
                if qr {
                    let accept = session.encrypt(Envelope::new(Body::Accept).to_bytes()?)?;
                    let accept = Frame::olm(self.account.curve25519_key(), accept).encode()?;
                    Self::enqueue(&tx, contact_id, None, &accept, now, false)?;
                    Event::ContactAdded { contact_id }
                } else {
                    Event::ContactRequest { contact_id }
                }
            }
            Body::Hello { .. } => {
                if replaced {
                    drop(tx);
                    self.reload_account()?;
                }
                return Ok(Event::Rejected(RejectReason::ProtocolViolation));
            }
        };
        Self::save_session(&tx, &self.pickle_key, contact_id, &session)?;
        Self::mark_seen(&tx, hash, now)?;
        tx.commit()?;
        // Nowi członkowie grupy, z którymi to my zakładamy sesję.
        for id in renew_after {
            self.renew_session(id, now)?;
        }
        Ok(event)
    }

    fn contact_keys_tx(tx: &Transaction, id: ContactId) -> Result<Ed25519PublicKey> {
        let ed: Vec<u8> = tx.query_row(
            "SELECT ed25519 FROM contacts WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )?;
        Ed25519PublicKey::from_slice(
            &<[u8; 32]>::try_from(ed.as_slice()).map_err(|_| Error::Encoding("klucz".into()))?,
        )
        .map_err(|e| Error::Crypto(e.to_string()))
    }

    // ------------------------------------------------------------------
    // Odnawianie sesji (np. po przeniesieniu konta na nowy telefon)
    // ------------------------------------------------------------------

    /// Rozpoczyna odnawianie sesji z kontaktem: kasuje obecną sesję i wysyła
    /// podpisaną prośbę o klucz jednorazowy. Używane po przywróceniu kopii
    /// zapasowej, a także ręcznie, gdy wiadomości przestały się odszyfrowywać.
    pub fn renew_session(&mut self, contact_id: ContactId, now: i64) -> Result<()> {
        let contact = self.contact(contact_id)?;
        if contact.state == ContactState::Blocked {
            return Err(Error::InvalidContactState("kontakt jest zablokowany"));
        }
        let nonce: [u8; 16] = random_bytes()?;
        let frame = self.control_frame(
            contact_id,
            &ControlBody::ResetRequest {
                nonce,
                sent_at: now,
            },
        )?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE contacts SET reset_nonce = ?1, reset_requested_at = ?2, nearby_sent = 0
             WHERE id = ?3",
            params![&nonce[..], now, contact_id],
        )?;
        tx.execute(
            "DELETE FROM sessions WHERE contact_id = ?1",
            params![contact_id],
        )?;
        // Stare ramki i tak nie dałyby się odczytać — wiadomości wyślemy po odnowieniu.
        tx.execute(
            "DELETE FROM outbox WHERE contact_id = ?1",
            params![contact_id],
        )?;
        Self::enqueue(&tx, contact_id, None, &frame, now, false)?;
        tx.commit()?;
        Ok(())
    }

    /// Buduje podpisaną ramkę kontrolną do kontaktu.
    fn control_frame(&self, contact_id: ContactId, body: &ControlBody) -> Result<Vec<u8>> {
        let (_, their_curve) = self.contact_keys(contact_id)?;
        let body = postcard::to_stdvec(body)?;
        let me = self.account.curve25519_key().to_bytes();
        let signature =
            self.account
                .sign(control_signed_message(&me, &their_curve.to_bytes(), &body));
        let control = Control {
            body,
            signature: signature.to_bytes().to_vec(),
        };
        Frame {
            sender: self.account.curve25519_key(),
            payload: Payload::Control(postcard::to_stdvec(&control)?),
        }
        .encode()
    }

    fn receive_control(
        &mut self,
        contact_id: ContactId,
        bytes: &[u8],
        hash: &[u8; 32],
        now: i64,
    ) -> Result<Event> {
        let contact = self.contact(contact_id)?;
        if contact.state == ContactState::Blocked {
            return Ok(Event::Rejected(RejectReason::Blocked));
        }
        let Ok(control) = postcard::from_bytes::<Control>(bytes) else {
            return Ok(Event::Rejected(RejectReason::Malformed));
        };
        // Podpis kluczem Ed25519 kontaktu — tym samym, który znamy od początku.
        let (their_ed, their_curve) = self.contact_keys(contact_id)?;
        let me = self.account.curve25519_key().to_bytes();
        let signed = control_signed_message(&their_curve.to_bytes(), &me, &control.body);
        let valid = Ed25519Signature::from_slice(&control.signature)
            .ok()
            .is_some_and(|sig| their_ed.verify(&signed, &sig).is_ok());
        if !valid {
            return Ok(Event::Rejected(RejectReason::BadHello));
        }
        let Ok(body) = postcard::from_bytes::<ControlBody>(&control.body) else {
            return Ok(Event::Rejected(RejectReason::Malformed));
        };

        match body {
            ControlBody::ResetRequest { nonce, .. } => {
                // Kontakt stracił sesję: dajemy mu nowy klucz jednorazowy.
                let one_time_key = *self
                    .account
                    .generate_one_time_keys(1)
                    .created
                    .first()
                    .ok_or_else(|| Error::Crypto("nie wygenerowano klucza".into()))?;
                self.account.mark_keys_as_published();
                let frame = self.control_frame(
                    contact_id,
                    &ControlBody::ResetOffer {
                        nonce,
                        one_time_key: one_time_key.to_bytes(),
                    },
                )?;
                let p = self.account.pickle().encrypt(&self.pickle_key);
                let tx = self.conn.transaction()?;
                tx.execute(
                    "UPDATE meta SET value = ?1 WHERE key = 'account'",
                    params![p],
                )?;
                tx.execute(
                    "UPDATE contacts SET last_seen = ?1 WHERE id = ?2",
                    params![now, contact_id],
                )?;
                Self::enqueue(&tx, contact_id, None, &frame, now, false)?;
                Self::mark_seen(&tx, hash, now)?;
                tx.commit()?;
                Ok(Event::SessionRenewalRequested { contact_id })
            }
            ControlBody::ResetOffer {
                nonce,
                one_time_key,
            } => {
                let expected: Option<Vec<u8>> = self.conn.query_row(
                    "SELECT reset_nonce FROM contacts WHERE id = ?1",
                    params![contact_id],
                    |r| r.get(0),
                )?;
                if expected.as_deref() != Some(&nonce[..]) {
                    return Ok(Event::Rejected(RejectReason::ProtocolViolation));
                }
                let mut session = self.account.create_outbound_session(
                    session_config(),
                    their_curve,
                    Curve25519PublicKey::from_bytes(one_time_key),
                )?;
                // Pierwsza wiadomość nowej sesji mówi kontaktowi o zmianie urządzenia.
                let reset = self.seal(&mut session, &Envelope::new(Body::Reset))?;
                let me_keys = self.me_keys();
                let tx = self.conn.transaction()?;
                tx.execute(
                    "UPDATE contacts SET reset_nonce = NULL, reset_requested_at = NULL, last_seen = ?1
                     WHERE id = ?2",
                    params![now, contact_id],
                )?;
                tx.execute(
                    "DELETE FROM outbox WHERE contact_id = ?1",
                    params![contact_id],
                )?;
                Self::enqueue(&tx, contact_id, None, &reset, now, false)?;
                Self::requeue_pending(
                    &tx,
                    &self.pickle_key,
                    &me_keys,
                    contact_id,
                    &mut session,
                    now,
                )?;
                Self::mark_seen(&tx, hash, now)?;
                tx.commit()?;
                Ok(Event::SessionRenewed { contact_id })
            }
        }
    }

    /// Po zmianie sesji: usuwa stare ramki kontaktu i szyfruje od nowa
    /// wszystkie jeszcze niedostarczone wiadomości. Zapisuje sesję.
    fn requeue_pending(
        tx: &Transaction,
        pickle_key: &[u8; 32],
        me_keys: &Me,
        contact_id: ContactId,
        session: &mut Session,
        now: i64,
    ) -> Result<()> {
        let me = me_keys.curve;
        // Zachowujemy tylko świeżo dodaną ramkę Reset (jeśli jest) — resztę zastępujemy.
        tx.execute(
            "DELETE FROM outbox WHERE contact_id = ?1 AND message_id IS NOT NULL",
            params![contact_id],
        )?;
        let pending: Vec<PendingRow> = {
            let mut stmt = tx.prepare(
                "SELECT id, body, sent_at, reply_to, kind FROM messages
                 WHERE contact_id = ?1 AND outgoing = 1 AND status IN (?2, ?3)
                 ORDER BY sent_at, rowid",
            )?;
            let rows = stmt.query_map(
                params![
                    contact_id,
                    MessageStatus::Pending.to_i64(),
                    MessageStatus::Failed.to_i64()
                ],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (id, text, sent_at, reply_to, kind) in pending {
            let Ok(id) = <MessageId>::try_from(id.as_slice()) else {
                continue;
            };
            let reply_to = reply_to.and_then(|r| <MessageId>::try_from(r.as_slice()).ok());
            tx.execute(
                "UPDATE messages SET status = ?1 WHERE id = ?2",
                params![MessageStatus::Pending.to_i64(), &id[..]],
            )?;
            if kind == 1 {
                // Plik: zapowiedź od nowa, fragmenty od początku (odbiorca pomija duplikaty).
                if let Some(meta) = files::load_file_meta(tx, &id)? {
                    files::enqueue_offer(
                        tx, me, session, contact_id, &id, &meta, &text, sent_at, reply_to, now,
                        false,
                    )?;
                }
                continue;
            }
            let body = Envelope::new(Body::Text {
                id,
                sent_at,
                text,
                reply_to,
            });
            let frame = Frame::olm(me, session.encrypt(body.to_bytes()?)?).encode()?;
            Self::enqueue(tx, contact_id, Some(&id), &frame, now, false)?;
        }
        // Klucz w pobliżu wysłany starą sesją byłby nieczytelny — wyślemy go ponownie.
        tx.execute(
            "UPDATE contacts SET nearby_sent = 0 WHERE id = ?1",
            params![contact_id],
        )?;
        // Grupy: stan od administratora i zaległe wiadomości grupowe.
        groups::requeue(tx, me_keys, pickle_key, contact_id, session, now)?;
        Self::save_session(tx, pickle_key, contact_id, session)?;
        Ok(())
    }

    fn read_receipts_tx(tx: &Transaction) -> Result<bool> {
        let v: Option<String> = tx
            .query_row(
                "SELECT value FROM meta WHERE key = 'read_receipts'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(v.as_deref() != Some("0"))
    }

    // ------------------------------------------------------------------
    // Historia
    // ------------------------------------------------------------------

    /// Historia rozmowy w kolejności nadania (US-3.2, US-6.1). Bez wiadomości grupowych.
    pub fn messages(&self, contact_id: ContactId) -> Result<Vec<Message>> {
        self.load_messages("m.contact_id = ?1 AND m.group_id IS NULL", &contact_id)
    }

    /// Wspólne wczytywanie wiadomości (rozmowa albo grupa) z plikami, reakcjami i dostarczeniami.
    pub(crate) fn load_messages(
        &self,
        filter: &str,
        param: &dyn rusqlite::ToSql,
    ) -> Result<Vec<Message>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT m.id, coalesce(m.contact_id, 0), m.outgoing, m.body, m.sent_at, m.received_at,
                    m.status, m.reply_to, f.name, f.mime, f.size, f.chunk_count, f.complete,
                    CASE WHEN m.outgoing = 1
                         THEN f.next_chunk - (SELECT count(*) FROM outbox o
                                              WHERE o.message_id = m.id AND o.seq >= 0)
                         ELSE f.received_chunks END,
                    m.kind, m.expire_at, m.group_id,
                    (SELECT count(*) FROM group_deliveries d WHERE d.message_id = m.id AND d.status > 0),
                    (SELECT count(*) FROM group_deliveries d WHERE d.message_id = m.id),
                    m.route
             FROM messages m LEFT JOIN files f ON f.message_id = m.id
             WHERE {filter} ORDER BY m.sent_at, m.rowid"
        ))?;
        let rows = stmt.query_map([param], |r| {
            let id: Vec<u8> = r.get(0)?;
            let reply_to: Option<Vec<u8>> = r.get(7)?;
            let name: Option<String> = r.get(8)?;
            let outgoing: bool = r.get(2)?;
            let status = MessageStatus::from_i64(r.get(6)?);
            let attachment = match name {
                Some(name) => {
                    let count: i64 = r.get(11)?;
                    let done: i64 = r.get(13)?;
                    // Dostarczony plik wychodzący — wszystkie fragmenty dotarły.
                    let done = if outgoing
                        && matches!(status, MessageStatus::Delivered | MessageStatus::Read)
                    {
                        count
                    } else {
                        done.clamp(0, count)
                    };
                    Some(Attachment {
                        name,
                        mime: r.get(9)?,
                        size: r.get::<_, i64>(10)? as u64,
                        chunk_count: count as u32,
                        chunks_done: done as u32,
                        complete: r.get(12)?,
                    })
                }
                None => None,
            };
            let group_id: Option<Vec<u8>> = r.get(16)?;
            let group_id = group_id.and_then(|g| <GroupId>::try_from(g.as_slice()).ok());
            let total: i64 = r.get(18)?;
            let deliveries = (group_id.is_some() && outgoing).then(|| Deliveries {
                delivered: r.get::<_, i64>(17).unwrap_or(0) as u32,
                total: total as u32,
            });
            Ok(Message {
                id: id.as_slice().try_into().unwrap_or_default(),
                contact_id: r.get(1)?,
                outgoing,
                text: r.get(3)?,
                sent_at: r.get(4)?,
                received_at: r.get(5)?,
                status,
                reply_to: reply_to.and_then(|v| v.as_slice().try_into().ok()),
                attachment,
                reactions: Vec::new(),
                system: r.get::<_, i64>(14)? == 2,
                expires_at: r.get(15)?,
                group_id,
                deliveries,
                route: r.get::<_, Option<i64>>(19)?.and_then(Route::from_i64),
            })
        })?;
        let mut messages: Vec<Message> = rows.collect::<rusqlite::Result<_>>()?;

        // Reakcje do wczytanych wiadomości.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT r.message_id, r.from_me, r.emoji FROM reactions r
             JOIN messages m ON m.id = r.message_id WHERE {filter}"
        ))?;
        let reactions = stmt.query_map([param], |r| {
            let id: Vec<u8> = r.get(0)?;
            Ok((id, r.get::<_, bool>(1)?, r.get::<_, String>(2)?))
        })?;
        let mut by_id: std::collections::HashMap<Vec<u8>, Vec<Reaction>> = Default::default();
        for row in reactions {
            let (id, from_me, emoji) = row?;
            by_id
                .entry(id)
                .or_default()
                .push(Reaction { emoji, from_me });
        }
        for m in &mut messages {
            if let Some(mut rs) = by_id.remove(&m.id[..]) {
                rs.sort_by_key(|r| !r.from_me);
                m.reactions = rs;
            }
        }
        Ok(messages)
    }
}
