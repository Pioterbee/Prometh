//! Typy błędów rdzenia.

use thiserror::Error;

/// Wynik operacji rdzenia.
pub type Result<T> = std::result::Result<T, Error>;

/// Błędy zwracane przez rdzeń Prometh.
#[derive(Debug, Error)]
pub enum Error {
    /// Błąd bazy danych (w tym zły klucz bazy).
    #[error("błąd bazy danych: {0}")]
    Database(#[from] rusqlite::Error),

    /// Klucz bazy nie pasuje do pliku albo plik nie jest bazą Prometh.
    #[error("nie można otworzyć bazy: zły klucz albo uszkodzony plik")]
    WrongDatabaseKey,

    /// Zaproszenie jest nieczytelne, ma złą wersję albo zły podpis.
    #[error("nieprawidłowe zaproszenie: {0}")]
    InvalidInvite(&'static str),

    /// Zaproszenie wygasło.
    #[error("zaproszenie wygasło")]
    InviteExpired,

    /// Próba dodania samego siebie.
    #[error("nie można dodać własnego zaproszenia")]
    OwnInvite,

    /// Kontakt o tym kluczu już istnieje.
    #[error("ten kontakt jest już dodany")]
    ContactExists,

    /// Nie ma takiego kontaktu.
    #[error("nie znaleziono kontaktu")]
    ContactNotFound,

    /// Nie ma takiej wiadomości.
    #[error("nie znaleziono wiadomości")]
    MessageNotFound,

    /// Operacja niedozwolona w obecnym stanie kontaktu.
    #[error("operacja niedozwolona dla tego kontaktu: {0}")]
    InvalidContactState(&'static str),

    /// Treść jest pusta albo za długa.
    #[error("nieprawidłowa treść wiadomości: {0}")]
    InvalidMessage(&'static str),

    /// Nie ma takiej grupy.
    #[error("nie znaleziono grupy")]
    GroupNotFound,

    /// Operacja na grupie niedozwolona.
    #[error("{0}")]
    InvalidGroup(&'static str),

    /// Ramka jest nieczytelna lub za duża.
    #[error("nieprawidłowa ramka: {0}")]
    InvalidFrame(&'static str),

    /// Błąd szyfrowania lub odszyfrowania.
    #[error("błąd kryptograficzny: {0}")]
    Crypto(String),

    /// Błąd serializacji danych wewnętrznych.
    #[error("błąd kodowania danych: {0}")]
    Encoding(String),

    /// Kopia zapasowa jest uszkodzona, w złym formacie albo hasło jest za krótkie.
    #[error("kopia zapasowa: {0}")]
    InvalidBackup(&'static str),

    /// Złe hasło kopii zapasowej (albo zmieniony plik).
    #[error("złe hasło albo uszkodzona kopia")]
    WrongBackupPassword,

    /// Brak dostępu do generatora liczb losowych systemu.
    #[error("brak dostępu do generatora liczb losowych")]
    Random,
}

impl From<postcard::Error> for Error {
    fn from(e: postcard::Error) -> Self {
        Error::Encoding(e.to_string())
    }
}

impl From<vodozemac::olm::SessionCreationError> for Error {
    fn from(e: vodozemac::olm::SessionCreationError) -> Self {
        Error::Crypto(e.to_string())
    }
}

impl From<vodozemac::olm::DecryptionError> for Error {
    fn from(e: vodozemac::olm::DecryptionError) -> Self {
        Error::Crypto(e.to_string())
    }
}

impl From<vodozemac::olm::EncryptionError> for Error {
    fn from(e: vodozemac::olm::EncryptionError) -> Self {
        Error::Crypto(e.to_string())
    }
}

impl From<vodozemac::PickleError> for Error {
    fn from(e: vodozemac::PickleError) -> Self {
        Error::Crypto(e.to_string())
    }
}

impl From<getrandom::Error> for Error {
    fn from(_: getrandom::Error) -> Self {
        Error::Random
    }
}
