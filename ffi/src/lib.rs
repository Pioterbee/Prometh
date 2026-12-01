//! Powiązania rdzenia Prometh dla Kotlina (Android), generowane przez UniFFI.
//!
//! Udostępnia obiekt [`PromethCore`] — cienką, bezpieczną wątkowo otoczkę na
//! [`prometh_core::Prometh`]. Identyfikatory wiadomości są przekazywane jako
//! tekst szesnastkowy (32 znaki), żeby wygodnie używać ich w Kotlinie.

use std::sync::{Arc, Mutex, MutexGuard};

use prometh_core as core;
use prometh_net as net;

uniffi::setup_scaffolding!();

// ----------------------------------------------------------------------
// Błędy
// ----------------------------------------------------------------------

/// Błąd zwracany do Kotlina jako wyjątek `CoreException`.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum CoreError {
    #[error("Zły klucz bazy albo uszkodzona baza")]
    WrongDatabaseKey,
    #[error("Nieprawidłowe zaproszenie: {reason}")]
    InvalidInvite { reason: String },
    #[error("Zaproszenie wygasło")]
    InviteExpired,
    #[error("To Twoje własne zaproszenie")]
    OwnInvite,
    #[error("Ten kontakt jest już dodany")]
    ContactExists,
    #[error("Nie znaleziono")]
    NotFound,
    #[error("{reason}")]
    InvalidInput { reason: String },
    #[error("Błąd wewnętrzny: {reason}")]
    Internal { reason: String },
}

impl From<core::Error> for CoreError {
    fn from(e: core::Error) -> Self {
        use core::Error as E;
        match e {
            E::WrongDatabaseKey => CoreError::WrongDatabaseKey,
            E::InvalidInvite(r) => CoreError::InvalidInvite {
                reason: r.to_string(),
            },
            E::InviteExpired => CoreError::InviteExpired,
            E::OwnInvite => CoreError::OwnInvite,
            E::ContactExists => CoreError::ContactExists,
            E::ContactNotFound | E::MessageNotFound => CoreError::NotFound,
            E::InvalidContactState(_) | E::InvalidMessage(_) | E::InvalidFrame(_) => {
                CoreError::InvalidInput {
                    reason: e.to_string(),
                }
            }
            other => CoreError::Internal {
                reason: other.to_string(),
            },
        }
    }
}

type Result<T> = std::result::Result<T, CoreError>;

// ----------------------------------------------------------------------
// Typy
// ----------------------------------------------------------------------

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum InviteKind {
    Qr,
    Link,
}

