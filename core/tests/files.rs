//! Pliki we fragmentach (US-3.4) i reakcje (US-3.5).

use prometh_core::*;
use tempfile::TempDir;

const T0: i64 = 1_767_225_600_000;

struct Phone {
    core: Prometh,
    onion: String,
    dir: TempDir,
}

impl Phone {
    fn new(name: &str) -> Phone {
        let dir = TempDir::new().unwrap();
        let mut core = Prometh::open(dir.path().join("p.db"), &[2; 32]).unwrap();
        let onion = format!("{}{}.onion", name.to_lowercase(), "f".repeat(50));
        core.set_profile(name, &onion).unwrap();
        Phone { core, onion, dir }
    }

    fn file(&self, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let p = self.dir.path().join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }
}

fn deliver(from: &mut Phone, to: &mut Phone, now: i64) -> Vec<Event> {
    let mut out = Vec::new();
    for f in from.core.due_frames(now).unwrap() {
        assert_eq!(f.onion, to.onion);
        assert!(FRAME_SIZES.contains(&f.bytes.len()));
        out.push(to.core.receive_frame(&f.bytes, now).unwrap());
        from.core.frame_sent(f.outbox_id, now).unwrap();
    }
    out
}

/// Wymienia ramki w obie strony, aż obie kolejki będą puste.
fn settle(a: &mut Phone, b: &mut Phone, now: i64) -> Vec<Event> {
    let mut all = Vec::new();
    for _ in 0..1000 {
        let x = deliver(a, b, now);
        let y = deliver(b, a, now);
        if x.is_empty() && y.is_empty() {
            return all;
        }
        all.extend(x);
        all.extend(y);
    }
    panic!("kolejki się nie opróżniły");
}

fn pair(a: &mut Phone, b: &mut Phone) -> (ContactId, ContactId) {
    let qr = a
        .core
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, T0)
        .unwrap();
    let a_in_b = b.core.accept_invite(&qr, T0).unwrap();
    settle(b, a, T0);
    (a.core.contacts().unwrap()[0].id, a_in_b)
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 31 % 251) as u8).collect()
}

#[test]
fn photo_is_sent_in_encrypted_chunks_and_reassembled() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair(&mut ania, &mut bartek);

    let original = pattern(5 * FILE_CHUNK_SIZE + 1234); // 6 fragmentów
    let path = bartek.file("zdjecie.jpg", &original);
    let mid = bartek
        .core
        .send_file(
            ania_id,
            &path,
            "../../zdjęcie z wakacji.jpg",
            "image/jpeg",
            "Mazury!",
            None,
            T0,
        )
        .unwrap();
    std::fs::remove_file(&path).unwrap(); // treść jest już w bazie

    let events = settle(&mut bartek, &mut ania, T0 + 1);
    assert!(events.contains(&Event::FileOffered {
        contact_id: bartek_id,
        message_id: mid
    }));
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::FileProgress { total: 6, .. })));
    assert!(events.contains(&Event::MessageReceived {
        contact_id: bartek_id,
        message_id: mid
    }));

    let got = ania.core.messages(bartek_id).unwrap().remove(0);
    assert_eq!(got.text, "Mazury!");
    let att = got.attachment.unwrap();
    assert_eq!(att.name, "zdjęcie z wakacji.jpg", "bez ścieżki");
    assert_eq!(att.mime, "image/jpeg");
    assert_eq!(att.size, original.len() as u64);
    assert_eq!(
        (att.chunks_done, att.chunk_count, att.complete),
        (6, 6, true)
    );

    let out = ania.dir.path().join("odebrane.jpg");
    ania.core.export_file(&mid, &out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), original);

    let sent = bartek.core.messages(ania_id).unwrap().remove(0);
    assert_eq!(sent.status, MessageStatus::Delivered);
    assert_eq!(sent.attachment.unwrap().chunks_done, 6);
    // Nadawca też może otworzyć wysłany plik.
    let back = bartek.dir.path().join("wyslane.jpg");
    bartek.core.export_file(&mid, &back).unwrap();
    assert_eq!(std::fs::read(&back).unwrap(), original);
}

