//! Znikające wiadomości (US-7.1), wyszukiwanie (US-6.2), usuwanie wiadomości.

use prometh_core::*;
use tempfile::TempDir;

const T0: i64 = 1_767_225_600_000;
const MIN: i64 = 60_000;

struct Phone {
    core: Prometh,
    onion: String,
    dir: TempDir,
}

impl Phone {
    fn new(name: &str) -> Phone {
        let dir = TempDir::new().unwrap();
        let mut core = Prometh::open(dir.path().join("p.db"), &[4; 32]).unwrap();
        let onion = format!("{}{}.onion", name.to_lowercase(), "p".repeat(50));
        core.set_profile(name, &onion).unwrap();
        Phone { core, onion, dir }
    }
}

fn deliver(from: &mut Phone, to: &mut Phone, now: i64) -> Vec<Event> {
    let mut out = Vec::new();
    for f in from.core.due_frames(now).unwrap() {
        assert_eq!(f.onion, to.onion);
        out.push(to.core.receive_frame(&f.bytes, now).unwrap());
        from.core.frame_sent(f.outbox_id, now).unwrap();
    }
    out
}

fn settle(a: &mut Phone, b: &mut Phone, now: i64) -> Vec<Event> {
    let mut all = Vec::new();
    for _ in 0..50 {
        let x = deliver(a, b, now);
        let y = deliver(b, a, now);
        if x.is_empty() && y.is_empty() {
            break;
        }
        all.extend(x);
        all.extend(y);
    }
    all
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

fn texts(p: &Phone, c: ContactId) -> Vec<String> {
    p.core
        .messages(c)
        .unwrap()
        .into_iter()
        .filter(|m| !m.system)
        .map(|m| m.text)
        .collect()
}

#[test]
fn disappearing_messages_vanish_on_both_phones_after_reading() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair(&mut ania, &mut bartek);

    bartek.core.send_text(ania_id, "zwykła", None, T0).unwrap();
    settle(&mut bartek, &mut ania, T0);

    // Ania włącza znikanie po 5 minutach — Bartek widzi zmianę.
    assert!(ania.core.set_disappearing(bartek_id, 42, T0).is_err());
    ania.core.set_disappearing(bartek_id, 300, T0 + 1).unwrap();
    let ev = settle(&mut ania, &mut bartek, T0 + 1);
    assert!(ev.contains(&Event::DisappearingChanged {
        contact_id: ania_id,
        seconds: 300
    }));
    assert_eq!(bartek.core.contact(ania_id).unwrap().disappear_secs, 300);
    let sys = bartek.core.messages(ania_id).unwrap();
    assert!(
        sys.iter().any(|m| m.system
            && prometh_core::render_notice(&m.text, prometh_core::Lang::Pl).contains("5 minut")),
        "{sys:?}"
    );

    // Nowa wiadomość jest znikająca; licznik u odbiorcy startuje dopiero po przeczytaniu.
    let t1 = T0 + 10 * MIN;
    let mid = bartek.core.send_text(ania_id, "tajne", None, t1).unwrap();
    settle(&mut bartek, &mut ania, t1);
    let at_ania = |p: &Phone| {
        p.core
            .messages(bartek_id)
            .unwrap()
            .into_iter()
            .find(|m| m.id == mid)
    };
    assert_eq!(at_ania(&ania).unwrap().expires_at, None);
    // U nadawcy liczy się od dostarczenia.
    let at_bartek = |p: &Phone| {
        p.core
            .messages(ania_id)
            .unwrap()
            .into_iter()
            .find(|m| m.id == mid)
    };
    assert_eq!(at_bartek(&bartek).unwrap().expires_at, Some(t1 + 300_000));

    // Ania czyta po 2 minutach — u obojga liczy się od przeczytania.
    let t2 = t1 + 2 * MIN;
    ania.core.mark_read(bartek_id, &[mid], t2).unwrap();
    settle(&mut ania, &mut bartek, t2);
    assert_eq!(at_ania(&ania).unwrap().expires_at, Some(t2 + 300_000));
    assert_eq!(at_bartek(&bartek).unwrap().expires_at, Some(t2 + 300_000));

    // Tuż przed czasem — jest; po czasie — znika u obojga (stara wiadomość zostaje).
    ania.core.purge_expired(t2 + 299_999).unwrap();
    assert!(at_ania(&ania).is_some());
    assert_eq!(ania.core.purge_expired(t2 + 300_000).unwrap(), 1);
    bartek.core.due_frames(t2 + 300_000).unwrap(); // sprzątanie przy przeglądzie kolejki
    assert!(at_ania(&ania).is_none() && at_bartek(&bartek).is_none());
    assert_eq!(texts(&ania, bartek_id), ["zwykła"]);
    assert_eq!(texts(&bartek, ania_id), ["zwykła"]);
    // Zniknęła też z wyszukiwania.
    assert!(ania.core.search("tajne", 10).unwrap().is_empty());

    // Wyłączenie — kolejne wiadomości zostają.
    bartek
        .core
        .set_disappearing(ania_id, 0, t2 + 400_000)
        .unwrap();
    settle(&mut bartek, &mut ania, t2 + 400_000);
    assert_eq!(ania.core.contact(bartek_id).unwrap().disappear_secs, 0);
    let keep = bartek
        .core
        .send_text(ania_id, "na zawsze", None, t2 + 500_000)
        .unwrap();
    settle(&mut bartek, &mut ania, t2 + 500_000);
    ania.core
        .mark_read(bartek_id, &[keep], t2 + 500_000)
        .unwrap();
    ania.core.purge_expired(t2 + 100 * 86_400_000).unwrap();
    assert_eq!(texts(&ania, bartek_id), ["zwykła", "na zawsze"]);
}

