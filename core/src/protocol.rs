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
        /// Klucz, z którego zapraszający rozpozna mnie w pobliżu (US-5.1).
        nearby_key: Option<[u8; 32]>,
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
    /// Pierwsza wiadomość nowej sesji po przeniesieniu konta na inny telefon.
    Reset,
    /// Zapowiedź pliku; fragmenty przychodzą w kolejnych wiadomościach (US-3.4).
    FileOffer {
        id: MessageId,
        sent_at: i64,
        name: String,
        mime: String,
        size: u64,
        chunk_count: u32,
        sha256: [u8; 32],
        caption: String,
        reply_to: Option<MessageId>,
    },
    /// Fragment pliku — każdy szyfrowany osobno.
    FileChunk {
        id: MessageId,
        index: u32,
        data: Vec<u8>,
    },
    /// Reakcja na wiadomość; pusty tekst usuwa reakcję (US-3.5).
    Reaction { target: MessageId, emoji: String },
    /// Zmiana czasu znikania wiadomości w rozmowie; 0 = wyłączone (US-7.1).
    SetDisappearing { seconds: u32 },
    /// Pełny stan grupy od administratora (US-8.1, 8.2). Wyższa wersja wygrywa.
    GroupUpdate {
        group_id: [u8; 16],
        version: u64,
        name: String,
        members: Vec<GroupMemberWire>,
    },
    /// Wiadomość w grupie — wysyłana osobno do każdego członka (US-8.3).
    GroupText {
        group_id: [u8; 16],
        id: MessageId,
        sent_at: i64,
        text: String,
        reply_to: Option<MessageId>,
    },
    /// Nadawca opuszcza grupę.
    GroupLeave { group_id: [u8; 16] },
    /// Klucz, z którego kontakt rozpozna mnie w pobliżu (US-5.1).
    NearbyKey { key: [u8; 32] },
    /// „Jestem teraz w sieci” — telefon w trybie oszczędnym prosi o zaległe
    /// wiadomości, zamiast czekać na kolejne ponowienie nadawcy (US-4.4).
    Awake,
    /// Adres mojej skrzynki offline; pusty — skrzynka odłączona (US-9.2).
    Mailbox { onion: String },
    /// Mój klucz mesh i czy przekazuję cudze wiadomości (US-5.4).
    MeshKey { key: [u8; 32], relay: bool },
    /// Część stanu dużej grupy (lista członków nie mieści się w jednej ramce, US-8.4).
    GroupUpdatePart {
        group_id: [u8; 16],
        version: u64,
        name: String,
        part: u16,
        parts: u16,
        members: Vec<GroupMemberWire>,
    },
    /// Klucz mojej sesji Megolm w dużej grupie (US-8.4).
    GroupSenderKey { group_id: [u8; 16], key: Vec<u8> },
}

/// Członek grupy w wiadomości od administratora: klucze i adres pozwalają
/// członkom, którzy się nie znają, nawiązać bezpośrednie połączenie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMemberWire {
    pub curve25519: [u8; 32],
    pub ed25519: [u8; 32],
    pub onion: String,
    pub name: String,
    pub admin: bool,
}

/// Wiadomość kontrolna wysyłana bez sesji Olm, podpisana kluczem Ed25519
/// nadawcy. Służy do odnowienia sesji (np. po przywróceniu kopii zapasowej).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Control {
    /// Zakodowane [`ControlBody`] — podpisywane dokładnie te bajty.
    pub body: Vec<u8>,
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlBody {
    /// „Zgubiłem sesję — podaj mi klucz jednorazowy”.
    ResetRequest { nonce: [u8; 16], sent_at: i64 },
    /// Odpowiedź z kluczem jednorazowym do nowej sesji.
    ResetOffer {
        nonce: [u8; 16],
        one_time_key: [u8; 32],
    },
}

/// Bajty podpisywane w wiadomości kontrolnej — wiążą nadawcę i odbiorcę.
pub(crate) fn control_signed_message(
    sender: &[u8; 32],
    recipient: &[u8; 32],
    body: &[u8],
) -> Vec<u8> {
    let mut m = Vec::with_capacity(19 + 64 + body.len());
    m.extend_from_slice(b"prometh-control-v1");
    m.extend_from_slice(sender);
    m.extend_from_slice(recipient);
    m.extend_from_slice(body);
    m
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