#[test]
fn transfer_resumes_after_connection_drop_and_respects_window() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair(&mut ania, &mut bartek);

    let original = pattern(80 * FILE_CHUNK_SIZE); // 80 fragmentów
    let path = bartek.file("film.mp4", &original);
    let mid = bartek
        .core
        .send_file(ania_id, &path, "film.mp4", "video/mp4", "", None, T0)
        .unwrap();

    // Najpierw tylko zapowiedź — fragmenty czekają, aż ona dotrze.
    let first = bartek.core.due_frames(T0).unwrap();
    assert_eq!(first.len(), 1);
    ania.core.receive_frame(&first[0].bytes, T0).unwrap();
    bartek.core.frame_sent(first[0].outbox_id, T0).unwrap();

    // Okno: najwyżej 32 fragmenty w kolejce.
    let window = bartek.core.due_frames(T0).unwrap();
    assert_eq!(window.len() as i64, FILE_WINDOW);
    // Połączenie zrywa się po 10 fragmentach.
    for f in &window[..10] {
        ania.core.receive_frame(&f.bytes, T0).unwrap();
        bartek.core.frame_sent(f.outbox_id, T0).unwrap();
    }
    for f in &window[10..] {
        bartek.core.frame_failed(f.outbox_id, T0).unwrap();
    }
    let progress = bartek.core.messages(ania_id).unwrap()[0]
        .attachment
        .clone()
        .unwrap();
    assert_eq!(progress.chunks_done, 10);
    let partial = ania.core.messages(bartek_id).unwrap()[0]
        .attachment
        .clone()
        .unwrap();
    assert_eq!((partial.chunks_done, partial.complete), (10, false));
    assert!(ania
        .core
        .export_file(&mid, ania.dir.path().join("x"))
        .is_err());

    // Po 30 s — wznowienie od 11. fragmentu, bez ponownego wysyłania 10 pierwszych.
    let events = settle(&mut bartek, &mut ania, T0 + 30_000);
    let chunk_events = events
        .iter()
        .filter(|e| {
            matches!(
                e,
                Event::FileProgress { .. } | Event::MessageReceived { .. }
            )
        })
        .count();
    assert_eq!(chunk_events, 70);
    let out = ania.dir.path().join("film.mp4");
    ania.core.export_file(&mid, &out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), original);
    assert_eq!(
        bartek.core.messages(ania_id).unwrap()[0].status,
        MessageStatus::Delivered
    );
}

#[test]
fn file_limits() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (_, ania_id) = pair(&mut ania, &mut bartek);

    let empty = bartek.file("pusty", b"");
    assert!(bartek
        .core
        .send_file(ania_id, &empty, "pusty", "text/plain", "", None, T0)
        .is_err());

    let big = bartek.dir.path().join("duzy.bin");
    let f = std::fs::File::create(&big).unwrap();
    f.set_len(MAX_FILE_SIZE + 1).unwrap(); // plik rzadki, nie zajmuje miejsca
    assert!(bartek
        .core
        .send_file(ania_id, &big, "duzy.bin", "", "", None, T0)
        .is_err());

    let ok = bartek.file("a.txt", b"abc");
    assert!(bartek
        .core
        .send_file(
            ania_id,
            &ok,
            "a.txt",
            "text/plain",
            &"x".repeat(MAX_CAPTION_CHARS + 1),
            None,
            T0
        )
        .is_err());
    assert!(bartek
        .core
        .send_file(ania_id, ok.with_extension("brak"), "a", "", "", None, T0)
        .is_err());
}

