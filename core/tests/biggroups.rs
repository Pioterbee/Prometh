//! Duże grupy (US-8.4): klucze nadawcy (Megolm) i stan grupy w częściach.

use prometh_core::*;
use tempfile::TempDir;

const T0: i64 = 1_767_225_600_000;

struct Phone {
    core: Prometh,
    onion: String,
    _dir: TempDir,
}

impl Phone {
    fn new(name: &str) -> Phone {
        let dir = TempDir::new().unwrap();
        let mut core = Prometh::open(dir.path().join("p.db"), &[1; 32]).unwrap();
        let onion = format!("{}{}.onion", name.to_lowercase(), "q".repeat(50));
        core.set_profile(name, &onion).unwrap();
        Phone {
            core,
            onion,
            _dir: dir,
        }
    }
}

/// Symulowana sieć: wszystkie telefony zawsze osiągalne.
struct Net {
    phones: Vec<Phone>,
    now: i64,
    events: Vec<Vec<Event>>,
    /// Telefony bez zasięgu: ramki do nich czekają w kolejce nadawcy.
    offline: Vec<usize>,
}

impl Net {
    fn new(names: &[&str]) -> Net {
        Net {
            phones: names.iter().map(|n| Phone::new(n)).collect(),
            now: T0,
            events: vec![Vec::new(); names.len()],
            offline: Vec::new(),
        }
    }

    fn p(&mut self, i: usize) -> &mut Prometh {
        &mut self.phones[i].core
    }

    /// Jedna runda: każdy telefon wysyła swoje ramki. Zwraca liczbę ramek.
    fn round(&mut self) -> usize {
        let mut sent = 0;
        for i in 0..self.phones.len() {
            if self.offline.contains(&i) {
                continue;
            }
            let frames = self.phones[i].core.due_frames(self.now).unwrap();
            for f in frames {
                let to = self
                    .phones
                    .iter()
                    .position(|p| p.onion == f.onion)
                    .expect("adres w sieci");
                if self.offline.contains(&to) {
                    continue;
                }
                let e = self.phones[to]
                    .core
                    .receive_frame(&f.bytes, self.now)
                    .unwrap();
                self.events[to].push(e);
                self.phones[i]
                    .core
                    .frame_sent(f.outbox_id, self.now)
                    .unwrap();
                sent += 1;
            }
        }
        sent
    }

    /// Wymienia ramki, aż sieć ucichnie — także po ponowieniu próśb o sesję.
    fn settle(&mut self) {
        for _ in 0..4 {
            while self.round() > 0 {
                self.now += 1;
            }
            self.now += RENEWAL_RETRY_MS + 1;
        }
    }

    /// Para kontaktów przez kod QR. Zwraca (id b u a, id a u b).
    fn pair(&mut self, a: usize, b: usize) -> (ContactId, ContactId) {
        let now = self.now;
        let qr = self
            .p(a)
            .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now)
            .unwrap();
        let a_in_b = self.p(b).accept_invite(&qr, now).unwrap();
        self.settle();
        let b_in_a = self
            .p(a)
            .contacts()
            .unwrap()
            .into_iter()
            .find(|c| c.name == self.phones[b].core.profile().unwrap().name)
            .unwrap()
            .id;
        (b_in_a, a_in_b)
    }
}

fn group_texts(p: &Prometh, g: &GroupId) -> Vec<String> {
    p.group_messages(g)
        .unwrap()
        .into_iter()
        .filter(|m| !m.system)
        .map(|m| m.text)
        .collect()
}

fn only_group(p: &Prometh) -> Group {
    let gs = p.groups().unwrap();
    assert_eq!(gs.len(), 1, "{gs:?}");
    gs.into_iter().next().unwrap()
}

const ADMIN: usize = 0;
const B: usize = 1;
const C: usize = 2;
const D: usize = 3;
/// Liczba członków poza administratorem — więcej niż próg kluczy nadawcy.
const OTHERS: usize = SENDER_KEYS_FROM + 5;

/// Administrator i `OTHERS` kontaktów. Poza B, C i D wszyscy są potem bez
/// zasięgu — test sprawdza przepływ, a nie wymianę ze wszystkimi.
fn big_group() -> (Net, GroupId) {
    let names: Vec<String> = std::iter::once("Admin".to_string())
        .chain((1..=OTHERS).map(|i| format!("Osoba{i}")))
        .collect();
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let mut net = Net::new(&refs);
    let mut ids = Vec::new();
    for i in 1..=OTHERS {
        let (id, _) = net.pair(ADMIN, i);
        ids.push(id);
    }
    net.offline = (D + 1..=OTHERS).collect();
    let now = net.now;
    let g = net.p(ADMIN).create_group("Zlot", &ids, now).unwrap();
    net.settle();
    (net, g)
}

