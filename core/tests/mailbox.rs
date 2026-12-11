//! Skrzynka offline (US-9.1–9.3) — rdzeń: parowanie, zostawianie, odbiór.

use prometh_core::*;
use tempfile::TempDir;

const T0: i64 = 1_767_225_600_000;
const MIN: i64 = 60_000;
const DAY: i64 = 24 * 60 * MIN;

struct Phone {
    core: Prometh,
    onion: String,
    _dir: TempDir,
}

impl Phone {
    fn new(name: &str) -> Phone {
        let dir = TempDir::new().unwrap();
        let mut core = Prometh::open(dir.path().join("p.db"), &[5; 32]).unwrap();
        let onion = format!("{}{}.onion", name.to_lowercase(), "p".repeat(50));
        core.set_profile(name, &onion).unwrap();
        Phone {
            core,
            onion,
            _dir: dir,
        }
    }

    fn mailbox(name: &str) -> Phone {
        let mut p = Phone::new(name);
        p.core.set_mailbox_mode(true).unwrap();
        p
    }
}

fn deliver(from: &mut Phone, to: &mut Phone, now: i64) -> usize {
    let frames = from.core.due_frames(now).unwrap();
    for f in &frames {
        to.core.receive_frame(&f.bytes, now).unwrap();
        from.core.frame_sent(f.outbox_id, now).unwrap();
    }
    frames.len()
}

fn settle(a: &mut Phone, b: &mut Phone, now: i64) {
    for _ in 0..50 {
        if deliver(a, b, now) + deliver(b, a, now) == 0 {
            break;
        }
    }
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

/// Telefon właściciela paruje się ze skrzynką tak, jak zrobi to transport.
fn pair_mailbox(owner: &mut Phone, mailbox: &mut Phone, now: i64) -> bool {
    let code = mailbox.core.mailbox_pairing_code(now).unwrap();
    let (onion, secret) = parse_mailbox_code(&code).unwrap();
    assert_eq!(onion, mailbox.onion);
    let (ed, sig) = owner.core.mailbox_sign(PURPOSE_PAIR, &secret);
    let ok = mailbox
        .core
        .mailbox_accept_pairing(&secret, &ed, &sig, now)
        .unwrap();
    if ok {
        owner.core.set_my_mailbox(Some(&onion)).unwrap();
    }
    ok
}

/// Pobranie przez właściciela: podpisane wyzwanie, potem ramki po kolei.
fn fetch(owner: &mut Phone, mailbox: &mut Phone, now: i64) -> Vec<Event> {
    let challenge = mailbox.core.mailbox_challenge().unwrap();
    let (ed, sig) = owner.core.mailbox_sign(PURPOSE_FETCH, &challenge);
    assert!(mailbox
        .core
        .mailbox_verify_owner(&challenge, &ed, &sig)
        .unwrap());
    let mut events = Vec::new();
    for (id, frame) in mailbox.core.mailbox_frames(now, 1000).unwrap() {
        events.push(owner.core.receive_frame(&frame, now).unwrap());
        mailbox.core.mailbox_remove(id).unwrap();
    }
    events
}

#[test]
fn message_waits_in_mailbox_while_recipient_is_offline() {
    let mut ania = Phone::new("Ania");
    let mut marek = Phone::new("Marek");
    let mut skrzynka = Phone::mailbox("Skrzynka");
    let (marek_in_a, ania_in_m) = pair(&mut ania, &mut marek);

    // Marek paruje skrzynkę; jego kontakty dostają jej adres.
    assert!(pair_mailbox(&mut marek, &mut skrzynka, T0));
    assert_eq!(
        marek.core.my_mailbox().unwrap(),
        Some(skrzynka.onion.clone())
    );
    settle(&mut marek, &mut ania, T0 + 1);
    assert_eq!(
        ania.core.contact_mailbox(marek_in_a).unwrap(),
        Some(skrzynka.onion.clone())
    );

    // Marek wyłącza telefon. Pierwsza próba wysyłki — bez skrzynki.
    let id = ania
        .core
        .send_text(marek_in_a, "Jutro o 10?", None, T0 + 2 * MIN)
        .unwrap();
    let first = ania.core.due_frames(T0 + 2 * MIN).unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].mailbox, None, "pierwsza próba idzie tylko wprost");
    ania.core
        .frame_failed(first[0].outbox_id, T0 + 2 * MIN)
        .unwrap();

    // Druga próba: transport może zostawić ramkę w skrzynce.
    let later = T0 + 10 * MIN;
    let second = ania.core.due_frames(later).unwrap();
    assert_eq!(second[0].mailbox.as_deref(), Some(skrzynka.onion.as_str()));
    assert!(skrzynka
        .core
        .mailbox_store(&second[0].bytes, later)
        .unwrap());
    ania.core
        .frame_deposited(second[0].outbox_id, later)
        .unwrap();
    assert!(ania.core.due_frames(later).unwrap().is_empty());
    let sent = ania.core.messages(marek_in_a).unwrap();
    let m = sent.iter().find(|m| m.id == id).unwrap();
    assert_eq!(
        m.status,
        MessageStatus::Pending,
        "czeka na potwierdzenie od Marka"
    );
    assert_eq!(m.route, Some(Route::Mailbox));
    assert_eq!(skrzynka.core.mailbox_stats().unwrap().frames, 1);

    // Marek włącza telefon i pobiera skrzynkę.
    let events = fetch(&mut marek, &mut skrzynka, T0 + 60 * MIN);
    assert!(matches!(events[..], [Event::MessageReceived { .. }]));
    assert_eq!(skrzynka.core.mailbox_stats().unwrap().frames, 0);
    let got = marek.core.messages(ania_in_m).unwrap();
    assert_eq!(got.last().unwrap().text, "Jutro o 10?");

    // Potwierdzenie wraca do Ani wprost.
    settle(&mut marek, &mut ania, T0 + 61 * MIN);
    let m = ania.core.messages(marek_in_a).unwrap();
    assert_eq!(
        m.iter().find(|m| m.id == id).unwrap().status,
        MessageStatus::Delivered
    );

    // Ta sama ramka drugi raz (np. i wprost, i ze skrzynki) — bez duplikatu.
    assert!(skrzynka
        .core
        .mailbox_store(&second[0].bytes, T0 + 62 * MIN)
        .unwrap());
    let again = fetch(&mut marek, &mut skrzynka, T0 + 62 * MIN);
    assert!(matches!(again[..], [Event::Duplicate]));
    assert_eq!(marek.core.messages(ania_in_m).unwrap().len(), got.len());
}

