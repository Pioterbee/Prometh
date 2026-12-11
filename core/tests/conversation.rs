//! Testy integracyjne: dwa (lub trzy) „telefony” w pamięci, połączone
//! symulowaną siecią, która przenosi ramki między kolejkami wysyłki.

use prometh_core::*;
use tempfile::TempDir;

const T0: i64 = 1_767_225_600_000; // 2026-01-01
const MIN: i64 = 60_000;
const DAY: i64 = 24 * 60 * MIN;

struct Phone {
    core: Prometh,
    onion: String,
    _dir: TempDir,
    path: std::path::PathBuf,
    key: [u8; 32],
}

impl Phone {
    fn new(name: &str) -> Phone {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("prometh.db");
        let key = [name.as_bytes()[0]; 32];
        let mut core = Prometh::open(&path, &key).unwrap();
        let onion = format!("{}{}.onion", name.to_lowercase(), "x".repeat(50));
        core.set_profile(name, &onion).unwrap();
        Phone {
            core,
            onion,
            _dir: dir,
            path,
            key,
        }
    }

    fn reopen(&mut self) {
        // Zamknięcie poprzedniego połączenia przed ponownym otwarciem.
        let tmp = Prometh::open(self.path.with_extension("tmp"), &self.key).unwrap();
        drop(std::mem::replace(&mut self.core, tmp));
        self.core = Prometh::open(&self.path, &self.key).unwrap();
    }

    fn only_contact(&self) -> Contact {
        let c = self.core.contacts().unwrap();
        assert_eq!(c.len(), 1, "oczekiwano jednego kontaktu");
        c.into_iter().next().unwrap()
    }
}

/// Wysyła wszystkie gotowe ramki `from` do `to` i zwraca zdarzenia u odbiorcy.
fn deliver(from: &mut Phone, to: &mut Phone, now: i64) -> Vec<Event> {
    let frames = from.core.due_frames(now).unwrap();
    let mut events = Vec::new();
    for f in frames {
        assert_eq!(f.onion, to.onion, "ramka zaadresowana do innego telefonu");
        assert!(FRAME_SIZES.contains(&f.bytes.len()));
        let e = to.core.receive_frame(&f.bytes, now).unwrap();
        // Ciche wiadomości kontrolne (klucze w pobliżu i mesh) nie są tu sprawdzane.
        if e != Event::Duplicate {
            events.push(e);
        }
        from.core.frame_sent(f.outbox_id, now).unwrap();
    }
    events
}

/// Paruje dwa telefony kodem QR: `a` pokazuje kod, `b` skanuje.
fn pair_qr(a: &mut Phone, b: &mut Phone) -> (ContactId, ContactId) {
    let qr = a
        .core
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, T0)
        .unwrap();
    let a_in_b = b.core.accept_invite(&qr, T0).unwrap();
    let ev = deliver(b, a, T0);
    let b_in_a = match ev.as_slice() {
        [Event::ContactAdded { contact_id }] => *contact_id,
        other => panic!("nieoczekiwane zdarzenia: {other:?}"),
    };
    let ev = deliver(a, b, T0);
    assert_eq!(ev, vec![Event::ContactAccepted { contact_id: a_in_b }]);
    (b_in_a, a_in_b)
}

