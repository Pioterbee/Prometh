//! Zaproszenia do kontaktu: kod QR i jednorazowy link.
//!
//! Zaproszenie zawiera wszystko, czego druga strona potrzebuje, żeby bez
//! żadnego serwera nawiązać szyfrowaną sesję: klucze tożsamości, klucz
//! jednorazowy (do 3DH), adres `.onion`, jednorazowy sekret i czas wygaśnięcia.
//! Całość jest podpisana kluczem Ed25519 zapraszającego.
//!
//! Format binarny (wersja 1), wszystkie liczby big-endian:
//!
//! ```text
//! wersja u8 | rodzaj u8 | ed25519 [32] | curve25519 [32] | klucz jednorazowy [32]
//! | sekret [16] | wygasa (s od epoki) u64 | dł. onion u8 | onion | dł. nazwy u8 | nazwa
//! | [wersja 2: klucz w pobliżu [32]]
//! | podpis Ed25519 [64] (nad wszystkimi wcześniejszymi bajtami, z prefiksem domeny)
//! ```
//!
//! Wersja 2 dodaje klucz, z którego zapraszany rozpozna zapraszającego w pobliżu
//! (Bluetooth, Wi-Fi) — dzięki temu parowanie działa także bez internetu.
//!
//! Tekstowo: `prometh://dodaj#<base64url bez dopełnienia>`.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use vodozemac::{Curve25519PublicKey, Ed25519PublicKey, Ed25519Signature};

use crate::error::{Error, Result};

/// Prefiks linku zaproszenia.
pub const INVITE_PREFIX: &str = "prometh://dodaj#";

const VERSION_1: u8 = 1;
const VERSION_2: u8 = 2;
const SIGNATURE_DOMAIN: &[u8] = b"prometh-invite-v1";
const MAX_ONION_LEN: usize = 128;
const MAX_NAME_LEN: usize = 160; // 40 znaków po 4 bajty UTF-8

/// Rodzaj zaproszenia — decyduje o tym, czy kontakt wymaga akceptacji.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteKind {
    /// Kod QR pokazany przy spotkaniu: kontakt jest od razu zweryfikowany
    /// i aktywny (US-2.1).
    Qr,
    /// Link wysłany innym kanałem: kontakt czeka na akceptację i nie jest
    /// zweryfikowany do porównania numeru bezpieczeństwa (US-2.2, US-2.4).
    Link,
}

impl InviteKind {
    pub(crate) fn to_u8(self) -> u8 {
        match self {
            InviteKind::Qr => 0,
            InviteKind::Link => 1,
        }
    }

    pub(crate) fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(InviteKind::Qr),
            1 => Some(InviteKind::Link),
            _ => None,
        }
    }
}

/// Odczytane i zweryfikowane zaproszenie.
#[derive(Debug, Clone)]
pub struct Invite {
    pub kind: InviteKind,
    pub ed25519: Ed25519PublicKey,
    pub curve25519: Curve25519PublicKey,
    pub one_time_key: Curve25519PublicKey,
    pub secret: [u8; 16],
    /// Czas wygaśnięcia w milisekundach od epoki Unix.
    pub expires_at_ms: i64,
    pub onion: String,
    pub name: String,
    /// Klucz rozpoznawania w pobliżu (wersja 2).
    pub nearby_key: Option<[u8; 32]>,
}

impl Invite {
    /// Bajty objęte podpisem (bez podpisu).
    fn unsigned_bytes(&self) -> Result<Vec<u8>> {
        if self.onion.len() > MAX_ONION_LEN {
            return Err(Error::InvalidInvite("adres onion jest za długi"));
        }
        if self.name.len() > MAX_NAME_LEN {
            return Err(Error::InvalidInvite("nazwa jest za długa"));
        }
        let mut out = Vec::with_capacity(220);
        out.push(if self.nearby_key.is_some() {
            VERSION_2
        } else {
            VERSION_1
        });
        out.push(self.kind.to_u8());
        out.extend_from_slice(self.ed25519.as_bytes());
        out.extend_from_slice(self.curve25519.as_bytes());
        out.extend_from_slice(self.one_time_key.as_bytes());
        out.extend_from_slice(&self.secret);
        let expires_s = u64::try_from(self.expires_at_ms.div_euclid(1000)).unwrap_or(0);
        out.extend_from_slice(&expires_s.to_be_bytes());
        out.push(self.onion.len() as u8);
        out.extend_from_slice(self.onion.as_bytes());
        out.push(self.name.len() as u8);
        out.extend_from_slice(self.name.as_bytes());
        if let Some(k) = &self.nearby_key {
            out.extend_from_slice(k);
        }
        Ok(out)
    }

