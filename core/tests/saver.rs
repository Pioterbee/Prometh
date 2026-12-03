//! Tryb oszczędzania baterii (US-4.4): „jestem w sieci” do kontaktów
//! z niedawnych rozmów i licznik kolejki.

use prometh_core::*;
use tempfile::TempDir;

const T0: i64 = 1_767_225_600_000;
const DAY: i64 = 24 * 60 * 60 * 1000;

struct Phone {
    core: Prometh,
    onion: String,
    _dir: TempDir,
}

fn phone(name: &str) -> Phone {
    let dir = TempDir::new().unwrap();
    let mut core = Prometh::open(dir.path().join("p.db"), &[4; 32]).unwrap();
    let onion = format!("{}{}.onion", name.to_lowercase(), "q".repeat(50));
    core.set_profile(name, &onion).unwrap();
    Phone {
        core,
        onion,
        _dir: dir,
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

fn pair(a: &mut Phone, b: &mut Phone, now: i64) -> ContactId {
    let qr = a
        .core
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now)
        .unwrap();
    let a_in_b = b.core.accept_invite(&qr, now).unwrap();
    deliver(b, a, now);
    deliver(a, b, now);
    a_in_b
}

#[test]
fn awake_goes_only_to_recent_conversations() {
    let mut ania = phone("Ania");
    let mut bartek = phone("Bartek");
    let mut celina = phone("Celina");
    let mut darek = phone("Darek");
    let ania_at_b = pair(&mut ania, &mut bartek, T0);
    pair(&mut ania, &mut celina, T0);
    let ania_at_d = pair(&mut ania, &mut darek, T0);

    // Tydzień później: z Bartkiem i Darkiem Ania niedawno rozmawiała, z Celiną nie.
    let now = T0 + 8 * DAY;
    bartek
        .core
        .send_text(ania_at_b, "jutro?", None, now - DAY)
        .unwrap();
    deliver(&mut bartek, &mut ania, now - DAY);
    darek
        .core
        .send_text(ania_at_d, "hej", None, now - DAY)
        .unwrap();
    deliver(&mut darek, &mut ania, now - DAY);
    // Darek jest zablokowany.
    let darek_at_a = ania
        .core
        .contacts()
        .unwrap()
        .into_iter()
        .find(|c| c.name == "Darek")
        .unwrap()
        .id;
    ania.core.block_contact(darek_at_a).unwrap();
    // Potwierdzenia dostarczenia już wyszły — kolejka pusta.
    deliver(&mut ania, &mut bartek, now);
    assert_eq!(ania.core.outbox_pending().unwrap(), 0);

    assert_eq!(ania.core.announce_awake(now).unwrap(), 1);
    assert_eq!(ania.core.outbox_pending().unwrap(), 1);
    let events = deliver(&mut ania, &mut bartek, now);
    assert_eq!(
        events,
        [Event::ContactAwake {
            contact_id: ania_at_b
        }]
    );
    // Nic nie trafia do historii.
    assert_eq!(bartek.core.messages(ania_at_b).unwrap().len(), 1);
}

#[test]
fn contacts_with_waiting_frames_are_not_pinged_twice() {
    let mut ania = phone("Ania");
    let mut bartek = phone("Bartek");
    pair(&mut ania, &mut bartek, T0);
    let bartek_at_a = ania.core.contacts().unwrap()[0].id;
    ania.core
        .send_text(bartek_at_a, "czeka w kolejce", None, T0 + 1)
        .unwrap();
    assert_eq!(ania.core.outbox_pending().unwrap(), 1);
    // Wiadomość i tak obudzi Bartka — drugi sygnał niepotrzebny.
    assert_eq!(ania.core.announce_awake(T0 + 2).unwrap(), 0);
    assert_eq!(ania.core.outbox_pending().unwrap(), 1);
}