#[test]
fn qr_pairing_then_conversation_with_receipts() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair_qr(&mut ania, &mut bartek);

    let a_view = ania.core.contact(bartek_id).unwrap();
    let b_view = bartek.core.contact(ania_id).unwrap();
    assert_eq!(a_view.name, "Bartek");
    assert_eq!(b_view.name, "Ania");
    assert_eq!(a_view.state, ContactState::Active);
    assert_eq!(b_view.state, ContactState::Active);
    assert!(a_view.verified && b_view.verified, "QR = zweryfikowany");

    // Ten sam numer bezpieczeństwa po obu stronach, 12 grup po 5 cyfr.
    let sn_a = ania.core.safety_number(bartek_id).unwrap();
    let sn_b = bartek.core.safety_number(ania_id).unwrap();
    assert_eq!(sn_a, sn_b);
    assert_eq!(sn_a.split(' ').count(), 12);
    assert!(sn_a
        .split(' ')
        .all(|g| g.len() == 5 && g.chars().all(|c| c.is_ascii_digit())));

    // Bartek pisze, Ania odbiera.
    let t1 = T0 + MIN;
    let mid = bartek
        .core
        .send_text(ania_id, "Cześć! Jak się masz?", None, t1)
        .unwrap();
    assert_eq!(
        bartek.core.messages(ania_id).unwrap()[0].status,
        MessageStatus::Pending
    );
    let ev = deliver(&mut bartek, &mut ania, t1);
    assert_eq!(
        ev,
        vec![Event::MessageReceived {
            contact_id: bartek_id,
            message_id: mid
        }]
    );
    let got = ania.core.messages(bartek_id).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].text, "Cześć! Jak się masz?");
    assert!(!got[0].outgoing);
    assert_eq!(got[0].received_at, Some(t1));

    // Potwierdzenie dostarczenia wraca do Bartka.
    let ev = deliver(&mut ania, &mut bartek, t1);
    assert_eq!(
        ev,
        vec![Event::Delivered {
            contact_id: ania_id,
            ids: vec![mid]
        }]
    );
    assert_eq!(
        bartek.core.messages(ania_id).unwrap()[0].status,
        MessageStatus::Delivered
    );

    // Ania czyta — potwierdzenie przeczytania.
    ania.core.mark_read(bartek_id, &[mid], t1).unwrap();
    deliver(&mut ania, &mut bartek, t1);
    assert_eq!(
        bartek.core.messages(ania_id).unwrap()[0].status,
        MessageStatus::Read
    );

    // Odpowiedź z cytatem.
    let reply = ania
        .core
        .send_text(bartek_id, "Dobrze, dzięki 🙂", Some(mid), t1 + 1000)
        .unwrap();
    deliver(&mut ania, &mut bartek, t1 + 1000);
    let conv = bartek.core.messages(ania_id).unwrap();
    assert_eq!(conv.len(), 2);
    assert_eq!(conv[1].id, reply);
    assert_eq!(conv[1].reply_to, Some(mid));
}

#[test]
fn link_invite_requires_approval_and_holds_messages() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");

    let link = ania
        .core
        .create_invite(InviteKind::Link, LINK_INVITE_TTL_MS, T0)
        .unwrap();
    assert!(link.starts_with(INVITE_PREFIX));
    let ania_id = bartek.core.accept_invite(&link, T0).unwrap();
    assert!(
        !bartek.core.contact(ania_id).unwrap().verified,
        "link ≠ weryfikacja"
    );

    // Bartek pisze, zanim Ania zaakceptuje: wiadomość czeka.
    bartek
        .core
        .send_text(ania_id, "To ja, Bartek", None, T0 + 1)
        .unwrap();
    assert_eq!(
        bartek.core.due_frames(T0 + 1).unwrap().len(),
        1,
        "tylko powitanie"
    );

    let ev = deliver(&mut bartek, &mut ania, T0 + 1);
    let bartek_id = match ev.as_slice() {
        [Event::ContactRequest { contact_id }] => *contact_id,
        other => panic!("{other:?}"),
    };
    let req = ania.core.contact(bartek_id).unwrap();
    assert_eq!(req.state, ContactState::PendingApproval);
    assert!(!req.verified);
    // Przed akceptacją Ania nie może pisać do Bartka.
    assert!(ania.core.send_text(bartek_id, "x", None, T0 + 2).is_err());

    ania.core.approve_contact(bartek_id, T0 + 2).unwrap();
    let ev = deliver(&mut ania, &mut bartek, T0 + 2);
    assert_eq!(
        ev,
        vec![Event::ContactAccepted {
            contact_id: ania_id
        }]
    );

    // Wstrzymana wiadomość wychodzi automatycznie.
    let ev = deliver(&mut bartek, &mut ania, T0 + 3);
    assert!(matches!(ev.as_slice(), [Event::MessageReceived { .. }]));
    assert_eq!(
        ania.core.messages(bartek_id).unwrap()[0].text,
        "To ja, Bartek"
    );

    // Weryfikacja numerem bezpieczeństwa.
    assert_eq!(
        ania.core.safety_number(bartek_id).unwrap(),
        bartek.core.safety_number(ania_id).unwrap()
    );
    ania.core.mark_verified(bartek_id).unwrap();
    assert!(ania.core.contact(bartek_id).unwrap().verified);
}