    fn signed_message(unsigned: &[u8]) -> Vec<u8> {
        let mut msg = Vec::with_capacity(SIGNATURE_DOMAIN.len() + unsigned.len());
        msg.extend_from_slice(SIGNATURE_DOMAIN);
        msg.extend_from_slice(unsigned);
        msg
    }

    /// Koduje zaproszenie do postaci tekstowej, podpisując je funkcją `sign`.
    pub(crate) fn encode(&self, sign: impl FnOnce(&[u8]) -> Ed25519Signature) -> Result<String> {
        let mut bytes = self.unsigned_bytes()?;
        let signature = sign(&Self::signed_message(&bytes));
        bytes.extend_from_slice(&signature.to_bytes());
        Ok(format!("{INVITE_PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes)))
    }

    /// Dekoduje zaproszenie z linku albo treści kodu QR i sprawdza podpis.
    /// Nie sprawdza wygaśnięcia — to robi [`crate::Prometh::accept_invite`].
    pub fn decode(text: &str) -> Result<Self> {
        let text = text.trim();
        let b64 = text
            .strip_prefix(INVITE_PREFIX)
            .ok_or(Error::InvalidInvite("to nie jest zaproszenie Prometh"))?;
        let bytes = URL_SAFE_NO_PAD
            .decode(b64)
            .map_err(|_| Error::InvalidInvite("uszkodzone kodowanie"))?;

        let mut r = Reader::new(&bytes);
        let version = r.u8()?;
        if version != VERSION_1 && version != VERSION_2 {
            return Err(Error::InvalidInvite("nieobsługiwana wersja"));
        }
        let kind = InviteKind::from_u8(r.u8()?).ok_or(Error::InvalidInvite("nieznany rodzaj"))?;
        let ed25519 = Ed25519PublicKey::from_slice(r.array::<32>()?)
            .map_err(|_| Error::InvalidInvite("zły klucz Ed25519"))?;
        let curve25519 = Curve25519PublicKey::from_bytes(*r.array::<32>()?);
        let one_time_key = Curve25519PublicKey::from_bytes(*r.array::<32>()?);
        let secret = *r.array::<16>()?;
        let expires_s = u64::from_be_bytes(*r.array::<8>()?);
        let onion_len = r.u8()? as usize;
        let onion = r.utf8(onion_len)?;
        let name_len = r.u8()? as usize;
        let name = r.utf8(name_len)?;
        let nearby_key = if version == VERSION_2 {
            Some(*r.array::<32>()?)
        } else {
            None
        };
        let signed_len = r.pos;
        let signature = Ed25519Signature::from_slice(r.take(64)?)
            .map_err(|_| Error::InvalidInvite("zły podpis"))?;
        if r.pos != bytes.len() {
            return Err(Error::InvalidInvite("nadmiarowe dane"));
        }

        ed25519
            .verify(&Self::signed_message(&bytes[..signed_len]), &signature)
            .map_err(|_| Error::InvalidInvite("podpis się nie zgadza"))?;

        let expires_at_ms = i64::try_from(expires_s)
            .ok()
            .and_then(|s| s.checked_mul(1000))
            .ok_or(Error::InvalidInvite("zła data wygaśnięcia"))?;

        Ok(Invite {
            kind,
            ed25519,
            curve25519,
            one_time_key,
            secret,
            expires_at_ms,
            onion,
            name,
            nearby_key,
        })
    }
}

/// Prosty czytnik bajtów z kontrolą granic.
pub(crate) struct Reader<'a> {
    buf: &'a [u8],
    pub(crate) pos: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(buf: &'a [u8]) -> Self {
        Reader { buf, pos: 0 }
    }

    pub(crate) fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.buf.len())
            .ok_or(Error::InvalidInvite("za krótkie dane"))?;
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    pub(crate) fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub(crate) fn array<const N: usize>(&mut self) -> Result<&'a [u8; N]> {
        Ok(self.take(N)?.try_into().expect("długość sprawdzona"))
    }

    fn utf8(&mut self, n: usize) -> Result<String> {
        let b = self.take(n)?;
        String::from_utf8(b.to_vec()).map_err(|_| Error::InvalidInvite("zły tekst UTF-8"))
    }
}
