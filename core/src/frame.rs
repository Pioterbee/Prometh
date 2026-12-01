//! Ramka przesyłana między telefonami.
//!
//! Ramka niesie jedną zaszyfrowaną wiadomość Olm. Jest dopełniana do jednego
//! ze stałych rozmiarów (1, 4 lub 16 KiB), żeby długość nie zdradzała treści.
//!
//! ```text
//! "PM" | wersja u8 | typ u8 | klucz curve25519 nadawcy [32] | dł. ładunku u32 | ładunek | zera
//! ```
//!
//! Klucz nadawcy jest jawny w ramce, żeby odbiorca wiedział, której sesji
//! użyć (i mógł odrzucić zablokowany kontakt bez odszyfrowywania). Przez Tor
//! ramka jest widoczna tylko dla odbiorcy.

use vodozemac::olm::OlmMessage;
use vodozemac::Curve25519PublicKey;

use crate::error::{Error, Result};

const MAGIC: &[u8; 2] = b"PM";
const VERSION: u8 = 1;
const HEADER_LEN: usize = 2 + 1 + 1 + 32 + 4;

/// Dozwolone rozmiary ramek w bajtach.
pub const FRAME_SIZES: [usize; 3] = [1024, 4096, 16384];

/// Największy ładunek, który mieści się w ramce.
pub const MAX_PAYLOAD: usize = FRAME_SIZES[2] - HEADER_LEN;

/// Zdekodowana ramka.
#[derive(Debug, Clone)]
pub struct Frame {
    pub sender: Curve25519PublicKey,
    pub message: OlmMessage,
}

impl Frame {
    /// Koduje ramkę do bajtów z dopełnieniem.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let (message_type, payload) = self.message.to_parts();
        if payload.len() > MAX_PAYLOAD {
            return Err(Error::InvalidFrame("ładunek za duży"));
        }
        let total = HEADER_LEN + payload.len();
        let size = *FRAME_SIZES
            .iter()
            .find(|&&s| s >= total)
            .expect("sprawdzone wyżej");

        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(MAGIC);
        out.push(VERSION);
        out.push(u8::try_from(message_type).map_err(|_| Error::InvalidFrame("zły typ"))?);
        out.extend_from_slice(self.sender.as_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&payload);
        out.resize(size, 0);
        Ok(out)
    }

    /// Dekoduje ramkę. Odrzuca ramki o niestandardowym rozmiarze.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if !FRAME_SIZES.contains(&bytes.len()) {
            return Err(Error::InvalidFrame("niedozwolony rozmiar ramki"));
        }
        if &bytes[0..2] != MAGIC {
            return Err(Error::InvalidFrame("to nie jest ramka Prometh"));
        }
        if bytes[2] != VERSION {
            return Err(Error::InvalidFrame("nieobsługiwana wersja ramki"));
        }
        let message_type = bytes[3] as usize;
        let sender = Curve25519PublicKey::from_bytes(bytes[4..36].try_into().expect("32 bajty"));
        let len = u32::from_be_bytes(bytes[36..40].try_into().expect("4 bajty")) as usize;
        let end = HEADER_LEN
            .checked_add(len)
            .filter(|&e| e <= bytes.len())
            .ok_or(Error::InvalidFrame("zła długość ładunku"))?;
        let payload = &bytes[HEADER_LEN..end];
        if bytes[end..].iter().any(|&b| b != 0) {
            return Err(Error::InvalidFrame("niezerowe dopełnienie"));
        }
        let message = OlmMessage::from_parts(message_type, payload)
            .map_err(|_| Error::InvalidFrame("uszkodzona wiadomość Olm"))?;
        Ok(Frame { sender, message })
    }
}