#[test]
fn rejected_request_leaves_sender_without_access() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let link = ania
        .core
        .create_invite(InviteKind::Link, LINK_INVITE_TTL_MS, T0)
        .unwrap();
    let ania_id = bartek.core.accept_invite(&link, T0).unwrap();
    let ev = deliver(&mut bartek, &mut ania, T0);
    let Event::ContactRequest { contact_id } = ev[0] else {
        panic!()
    };
    ania.core.reject_contact(contact_id).unwrap();
    assert!(ania.core.contacts().unwrap().is_empty());

    // Bartek nic nie wie i dalej próbuje — jego ramki są odrzucane.
    bartek.core.unblock_contact(ania_id, T0).unwrap_err();
    let mut frames = Vec::new();
    // Wymuszamy wysyłkę wstrzymanej wiadomości, jakby była aktywna.
    bartek.core.send_text(ania_id, "halo?", None, T0).unwrap();
    frames.extend(bartek.core.due_frames(T0).unwrap());
    assert!(
        frames.is_empty(),
        "wiadomość czeka na akceptację, której nie będzie"
    );
}

#[test]
fn invite_validation() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let mut celina = Phone::new("Celina");

    let qr = ania
        .core
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, T0)
        .unwrap();

    // Własne zaproszenie.
    assert!(matches!(
        ania.core.accept_invite(&qr, T0),
        Err(Error::OwnInvite)
    ));
    // Wygasłe.
    assert!(matches!(
        bartek.core.accept_invite(&qr, T0 + QR_INVITE_TTL_MS + 1000),
        Err(Error::InviteExpired)
    ));
    // Zmieniony bajt = zły podpis albo kodowanie.
    let mut tampered: Vec<char> = qr.chars().collect();
    let i = INVITE_PREFIX.len() + 40;
    tampered[i] = if tampered[i] == 'A' { 'B' } else { 'A' };
    let tampered: String = tampered.into_iter().collect();
    assert!(matches!(
        bartek.core.accept_invite(&tampered, T0),
        Err(Error::InvalidInvite(_))
    ));
    assert!(matches!(
        bartek.core.accept_invite("https://example.com", T0),
        Err(Error::InvalidInvite(_))
    ));

    // Poprawne przyjęcie, potem drugi raz = kontakt istnieje.
    bartek.core.accept_invite(&qr, T0).unwrap();
    assert!(matches!(
        bartek.core.accept_invite(&qr, T0),
        Err(Error::ContactExists)
    ));
    deliver(&mut bartek, &mut ania, T0);

    // Ktoś trzeci z tym samym (już użytym) kodem jest odrzucany.
    celina.core.accept_invite(&qr, T0).unwrap();
    let frames = celina.core.due_frames(T0).unwrap();
    let ev = ania.core.receive_frame(&frames[0].bytes, T0).unwrap();
    assert!(matches!(ev, Event::Rejected(_)), "{ev:?}");
    assert_eq!(ania.core.contacts().unwrap().len(), 1);

    // Konto Ani nie ucierpiało: nowe zaproszenie działa dla Celiny.
    let qr2 = ania
        .core
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, T0)
        .unwrap();
    let mut celina2 = Phone::new("Celina");
    celina2.core.accept_invite(&qr2, T0).unwrap();
    let ev = deliver(&mut celina2, &mut ania, T0);
    assert!(matches!(ev.as_slice(), [Event::ContactAdded { .. }]));
}

#[test]
fn invite_needs_profile_and_sane_ttl() {
    let dir = TempDir::new().unwrap();
    let mut p = Prometh::open(dir.path().join("x.db"), &[1; 32]).unwrap();
    assert!(p
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, T0)
        .is_err());
    assert!(p.set_profile("", "a.onion").is_err());
    assert!(p.set_profile(&"x".repeat(41), "a.onion").is_err());
    p.set_profile("Żaneta Łęcka", "a.onion").unwrap();
    assert!(p.create_invite(InviteKind::Link, 0, T0).is_err());
    assert!(p
        .create_invite(InviteKind::Link, MAX_INVITE_TTL_MS + 1, T0)
        .is_err());
    let link = p
        .create_invite(InviteKind::Link, MAX_INVITE_TTL_MS, T0)
        .unwrap();
    let inv = Invite::decode(&link).unwrap();
    assert_eq!(inv.name, "Żaneta Łęcka");
    assert_eq!(inv.kind, InviteKind::Link);
}

