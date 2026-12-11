//! Ramka przesyłana między telefonami.
//!
//! Ramka niesie jedną zaszyfrowaną wiadomość Olm albo podpisaną wiadomość
//! kontrolną (odnawianie sesji). Jest dopełniana do jednego ze stałych
//! rozmiarów (1, 4 lub 16 KiB), żeby długość nie zdradzała treści.
//!
//! ```text
//! "PM" | wersja u8 | typ u8 | klucz curve25519 nadawcy [32] | dł. ładunku u32 | ładunek | zera
//! ```
//!
//! Typ: 0 = Olm pre-key, 1 = Olm zwykła, 0x10 = kontrolna, 0x20 = grupowa Megolm.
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
const CONTROL_TYPE: u8 = 0x10;
/// Wiadomość grupowa zaszyfrowana kluczem nadawcy (Megolm, US-8.4).
const MEGOLM_TYPE: u8 = 0x20;

/// Dozwolone rozmiary ramek w bajtach.
pub const FRAME_SIZES: [usize; 3] = [1024, 4096, 16384];

/// Największy ładunek, który mieści się w ramce.
pub const MAX_PAYLOAD: usize = FRAME_SIZES[2] - HEADER_LEN;

/// Zawartość ramki.
#[derive(Debug, Clone)]
pub enum Payload {
    /// Wiadomość zaszyfrowana w sesji Olm.
    Olm(OlmMessage),
    /// Podpisana wiadomość kontrolna (zakodowane [`crate::protocol::Control`]).
    Control(Vec<u8>),
    /// Identyfikator grupy [16] i wiadomość Megolm — ta sama dla wszystkich członków.
    Megolm(Vec<u8>),
}

/// Zdekodowana ramka.
#[derive(Debug, Clone)]
pub struct Frame {
    pub sender: Curve25519PublicKey,
    pub payload: Payload,
}

impl Frame {
    pub fn olm(sender: Curve25519PublicKey, message: OlmMessage) -> Self {
        Frame {
            sender,
            payload: Payload::Olm(message),
        }
    }

    /// Koduje ramkę do bajtów z dopełnieniem.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let (message_type, payload) = match &self.payload {
            Payload::Olm(m) => {
                let (t, p) = m.to_parts();
                (
                    u8::try_from(t).map_err(|_| Error::InvalidFrame("zły typ"))?,
                    p,
                )
            }
            Payload::Control(c) => (CONTROL_TYPE, c.clone()),
            Payload::Megolm(m) => (MEGOLM_TYPE, m.clone()),
        };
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
        out.push(message_type);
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
        let message_type = bytes[3];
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
        let payload = if message_type == CONTROL_TYPE {
            Payload::Control(payload.to_vec())
        } else if message_type == MEGOLM_TYPE {
            Payload::Megolm(payload.to_vec())
        } else {
            Payload::Olm(
                OlmMessage::from_parts(message_type as usize, payload)
                    .map_err(|_| Error::InvalidFrame("uszkodzona wiadomość Olm"))?,
            )
        };
        Ok(Frame { sender, payload })
    }
}
