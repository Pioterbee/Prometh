//! Mesh — przekazywanie przez telefony innych osób (US-5.4), część rdzenia.
//! Łącza lokalne zastępuje tu ręczne przekazywanie bajtów między telefonami.

use prometh_core::*;
use tempfile::TempDir;

const T0: i64 = 1_767_225_600_000;
const MIN: i64 = 60_000;

struct Phone {
    core: Prometh,
    onion: String,
    _dir: TempDir,
}

impl Phone {
    fn new(name: &str) -> Phone {
        let dir = TempDir::new().unwrap();
        let mut core = Prometh::open(dir.path().join("p.db"), &[6; 32]).unwrap();
        let onion = format!("{}{}.onion", name.to_lowercase(), "m".repeat(50));
        core.set_profile(name, &onion).unwrap();
        Phone {
            core,
            onion,
            _dir: dir,
        }
    }

    fn id_of(&self, other: &Phone) -> ContactId {
        self.core
            .contacts()
            .unwrap()
            .into_iter()
            .find(|c| c.onion == other.onion)
            .unwrap()
            .id
    }
}

fn deliver(from: &mut Phone, to: &mut Phone, now: i64) -> usize {
    let mut moved = 0;
    for f in from.core.due_frames(now).unwrap() {
        if f.onion == to.onion {
            to.core.receive_frame(&f.bytes, now).unwrap();
            from.core.frame_sent(f.outbox_id, now).unwrap();
            moved += 1;
        }
    }
    moved
}

/// Wymiana przez internet — wszystkie zaległe ramki między dwoma telefonami.
fn settle(a: &mut Phone, b: &mut Phone, now: i64) {
    for _ in 0..20 {
        if deliver(a, b, now) + deliver(b, a, now) == 0 {
            break;
        }
    }
}

fn pair(a: &mut Phone, b: &mut Phone) {
    let qr = a
        .core
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, T0)
        .unwrap();
    b.core.accept_invite(&qr, T0).unwrap();
    settle(a, b, T0);
}

/// Łącze lokalne `from` → `to`: wszystkie pakiety mesh, które `from` ma dla `to`.
fn link(from: &mut Phone, to: &mut Phone, now: i64) -> Vec<MeshOutcome> {
    let peer = from.id_of(to);
    let me = to.id_of(from);
    let mut out = Vec::new();
    for (id, packet) in from.core.mesh_outgoing(peer, now).unwrap() {
        out.push(to.core.mesh_receive(&packet, me, now).unwrap());
        from.core.mesh_forwarded(&id, peer).unwrap();
    }
    out
}

/// Pierwsza próba wysyłki przez internet się nie udaje (odbiorca poza zasięgiem).
fn fail_once(p: &mut Phone, now: i64) {
    for f in p.core.due_frames(now).unwrap() {
        p.core.frame_failed(f.outbox_id, now).unwrap();
    }
}

fn texts(p: &Phone, other: &Phone) -> Vec<String> {
    p.core
        .messages(p.id_of(other))
        .unwrap()
        .into_iter()
        .filter(|m| !m.system)
        .map(|m| m.text)
        .collect()
}

