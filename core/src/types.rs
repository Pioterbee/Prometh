//! Typy publiczne zwracane przez rdzeń.

use crate::protocol::MessageId;

/// Identyfikator kontaktu w lokalnej bazie.
pub type ContactId = i64;

/// Identyfikator wpisu w kolejce wysyłki.
pub type OutboxId = i64;

/// Czas życia kodu QR (US-2.1): 10 minut.
pub const QR_INVITE_TTL_MS: i64 = 10 * 60 * 1000;
/// Domyślny czas życia linku zaproszenia (US-2.2): 24 godziny.
pub const LINK_INVITE_TTL_MS: i64 = 24 * 60 * 60 * 1000;
/// Najdłuższy dozwolony czas życia linku: 7 dni.
pub const MAX_INVITE_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// Maksymalna długość nazwy profilu w znakach (US-1.2).
pub const MAX_NAME_CHARS: usize = 40;
/// Maksymalna długość wiadomości w znakach (US-3.1).
pub const MAX_TEXT_CHARS: usize = 10_000;
/// Maksymalna długość wiadomości w bajtach UTF-8 — musi zmieścić się w ramce 16 KiB.
pub const MAX_TEXT_BYTES: usize = 15_000;

/// Największy plik, jaki można wysłać (US-3.4): 100 MiB.
pub const MAX_FILE_SIZE: u64 = 100 * 1024 * 1024;
/// Rozmiar fragmentu pliku — mieści się w ramce 16 KiB razem z narzutem Olm.
pub const FILE_CHUNK_SIZE: usize = 12 * 1024;
/// Ile fragmentów jednego pliku może jednocześnie czekać w kolejce wysyłki.
pub const FILE_WINDOW: i64 = 32;
/// Maksymalna długość podpisu pod plikiem.
pub const MAX_CAPTION_CHARS: usize = 2000;
/// Dozwolone reakcje (US-3.5).
pub const REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🙏"];

/// Dozwolone czasy znikania wiadomości w sekundach (US-7.1): 5 min, 1 h, 1 dzień, 7 dni.
pub const DISAPPEARING_OPTIONS: [u32; 4] = [300, 3600, 86_400, 604_800];

/// Identyfikator grupy: 16 losowych bajtów.
pub type GroupId = [u8; 16];

/// Największa grupa w v1 — razem ze mną (US-8.1).
pub const MAX_GROUP_MEMBERS: usize = 500;

/// Po tylu ms bez odpowiedzi prośba o odnowienie sesji jest wysyłana ponownie.
pub const RENEWAL_RETRY_MS: i64 = 2 * 60 * 1000;

/// Po tylu dniach niedostarczona wiadomość jest oznaczana jako nieudana (US-4.1).
pub const OUTBOX_EXPIRY_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// Odstępy kolejnych ponowień wysyłki (US-4.1): 30 s, 2 min, 10 min, potem co 30 min.
pub const RETRY_DELAYS_MS: [i64; 4] = [30_000, 120_000, 600_000, 1_800_000];

/// Stan kontaktu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactState {
    /// Przyjęliśmy zaproszenie; czekamy, aż druga strona nas zaakceptuje.
    /// Wiadomości są szyfrowane i wstrzymane w kolejce.
    AwaitingAcceptance,
    /// Ktoś przyjął nasz link; czeka na naszą decyzję (US-2.4).
    PendingApproval,
    /// Kontakt aktywny.
    Active,
    /// Kontakt zablokowany (US-7.3).
    Blocked,
    /// Członek grupy przedstawiony przez administratora — nie jest na liście
    /// kontaktów, rozmawia z nami tylko w grupach (US-8.1).
    GroupOnly,
}

impl ContactState {
    pub(crate) fn to_i64(self) -> i64 {
        match self {
            ContactState::AwaitingAcceptance => 0,
            ContactState::PendingApproval => 1,
            ContactState::Active => 2,
            ContactState::Blocked => 3,
            ContactState::GroupOnly => 4,
        }
    }

