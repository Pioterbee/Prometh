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
    #[error("Złe hasło albo uszkodzona kopia")]
    WrongBackupPassword,
    #[error("Kopia zapasowa: {reason}")]
    InvalidBackup { reason: String },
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
            E::ContactNotFound | E::MessageNotFound | E::GroupNotFound => CoreError::NotFound,
            E::WrongBackupPassword => CoreError::WrongBackupPassword,
            E::InvalidBackup(r) => CoreError::InvalidBackup {
                reason: r.to_string(),
            },
            E::InvalidContactState(_)
            | E::InvalidMessage(_)
            | E::InvalidFrame(_)
            | E::InvalidGroup(_) => CoreError::InvalidInput {
                reason: e.to_string(),
            },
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
    GroupOnly,
}

impl From<core::ContactState> for ContactState {
    fn from(s: core::ContactState) -> Self {
        match s {
            core::ContactState::AwaitingAcceptance => ContactState::AwaitingAcceptance,
            core::ContactState::PendingApproval => ContactState::PendingApproval,
            core::ContactState::Active => ContactState::Active,
            core::ContactState::Blocked => ContactState::Blocked,
            core::ContactState::GroupOnly => ContactState::GroupOnly,
        }
    }
}

/// Droga wiadomości (US-5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Route {
    Tor,
    Bluetooth,
    Wifi,
    Mailbox,
    Mesh,
}

impl From<core::Route> for Route {
    fn from(r: core::Route) -> Self {
        match r {
            core::Route::Tor => Route::Tor,
            core::Route::Bluetooth => Route::Bluetooth,
            core::Route::Wifi => Route::Wifi,
            core::Route::Mailbox => Route::Mailbox,
            core::Route::Mesh => Route::Mesh,
        }
    }
}