#[test]
fn message_reaches_friend_through_relay_and_receipt_comes_back() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let mut celina = Phone::new("Celina");
    pair(&mut ania, &mut celina);
    pair(&mut ania, &mut bartek);
    pair(&mut bartek, &mut celina);
    bartek.core.set_mesh_relay(true).unwrap();
    assert!(bartek.core.mesh_relay().unwrap());
    settle(&mut bartek, &mut ania, T0);
    settle(&mut bartek, &mut celina, T0);
    let bartek_in_a = ania.id_of(&bartek);
    assert!(ania.core.contact_relays(bartek_in_a).unwrap());
    assert!(!bartek.core.contact_relays(bartek.id_of(&ania)).unwrap());

    // Ania pisze do Celiny, która jest poza zasięgiem i bez internetu.
    let t = T0 + MIN;
    let celina_in_a = ania.id_of(&celina);
    let id = ania
        .core
        .send_text(celina_in_a, "Jesteśmy przy schronisku", None, t)
        .unwrap();
    // Przed nieudaną próbą wprost nic nie idzie przez mesh.
    assert!(link(&mut ania, &mut bartek, t).is_empty());
    fail_once(&mut ania, t);

    // Ania spotyka Bartka: pakiet do przewiezienia.
    let got = link(&mut ania, &mut bartek, t + 1);
    assert_eq!(got, vec![MeshOutcome::Relaying]);
    assert_eq!(bartek.core.mesh_carrying().unwrap(), 1);
    // Drugi raz ten sam pakiet nie jest wysyłany.
    assert!(link(&mut ania, &mut bartek, t + 2).is_empty());
    // Wiadomość ma drogę „mesh”, ale czeka na potwierdzenie.
    let m = ania
        .core
        .messages(celina_in_a)
        .unwrap()
        .into_iter()
        .find(|m| m.id == id)
        .unwrap();
    assert_eq!(m.route, Some(Route::Mesh));
    assert_eq!(m.status, MessageStatus::Pending);

    // Bartek spotyka Celinę.
    let got = link(&mut bartek, &mut celina, t + 30 * MIN);
    assert!(matches!(
        got[..],
        [MeshOutcome::Delivered(Event::MessageReceived { .. })]
    ));
    assert!(texts(&celina, &ania).contains(&"Jesteśmy przy schronisku".to_string()));
    // Bartek nic nie przeczytał: nie ma tej wiadomości w żadnej rozmowie.
    for c in bartek.core.contacts().unwrap() {
        assert!(bartek
            .core
            .messages(c.id)
            .unwrap()
            .iter()
            .all(|m| m.text != "Jesteśmy przy schronisku"));
    }

    // Potwierdzenie wraca tą samą drogą: Celina → Bartek → Ania.
    fail_once(&mut celina, t + 31 * MIN);
    assert_eq!(
        link(&mut celina, &mut bartek, t + 32 * MIN),
        vec![MeshOutcome::Relaying]
    );
    let back = link(&mut bartek, &mut ania, t + 40 * MIN);
    assert!(matches!(
        back[..],
        [MeshOutcome::Delivered(Event::Delivered { .. })]
    ));
    let m = ania
        .core
        .messages(celina_in_a)
        .unwrap()
        .into_iter()
        .find(|m| m.id == id)
        .unwrap();
    assert_eq!(m.status, MessageStatus::Delivered);

    // Ta sama ramka później przez internet — bez duplikatu w rozmowie.
    let before = texts(&celina, &ania).len();
    settle(&mut ania, &mut celina, t + 50 * MIN);
    assert_eq!(texts(&celina, &ania).len(), before);
}

#[test]
fn relay_sees_neither_sender_nor_recipient_and_only_volunteers_relay() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let mut celina = Phone::new("Celina");
    pair(&mut ania, &mut celina);
    pair(&mut ania, &mut bartek);
    let celina_in_a = ania.id_of(&celina);
    ania.core.send_text(celina_in_a, "tajne", None, T0).unwrap();
    fail_once(&mut ania, T0);

    // Bartek nie włączył przekazywania — nic od Ani nie dostaje.
    assert!(link(&mut ania, &mut bartek, T0 + 1).is_empty());

    bartek.core.set_mesh_relay(true).unwrap();
    settle(&mut bartek, &mut ania, T0 + 2);
    let peer = ania.id_of(&bartek);
    let packets = ania.core.mesh_outgoing(peer, T0 + 3).unwrap();
    assert_eq!(packets.len(), 1);
    let bytes = &packets[0].1;
    // W pakiecie nie ma kluczy tożsamości nadawcy ani odbiorcy.
    for who in [&ania, &celina] {
        let key = who.core.identity_key();
        assert!(
            !bytes.windows(32).any(|w| w == key),
            "klucz widoczny w pakiecie"
        );
    }
    // Pośrednik po wyłączeniu opcji zapomina cudze pakiety i ich nie przyjmuje.
    let me = bartek.id_of(&ania);
    assert_eq!(
        bartek.core.mesh_receive(bytes, me, T0 + 4).unwrap(),
        MeshOutcome::Relaying
    );
    bartek.core.set_mesh_relay(false).unwrap();
    assert_eq!(bartek.core.mesh_carrying().unwrap(), 0);
    let mut copy = bytes.clone();
    copy[20] ^= 1; // inny identyfikator — nie duplikat
    assert_eq!(
        bartek.core.mesh_receive(&copy, me, T0 + 5).unwrap(),
        MeshOutcome::Dropped
    );
    // Śmieci i pakiety po terminie są odrzucane.
    assert_eq!(
        bartek.core.mesh_receive(&[1, 2, 3], me, T0).unwrap(),
        MeshOutcome::Dropped
    );
    bartek.core.set_mesh_relay(true).unwrap();
    assert_eq!(
        bartek
            .core
            .mesh_receive(bytes, me, T0 + 2 * MESH_TTL_MS)
            .unwrap(),
        MeshOutcome::Dropped
    );
}