#[test]
fn offline_queue_backoff_expiry_and_retry() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair_qr(&mut ania, &mut bartek);

    let mid = ania.core.send_text(bartek_id, "jesteś?", None, T0).unwrap();
    let f = ania.core.due_frames(T0).unwrap().remove(0);

    // Kolejne nieudane próby: 30 s, 2 min, 10 min, 30 min, 30 min.
    let mut t = T0;
    for delay in [30_000, 120_000, 600_000, 1_800_000, 1_800_000] {
        ania.core.frame_failed(f.outbox_id, t).unwrap();
        assert!(ania.core.due_frames(t + delay - 1).unwrap().is_empty());
        assert_eq!(ania.core.due_frames(t + delay).unwrap().len(), 1);
        t += delay;
    }

    // Kontakt pojawia się online — kolejka od razu.
    ania.core.frame_failed(f.outbox_id, t).unwrap();
    assert!(ania.core.due_frames(t + 1).unwrap().is_empty());
    ania.core.contact_online(bartek_id, t + 1).unwrap();
    assert_eq!(ania.core.due_frames(t + 1).unwrap().len(), 1);

    // Po 30 dniach — nieudana, znika z kolejki.
    let later = T0 + 30 * DAY + 1;
    assert!(ania.core.due_frames(later).unwrap().is_empty());
    assert_eq!(
        ania.core.messages(bartek_id).unwrap()[0].status,
        MessageStatus::Failed
    );

    // Ponowienie: nowa ramka, dociera.
    ania.core.retry_failed(&mid, later).unwrap();
    let ev = deliver(&mut ania, &mut bartek, later);
    assert_eq!(
        ev,
        vec![Event::MessageReceived {
            contact_id: ania_id,
            message_id: mid
        }]
    );
    deliver(&mut bartek, &mut ania, later);
    assert_eq!(
        ania.core.messages(bartek_id).unwrap()[0].status,
        MessageStatus::Delivered
    );
}

#[test]
fn duplicates_tampering_and_garbage() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair_qr(&mut ania, &mut bartek);

    bartek.core.send_text(ania_id, "raz", None, T0).unwrap();
    let f = bartek.core.due_frames(T0).unwrap().remove(0);

    // Zmieniona ramka — odrzucona, sesja nienaruszona.
    let mut bad = f.bytes.clone();
    bad[60] ^= 0x01;
    assert_eq!(
        ania.core.receive_frame(&bad, T0).unwrap(),
        Event::Rejected(RejectReason::DecryptionFailed)
    );
    assert!(matches!(
        ania.core.receive_frame(&f.bytes, T0).unwrap(),
        Event::MessageReceived { .. }
    ));
    // Ta sama ramka drugi raz.
    assert_eq!(
        ania.core.receive_frame(&f.bytes, T0).unwrap(),
        Event::Duplicate
    );
    assert_eq!(ania.core.messages(bartek_id).unwrap().len(), 1);

    // Śmieci i złe rozmiary.
    assert_eq!(
        ania.core.receive_frame(&[0u8; 100], T0).unwrap(),
        Event::Rejected(RejectReason::Malformed)
    );
    assert_eq!(
        ania.core.receive_frame(&vec![7u8; 1024], T0).unwrap(),
        Event::Rejected(RejectReason::Malformed)
    );
    let mut padded = f.bytes.clone();
    *padded.last_mut().unwrap() = 1;
    assert_eq!(
        ania.core.receive_frame(&padded, T0).unwrap(),
        Event::Rejected(RejectReason::Malformed)
    );

    // Obcy nadawca bez zaproszenia.
    let mut obcy = Phone::new("Obcy");
    let mut celina = Phone::new("Celina");
    pair_qr(&mut celina, &mut obcy);
    let c_id = obcy.core.contacts().unwrap()[0].id;
    obcy.core.send_text(c_id, "spam", None, T0).unwrap();
    let spam = obcy.core.due_frames(T0).unwrap().remove(0);
    assert!(matches!(
        ania.core.receive_frame(&spam.bytes, T0).unwrap(),
        Event::Rejected(_)
    ));
}

#[test]
fn out_of_order_delivery_keeps_send_order() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair_qr(&mut ania, &mut bartek);

    for (i, t) in ["pierwsza", "druga", "trzecia"].iter().enumerate() {
        bartek
            .core
            .send_text(ania_id, t, None, T0 + i as i64 * 1000)
            .unwrap();
    }
    let mut frames = bartek.core.due_frames(T0 + 5000).unwrap();
    frames.reverse();
    for f in frames {
        let e = ania.core.receive_frame(&f.bytes, T0 + 6000).unwrap();
        // Poza wiadomościami w kolejce może być cichy klucz mesh.
        assert!(
            matches!(e, Event::MessageReceived { .. } | Event::Duplicate),
            "{e:?}"
        );
    }
    let texts: Vec<_> = ania
        .core
        .messages(bartek_id)
        .unwrap()
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert_eq!(texts, ["pierwsza", "druga", "trzecia"]);
}

