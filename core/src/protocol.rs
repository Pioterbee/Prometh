//! Treść zaszyfrowana wewnątrz wiadomości Olm.
//!
//! Każda wiadomość Olm niesie jedną [`Envelope`], zakodowaną postcard.
//! Pole `v` pozwala w przyszłości zmieniać format (TS-7).

use serde::{Deserialize, Serialize};

use crate::error::Result;

/// Bieżąca wersja protokołu treści.
pub const PROTOCOL_VERSION: u8 = 1;

/// Identyfikator wiadomości: 16 losowych bajtów.
pub type MessageId = [u8; 16];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    pub v: u8,
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Body {
    /// Pierwsza wiadomość od osoby, która przyjęła zaproszenie.
    Hello {
        /// Klucz Ed25519 nadawcy (klucz Curve25519 jest w ramce i w Olm).
        ed25519: [u8; 32],
        /// Podpis Ed25519 wiążący oba klucze, adres i sekret zaproszenia.
        signature: Vec<u8>,
        onion: String,
        name: String,
        /// Sekret z zaproszenia — dowód, że nadawca je widział.
        invite_secret: [u8; 16],
    },
    /// Zapraszający przyjął kontakt; od teraz można wysyłać wiadomości.
    Accept,
    /// Wiadomość tekstowa.
    Text {
        id: MessageId,
        /// Czas nadania w ms od epoki Unix (zegar nadawcy).
        sent_at: i64,
        text: String,
        reply_to: Option<MessageId>,
    },
    /// Potwierdzenie dostarczenia.
    Delivered { ids: Vec<MessageId> },
    /// Potwierdzenie przeczytania.
    Read { ids: Vec<MessageId> },
}

impl Envelope {
    pub fn new(body: Body) -> Self {
        Envelope {
            v: PROTOCOL_VERSION,
            body,
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(postcard::to_stdvec(self)?)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        Ok(postcard::from_bytes(bytes)?)
    }
}

/// Wiadomość, którą podpisuje nadawca `Hello`.
pub(crate) fn hello_signed_message(
    curve25519: &[u8; 32],
    ed25519: &[u8; 32],
    onion: &str,
    invite_secret: &[u8; 16],
) -> Vec<u8> {
    let mut m = Vec::with_capacity(17 + 32 + 32 + onion.len() + 16);
    m.extend_from_slice(b"prometh-hello-v1");
    m.extend_from_slice(curve25519);
    m.extend_from_slice(ed25519);
    m.extend_from_slice(&(onion.len() as u32).to_be_bytes());
    m.extend_from_slice(onion.as_bytes());
    m.extend_from_slice(invite_secret);
    m
}