impl From<Route> for core::Route {
    fn from(r: Route) -> Self {
        match r {
            Route::Tor => core::Route::Tor,
            Route::Bluetooth => core::Route::Bluetooth,
            Route::Wifi => core::Route::Wifi,
            Route::Mailbox => core::Route::Mailbox,
            Route::Mesh => core::Route::Mesh,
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
    pub last_seen: Option<i64>,
    pub renewing_session: bool,
    pub disappear_secs: u32,
}

impl From<core::Contact> for Contact {
    fn from(c: core::Contact) -> Self {
        Contact {
            last_seen: c.last_seen,
            renewing_session: c.renewing_session,
            disappear_secs: c.disappear_secs,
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
pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub chunk_count: u32,
    pub chunks_done: u32,
    pub complete: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Reaction {
    pub emoji: String,
    pub from_me: bool,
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
    pub attachment: Option<Attachment>,
    pub reactions: Vec<Reaction>,
    pub system: bool,
    pub expires_at: Option<i64>,
    /// Grupa (hex), jeśli to wiadomość grupowa; `contact_id` to wtedy nadawca (0 = ja).
    pub group_id: Option<String>,
    /// Moja wiadomość grupowa: do ilu członków dotarła.
    pub delivered_to: Option<u32>,
    pub recipients: Option<u32>,
    /// Którą drogą dotarła lub wyszła (US-5.3); None = nieznana (sprzed etapu 9).
    pub route: Option<Route>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SearchHit {
    pub contact_id: i64,
    pub message_id: String,
    pub outgoing: bool,
    pub sent_at: i64,
    pub snippet: String,
    pub group_id: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub i_am_admin: bool,
    pub left: bool,
    pub member_count: u32,
    pub last_activity: Option<i64>,
    pub unread: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct GroupMember {
    pub contact_id: i64,
    pub name: String,
    pub admin: bool,
    pub is_contact: bool,
    pub verified: bool,
    pub connected: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct GroupDelivery {
    pub contact_id: i64,
    pub name: String,
    pub delivered: bool,
}

/// Język komunikatów systemowych (0 — polski, 1 — angielski).
static LANGUAGE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn language() -> core::Lang {
    match LANGUAGE.load(std::sync::atomic::Ordering::Relaxed) {
        0 => core::Lang::Pl,
        _ => core::Lang::En,
    }
}

/// Ustawia język komunikatów systemowych w rozmowach i opisów rdzenia
/// (kod BCP 47 języka telefonu, np. `pl-PL`; inny niż polski → angielski).
#[uniffi::export]
pub fn set_language(tag: String) {
    let v = match core::Lang::from_tag(&tag) {
        core::Lang::Pl => 0,
        core::Lang::En => 1,
    };
    LANGUAGE.store(v, std::sync::atomic::Ordering::Relaxed);
}

impl From<core::Message> for Message {
    fn from(m: core::Message) -> Self {
        Message {
            id: hex(&m.id),
            contact_id: m.contact_id,
            outgoing: m.outgoing,
            text: if m.system {
                core::render_notice(&m.text, language())
            } else {
                m.text
            },
            sent_at: m.sent_at,
            received_at: m.received_at,
            status: m.status.into(),
            reply_to: m.reply_to.as_ref().map(|r| hex(r)),
            attachment: m.attachment.map(|a| Attachment {
                name: a.name,
                mime: a.mime,
                size: a.size,
                chunk_count: a.chunk_count,
                chunks_done: a.chunks_done,
                complete: a.complete,
            }),
            reactions: m
                .reactions
                .into_iter()
                .map(|r| Reaction {
                    emoji: r.emoji,
                    from_me: r.from_me,
                })
                .collect(),
            system: m.system,
            expires_at: m.expires_at,
            group_id: m.group_id.as_ref().map(|g| hex(g)),
            delivered_to: m.deliveries.map(|d| d.delivered),
            recipients: m.deliveries.map(|d| d.total),
            route: m.route.map(Into::into),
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
    ContactAdded {
        contact_id: i64,
    },
    ContactRequest {
        contact_id: i64,
    },
    ContactAccepted {
        contact_id: i64,
    },
    MessageReceived {
        contact_id: i64,
        message_id: String,
    },
    Delivered {
        contact_id: i64,
        ids: Vec<String>,
    },
    Read {
        contact_id: i64,
        ids: Vec<String>,
    },
    SessionRenewalRequested {
        contact_id: i64,
    },
    SessionRenewed {
        contact_id: i64,
    },
    ContactAwake {
        contact_id: i64,
    },
    ContactChangedDevice {
        contact_id: i64,
    },
    FileOffered {
        contact_id: i64,
        message_id: String,
    },
    FileProgress {
        contact_id: i64,
        message_id: String,
        received: u32,
        total: u32,
    },
    ReactionChanged {
        contact_id: i64,
        message_id: String,
    },
    DisappearingChanged {
        contact_id: i64,
        seconds: u32,
    },
    GroupChanged {
        group_id: String,
    },
    GroupRemoved {
        group_id: String,
    },
    GroupMessageReceived {
        group_id: String,
        contact_id: i64,
        message_id: String,
    },
    Duplicate,
    Rejected {
        reason: RejectReason,
    },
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
            E::SessionRenewalRequested { contact_id } => {
                Event::SessionRenewalRequested { contact_id }
            }
            E::SessionRenewed { contact_id } => Event::SessionRenewed { contact_id },
            E::ContactAwake { contact_id } => Event::ContactAwake { contact_id },
            E::ContactChangedDevice { contact_id } => Event::ContactChangedDevice { contact_id },
            E::FileOffered {
                contact_id,
                message_id,
            } => Event::FileOffered {
                contact_id,
                message_id: hex(&message_id),
            },
            E::FileProgress {
                contact_id,
                message_id,
                received,
                total,
            } => Event::FileProgress {
                contact_id,
                message_id: hex(&message_id),
                received,
                total,
            },
            E::ReactionChanged {
                contact_id,
                message_id,
            } => Event::ReactionChanged {
                contact_id,
                message_id: hex(&message_id),
            },
            E::DisappearingChanged {
                contact_id,
                seconds,
            } => Event::DisappearingChanged {
                contact_id,
                seconds,
            },
            E::GroupChanged { group_id } => Event::GroupChanged {
                group_id: hex(&group_id),
            },
            E::GroupRemoved { group_id } => Event::GroupRemoved {
                group_id: hex(&group_id),
            },
            E::GroupMessageReceived {
                group_id,
                contact_id,
                message_id,
            } => Event::GroupMessageReceived {
                group_id: hex(&group_id),
                contact_id,
                message_id: hex(&message_id),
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

/// Okno „osiągalności” kontaktu w ms (US-4.2).
#[uniffi::export]
pub fn reachable_window_ms() -> i64 {
    core::REACHABLE_WINDOW_MS
}

/// Największy plik do wysłania w bajtach (100 MiB).
#[uniffi::export]
pub fn max_file_size() -> u64 {
    core::MAX_FILE_SIZE
}

/// Dozwolone czasy znikania wiadomości w sekundach (bez 0 = wyłączone).
#[uniffi::export]
pub fn disappearing_options() -> Vec<u32> {
    core::DISAPPEARING_OPTIONS.to_vec()
}

/// Opis czasu znikania w języku ustawionym przez [`set_language`] („1 godzina”).
#[uniffi::export]
pub fn describe_disappearing(seconds: u32) -> String {
    core::describe_disappearing(seconds, language()).to_string()
}

/// Dozwolone reakcje, w kolejności wyświetlania.
#[uniffi::export]
pub fn allowed_reactions() -> Vec<String> {
    core::REACTIONS.iter().map(|r| r.to_string()).collect()
}

/// Minimalna długość hasła kopii zapasowej.
/// Co ile telefon w trybie oszczędzania baterii łączy się z siecią (ms).
#[uniffi::export]
pub fn saver_interval_ms() -> i64 {
    core::SAVER_INTERVAL_MS
}

/// Największa grupa (razem ze mną).
#[uniffi::export]
pub fn max_group_members() -> u32 {
    core::MAX_GROUP_MEMBERS as u32
}

#[uniffi::export]
pub fn min_backup_password_chars() -> u32 {
    core::MIN_BACKUP_PASSWORD_CHARS as u32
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

/// Katalog magazynu kluczy Arti względem katalogu stanu Tora — klucz adresu `.onion`.
const TOR_KEYSTORE_DIR: &str = "keystore";

fn collect_files(
    base: &std::path::Path,
    rel: &str,
    out: &mut Vec<core::BackupFile>,
) -> std::io::Result<()> {
    let dir = base.join(rel);
    if !dir.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        let child = format!("{rel}/{name}");
        if entry.file_type()?.is_dir() {
            collect_files(base, &child, out)?;
        } else if core::is_safe_relative_path(&child) {
            out.push(core::BackupFile {
                path: child,
                bytes: std::fs::read(entry.path())?,
            });
        }
    }
    Ok(())
}

fn io_err(e: std::io::Error) -> CoreError {
    CoreError::Internal {
        reason: e.to_string(),
    }
}

fn group_record(core: &core::Prometh, g: core::Group) -> Result<Group> {
    Ok(Group {
        id: hex(&g.id),
        unread: core.group_unread(&g.id)?,
        name: g.name,
        created_at: g.created_at,
        i_am_admin: g.i_am_admin,
        left: g.left,
        member_count: g.member_count,
        last_activity: g.last_activity,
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

    /// Przywraca konto z kopii do nowej bazy pod `path` (US-6.4) i zapisuje
    /// klucz adresu `.onion` w `tor_state_dir` (przed uruchomieniem Tora).
    #[uniffi::constructor]
    pub fn restore(
        path: String,
        db_key: Vec<u8>,
        backup: Vec<u8>,
        password: String,
        tor_state_dir: String,
        now: i64,
    ) -> Result<Arc<Self>> {
        let key = key32(&db_key)?;
        let (p, files) = core::Prometh::restore_backup(path, &key, &backup, &password, now)?;
        let base = std::path::Path::new(&tor_state_dir);
        for f in files {
            if !core::is_safe_relative_path(&f.path) {
                continue;
            }
            let target = base.join(&f.path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(io_err)?;
            }
            std::fs::write(&target, &f.bytes).map_err(io_err)?;
        }
        Ok(Arc::new(PromethCore {
            inner: Arc::new(Mutex::new(p)),
        }))
    }

    /// Tworzy zaszyfrowaną kopię zapasową (US-6.3) razem z kluczem adresu `.onion`.
    pub fn export_backup(
        &self,
        password: String,
        tor_state_dir: String,
        now: i64,
    ) -> Result<Vec<u8>> {
        let mut files = Vec::new();
        collect_files(
            std::path::Path::new(&tor_state_dir),
            TOR_KEYSTORE_DIR,
            &mut files,
        )
        .map_err(io_err)?;
        Ok(self.lock().export_backup(&password, files, now)?)
    }

    pub fn last_backup_at(&self) -> Result<Option<i64>> {
        Ok(self.lock().last_backup_at()?)
    }

    /// Odnawia sesję szyfrowania z kontaktem (np. gdy wiadomości przestały dochodzić).
    pub fn renew_session(&self, id: i64, now: i64) -> Result<()> {
        Ok(self.lock().renew_session(id, now)?)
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

    /// Wysyła plik spod `path` (kopia robocza; po powrocie można ją usunąć).
    #[allow(clippy::too_many_arguments)]
    pub fn send_file(
        &self,
        contact_id: i64,
        path: String,
        name: String,
        mime: String,
        caption: String,
        reply_to: Option<String>,
        now: i64,
    ) -> Result<String> {
        let reply_to = reply_to.as_deref().map(unhex_id).transpose()?;
        let id = self
            .lock()
            .send_file(contact_id, path, &name, &mime, &caption, reply_to, now)?;
        Ok(hex(&id))
    }

    /// Zapisuje treść pliku z wiadomości pod `dest`.
    pub fn export_file(&self, message_id: String, dest: String) -> Result<()> {
        let id = unhex_id(&message_id)?;
        Ok(self.lock().export_file(&id, dest)?)
    }

    /// Reakcja na wiadomość; pusty tekst usuwa moją reakcję.
    pub fn react(
        &self,
        contact_id: i64,
        message_id: String,
        emoji: String,
        now: i64,
    ) -> Result<()> {
        let id = unhex_id(&message_id)?;
        Ok(self.lock().react(contact_id, &id, &emoji, now)?)
    }

    /// Czas znikania wiadomości w rozmowie (0 = wyłączone).
    pub fn set_disappearing(&self, contact_id: i64, seconds: u32, now: i64) -> Result<()> {
        Ok(self.lock().set_disappearing(contact_id, seconds, now)?)
    }

    /// Usuwa wiadomości, których czas znikania minął. Zwraca ich liczbę.
    pub fn purge_expired(&self, now: i64) -> Result<u32> {
        Ok(self.lock().purge_expired(now)? as u32)
    }

    /// Wyszukiwanie w historii, najnowsze najpierw.
    pub fn search(&self, query: String, limit: u32) -> Result<Vec<SearchHit>> {
        Ok(self
            .lock()
            .search(&query, limit)?
            .into_iter()
            .map(|h| SearchHit {
                contact_id: h.contact_id,
                message_id: hex(&h.message_id),
                outgoing: h.outgoing,
                sent_at: h.sent_at,
                snippet: h.snippet,
                group_id: h.group_id.as_ref().map(|g| hex(g)),
            })
            .collect())
    }

    /// Usuwa wiadomość tylko na tym telefonie.
    pub fn delete_message(&self, message_id: String) -> Result<()> {
        let id = unhex_id(&message_id)?;
        Ok(self.lock().delete_message(&id)?)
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

    // --------------------------------------------------------------
    // Grupy (US-8.1–8.3). Identyfikator grupy to 32 znaki hex.
    // --------------------------------------------------------------

    pub fn create_group(&self, name: String, members: Vec<i64>, now: i64) -> Result<String> {
        Ok(hex(&self.lock().create_group(&name, &members, now)?))
    }

    pub fn groups(&self) -> Result<Vec<Group>> {
        let core = self.lock();
        core.groups()?
            .into_iter()
            .map(|g| group_record(&core, g))
            .collect()
    }

    pub fn group(&self, group_id: String) -> Result<Group> {
        let core = self.lock();
        let g = core.group(&unhex_id(&group_id)?)?;
        group_record(&core, g)
    }

    pub fn group_members(&self, group_id: String) -> Result<Vec<GroupMember>> {
        Ok(self
            .lock()
            .group_members(&unhex_id(&group_id)?)?
            .into_iter()
            .map(|m| GroupMember {
                contact_id: m.contact_id,
                name: m.name,
                admin: m.admin,
                is_contact: m.is_contact,
                verified: m.verified,
                connected: m.connected,
            })
            .collect())
    }

    pub fn group_messages(&self, group_id: String) -> Result<Vec<Message>> {
        Ok(self
            .lock()
            .group_messages(&unhex_id(&group_id)?)?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    pub fn send_group_text(
        &self,
        group_id: String,
        text: String,
        reply_to: Option<String>,
        now: i64,
    ) -> Result<String> {
        let reply_to = reply_to.as_deref().map(unhex_id).transpose()?;
        let id = self
            .lock()
            .send_group_text(&unhex_id(&group_id)?, &text, reply_to, now)?;
        Ok(hex(&id))
    }

    pub fn mark_group_read(&self, group_id: String) -> Result<()> {
        Ok(self.lock().mark_group_read(&unhex_id(&group_id)?)?)
    }

    pub fn group_message_deliveries(&self, message_id: String) -> Result<Vec<GroupDelivery>> {
        Ok(self
            .lock()
            .group_message_deliveries(&unhex_id(&message_id)?)?
            .into_iter()
            .map(|d| GroupDelivery {
                contact_id: d.contact_id,
                name: d.name,
                delivered: d.delivered,
            })
            .collect())
    }

    pub fn add_group_members(&self, group_id: String, members: Vec<i64>, now: i64) -> Result<()> {
        Ok(self
            .lock()
            .add_group_members(&unhex_id(&group_id)?, &members, now)?)
    }

    pub fn remove_group_member(&self, group_id: String, contact_id: i64, now: i64) -> Result<()> {
        Ok(self
            .lock()
            .remove_group_member(&unhex_id(&group_id)?, contact_id, now)?)
    }

    pub fn set_group_admin(
        &self,
        group_id: String,
        contact_id: i64,
        admin: bool,
        now: i64,
    ) -> Result<()> {
        Ok(self
            .lock()
            .set_group_admin(&unhex_id(&group_id)?, contact_id, admin, now)?)
    }

    pub fn rename_group(&self, group_id: String, name: String, now: i64) -> Result<()> {
        Ok(self
            .lock()
            .rename_group(&unhex_id(&group_id)?, &name, now)?)
    }

    pub fn leave_group(&self, group_id: String, now: i64) -> Result<()> {
        Ok(self.lock().leave_group(&unhex_id(&group_id)?, now)?)
    }

    pub fn delete_group(&self, group_id: String, now: i64) -> Result<()> {
        Ok(self.lock().delete_group(&unhex_id(&group_id)?, now)?)
    }

    // --------------------------------------------------------------
    // Tryb lokalny (US-5.1–5.3, US-2.5)
    // --------------------------------------------------------------

    /// Moje bieżące oznaczenie do ogłaszania w pobliżu (8 bajtów, zmienia się co 15 min).
    pub fn nearby_token(&self, now: i64) -> Result<Vec<u8>> {
        Ok(self.lock().nearby_token(now)?.to_vec())
    }

    /// Który kontakt ogłasza to oznaczenie (None = obcy).
    pub fn match_nearby_token(&self, token: Vec<u8>, now: i64) -> Result<Option<i64>> {
        Ok(self.lock().match_nearby_token(&token, now)?)
    }

    /// Tryb oszczędzania baterii (US-4.4): „jestem w sieci” do kontaktów z niedawnych rozmów.
    pub fn announce_awake(&self, now: i64) -> Result<u32> {
        Ok(self.lock().announce_awake(now)?)
    }

    /// Ile ramek czeka na wysłanie.
    pub fn outbox_pending(&self) -> Result<u32> {
        Ok(self.lock().outbox_pending()?)
    }

    /// Wizytówka dla osób w pobliżu: zaproszenie ważne 5 minut, wymagające akceptacji.
    pub fn nearby_card(&self, now: i64) -> Result<String> {
        Ok(self.lock().nearby_card(now)?)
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

    // --- Mesh (US-5.4) ---

    /// Czy przekazuję cudze wiadomości przez łącza w pobliżu.
    pub fn mesh_relay(&self) -> Result<bool> {
        Ok(self.lock().mesh_relay()?)
    }

    pub fn set_mesh_relay(&self, on: bool) -> Result<()> {
        Ok(self.lock().set_mesh_relay(on)?)
    }

    /// Ile cudzych (zaszyfrowanych) wiadomości teraz przewożę.
    pub fn mesh_carrying(&self) -> Result<u32> {
        Ok(self.lock().mesh_carrying()?)
    }

    /// Czy kontakt przekazuje wiadomości innych.
    pub fn contact_relays(&self, contact_id: i64) -> Result<bool> {
        Ok(self.lock().contact_relays(contact_id)?)
    }

    // --- Skrzynka offline (US-9.1–9.3) ---

    /// Tryb „Skrzynka” (wybierany przy pierwszym uruchomieniu na drugim urządzeniu).
    pub fn set_mailbox_mode(&self, on: bool) -> Result<()> {
        Ok(self.lock().set_mailbox_mode(on)?)
    }

    pub fn is_mailbox(&self) -> Result<bool> {
        Ok(self.lock().is_mailbox()?)
    }

    /// Jednorazowy kod parowania do pokazania jako kod QR (ważny 10 min).
    pub fn mailbox_pairing_code(&self, now: i64) -> Result<String> {
        Ok(self.lock().mailbox_pairing_code(now)?)
    }

    /// Klucz właściciela (hex), jeśli skrzynka jest sparowana.
    pub fn mailbox_owner(&self) -> Result<Option<String>> {
        Ok(self.lock().mailbox_owner()?)
    }

    pub fn mailbox_stats(&self) -> Result<MailboxStats> {
        let s = self.lock().mailbox_stats()?;
        Ok(MailboxStats {
            frames: s.frames,
            bytes: s.bytes,
            oldest_at: s.oldest_at,
        })
    }

    /// Adres mojej skrzynki, jeśli telefon jest z nią sparowany.
    pub fn my_mailbox(&self) -> Result<Option<String>> {
        Ok(self.lock().my_mailbox()?)
    }

    /// Odłącza skrzynkę; kontakty dostaną informację o usunięciu adresu.
    pub fn remove_my_mailbox(&self) -> Result<()> {
        Ok(self.lock().set_my_mailbox(None)?)
    }

    /// Adres skrzynki kontaktu (jeśli ją ma).
    pub fn contact_mailbox(&self, contact_id: i64) -> Result<Option<String>> {
        Ok(self.lock().contact_mailbox(contact_id)?)
    }

    pub fn frame_sent(&self, outbox_id: i64, now: i64) -> Result<()> {
        Ok(self.lock().frame_sent(outbox_id, now)?)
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
    /// Czy własny adres `.onion` odpowiadał przy ostatnim sprawdzeniu.
    pub reachable: Option<bool>,
    pub checked_at: Option<i64>,
    /// Ostatnie pobranie ze skrzynki: kiedy i czy się udało.
    pub mailbox_checked_at: Option<i64>,
    pub mailbox_ok: Option<bool>,
}

/// Stan skrzynki offline (na jej ekranie).
#[derive(Debug, Clone, uniffi::Record)]
pub struct MailboxStats {
    pub frames: u32,
    pub bytes: u64,
    pub oldest_at: Option<i64>,
}

impl From<net::NetStatus> for NetworkStatus {
    fn from(s: net::NetStatus) -> Self {
        NetworkStatus {
            phase: s.phase.into(),
            bootstrap_percent: s.bootstrap_percent,
            onion: s.onion,
            detail: s.detail,
            reachable: s.reachable,
            checked_at: s.checked_at,
            mailbox_checked_at: s.mailbox_checked_at,
            mailbox_ok: s.mailbox_ok,
        }
    }
}

/// Odbiorca zdarzeń sieci, implementowany w Kotlinie.
/// Wywoływany z wątków sieci — implementacja musi sama przejść na wątek UI.
#[uniffi::export(with_foreign)]
pub trait NetListener: Send + Sync {
    fn on_event(&self, event: Event);
    fn on_status(&self, status: NetworkStatus);
    /// Zmieniła się lista kontaktów połączonych bezpośrednio (Bluetooth, Wi-Fi).
    fn on_nearby(&self, peers: Vec<NearbyPeer>);
    /// Zmieniła się zawartość skrzynki albo zakończyło się pobieranie z mojej.
    fn on_mailbox(&self);
}

/// Kontakt połączony bezpośrednio.
#[derive(Debug, Clone, uniffi::Record)]
pub struct NearbyPeer {
    pub contact_id: i64,
    pub route: Route,
}

impl From<net::NearbyPeer> for NearbyPeer {
    fn from(p: net::NearbyPeer) -> Self {
        NearbyPeer {
            contact_id: p.contact_id,
            route: p.route.into(),
        }
    }
}

/// Rodzaj łącza lokalnego.
#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum LinkMode {
    /// Łączę się z rozpoznanym kontaktem.
    Contact,
    /// Wymieniam wizytówki z osobą w pobliżu.
    Card,
    /// Ktoś łączy się ze mną.
    Accept,
}

impl From<LinkMode> for net::LinkMode {
    fn from(m: LinkMode) -> Self {
        match m {
            LinkMode::Contact => net::LinkMode::Contact,
            LinkMode::Card => net::LinkMode::Card,
            LinkMode::Accept => net::LinkMode::Accept,
        }
    }
}

/// Gniazdo Bluetooth albo TCP po stronie aplikacji.
/// Metody są wywoływane z wątku sieci i mogą blokować.
#[uniffi::export(with_foreign)]
pub trait LinkIo: Send + Sync {
    /// Zapisuje bajty do gniazda; false = gniazdo zamknięte.
    fn write(&self, data: Vec<u8>) -> bool;
    /// Rdzeń skończył z tym łączem — zamknij gniazdo.
    /// (Nie `close`: ta nazwa jest zajęta przez `AutoCloseable` w Kotlinie.)
    fn shutdown(&self);
    /// Wizytówka osoby w pobliżu (US-2.5).
    fn on_card(&self, card: String);
}

struct CardAdapter(Arc<dyn LinkIo>);

impl net::CardSink for CardAdapter {
    fn on_card(&self, card: String) {
        self.0.on_card(card);
    }
}

/// Łącze lokalne: aplikacja przekazuje tu bajty odczytane z gniazda.
#[derive(uniffi::Object)]
pub struct LocalLink {
    incoming: Mutex<Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>>,
}

#[uniffi::export]
impl LocalLink {
    /// Bajty odczytane z gniazda.
    pub fn received(&self, data: Vec<u8>) {
        if let Some(tx) = self
            .incoming
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
        {
            let _ = tx.send(data);
        }
    }

    /// Gniazdo zostało zamknięte (np. telefon się oddalił).
    pub fn closed(&self) {
        self.incoming
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
    }
}

struct ListenerAdapter(Arc<dyn NetListener>);

impl net::Listener for ListenerAdapter {
    fn on_event(&self, event: core::Event) {
        self.0.on_event(event.into());
    }
    fn on_status(&self, status: net::NetStatus) {
        self.0.on_status(status.into());
    }
    fn on_nearby(&self, peers: Vec<net::NearbyPeer>) {
        self.0
            .on_nearby(peers.into_iter().map(Into::into).collect());
    }
    fn on_mailbox(&self) {
        self.0.on_mailbox();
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

    /// Kontakty połączone teraz bezpośrednio.
    pub fn nearby(&self) -> Vec<NearbyPeer> {
        self.inner.nearby().into_iter().map(Into::into).collect()
    }

    /// Widoczność dla osób w pobliżu: wizytówka (z `nearby_card`) albo None.
    pub fn set_visible_card(&self, card: Option<String>) {
        self.inner.set_visible_card(card);
    }

    /// Paruje telefon ze skrzynką kodem z jej ekranu (US-9.2). Blokuje do
    /// zakończenia (łączenie przez Tor) — wywoływać poza wątkiem interfejsu.
    pub fn pair_mailbox(&self, code: String) -> Result<()> {
        self.inner
            .pair_mailbox(&code)
            .map_err(|reason| CoreError::InvalidInput { reason })
    }

    /// Pobierz wiadomości ze skrzynki teraz (US-9.3).
    pub fn fetch_mailbox(&self) {
        self.inner.fetch_mailbox();
    }

    /// Uruchamia łącze lokalne na gnieździe aplikacji (Bluetooth albo TCP w sieci Wi-Fi).
    pub fn open_link(&self, route: Route, mode: LinkMode, io: Arc<dyn LinkIo>) -> Arc<LocalLink> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let link = Arc::new(LocalLink {
            incoming: Mutex::new(Some(tx)),
        });
        let Some(rt) = self.inner.runtime_handle() else {
            io.shutdown();
            return link;
        };
        let (ours, theirs) = tokio::io::duplex(256 * 1024);
        let (mut theirs_r, mut theirs_w) = tokio::io::split(theirs);

        // Gniazdo → rdzeń.
        rt.spawn(async move {
            while let Some(data) = rx.recv().await {
                if theirs_w.write_all(&data).await.is_err() {
                    break;
                }
            }
            let _ = theirs_w.shutdown().await;
        });
        // Rdzeń → gniazdo (zapis blokujący w wątku pomocniczym).
        let writer_io = io.clone();
        rt.spawn(async move {
            let mut buf = vec![0u8; 32 * 1024];
            loop {
                let n = match theirs_r.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                let data = buf[..n].to_vec();
                let io = writer_io.clone();
                let ok = tokio::task::spawn_blocking(move || io.write(data))
                    .await
                    .unwrap_or(false);
                if !ok {
                    break;
                }
            }
            writer_io.shutdown();
        });
        self.inner
            .spawn_link(ours, route.into(), mode.into(), Arc::new(CardAdapter(io)));
        link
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
            b.frame_sent(f.outbox_id, 0).unwrap();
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

    #[test]
    fn backup_carries_onion_key_files() {
        let dir = std::env::temp_dir().join(format!("prometh-ffi-bak-{}", std::process::id()));
        let tor = dir.join("tor-state");
        std::fs::create_dir_all(tor.join("keystore/hss/prometh")).unwrap();
        std::fs::write(tor.join("keystore/hss/prometh/ks_hs_id.key"), b"sekret").unwrap();
        std::fs::write(tor.join("state.json"), b"nie do kopii").unwrap();

        let a = PromethCore::open(dir.join("a.db").display().to_string(), vec![1; 32]).unwrap();
        a.set_profile("Ania".into(), "a.onion".into()).unwrap();
        let pass = "długie-hasło-kopii".to_string();
        let backup = a
            .export_backup(pass.clone(), tor.display().to_string(), 5)
            .unwrap();

        let tor2 = dir.join("tor-state-2");
        let b = PromethCore::restore(
            dir.join("b.db").display().to_string(),
            vec![2; 32],
            backup,
            pass,
            tor2.display().to_string(),
            6,
        )
        .unwrap();
        assert_eq!(b.profile().unwrap().name, "Ania");
        assert_eq!(b.last_backup_at().unwrap(), Some(5));
        assert_eq!(
            std::fs::read(tor2.join("keystore/hss/prometh/ks_hs_id.key")).unwrap(),
            b"sekret"
        );
        assert!(!tor2.join("state.json").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    struct Quiet;
    impl NetListener for Quiet {
        fn on_event(&self, _: Event) {}
        fn on_status(&self, _: NetworkStatus) {}
        fn on_nearby(&self, _: Vec<NearbyPeer>) {}
        fn on_mailbox(&self) {}
    }

    /// Gniazdo w pamięci, jak w aplikacji: zapis po jednej stronie trafia
    /// do `received` drugiej (z osobnego wątku, jak wątek czytający gniazdo).
    struct PipeIo {
        other: Mutex<Option<Arc<LocalLink>>>,
        tx: Mutex<std::sync::mpsc::Sender<Option<Vec<u8>>>>,
    }
    impl LinkIo for PipeIo {
        fn write(&self, data: Vec<u8>) -> bool {
            self.tx.lock().unwrap().send(Some(data)).is_ok()
        }
        fn shutdown(&self) {
            let _ = self.tx.lock().unwrap().send(None);
        }
        fn on_card(&self, _: String) {}
    }

    fn pipe() -> (Arc<PipeIo>, std::sync::mpsc::Receiver<Option<Vec<u8>>>) {
        let (tx, rx) = std::sync::mpsc::channel();
        (
            Arc::new(PipeIo {
                other: Mutex::new(None),
                tx: Mutex::new(tx),
            }),
            rx,
        )
    }

    fn forward(rx: std::sync::mpsc::Receiver<Option<Vec<u8>>>, io: Arc<PipeIo>) {
        std::thread::spawn(move || {
            while let Ok(Some(data)) = rx.recv() {
                if let Some(o) = io.other.lock().unwrap().as_ref() {
                    o.received(data);
                }
            }
            if let Some(o) = io.other.lock().unwrap().as_ref() {
                o.closed();
            }
        });
    }

    /// Most bajtów między gniazdem aplikacji a rdzeniem: parowanie i wiadomość
    /// przez łącze lokalne, bez internetu.
    #[test]
    fn local_link_bridge_pairs_and_delivers() {
        let dir = std::env::temp_dir().join(format!("prometh-ffi-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = PromethCore::open(dir.join("a.db").display().to_string(), vec![1; 32]).unwrap();
        let b = PromethCore::open(dir.join("b.db").display().to_string(), vec![2; 32]).unwrap();
        a.set_profile("Ania".into(), "a.onion".into()).unwrap();
        b.set_profile("Bartek".into(), "b.onion".into()).unwrap();
        let net = |core: &Arc<PromethCore>, name: &str| {
            Network::start(
                core.clone(),
                dir.join(format!("{name}-state")).display().to_string(),
                dir.join(format!("{name}-cache")).display().to_string(),
                Arc::new(Quiet),
            )
            .unwrap()
        };
        let (na, nb) = (net(&a, "a"), net(&b, "b"));

        let now = net::now_ms();
        let qr = a
            .create_invite(InviteKind::Qr, qr_invite_ttl_ms(), now)
            .unwrap();
        let a_in_b = b.accept_invite(qr, now).unwrap();
        let token = a.nearby_token(now).unwrap();
        assert_eq!(b.match_nearby_token(token, now).unwrap(), Some(a_in_b));

        let (io_b, rx_b) = pipe();
        let (io_a, rx_a) = pipe();
        let link_b = nb.open_link(Route::Bluetooth, LinkMode::Contact, io_b.clone());
        let link_a = na.open_link(Route::Bluetooth, LinkMode::Accept, io_a.clone());
        *io_b.other.lock().unwrap() = Some(link_a);
        *io_a.other.lock().unwrap() = Some(link_b);
        forward(rx_b, io_b);
        forward(rx_a, io_a);

        let wait = |what: &str, f: &dyn Fn() -> bool| {
            for _ in 0..400 {
                if f() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            panic!("nie doczekano się: {what}");
        };
        wait("parowanie", &|| {
            matches!(b.contact(a_in_b).map(|c| c.state), Ok(ContactState::Active))
        });
        wait("w pobliżu", &|| {
            nb.nearby().len() == 1 && na.nearby().len() == 1
        });
        let id = b
            .send_text(a_in_b, "przez most".into(), None, net::now_ms())
            .unwrap();
        nb.flush();
        wait("dostarczenie", &|| {
            b.messages(a_in_b)
                .unwrap()
                .iter()
                .any(|m| m.id == id && matches!(m.status, MessageStatus::Delivered))
        });
        let b_in_a = a.contacts().unwrap()[0].id;
        let got = a.messages(b_in_a).unwrap();
        assert_eq!(got[0].text, "przez most");
        assert_eq!(got[0].route, Some(Route::Bluetooth));

        na.stop();
        nb.stop();
        std::fs::remove_dir_all(&dir).ok();
    }
}