#[test]
fn large_group_uses_one_encryption_for_everyone() {
    assert_eq!(MAX_GROUP_MEMBERS, 500);
    let (mut net, g) = big_group();

    // Stan grupy dotarł w częściach — B zna wszystkich.
    for i in [B, C, D] {
        let group = only_group(net.p(i));
        assert_eq!(group.member_count as usize, OTHERS + 1);
        assert_eq!(net.p(i).group_members(&g).unwrap().len(), OTHERS);
    }

    // B pisze: klucz nadawcy do każdego połączonego członka, potem ta sama ramka.
    let now = net.now;
    let id = net
        .p(B)
        .send_group_text(&g, "Zbiórka o 9:00", None, now)
        .unwrap();
    let frames = net.p(B).due_frames(now).unwrap();
    let megolm: Vec<&OutgoingFrame> = frames.iter().filter(|f| f.bytes[3] == 0x20).collect();
    assert_eq!(megolm.len(), 3, "do Admina, C i D");
    assert!(
        megolm.iter().all(|f| f.bytes == megolm[0].bytes),
        "jedna wiadomość zaszyfrowana raz"
    );
    net.settle();
    for i in [ADMIN, C, D] {
        assert_eq!(group_texts(net.p(i), &g), ["Zbiórka o 9:00"]);
    }
    let mine = net
        .p(B)
        .group_messages(&g)
        .unwrap()
        .into_iter()
        .find(|m| m.id == id)
        .unwrap();
    assert_eq!(mine.deliveries.unwrap().delivered, 3);
    assert_eq!(mine.deliveries.unwrap().total as usize, OTHERS);

    // Druga wiadomość nie wysyła już klucza — tylko ramki Megolm.
    let now = net.now;
    net.p(B)
        .send_group_text(&g, "Weźcie latarki", None, now)
        .unwrap();
    let online: Vec<String> = [ADMIN, C, D]
        .iter()
        .map(|&i| net.phones[i].onion.clone())
        .collect();
    let frames: Vec<OutgoingFrame> = net
        .p(B)
        .due_frames(now)
        .unwrap()
        .into_iter()
        .filter(|f| online.contains(&f.onion))
        .collect();
    assert_eq!(frames.len(), 3, "jedna ramka na członka, bez klucza");
    assert!(frames.iter().all(|f| f.bytes[3] == 0x20));
    net.settle();
    assert_eq!(
        group_texts(net.p(C), &g),
        ["Zbiórka o 9:00", "Weźcie latarki"]
    );
}

#[test]
fn removed_member_cannot_read_new_messages() {
    let (mut net, g) = big_group();
    let now = net.now;
    net.p(B).send_group_text(&g, "pierwsza", None, now).unwrap();
    net.settle();
    assert_eq!(group_texts(net.p(D), &g), ["pierwsza"]);

    // Administrator usuwa D; B zaczyna nową sesję nadawcy.
    let d_id = net
        .p(ADMIN)
        .group_members(&g)
        .unwrap()
        .into_iter()
        .find(|m| m.name == "Osoba3")
        .unwrap()
        .contact_id;
    let now = net.now;
    net.p(ADMIN).remove_group_member(&g, d_id, now).unwrap();
    net.settle();
    assert!(only_group(net.p(D)).left);

    let now = net.now;
    net.p(B)
        .send_group_text(&g, "po usunięciu", None, now)
        .unwrap();
    let frames = net.p(B).due_frames(now).unwrap();
    let megolm = frames
        .iter()
        .find(|f| f.bytes[3] == 0x20)
        .expect("ramka Megolm")
        .bytes
        .clone();
    // Ta sama ramka podsunięta D: stary klucz nie wystarcza.
    let at_d = net.p(D).receive_frame(&megolm, now).unwrap();
    assert!(matches!(at_d, Event::Rejected(_)), "{at_d:?}");
    net.settle();
    assert_eq!(group_texts(net.p(C), &g), ["pierwsza", "po usunięciu"]);
    assert_eq!(group_texts(net.p(D), &g), ["pierwsza"]);
}