#[test]
fn only_the_owner_can_fetch_and_pairing_code_is_single_use() {
    let marek = Phone::new("Marek");
    let mut obcy = Phone::new("Obcy");
    let mut skrzynka = Phone::mailbox("Skrzynka");

    // Przed sparowaniem skrzynka niczego nie przyjmuje.
    let frame = vec![b'P', b'M']
        .into_iter()
        .chain([0u8; 1022])
        .collect::<Vec<_>>();
    assert!(!skrzynka.core.mailbox_store(&frame, T0).unwrap());

    let code = skrzynka.core.mailbox_pairing_code(T0).unwrap();
    let (_, secret) = parse_mailbox_code(&code).unwrap();
    // Zły podpis (podpisany inny cel).
    let (ed, bad) = marek.core.mailbox_sign(PURPOSE_FETCH, &secret);
    assert!(!skrzynka
        .core
        .mailbox_accept_pairing(&secret, &ed, &bad, T0)
        .unwrap());
    // Zły sekret.
    let (ed, sig) = marek.core.mailbox_sign(PURPOSE_PAIR, &[9; 32]);
    assert!(!skrzynka
        .core
        .mailbox_accept_pairing(&[9; 32], &ed, &sig, T0)
        .unwrap());
    // Poprawnie — raz.
    let (ed, sig) = marek.core.mailbox_sign(PURPOSE_PAIR, &secret);
    assert!(skrzynka
        .core
        .mailbox_accept_pairing(&secret, &ed, &sig, T0)
        .unwrap());
    let (ed2, sig2) = obcy.core.mailbox_sign(PURPOSE_PAIR, &secret);
    assert!(
        !skrzynka
            .core
            .mailbox_accept_pairing(&secret, &ed2, &sig2, T0)
            .unwrap(),
        "kod parowania jest jednorazowy"
    );

    // Obcy nie pobierze ramek, właściciel tak.
    assert!(skrzynka.core.mailbox_store(&frame, T0).unwrap());
    let challenge = skrzynka.core.mailbox_challenge().unwrap();
    let (ed, sig) = obcy.core.mailbox_sign(PURPOSE_FETCH, &challenge);
    assert!(!skrzynka
        .core
        .mailbox_verify_owner(&challenge, &ed, &sig)
        .unwrap());
    let (ed, sig) = marek.core.mailbox_sign(PURPOSE_FETCH, &challenge);
    assert!(skrzynka
        .core
        .mailbox_verify_owner(&challenge, &ed, &sig)
        .unwrap());
    // Podpis innego wyzwania nie przechodzi (powtórzenie starego podpisu).
    let other = skrzynka.core.mailbox_challenge().unwrap();
    assert!(!skrzynka
        .core
        .mailbox_verify_owner(&other, &ed, &sig)
        .unwrap());

    obcy.core.set_mailbox_mode(false).unwrap();
}