    pub(crate) fn from_i64(v: i64) -> Self {
        match v {
            0 => ContactState::AwaitingAcceptance,
            1 => ContactState::PendingApproval,
            2 => ContactState::Active,
            4 => ContactState::GroupOnly,
            _ => ContactState::Blocked,
        }
    }
}

/// Kontakt z lokalnej bazy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub id: ContactId,
    /// Nazwa ustawiona przez kontakt.
    pub name: String,
    /// Nazwa nadana lokalnie (widoczna tylko u nas, US-2.6).
    pub local_name: Option<String>,
    pub onion: String,
    pub state: ContactState,
    pub verified: bool,
    pub created_at: i64,
    /// Kiedy ostatnio mieliśmy z kontaktem udane połączenie (US-4.2).
    pub last_seen: Option<i64>,
    /// Trwa odnawianie sesji szyfrowania (np. po przeniesieniu na nowy telefon).
    pub renewing_session: bool,
    /// Czas znikania wiadomości w rozmowie w sekundach; 0 = wyłączone (US-7.1).
    pub disappear_secs: u32,
}

/// Kontakt uznajemy za osiągalnego, jeśli połączenie było w ciągu tylu ms.
pub const REACHABLE_WINDOW_MS: i64 = 2 * 60 * 1000;

impl Contact {
    /// Czy kontakt jest teraz osiągalny (udane połączenie w ostatnich 2 minutach).
    pub fn reachable(&self, now: i64) -> bool {
        self.last_seen
            .is_some_and(|t| now - t <= REACHABLE_WINDOW_MS)
    }

    /// Nazwa do wyświetlenia: lokalna, jeśli ustawiona.
    pub fn display_name(&self) -> &str {
        self.local_name.as_deref().unwrap_or(&self.name)
    }
}

/// Droga, którą przeszła ramka (US-5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Route {
    /// Przez internet, siecią Tor.
    Tor,
    /// Bezpośrednio przez Bluetooth.
    Bluetooth,
    /// Bezpośrednio przez wspólną sieć Wi-Fi (także hotspot bez internetu).
    Wifi,
    /// Przez skrzynkę offline odbiorcy (US-9.1–9.3).
    Mailbox,
    /// Przez telefony innych osób (mesh, US-5.4).
    Mesh,
}

impl Route {
    pub fn to_i64(self) -> i64 {
        match self {
            Route::Tor => 0,
            Route::Bluetooth => 1,
            Route::Wifi => 2,
            Route::Mailbox => 3,
            Route::Mesh => 4,
        }
    }

    pub fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Route::Tor),
            1 => Some(Route::Bluetooth),
            2 => Some(Route::Wifi),
            3 => Some(Route::Mailbox),
            4 => Some(Route::Mesh),
            _ => None,
        }
    }
}

/// Tryb oszczędzania baterii (US-4.4): co ile telefon łączy się z siecią
/// i komu daje znać, że jest dostępny.
pub const SAVER_INTERVAL_MS: i64 = 15 * 60 * 1000;
/// „Niedawna rozmowa” — tym kontaktom dajemy znać o połączeniu.
pub const AWAKE_RECENT_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Najwyżej tylu kontaktom naraz (każdy to osobne połączenie przez Tor).
pub const AWAKE_MAX_CONTACTS: usize = 20;

/// Co ile zmienia się oznaczenie w pobliżu (żeby obcy nie mogli śledzić telefonu).
pub const NEARBY_EPOCH_MS: i64 = 15 * 60 * 1000;

/// Długość oznaczenia w pobliżu w bajtach.
pub const NEARBY_TOKEN_LEN: usize = 8;

/// Jak długo ważna jest wizytówka do dodania osoby w pobliżu (US-2.5).
pub const NEARBY_CARD_TTL_MS: i64 = 5 * 60 * 1000;