#[test]
fn blocking_rejects_without_decrypting() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair_qr(&mut ania, &mut bartek);

    ania.core.block_contact(bartek_id).unwrap();
    assert!(ania.core.send_text(bartek_id, "x", None, T0).is_err());
    bartek.core.send_text(ania_id, "halo", None, T0).unwrap();
    let f = bartek.core.due_frames(T0).unwrap().remove(0);
    assert_eq!(
        ania.core.receive_frame(&f.bytes, T0).unwrap(),
        Event::Rejected(RejectReason::Blocked)
    );

    ania.core.unblock_contact(bartek_id, T0).unwrap();
    assert!(matches!(
        ania.core.receive_frame(&f.bytes, T0).unwrap(),
        Event::MessageReceived { .. }
    ));
}

#[test]
fn read_receipts_can_be_disabled() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair_qr(&mut ania, &mut bartek);

    ania.core.set_read_receipts(false).unwrap();
    let mid = bartek.core.send_text(ania_id, "hej", None, T0).unwrap();
    deliver(&mut bartek, &mut ania, T0);
    deliver(&mut ania, &mut bartek, T0); // potwierdzenie dostarczenia
    ania.core.mark_read(bartek_id, &[mid], T0).unwrap();
    assert!(
        ania.core.due_frames(T0).unwrap().is_empty(),
        "bez potwierdzenia przeczytania"
    );
    assert_eq!(
        ania.core.messages(bartek_id).unwrap()[0].status,
        MessageStatus::Read
    );
    assert_eq!(
        bartek.core.messages(ania_id).unwrap()[0].status,
        MessageStatus::Delivered
    );

    // I nie widzi cudzych potwierdzeń.
    let mid2 = ania.core.send_text(bartek_id, "ok", None, T0).unwrap();
    deliver(&mut ania, &mut bartek, T0);
    deliver(&mut bartek, &mut ania, T0);
    bartek.core.mark_read(ania_id, &[mid2], T0).unwrap();
    let ev = deliver(&mut bartek, &mut ania, T0);
    assert!(matches!(ev.as_slice(), [Event::Read { .. }]));
    let m = ania.core.messages(bartek_id).unwrap();
    assert_eq!(
        m.iter().find(|x| x.id == mid2).unwrap().status,
        MessageStatus::Delivered
    );
}

#[test]
fn message_size_limits_and_padding() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, _) = pair_qr(&mut ania, &mut bartek);

    assert!(ania.core.send_text(bartek_id, "   ", None, T0).is_err());
    assert!(ania
        .core
        .send_text(bartek_id, &"a".repeat(MAX_TEXT_CHARS + 1), None, T0)
        .is_err());
    assert!(ania
        .core
        .send_text(bartek_id, &"ż".repeat(MAX_TEXT_BYTES / 2 + 1), None, T0)
        .is_err());

    ania.core.send_text(bartek_id, "krótka", None, T0).unwrap();
    ania.core
        .send_text(bartek_id, &"a".repeat(2000), None, T0)
        .unwrap();
    ania.core
        .send_text(bartek_id, &"a".repeat(MAX_TEXT_CHARS), None, T0)
        .unwrap();
    ania.core
        .send_text(bartek_id, &"ż".repeat(MAX_TEXT_BYTES / 2), None, T0)
        .unwrap();
    let sizes: Vec<_> = ania
        .core
        .due_frames(T0)
        .unwrap()
        .iter()
        .map(|f| f.bytes.len())
        .collect();
    assert_eq!(sizes, [1024, 4096, 16384, 16384]);
    let ev = deliver(&mut ania, &mut bartek, T0);
    assert!(ev
        .iter()
        .all(|e| matches!(e, Event::MessageReceived { .. })));
}