#[test]
fn at_most_three_hops() {
    let mut a = Phone::new("Ania");
    let mut r1 = Phone::new("Rafal");
    let mut r2 = Phone::new("Roza");
    let mut r3 = Phone::new("Rysiek");
    let mut c = Phone::new("Celina");
    pair(&mut a, &mut c);
    pair(&mut a, &mut r1);
    pair(&mut r1, &mut r2);
    pair(&mut r2, &mut r3);
    pair(&mut r2, &mut c);
    pair(&mut r3, &mut c);
    for r in [&mut r1, &mut r2, &mut r3] {
        r.core.set_mesh_relay(true).unwrap();
    }
    settle(&mut r1, &mut a, T0);
    settle(&mut r1, &mut r2, T0);
    settle(&mut r2, &mut r3, T0);
    settle(&mut r2, &mut c, T0);
    settle(&mut r3, &mut c, T0);

    let ca = a.id_of(&c);
    a.core.send_text(ca, "daleko", None, T0 + MIN).unwrap();
    fail_once(&mut a, T0 + MIN);
    let t = T0 + 2 * MIN;
    assert_eq!(link(&mut a, &mut r1, t), vec![MeshOutcome::Relaying]); // 1. przeskok
    assert_eq!(link(&mut r1, &mut r2, t), vec![MeshOutcome::Relaying]); // 2.
                                                                        // Trzeci przeskok kończy drogę: do odbiorcy tak, do kolejnego pośrednika nie.
    assert_eq!(link(&mut r2, &mut r3, t), vec![MeshOutcome::Dropped]);
    assert_eq!(r3.core.mesh_carrying().unwrap(), 0);
    let delivered = link(&mut r2, &mut c, t);
    assert!(matches!(
        delivered[..],
        [MeshOutcome::Delivered(Event::MessageReceived { .. })]
    ));
    assert!(texts(&c, &a).contains(&"daleko".to_string()));
}

#[test]
fn without_internet_frames_go_to_mesh_after_a_minute() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let mut celina = Phone::new("Celina");
    pair(&mut ania, &mut celina);
    pair(&mut ania, &mut bartek);
    bartek.core.set_mesh_relay(true).unwrap();
    settle(&mut bartek, &mut ania, T0);
    let celina_in_a = ania.id_of(&celina);
    ania.core
        .send_text(celina_in_a, "bez sieci", None, T0 + MIN)
        .unwrap();
    // Tor nie działa — żadnej próby wprost. Po chwili jeszcze czekamy…
    assert!(link(&mut ania, &mut bartek, T0 + MIN + 30_000).is_empty());
    // …po minucie pakiet jedzie z pośrednikiem.
    assert_eq!(
        link(&mut ania, &mut bartek, T0 + 2 * MIN + 1),
        vec![MeshOutcome::Relaying]
    );
}