/// Status wiadomości.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageStatus {
    /// Wychodząca, jeszcze niepotwierdzona przez odbiorcę.
    Pending,
    /// Dostarczona (dla przychodzących: odebrana).
    Delivered,
    /// Przeczytana.
    Read,
    /// Niedostarczona w ciągu 30 dni.
    Failed,
}

impl MessageStatus {
    pub(crate) fn to_i64(self) -> i64 {
        match self {
            MessageStatus::Pending => 0,
            MessageStatus::Delivered => 1,
            MessageStatus::Read => 2,
            MessageStatus::Failed => 3,
        }
    }

    pub(crate) fn from_i64(v: i64) -> Self {
        match v {
            0 => MessageStatus::Pending,
            1 => MessageStatus::Delivered,
            2 => MessageStatus::Read,
            _ => MessageStatus::Failed,
        }
    }
}

/// Wiadomość z historii rozmowy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: MessageId,
    pub contact_id: ContactId,
    pub outgoing: bool,
    pub text: String,
    /// Czas nadania (zegar nadawcy), ms od epoki.
    pub sent_at: i64,
    /// Czas odebrania (tylko przychodzące).
    pub received_at: Option<i64>,
    pub status: MessageStatus,
    pub reply_to: Option<MessageId>,
    /// Załącznik — dla wiadomości z plikiem; `text` jest wtedy podpisem.
    pub attachment: Option<Attachment>,
    /// Reakcje: moja i kontaktu.
    pub reactions: Vec<Reaction>,
    /// Komunikat systemowy (np. „włączono znikające wiadomości”), nie wiadomość.
    pub system: bool,
    /// Kiedy wiadomość zniknie (ms od epoki), jeśli jest znikająca i odliczanie trwa.
    pub expires_at: Option<i64>,
    /// Grupa, jeśli to wiadomość grupowa. `contact_id` to wtedy nadawca
    /// (0 dla moich wiadomości).
    pub group_id: Option<GroupId>,
    /// Moja wiadomość grupowa: do ilu członków dotarła (US-8.3).
    pub deliveries: Option<Deliveries>,
    /// Którą drogą wiadomość dotarła albo została wysłana (US-5.3).
    pub route: Option<Route>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deliveries {
    pub delivered: u32,
    pub total: u32,
}

/// Grupa (US-8.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    pub created_at: i64,
    pub i_am_admin: bool,
    /// Opuściłem grupę albo zostałem usunięty — tylko do odczytu.
    pub left: bool,
    /// Liczba członków razem ze mną.
    pub member_count: u32,
    /// Czas ostatniej wiadomości.
    pub last_activity: Option<i64>,
}

/// Członek grupy (bez mnie).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupMember {
    pub contact_id: ContactId,
    pub name: String,
    pub admin: bool,
    /// Czy to także mój kontakt (a nie tylko członek przedstawiony przez administratora).
    pub is_contact: bool,
    pub verified: bool,
    /// Czy mamy już z nim bezpośrednie szyfrowane połączenie.
    pub connected: bool,
}

/// Status dostarczenia wiadomości grupowej do jednego członka.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupDelivery {
    pub contact_id: ContactId,
    pub name: String,
    pub delivered: bool,
}

/// Wynik wyszukiwania (US-6.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub contact_id: ContactId,
    pub message_id: MessageId,
    pub outgoing: bool,
    pub sent_at: i64,
    /// Grupa, jeśli wiadomość jest z czatu grupowego.
    pub group_id: Option<GroupId>,
    /// Fragment wiadomości wokół znalezionego słowa.
    pub snippet: String,
}

/// Plik dołączony do wiadomości.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub chunk_count: u32,
    /// Fragmenty już wysłane (wychodzące) albo odebrane (przychodzące).
    pub chunks_done: u32,
    /// Plik kompletny i sprawdzony (przychodzące) / zapisany lokalnie (wychodzące).
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reaction {
    pub emoji: String,
    pub from_me: bool,
}