#[test]
fn history_survives_restart_and_is_encrypted_at_rest() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair_qr(&mut ania, &mut bartek);

    let secret_text = "TAJNE-HASLO-do-sejfu-4711";
    bartek
        .core
        .send_text(ania_id, secret_text, None, T0)
        .unwrap();
    deliver(&mut bartek, &mut ania, T0);
    let profile_before = ania.core.profile().unwrap();

    ania.reopen();
    bartek.reopen();

    // Tożsamość, kontakty, historia i sesja przetrwały.
    assert_eq!(ania.core.profile().unwrap(), profile_before);
    assert_eq!(ania.only_contact().id, bartek_id);
    assert_eq!(ania.core.messages(bartek_id).unwrap()[0].text, secret_text);
    bartek
        .core
        .send_text(ania_id, "po restarcie", None, T0 + 1)
        .unwrap();
    deliver(&mut ania, &mut bartek, T0 + 1); // zaległe potwierdzenie
    let ev = deliver(&mut bartek, &mut ania, T0 + 1);
    assert!(ev
        .iter()
        .any(|e| matches!(e, Event::MessageReceived { .. })));

    // Zły klucz bazy.
    assert!(matches!(
        Prometh::open(&ania.path, &[0xEE; 32]),
        Err(Error::WrongDatabaseKey)
    ));

    // Na dysku nie ma jawnego tekstu (ani w bazie, ani w pliku WAL).
    drop(std::mem::replace(
        &mut ania.core,
        Prometh::open(ania.path.with_extension("x"), &[1; 32]).unwrap(),
    ));
    let mut checked = 0;
    for ext in ["db", "db-wal"] {
        let p = ania.path.with_extension(ext);
        if let Ok(bytes) = std::fs::read(&p) {
            checked += 1;
            let needle = secret_text.as_bytes();
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle),
                "jawny tekst w {p:?}"
            );
            assert!(!bytes.starts_with(b"SQLite format 3"));
        }
    }
    assert!(checked >= 1, "nie znaleziono pliku bazy");
}

#[test]
fn contact_management() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, _) = pair_qr(&mut ania, &mut bartek);

    ania.core.rename_contact(bartek_id, Some("Bartuś")).unwrap();
    let c = ania.core.contact(bartek_id).unwrap();
    assert_eq!(c.display_name(), "Bartuś");
    assert_eq!(c.name, "Bartek");
    ania.core.rename_contact(bartek_id, None).unwrap();
    assert_eq!(
        ania.core.contact(bartek_id).unwrap().display_name(),
        "Bartek"
    );

    ania.core
        .send_text(bartek_id, "archiwum", None, T0)
        .unwrap();
    ania.core.delete_contact(bartek_id, true).unwrap();
    assert_eq!(ania.core.messages(bartek_id).unwrap().len(), 1);
    assert!(ania.core.due_frames(T0).unwrap().is_empty());
    ania.core.delete_contact(bartek_id, false).unwrap();
    assert!(ania.core.contacts().unwrap().is_empty());
    assert!(ania.core.messages(bartek_id).unwrap().is_empty());
}

#[test]
fn message_arriving_before_accept_counts_as_acceptance() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let link = ania
        .core
        .create_invite(InviteKind::Link, LINK_INVITE_TTL_MS, T0)
        .unwrap();
    let ania_id = bartek.core.accept_invite(&link, T0).unwrap();
    bartek.core.send_text(ania_id, "czekam", None, T0).unwrap();
    let ev = deliver(&mut bartek, &mut ania, T0);
    let Event::ContactRequest {
        contact_id: bartek_id,
    } = ev[0]
    else {
        panic!("{ev:?}")
    };
    ania.core.approve_contact(bartek_id, T0).unwrap();
    let mid = ania
        .core
        .send_text(bartek_id, "witaj", None, T0 + 1)
        .unwrap();

    // Sieć zamienia kolejność: wiadomość przed Accept.
    let mut frames = ania.core.due_frames(T0 + 1).unwrap();
    frames.reverse();
    let ev: Vec<_> = frames
        .iter()
        .map(|f| bartek.core.receive_frame(&f.bytes, T0 + 1).unwrap())
        .collect();
    // Wiadomość przychodzi pierwsza; spóźnione Accept (i cichy klucz mesh)
    // są już tylko duplikatami.
    let real: Vec<_> = ev.iter().filter(|e| **e != Event::Duplicate).collect();
    assert_eq!(
        real,
        vec![&Event::MessageReceived {
            contact_id: ania_id,
            message_id: mid
        }]
    );
    assert!(ev.contains(&Event::Duplicate));
    assert_eq!(
        bartek.core.contact(ania_id).unwrap().state,
        ContactState::Active
    );
    // Wstrzymana wiadomość Bartka została zwolniona.
    let ev = deliver(&mut bartek, &mut ania, T0 + 2);
    assert!(ev
        .iter()
        .any(|e| matches!(e, Event::MessageReceived { .. })));
}