#[test]
fn pairing_code_expires_and_mailbox_keeps_frames_30_days() {
    let mut marek = Phone::new("Marek");
    let mut skrzynka = Phone::mailbox("Skrzynka");
    let code = skrzynka.core.mailbox_pairing_code(T0).unwrap();
    let (_, secret) = parse_mailbox_code(&code).unwrap();
    let (ed, sig) = marek.core.mailbox_sign(PURPOSE_PAIR, &secret);
    assert!(!skrzynka
        .core
        .mailbox_accept_pairing(&secret, &ed, &sig, T0 + MAILBOX_PAIRING_TTL_MS + 1)
        .unwrap());
    assert!(pair_mailbox(&mut marek, &mut skrzynka, T0));

    let frame = |n: u8| {
        let mut f = vec![n; 1024];
        f[0] = b'P';
        f[1] = b'M';
        f
    };
    assert!(skrzynka.core.mailbox_store(&frame(1), T0).unwrap());
    assert!(skrzynka
        .core
        .mailbox_store(&frame(2), T0 + 20 * DAY)
        .unwrap());
    // Nie ramka Prometh / zły rozmiar — odrzucone.
    assert!(!skrzynka.core.mailbox_store(&[1, 2, 3], T0).unwrap());
    assert!(!skrzynka.core.mailbox_store(&vec![b'P'; 1024], T0).unwrap());
    let stats = skrzynka.core.mailbox_stats().unwrap();
    assert_eq!(
        (stats.frames, stats.bytes, stats.oldest_at),
        (2, 2048, Some(T0))
    );

    let left = skrzynka.core.mailbox_frames(T0 + 31 * DAY, 10).unwrap();
    assert_eq!(left.len(), 1, "ramka sprzed 31 dni usunięta");
    assert_eq!(left[0].1, frame(2));
}

#[test]
fn removing_mailbox_tells_contacts() {
    let mut ania = Phone::new("Ania");
    let mut marek = Phone::new("Marek");
    let mut skrzynka = Phone::mailbox("Skrzynka");
    let (marek_in_a, _) = pair(&mut ania, &mut marek);
    assert!(pair_mailbox(&mut marek, &mut skrzynka, T0));
    settle(&mut marek, &mut ania, T0);
    assert!(ania.core.contact_mailbox(marek_in_a).unwrap().is_some());

    marek.core.set_my_mailbox(None).unwrap();
    settle(&mut marek, &mut ania, T0 + MIN);
    assert_eq!(ania.core.contact_mailbox(marek_in_a).unwrap(), None);
    // Nic więcej do wysłania — zmiana poszła raz.
    assert!(marek.core.due_frames(T0 + 2 * MIN).unwrap().is_empty());

    // Nowy kontakt dostaje adres skrzynki od razu po nawiązaniu sesji.
    assert!(pair_mailbox(&mut marek, &mut skrzynka, T0 + 3 * MIN));
    let mut bartek = Phone::new("Bartek");
    let (marek_in_b, _) = pair(&mut bartek, &mut marek);
    settle(&mut marek, &mut bartek, T0 + 4 * MIN);
    assert_eq!(
        bartek.core.contact_mailbox(marek_in_b).unwrap(),
        Some(skrzynka.onion.clone())
    );
}
