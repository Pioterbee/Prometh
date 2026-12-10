//! Generator ziaren dla fuzzingu (TS-3): prawdziwe ramki z rozmowy, żeby
//! fuzzer zaczynał od poprawnych struktur, a nie od losowych bajtów.
//! Uruchomienie: `cargo test -p prometh-core --test fuzz_seeds -- --ignored`.

use std::path::Path;

use prometh_core::*;
use tempfile::TempDir;

fn write(dir: &Path, name: &str, bytes: &[u8]) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), bytes).unwrap();
}

fn wire(frames: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"PROMETH1".to_vec();
    for f in frames {
        out.extend_from_slice(&(f.len() as u32).to_be_bytes());
        out.extend_from_slice(f);
    }
    out
}

fn local(sender: &[u8; 32], frames: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"PROMETHLC".to_vec();
    out.extend_from_slice(sender);
    for f in frames {
        out.push(0x01);
        out.extend_from_slice(&(f.len() as u32).to_be_bytes());
        out.extend_from_slice(f);
    }
    out.push(0x03);
    out
}

#[test]
#[ignore]
fn write_fuzz_seeds() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fuzz/seeds");
    let (da, db) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let mut a = Prometh::open(da.path().join("a.db"), &[1; 32]).unwrap();
    let mut b = Prometh::open(db.path().join("b.db"), &[2; 32]).unwrap();
    a.set_profile("Ania", &format!("a{}.onion", "q".repeat(55)))
        .unwrap();
    b.set_profile("Bartek", &format!("b{}.onion", "q".repeat(55)))
        .unwrap();
    let t = 1_767_225_600_000;

    let qr = a
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, t)
        .unwrap();
    let link = a
        .create_invite(InviteKind::Link, LINK_INVITE_TTL_MS, t)
        .unwrap();
    write(&root.join("invite"), "qr", qr.as_bytes());
    write(&root.join("invite"), "link", link.as_bytes());

    let ania = b.accept_invite(&qr, t).unwrap();
    let mut frames: Vec<Vec<u8>> = Vec::new();
    let pump = |from: &mut Prometh, to: &mut Prometh, now: i64, out: &mut Vec<Vec<u8>>| {
        for f in from.due_frames(now).unwrap() {
            to.receive_frame(&f.bytes, now).unwrap();
            from.frame_sent(f.outbox_id, now).unwrap();
            out.push(f.bytes);
        }
    };
    pump(&mut b, &mut a, t, &mut frames); // powitanie (pre-key)
    pump(&mut a, &mut b, t, &mut frames); // akceptacja
    b.send_text(ania, "Cześć! 👋", None, t + 1).unwrap();
    pump(&mut b, &mut a, t + 1, &mut frames); // tekst
    pump(&mut a, &mut b, t + 1, &mut frames); // potwierdzenie
    b.renew_session(ania, t + 2).unwrap();
    pump(&mut b, &mut a, t + 2, &mut frames); // ramka kontrolna (prośba o klucz)

    for (i, f) in frames.iter().enumerate() {
        write(&root.join("frame"), &format!("ramka-{i}"), f);
        write(&root.join("receive_frame"), &format!("ramka-{i}"), f);
    }
    write(&root.join("wire"), "rozmowa", &wire(&frames));
    write(
        &root.join("local_link"),
        "rozmowa",
        &local(&b.identity_key(), &frames),
    );
    // Koperty (treść po odszyfrowaniu).
    use prometh_core::internals::{Body, Envelope};
    let envelopes = [
        Body::Text {
            id: [7; 16],
            sent_at: t,
            text: "Zażółć gęślą jaźń".into(),
            reply_to: Some([8; 16]),
        },
        Body::Delivered {
            ids: vec![[1; 16], [2; 16]],
        },
        Body::Awake,
        Body::NearbyKey { key: [9; 32] },
        Body::GroupLeave { group_id: [3; 16] },
    ];
    for (i, body) in envelopes.into_iter().enumerate() {
        write(
            &root.join("envelope"),
            &format!("koperta-{i}"),
            &Envelope::new(body).to_bytes().unwrap(),
        );
    }

    let mut card = b"PROMETHLV".to_vec();
    card.extend_from_slice(&(link.len() as u16).to_be_bytes());
    card.extend_from_slice(link.as_bytes());
    write(&root.join("local_link"), "wizytowka", &card);
}