#[test]
fn file_names_are_sanitized() {
    assert_eq!(sanitize_file_name("../../etc/passwd"), "passwd");
    assert_eq!(sanitize_file_name("C:\\Users\\x\\raport.pdf"), "raport.pdf");
    assert_eq!(sanitize_file_name(".ukryty"), "ukryty");
    assert_eq!(sanitize_file_name("a\u{0}b\nc.txt"), "a_b_c.txt");
    assert_eq!(sanitize_file_name(""), "plik");
    assert!(sanitize_file_name(&"ż".repeat(300)).len() <= 255);
}

#[test]
fn reactions_roundtrip() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair(&mut ania, &mut bartek);

    let mid = bartek
        .core
        .send_text(ania_id, "Zdałam egzamin!", None, T0)
        .unwrap();
    settle(&mut bartek, &mut ania, T0);

    assert!(ania.core.react(bartek_id, &mid, "🍕", T0).is_err());
    ania.core.react(bartek_id, &mid, "❤️", T0).unwrap();
    let ev = settle(&mut ania, &mut bartek, T0);
    assert!(ev.contains(&Event::ReactionChanged {
        contact_id: ania_id,
        message_id: mid
    }));
    let seen = |p: &Phone, c| p.core.messages(c).unwrap()[0].reactions.clone();
    assert_eq!(
        seen(&bartek, ania_id),
        vec![Reaction {
            emoji: "❤️".into(),
            from_me: false
        }]
    );
    assert_eq!(
        seen(&ania, bartek_id),
        vec![Reaction {
            emoji: "❤️".into(),
            from_me: true
        }]
    );

    // Bartek też reaguje; Ania zmienia, potem usuwa swoją.
    bartek.core.react(ania_id, &mid, "😂", T0).unwrap();
    ania.core.react(bartek_id, &mid, "👍", T0).unwrap();
    settle(&mut ania, &mut bartek, T0);
    assert_eq!(
        seen(&bartek, ania_id),
        vec![
            Reaction {
                emoji: "😂".into(),
                from_me: true
            },
            Reaction {
                emoji: "👍".into(),
                from_me: false
            }
        ]
    );
    ania.core.react(bartek_id, &mid, "", T0).unwrap();
    settle(&mut ania, &mut bartek, T0);
    assert_eq!(
        seen(&bartek, ania_id),
        vec![Reaction {
            emoji: "😂".into(),
            from_me: true
        }]
    );
}

#[test]
fn pending_file_is_resent_after_session_renewal_and_backup_keeps_placeholder() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair(&mut ania, &mut bartek);

    let original = pattern(3 * FILE_CHUNK_SIZE);
    let path = bartek.file("dok.pdf", &original);
    let mid = bartek
        .core
        .send_file(
            ania_id,
            &path,
            "dok.pdf",
            "application/pdf",
            "umowa",
            None,
            T0,
        )
        .unwrap();
    // Zanim cokolwiek wyjdzie, Bartek odnawia sesję — plik trzeba wysłać od nowa.
    bartek.core.renew_session(ania_id, T0).unwrap();
    settle(&mut bartek, &mut ania, T0 + 1);
    let out = ania.dir.path().join("dok.pdf");
    ania.core.export_file(&mid, &out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), original);

    // Kopia zapasowa: wiadomość z plikiem wraca jako tekst z nazwą pliku.
    let backup = ania
        .core
        .export_backup("haslo-do-kopii-1", vec![], T0 + 2)
        .unwrap();
    let dir = TempDir::new().unwrap();
    let (restored, _) = Prometh::restore_backup(
        dir.path().join("r.db"),
        &[3; 32],
        &backup,
        "haslo-do-kopii-1",
        T0 + 3,
    )
    .unwrap();
    let m = restored.messages(bartek_id).unwrap().remove(0);
    assert!(
        m.text.contains("dok.pdf") && m.text.contains("umowa"),
        "{}",
        m.text
    );
    assert!(m.attachment.is_none());
}