/// Ramka do wysłania przez warstwę transportu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingFrame {
    pub outbox_id: OutboxId,
    pub contact_id: ContactId,
    /// Adres `.onion` odbiorcy.
    pub onion: String,
    pub bytes: Vec<u8>,
    /// Skrzynka odbiorcy, gdy wysyłka wprost już raz się nie udała —
    /// transport zostawi tam ramkę, jeśli odbiorca znów nie odpowie (US-9.2).
    pub mailbox: Option<String>,
}

/// Dane własnego profilu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub onion: String,
    /// Klucz Ed25519 (base64) — do wyświetlenia w ustawieniach.
    pub ed25519: String,
    /// Klucz Curve25519 (base64).
    pub curve25519: String,
}

/// Powód odrzucenia ramki — logowany lokalnie bez treści (US-3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    /// Ramka nieczytelna.
    Malformed,
    /// Nadawca nie jest kontaktem i nie użył ważnego zaproszenia.
    UnknownSender,
    /// Nadawca jest zablokowany.
    Blocked,
    /// Nie udało się odszyfrować (zmieniona lub sfałszowana ramka).
    DecryptionFailed,
    /// Powitanie z błędnym podpisem albo sekretem.
    BadHello,
    /// Zaproszenie wygasło lub zostało już użyte.
    InviteExpired,
    /// Wiadomość niezgodna ze stanem kontaktu.
    ProtocolViolation,
}

/// Wynik przetworzenia odebranej ramki.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Nowy kontakt z kodu QR — od razu aktywny i zweryfikowany.
    ContactAdded { contact_id: ContactId },
    /// Prośba o kontakt z linku — czeka na akceptację (US-2.4).
    ContactRequest { contact_id: ContactId },
    /// Druga strona zaakceptowała nas jako kontakt.
    ContactAccepted { contact_id: ContactId },
    /// Nowa wiadomość.
    MessageReceived {
        contact_id: ContactId,
        message_id: MessageId,
    },
    /// Nasze wiadomości dotarły.
    Delivered {
        contact_id: ContactId,
        ids: Vec<MessageId>,
    },
    /// Nasze wiadomości zostały przeczytane.
    Read {
        contact_id: ContactId,
        ids: Vec<MessageId>,
    },
    /// Kontakt poprosił o odnowienie sesji — odpowiedź jest w kolejce.
    SessionRenewalRequested { contact_id: ContactId },
    /// Nasza sesja z kontaktem została odnowiona (po przywróceniu kopii).
    SessionRenewed { contact_id: ContactId },
    /// Kontakt w trybie oszczędzania baterii właśnie się połączył i czeka
    /// na zaległe wiadomości (US-4.4).
    ContactAwake { contact_id: ContactId },
    /// Kontakt zapowiedział plik — fragmenty są w drodze.
    FileOffered {
        contact_id: ContactId,
        message_id: MessageId,
    },
    /// Postęp odbioru pliku.
    FileProgress {
        contact_id: ContactId,
        message_id: MessageId,
        received: u32,
        total: u32,
    },
    /// Kontakt dodał, zmienił lub usunął reakcję.
    ReactionChanged {
        contact_id: ContactId,
        message_id: MessageId,
    },
    /// Kontakt zmienił czas znikania wiadomości w rozmowie.
    DisappearingChanged { contact_id: ContactId, seconds: u32 },
    /// Grupa powstała lub zmieniła się (nazwa, członkowie, administratorzy).
    GroupChanged { group_id: GroupId },
    /// Zostałem usunięty z grupy.
    GroupRemoved { group_id: GroupId },
    /// Nowa wiadomość w grupie.
    GroupMessageReceived {
        group_id: GroupId,
        contact_id: ContactId,
        message_id: MessageId,
    },
    /// Kontakt przeniósł konto na nowe urządzenie (US-6.4).
    ContactChangedDevice { contact_id: ContactId },
    /// Ta sama ramka lub wiadomość przyszła drugi raz — zignorowana.
    Duplicate,
    /// Ramka odrzucona.
    Rejected(RejectReason),
}