impl From<InviteKind> for core::InviteKind {
    fn from(k: InviteKind) -> Self {
        match k {
            InviteKind::Qr => core::InviteKind::Qr,
            InviteKind::Link => core::InviteKind::Link,
        }
    }
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum ContactState {
    AwaitingAcceptance,
    PendingApproval,
    Active,
    Blocked,
}

impl From<core::ContactState> for ContactState {
    fn from(s: core::ContactState) -> Self {
        match s {
            core::ContactState::AwaitingAcceptance => ContactState::AwaitingAcceptance,
            core::ContactState::PendingApproval => ContactState::PendingApproval,
            core::ContactState::Active => ContactState::Active,
            core::ContactState::Blocked => ContactState::Blocked,
        }
    }
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum MessageStatus {
    Pending,
    Delivered,
    Read,
    Failed,
}

impl From<core::MessageStatus> for MessageStatus {
    fn from(s: core::MessageStatus) -> Self {
        match s {
            core::MessageStatus::Pending => MessageStatus::Pending,
            core::MessageStatus::Delivered => MessageStatus::Delivered,
            core::MessageStatus::Read => MessageStatus::Read,
            core::MessageStatus::Failed => MessageStatus::Failed,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Contact {
    pub id: i64,
    pub name: String,
    pub local_name: Option<String>,
    pub display_name: String,
    pub onion: String,
    pub state: ContactState,
    pub verified: bool,
    pub created_at: i64,
}

impl From<core::Contact> for Contact {
    fn from(c: core::Contact) -> Self {
        Contact {
            display_name: c.display_name().to_owned(),
            id: c.id,
            name: c.name,
            local_name: c.local_name,
            onion: c.onion,
            state: c.state.into(),
            verified: c.verified,
            created_at: c.created_at,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Message {
    pub id: String,
    pub contact_id: i64,
    pub outgoing: bool,
    pub text: String,
    pub sent_at: i64,
    pub received_at: Option<i64>,
    pub status: MessageStatus,
    pub reply_to: Option<String>,
}

impl From<core::Message> for Message {
    fn from(m: core::Message) -> Self {
        Message {
            id: hex(&m.id),
            contact_id: m.contact_id,
            outgoing: m.outgoing,
            text: m.text,
            sent_at: m.sent_at,
            received_at: m.received_at,
            status: m.status.into(),
            reply_to: m.reply_to.as_ref().map(|r| hex(r)),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct OutgoingFrame {
    pub outbox_id: i64,
    pub contact_id: i64,
    pub onion: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Profile {
    pub name: String,
    pub onion: String,
    pub ed25519: String,
    pub curve25519: String,
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum RejectReason {
    Malformed,
    UnknownSender,
    Blocked,
    DecryptionFailed,
    BadHello,
    InviteExpired,
    ProtocolViolation,
}

impl From<core::RejectReason> for RejectReason {
    fn from(r: core::RejectReason) -> Self {
        use core::RejectReason as R;
        match r {
            R::Malformed => RejectReason::Malformed,
            R::UnknownSender => RejectReason::UnknownSender,
            R::Blocked => RejectReason::Blocked,
            R::DecryptionFailed => RejectReason::DecryptionFailed,
            R::BadHello => RejectReason::BadHello,
            R::InviteExpired => RejectReason::InviteExpired,
            R::ProtocolViolation => RejectReason::ProtocolViolation,
        }
    }
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum Event {
    ContactAdded { contact_id: i64 },
    ContactRequest { contact_id: i64 },
    ContactAccepted { contact_id: i64 },
    MessageReceived { contact_id: i64, message_id: String },
    Delivered { contact_id: i64, ids: Vec<String> },
    Read { contact_id: i64, ids: Vec<String> },
    Duplicate,
    Rejected { reason: RejectReason },
}

impl From<core::Event> for Event {
    fn from(e: core::Event) -> Self {
        use core::Event as E;
        match e {
            E::ContactAdded { contact_id } => Event::ContactAdded { contact_id },
            E::ContactRequest { contact_id } => Event::ContactRequest { contact_id },
            E::ContactAccepted { contact_id } => Event::ContactAccepted { contact_id },
            E::MessageReceived {
                contact_id,
                message_id,
            } => Event::MessageReceived {
                contact_id,
                message_id: hex(&message_id),
            },
            E::Delivered { contact_id, ids } => Event::Delivered {
                contact_id,
                ids: ids.iter().map(|i| hex(i)).collect(),
            },
            E::Read { contact_id, ids } => Event::Read {
                contact_id,
                ids: ids.iter().map(|i| hex(i)).collect(),
            },
            E::Duplicate => Event::Duplicate,
            E::Rejected(r) => Event::Rejected { reason: r.into() },
        }
    }
}

// ----------------------------------------------------------------------
// Stałe
// ----------------------------------------------------------------------

/// Czas życia kodu QR w ms.
#[uniffi::export]
pub fn qr_invite_ttl_ms() -> i64 {
    core::QR_INVITE_TTL_MS
}

/// Domyślny czas życia linku w ms.
#[uniffi::export]
pub fn link_invite_ttl_ms() -> i64 {
    core::LINK_INVITE_TTL_MS
}

/// Prefiks linków zaproszeń (`prometh://dodaj#`).
#[uniffi::export]
pub fn invite_prefix() -> String {
    core::INVITE_PREFIX.to_owned()
}

/// Czy tekst wygląda na zaproszenie Prometh (do rozpoznawania schowka i kodów QR).
#[uniffi::export]
pub fn looks_like_invite(text: String) -> bool {
    core::Invite::decode(&text).is_ok()
}

/// Podgląd zaproszenia przed jego przyjęciem (kto zaprasza, do kiedy).
#[derive(Debug, Clone, uniffi::Record)]
pub struct InvitePreview {
    pub name: String,
    pub kind: InviteKind,
    pub expires_at: i64,
}

/// Odczytuje i weryfikuje podpis zaproszenia, nie zmieniając stanu.
#[uniffi::export]
pub fn invite_preview(text: String) -> Result<InvitePreview> {
    let inv = core::Invite::decode(&text)?;
    Ok(InvitePreview {
        name: inv.name,
        kind: match inv.kind {
            core::InviteKind::Qr => InviteKind::Qr,
            core::InviteKind::Link => InviteKind::Link,
        },
        expires_at: inv.expires_at_ms,
    })
}

// ----------------------------------------------------------------------
// Obiekt rdzenia
// ----------------------------------------------------------------------

/// Rdzeń komunikatora. Bezpieczny wątkowo — wywołania są serializowane.
#[derive(uniffi::Object)]
pub struct PromethCore {
    inner: Arc<Mutex<core::Prometh>>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex_id(s: &str) -> Result<core::MessageId> {
    let invalid = || CoreError::InvalidInput {
        reason: "zły identyfikator wiadomości".into(),
    };
    if s.len() != 32 {
        return Err(invalid());
    }
    let mut out = [0u8; 16];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).map_err(|_| invalid())?;
    }
    Ok(out)
}

fn key32(v: &[u8]) -> Result<[u8; 32]> {
    v.try_into().map_err(|_| CoreError::InvalidInput {
        reason: "klucz bazy musi mieć 32 bajty".into(),
    })
}

impl PromethCore {
    fn lock(&self) -> MutexGuard<'_, core::Prometh> {
        // Panika w innym wątku nie powinna blokować aplikacji na zawsze.
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }
}

#[uniffi::export]
impl PromethCore {
    /// Otwiera (lub tworzy) bazę pod `path`, zaszyfrowaną 32-bajtowym kluczem.
    #[uniffi::constructor]
    pub fn open(path: String, db_key: Vec<u8>) -> Result<Arc<Self>> {
        let key = key32(&db_key)?;
        let p = core::Prometh::open(path, &key)?;
        Ok(Arc::new(PromethCore {
            inner: Arc::new(Mutex::new(p)),
        }))
    }

    pub fn profile(&self) -> Result<Profile> {
        let p = self.lock().profile()?;
        Ok(Profile {
            name: p.name,
            onion: p.onion,
            ed25519: p.ed25519,
            curve25519: p.curve25519,
        })
    }

    pub fn set_profile(&self, name: String, onion: String) -> Result<()> {
        Ok(self.lock().set_profile(&name, &onion)?)
    }

    pub fn read_receipts(&self) -> Result<bool> {
        Ok(self.lock().read_receipts()?)
    }

    pub fn set_read_receipts(&self, enabled: bool) -> Result<()> {
        Ok(self.lock().set_read_receipts(enabled)?)
    }

    pub fn create_invite(&self, kind: InviteKind, ttl_ms: i64, now: i64) -> Result<String> {
        Ok(self.lock().create_invite(kind.into(), ttl_ms, now)?)
    }

    pub fn accept_invite(&self, text: String, now: i64) -> Result<i64> {
        Ok(self.lock().accept_invite(&text, now)?)
    }

    pub fn contacts(&self) -> Result<Vec<Contact>> {
        Ok(self
            .lock()
            .contacts()?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    pub fn contact(&self, id: i64) -> Result<Contact> {
        Ok(self.lock().contact(id)?.into())
    }

    pub fn safety_number(&self, id: i64) -> Result<String> {
        Ok(self.lock().safety_number(id)?)
    }

    pub fn mark_verified(&self, id: i64) -> Result<()> {
        Ok(self.lock().mark_verified(id)?)
    }

    pub fn rename_contact(&self, id: i64, local_name: Option<String>) -> Result<()> {
        Ok(self.lock().rename_contact(id, local_name.as_deref())?)
    }

    pub fn approve_contact(&self, id: i64, now: i64) -> Result<()> {
        Ok(self.lock().approve_contact(id, now)?)
    }

    pub fn reject_contact(&self, id: i64) -> Result<()> {
        Ok(self.lock().reject_contact(id)?)
    }

    pub fn block_contact(&self, id: i64) -> Result<()> {
        Ok(self.lock().block_contact(id)?)
    }

    pub fn unblock_contact(&self, id: i64, now: i64) -> Result<()> {
        Ok(self.lock().unblock_contact(id, now)?)
    }

    pub fn delete_contact(&self, id: i64, keep_history: bool) -> Result<()> {
        Ok(self.lock().delete_contact(id, keep_history)?)
    }

    pub fn send_text(
        &self,
        contact_id: i64,
        text: String,
        reply_to: Option<String>,
        now: i64,
    ) -> Result<String> {
        let reply_to = reply_to.as_deref().map(unhex_id).transpose()?;
        let id = self.lock().send_text(contact_id, &text, reply_to, now)?;
        Ok(hex(&id))
    }

    pub fn mark_read(&self, contact_id: i64, ids: Vec<String>, now: i64) -> Result<()> {
        let ids = ids
            .iter()
            .map(|s| unhex_id(s))
            .collect::<Result<Vec<_>>>()?;
        Ok(self.lock().mark_read(contact_id, &ids, now)?)
    }

    pub fn retry_failed(&self, message_id: String, now: i64) -> Result<()> {
        let id = unhex_id(&message_id)?;
        Ok(self.lock().retry_failed(&id, now)?)
    }

    pub fn messages(&self, contact_id: i64) -> Result<Vec<Message>> {
        Ok(self
            .lock()
            .messages(contact_id)?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    pub fn due_frames(&self, now: i64) -> Result<Vec<OutgoingFrame>> {
        Ok(self
            .lock()
            .due_frames(now)?
            .into_iter()
            .map(|f| OutgoingFrame {
                outbox_id: f.outbox_id,
                contact_id: f.contact_id,
                onion: f.onion,
                bytes: f.bytes,
            })
            .collect())
    }

    pub fn frame_sent(&self, outbox_id: i64) -> Result<()> {
        Ok(self.lock().frame_sent(outbox_id)?)
    }

    pub fn frame_failed(&self, outbox_id: i64, now: i64) -> Result<()> {
        Ok(self.lock().frame_failed(outbox_id, now)?)
    }

    pub fn contact_online(&self, contact_id: i64, now: i64) -> Result<()> {
        Ok(self.lock().contact_online(contact_id, now)?)
    }

    pub fn receive_frame(&self, bytes: Vec<u8>, now: i64) -> Result<Event> {
        Ok(self.lock().receive_frame(&bytes, now)?.into())
    }
}

// ----------------------------------------------------------------------
// Sieć (Tor)
// ----------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NetworkPhase {
    Starting,
    Bootstrapping,
    Publishing,
    Online,
    Offline,
    Stopped,
}

impl From<net::NetPhase> for NetworkPhase {
    fn from(p: net::NetPhase) -> Self {
        match p {
            net::NetPhase::Starting => NetworkPhase::Starting,
            net::NetPhase::Bootstrapping => NetworkPhase::Bootstrapping,
            net::NetPhase::Publishing => NetworkPhase::Publishing,
            net::NetPhase::Online => NetworkPhase::Online,
            net::NetPhase::Offline => NetworkPhase::Offline,
            net::NetPhase::Stopped => NetworkPhase::Stopped,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct NetworkStatus {
    pub phase: NetworkPhase,
    pub bootstrap_percent: u8,
    pub onion: Option<String>,
    pub detail: String,
}

impl From<net::NetStatus> for NetworkStatus {
    fn from(s: net::NetStatus) -> Self {
        NetworkStatus {
            phase: s.phase.into(),
            bootstrap_percent: s.bootstrap_percent,
            onion: s.onion,
            detail: s.detail,
        }
    }
}

/// Odbiorca zdarzeń sieci, implementowany w Kotlinie.
/// Wywoływany z wątków sieci — implementacja musi sama przejść na wątek UI.
#[uniffi::export(with_foreign)]
pub trait NetListener: Send + Sync {
    fn on_event(&self, event: Event);
    fn on_status(&self, status: NetworkStatus);
}

struct ListenerAdapter(Arc<dyn NetListener>);

impl net::Listener for ListenerAdapter {
    fn on_event(&self, event: core::Event) {
        self.0.on_event(event.into());
    }
    fn on_status(&self, status: net::NetStatus) {
        self.0.on_status(status.into());
    }
}

/// Transport przez sieć Tor: własna usługa `.onion`, wysyłka kolejki, odbiór.
#[derive(uniffi::Object)]
pub struct Network {
    inner: Arc<net::TorNetwork>,
}

#[uniffi::export]
impl Network {
    /// Uruchamia Tor w tle. `state_dir` musi być trwały (klucz adresu `.onion`).
    #[uniffi::constructor]
    pub fn start(
        core: Arc<PromethCore>,
        state_dir: String,
        cache_dir: String,
        listener: Arc<dyn NetListener>,
    ) -> Result<Arc<Self>> {
        let inner = net::TorNetwork::start(
            core.inner.clone(),
            state_dir.into(),
            cache_dir.into(),
            Arc::new(ListenerAdapter(listener)),
        )
        .map_err(|e| CoreError::Internal {
            reason: e.to_string(),
        })?;
        Ok(Arc::new(Network { inner }))
    }

    pub fn status(&self) -> NetworkStatus {
        self.inner.status().into()
    }

    /// Wyślij kolejkę teraz (po napisaniu wiadomości, akceptacji itp.).
    pub fn flush(&self) {
        self.inner.flush();
    }

    pub fn stop(&self) {
        self.inner.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_cores_talk_through_ffi_api() {
        let dir = std::env::temp_dir().join(format!("prometh-ffi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = PromethCore::open(dir.join("a.db").display().to_string(), vec![1; 32]).unwrap();
        let b = PromethCore::open(dir.join("b.db").display().to_string(), vec![2; 32]).unwrap();
        a.set_profile("Ania".into(), "a.onion".into()).unwrap();
        b.set_profile("Bartek".into(), "b.onion".into()).unwrap();

        let qr = a
            .create_invite(InviteKind::Qr, qr_invite_ttl_ms(), 0)
            .unwrap();
        assert!(looks_like_invite(qr.clone()));
        let a_id = b.accept_invite(qr, 0).unwrap();
        for f in b.due_frames(0).unwrap() {
            assert!(matches!(
                a.receive_frame(f.bytes, 0).unwrap(),
                Event::ContactAdded { .. }
            ));
            b.frame_sent(f.outbox_id).unwrap();
        }
        let mid = b.send_text(a_id, "hej".into(), None, 1).unwrap();
        assert_eq!(mid.len(), 32);
        assert_eq!(unhex_id(&mid).map(|m| hex(&m)).unwrap(), mid);
        assert!(matches!(
            PromethCore::open(dir.join("a.db").display().to_string(), vec![9; 32]),
            Err(CoreError::WrongDatabaseKey)
        ));
        std::fs::remove_dir_all(&dir).ok();
    }
}