#[test]
fn disappearing_messages_are_not_in_backup() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair(&mut ania, &mut bartek);
    bartek.core.send_text(ania_id, "zostaje", None, T0).unwrap();
    settle(&mut bartek, &mut ania, T0);
    ania.core.set_disappearing(bartek_id, 3600, T0).unwrap();
    settle(&mut ania, &mut bartek, T0);
    bartek
        .core
        .send_text(ania_id, "znika", None, T0 + 1)
        .unwrap();
    settle(&mut bartek, &mut ania, T0 + 1);
    assert_eq!(texts(&ania, bartek_id), ["zostaje", "znika"]);

    let backup = ania
        .core
        .export_backup("hasło-kopii-123", vec![], T0 + 2)
        .unwrap();
    let dir = TempDir::new().unwrap();
    let (restored, _) = Prometh::restore_backup(
        dir.path().join("r.db"),
        &[5; 32],
        &backup,
        "hasło-kopii-123",
        T0 + 3,
    )
    .unwrap();
    let all = restored.messages(bartek_id).unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].text, "zostaje");
}

#[test]
fn search_finds_words_regardless_of_polish_letters() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair(&mut ania, &mut bartek);

    bartek
        .core
        .send_text(
            ania_id,
            "Spotkajmy się w Łodzi przy ul. Piotrkowskiej 12 o 18:30",
            None,
            T0,
        )
        .unwrap();
    bartek
        .core
        .send_text(ania_id, "Żółw uciekł z akwarium!", None, T0 + 1)
        .unwrap();
    ania.core
        .send_text(bartek_id, "Kupiłam bilety do Łodzi", None, T0 + 2)
        .unwrap();
    settle(&mut bartek, &mut ania, T0 + 3);

    let hits = ania.core.search("lodzi", 10).unwrap();
    assert_eq!(hits.len(), 2);
    assert!(hits[0].sent_at > hits[1].sent_at, "najnowsze najpierw");
    assert!(hits[0].outgoing && !hits[1].outgoing);
    assert!(hits[1].snippet.contains("Łodzi"), "{}", hits[1].snippet);
    assert!(hits.iter().all(|h| h.contact_id == bartek_id));

    // Początek słowa, kilka słów naraz (wszystkie muszą wystąpić), wielkość liter.
    assert_eq!(ania.core.search("zolw", 10).unwrap().len(), 1);
    assert_eq!(ania.core.search("ŻÓŁW akwa", 10).unwrap().len(), 1);
    assert_eq!(ania.core.search("piotrk 18", 10).unwrap().len(), 1);
    assert!(ania.core.search("łódź kot", 10).unwrap().is_empty());
    // Bezpieczne wobec składni FTS i pustych zapytań.
    assert!(ania
        .core
        .search("\"; DROP TABLE messages; --", 10)
        .unwrap()
        .is_empty());
    assert!(ania.core.search("  !!! ", 10).unwrap().is_empty());
    assert!(ania.core.search("NEAR(a b) OR *", 10).is_ok());
}

#[test]
fn search_includes_file_names_and_delete_removes_everything() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair(&mut ania, &mut bartek);

    let path = bartek.dir.path().join("f.pdf");
    std::fs::write(&path, vec![7u8; 30_000]).unwrap();
    let fid = bartek
        .core
        .send_file(
            ania_id,
            &path,
            "Umowa najmu.pdf",
            "application/pdf",
            "",
            None,
            T0,
        )
        .unwrap();
    settle(&mut bartek, &mut ania, T0);
    let hits = ania.core.search("umowa", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].message_id, fid);
    assert!(hits[0].snippet.contains("Umowa najmu.pdf"));

    // Usunięcie u mnie: znika wiadomość, plik i wynik wyszukiwania; u kontaktu zostaje.
    ania.core.delete_message(&fid).unwrap();
    assert!(ania.core.messages(bartek_id).unwrap().is_empty());
    assert!(ania.core.search("umowa", 10).unwrap().is_empty());
    assert!(ania
        .core
        .export_file(&fid, ania.dir.path().join("x"))
        .is_err());
    assert!(matches!(
        ania.core.delete_message(&fid),
        Err(Error::MessageNotFound)
    ));
    assert_eq!(bartek.core.messages(ania_id).unwrap().len(), 1);

    // Usunięcie niewysłanej wiadomości zdejmuje ją z kolejki.
    let mid = ania
        .core
        .send_text(bartek_id, "jednak nie", None, T0 + 1)
        .unwrap();
    ania.core.delete_message(&mid).unwrap();
    assert!(ania.core.due_frames(T0 + 1).unwrap().is_empty());
}
