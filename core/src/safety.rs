//! Numer bezpieczeństwa do weryfikacji kontaktu (US-2.3).
//!
//! Konstrukcja jak „safety number” w Signalu: dla każdej strony 5200 iteracji
//! SHA-512 nad jej kluczami tożsamości, z wyniku 30 cyfr; numer to 60 cyfr
//! (obie połowy w ustalonej kolejności), więc obie strony widzą ten sam ciąg.
//!
//! Uwaga do US-2.3: 6 słów z listy 256 słów to tylko 48 bitów — za mało,
//! by uniemożliwić dobranie klucza o tych samych słowach. 60 cyfr daje
//! ok. 199 bitów (po ~99 na stronę).

use sha2::{Digest, Sha512};
use vodozemac::{Curve25519PublicKey, Ed25519PublicKey};

const ITERATIONS: usize = 5200;
const VERSION: [u8; 2] = [0, 1];

/// Wylicza 30-cyfrową połowę numeru dla jednej strony.
fn half(ed25519: &Ed25519PublicKey, curve25519: &Curve25519PublicKey) -> String {
    let mut key = Vec::with_capacity(64);
    key.extend_from_slice(ed25519.as_bytes());
    key.extend_from_slice(curve25519.as_bytes());

    let mut hasher = Sha512::new();
    hasher.update(VERSION);
    hasher.update(&key);
    hasher.update(b"prometh-safety-number");
    let mut digest = hasher.finalize();
    for _ in 0..ITERATIONS {
        let mut h = Sha512::new();
        h.update(digest);
        h.update(&key);
        digest = h.finalize();
    }

    let mut out = String::with_capacity(30);
    for chunk in digest[..30].chunks(5) {
        let mut v: u64 = 0;
        for b in chunk {
            v = (v << 8) | u64::from(*b);
        }
        out.push_str(&format!("{:05}", v % 100_000));
    }
    out
}

/// Numer bezpieczeństwa dwóch stron: 12 grup po 5 cyfr rozdzielonych spacją.
/// Wynik nie zależy od kolejności argumentów.
pub fn safety_number(
    a: (&Ed25519PublicKey, &Curve25519PublicKey),
    b: (&Ed25519PublicKey, &Curve25519PublicKey),
) -> String {
    let ha = half(a.0, a.1);
    let hb = half(b.0, b.1);
    let digits = if ha <= hb { ha + &hb } else { hb + &ha };
    digits
        .as_bytes()
        .chunks(5)
        .map(|c| std::str::from_utf8(c).expect("same cyfry ASCII"))
        .collect::<Vec<_>>()
        .join(" ")
}
