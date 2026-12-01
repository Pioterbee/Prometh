//! Testy jednostkowe formatów: ramka, koperta, zaproszenie, numer bezpieczeństwa.

use prometh_core::internals::{safety_number, Body, Envelope};
use prometh_core::{Invite, InviteKind, Prometh, QR_INVITE_TTL_MS};
use tempfile::TempDir;
use vodozemac::olm::Account;

#[test]
fn envelope_roundtrip() {
    let e = Envelope::new(Body::Text {
        id: [9; 16],
        sent_at: 123,
        text: "zażółć gęślą jaźń".into(),
        reply_to: Some([1; 16]),
    });
    assert_eq!(Envelope::from_bytes(&e.to_bytes().unwrap()).unwrap(), e);
    assert!(Envelope::from_bytes(&[0xff, 0xff, 0xff]).is_err());
}

#[test]
fn safety_number_is_symmetric_and_pair_specific() {
    let a = Account::new();
    let b = Account::new();
    let c = Account::new();
    let ka = (a.ed25519_key(), a.curve25519_key());
    let kb = (b.ed25519_key(), b.curve25519_key());
    let kc = (c.ed25519_key(), c.curve25519_key());
    let ab = safety_number((&ka.0, &ka.1), (&kb.0, &kb.1));
    let ba = safety_number((&kb.0, &kb.1), (&ka.0, &ka.1));
    let ac = safety_number((&ka.0, &ka.1), (&kc.0, &kc.1));
    assert_eq!(ab, ba);
    assert_ne!(ab, ac);
    assert_eq!(ab.len(), 60 + 11);
}

#[test]
fn invite_roundtrip_and_strict_parsing() {
    let dir = TempDir::new().unwrap();
    let mut p = Prometh::open(dir.path().join("a.db"), &[3; 32]).unwrap();
    p.set_profile("Ania", "ania.onion").unwrap();
    let text = p
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, 1_000_000)
        .unwrap();
    let inv = Invite::decode(&text).unwrap();
    assert_eq!(inv.name, "Ania");
    assert_eq!(inv.onion, "ania.onion");
    assert_eq!(inv.expires_at_ms, 1_000_000 + QR_INVITE_TTL_MS);
    assert_eq!(inv.ed25519.to_base64(), p.profile().unwrap().ed25519);

    // Dopisane dane, ucięte dane — odrzucone.
    assert!(Invite::decode(&format!("{text}AA")).is_err());
    assert!(Invite::decode(&text[..text.len() - 4]).is_err());
    // Białe znaki wokół (np. z kopiowania) są w porządku.
    assert!(Invite::decode(&format!("  {text}\n")).is_ok());
    // Długość mieści się w kodzie QR (wersja 10, poziom M: 213 bajtów binarnie).
    assert!(text.len() < 400, "{}", text.len());
}
