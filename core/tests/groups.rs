//! Czaty grupowe (US-8.1–8.3): kilka telefonów w symulowanej sieci.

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

    fn take_events(&mut self, i: usize) -> Vec<Event> {
        std::mem::take(&mut self.events[i])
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

const ANIA: usize = 0;
const BARTEK: usize = 1;
const CELINA: usize = 2;

/// Ania zna Bartka i Celinę; oni nie znają się nawzajem.
fn three_strangers() -> (Net, ContactId, ContactId) {
    let mut net = Net::new(&["Ania", "Bartek", "Celina"]);
    let (b, _) = net.pair(ANIA, BARTEK);
    let (c, _) = net.pair(ANIA, CELINA);
    (net, b, c)
}

fn make_group(net: &mut Net, b: ContactId, c: ContactId) -> GroupId {
    let now = net.now;
    let g = net.p(ANIA).create_group("Wycieczka", &[b, c], now).unwrap();
    net.settle();
    g
}

#[test]
fn strangers_are_introduced_and_talk() {
    let (mut net, b, c) = three_strangers();
    let g = make_group(&mut net, b, c);

    for i in [BARTEK, CELINA] {
        let group = only_group(net.p(i));
        assert_eq!(group.id, g);
        assert_eq!(group.name, "Wycieczka");
        assert_eq!(group.member_count, 3);
        assert!(!group.i_am_admin && !group.left);
        assert!(net
            .take_events(i)
            .contains(&Event::GroupChanged { group_id: g }));
    }
    assert!(only_group(net.p(ANIA)).i_am_admin);

    // Bartek widzi Celinę jako członka grupy, połączonego, ale nie jako kontakt.
    let members = net.p(BARTEK).group_members(&g).unwrap();
    assert_eq!(members.len(), 2);
    assert_eq!(members[0].name, "Ania");
    assert!(members[0].admin && members[0].is_contact);
    assert_eq!(members[1].name, "Celina");
    assert!(!members[1].admin && !members[1].is_contact && !members[1].verified);
    assert!(members[1].connected, "sesja Bartek–Celina powinna powstać");
    assert_eq!(net.p(BARTEK).contacts().unwrap().len(), 1);
    // Numer bezpieczeństwa z członkiem grupy można porównać jak z kontaktem.
    let celina_at_bartek = members[1].contact_id;
    assert_eq!(
        net.p(BARTEK).safety_number(celina_at_bartek).unwrap().len(),
        net.p(ANIA).safety_number(c).unwrap().len()
    );

    // Bartek pisze — dociera do Ani i Celiny, a Bartek widzi „2 z 2”.
    let now = net.now;
    let id = net
        .p(BARTEK)
        .send_group_text(&g, "Kto bierze namiot?", None, now)
        .unwrap();
    let mine = net.p(BARTEK).group_messages(&g).unwrap();
    let mine = mine.iter().find(|m| m.id == id).unwrap();
    assert_eq!(mine.status, MessageStatus::Pending);
    assert_eq!(
        mine.deliveries,
        Some(Deliveries {
            delivered: 0,
            total: 2
        })
    );
    net.settle();
    for i in [ANIA, CELINA] {
        assert_eq!(group_texts(net.p(i), &g), ["Kto bierze namiot?"]);
        let m = net
            .p(i)
            .group_messages(&g)
            .unwrap()
            .into_iter()
            .find(|m| m.id == id)
            .unwrap();
        assert!(!m.outgoing && m.group_id == Some(g));
        assert_eq!(m.status, MessageStatus::Delivered);
        assert_eq!(net.p(i).group_unread(&g).unwrap(), 1);
        assert!(net.take_events(i).iter().any(|e| matches!(
            e,
            Event::GroupMessageReceived { group_id, message_id, .. }
                if *group_id == g && *message_id == id
        )));
    }
    let mine = net.p(BARTEK).group_messages(&g).unwrap();
    let mine = mine.iter().find(|m| m.id == id).unwrap();
    assert_eq!(mine.status, MessageStatus::Delivered);
    assert_eq!(
        mine.deliveries,
        Some(Deliveries {
            delivered: 2,
            total: 2
        })
    );
    let who = net.p(BARTEK).group_message_deliveries(&id).unwrap();
    assert!(who.iter().all(|d| d.delivered));

    // Odpowiedź Celiny; wiadomości grupowe nie trafiają do rozmów 1:1.
    let now = net.now;
    net.p(CELINA)
        .send_group_text(&g, "Ja!", Some(id), now)
        .unwrap();
    net.settle();
    assert_eq!(
        group_texts(net.p(BARTEK), &g),
        ["Kto bierze namiot?", "Ja!"]
    );
    let reply = net.p(ANIA).group_messages(&g).unwrap();
    assert_eq!(reply.last().unwrap().reply_to, Some(id));
    assert_eq!(reply.last().unwrap().contact_id, c);
    assert!(net.p(ANIA).messages(b).unwrap().is_empty());

    net.p(ANIA).mark_group_read(&g).unwrap();
    assert_eq!(net.p(ANIA).group_unread(&g).unwrap(), 0);

    // Wyszukiwanie obejmuje grupy.
    let hits = net.p(ANIA).search("namiot", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].group_id, Some(g));
    assert_eq!(hits[0].contact_id, b);
}

#[test]
fn message_waits_for_new_member_session() {
    let (mut net, b, c) = three_strangers();
    let now = net.now;
    let g = net.p(ANIA).create_group("Szybcy", &[b, c], now).unwrap();
    // Tylko Bartek dostaje grupę i od razu pisze — sesji z Celiną jeszcze nie ma.
    let frames = net.p(ANIA).due_frames(now).unwrap();
    let bartek_onion = net.phones[BARTEK].onion.clone();
    for f in frames {
        if f.onion == bartek_onion {
            net.phones[BARTEK]
                .core
                .receive_frame(&f.bytes, now)
                .unwrap();
            net.p(ANIA).frame_sent(f.outbox_id, now).unwrap();
        }
    }
    let id = net
        .p(BARTEK)
        .send_group_text(&g, "Pierwszy!", None, now)
        .unwrap();
    let mine = net.p(BARTEK).group_messages(&g).unwrap();
    let m = mine.iter().find(|m| m.id == id).unwrap();
    assert_eq!(m.deliveries.unwrap().total, 2);

    net.settle();
    assert_eq!(group_texts(net.p(CELINA), &g), ["Pierwszy!"]);
    assert_eq!(group_texts(net.p(ANIA), &g), ["Pierwszy!"]);
    let mine = net.p(BARTEK).group_messages(&g).unwrap();
    let m = mine.iter().find(|m| m.id == id).unwrap();
    assert_eq!(m.status, MessageStatus::Delivered);
    assert_eq!(m.deliveries.unwrap().delivered, 2);
}

#[test]
fn admin_manages_members_and_name() {
    let mut net = Net::new(&["Ania", "Bartek", "Celina", "Darek"]);
    let (b, _) = net.pair(ANIA, BARTEK);
    let (c, _) = net.pair(ANIA, CELINA);
    let (d, _) = net.pair(ANIA, 3);
    let g = make_group(&mut net, b, c);

    // Tylko administrator zmienia grupę.
    let now = net.now;
    assert!(matches!(
        net.p(BARTEK).rename_group(&g, "Moja", now),
        Err(Error::InvalidGroup(_))
    ));

    net.p(ANIA).rename_group(&g, "Góry 2027", now).unwrap();
    net.p(ANIA).add_group_members(&g, &[d], now).unwrap();
    net.settle();
    for i in [BARTEK, CELINA, 3] {
        let group = only_group(net.p(i));
        assert_eq!(group.name, "Góry 2027");
        assert_eq!(group.member_count, 4);
    }
    let system: Vec<String> = net
        .p(BARTEK)
        .group_messages(&g)
        .unwrap()
        .into_iter()
        .filter(|m| m.system)
        .map(|m| prometh_core::render_notice(&m.text, prometh_core::Lang::Pl))
        .collect();
    assert_eq!(
        system,
        [
            "Ania dodaje cię do grupy",
            "Ania zmienia nazwę grupy na „Góry 2027”",
            "Ania dodaje: Darek"
        ]
    );

    // Bartek zostaje administratorem i usuwa Celinę.
    let now = net.now;
    net.p(ANIA).set_group_admin(&g, b, true, now).unwrap();
    net.settle();
    assert!(only_group(net.p(BARTEK)).i_am_admin);
    let celina_at_bartek = net
        .p(BARTEK)
        .group_members(&g)
        .unwrap()
        .into_iter()
        .find(|m| m.name == "Celina")
        .unwrap()
        .contact_id;
    let now = net.now;
    net.p(BARTEK)
        .remove_group_member(&g, celina_at_bartek, now)
        .unwrap();
    net.settle();

    let celina = only_group(net.p(CELINA));
    assert!(celina.left);
    assert!(net
        .take_events(CELINA)
        .contains(&Event::GroupRemoved { group_id: g }));
    let now = net.now;
    assert!(net
        .p(CELINA)
        .send_group_text(&g, "halo?", None, now)
        .is_err());
    for i in [ANIA, 3] {
        assert_eq!(only_group(net.p(i)).member_count, 3);
    }

    // Wiadomość po usunięciu nie trafia do Celiny.
    let now = net.now;
    let id = net
        .p(ANIA)
        .send_group_text(&g, "Już we trójkę", None, now)
        .unwrap();
    net.settle();
    assert_eq!(group_texts(net.p(3), &g), ["Już we trójkę"]);
    assert!(group_texts(net.p(CELINA), &g).is_empty());
    let mine = net.p(ANIA).group_messages(&g).unwrap();
    let m = mine.iter().find(|m| m.id == id).unwrap();
    assert_eq!(m.deliveries.unwrap().total, 2);
}

#[test]
fn last_admin_leaves_and_someone_takes_over() {
    let (mut net, b, c) = three_strangers();
    let g = make_group(&mut net, b, c);

    let now = net.now;
    net.p(ANIA).leave_group(&g, now).unwrap();
    net.settle();
    assert!(only_group(net.p(ANIA)).left);

    // Bartek i Celina zgodnie wybierają tego samego administratora.
    let bartek_admin = only_group(net.p(BARTEK)).i_am_admin;
    let celina_admin = only_group(net.p(CELINA)).i_am_admin;
    assert!(bartek_admin ^ celina_admin, "dokładnie jeden administrator");
    for i in [BARTEK, CELINA] {
        let members = net.p(i).group_members(&g).unwrap();
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].admin, !only_group(net.p(i)).i_am_admin);
        assert!(group_texts(net.p(i), &g).is_empty());
        let system = net.p(i).group_messages(&g).unwrap();
        assert_eq!(
            prometh_core::render_notice(&system.last().unwrap().text, prometh_core::Lang::Pl),
            "Ania opuszcza grupę"
        );
        assert_eq!(
            prometh_core::render_notice(&system.last().unwrap().text, prometh_core::Lang::En),
            "Ania left the group"
        );
    }

    // Nowy administrator może zmieniać grupę, a rozmowa trwa.
    let admin = if bartek_admin { BARTEK } else { CELINA };
    let other = if bartek_admin { CELINA } else { BARTEK };
    let now = net.now;
    net.p(admin).rename_group(&g, "Bez Ani", now).unwrap();
    net.p(other)
        .send_group_text(&g, "Szkoda", None, now)
        .unwrap();
    net.settle();
    assert_eq!(only_group(net.p(other)).name, "Bez Ani");
    assert_eq!(group_texts(net.p(admin), &g), ["Szkoda"]);
    assert!(group_texts(net.p(ANIA), &g).is_empty());
}

#[test]
fn demoted_admin_changes_are_rejected_and_state_converges() {
    let (mut net, b, c) = three_strangers();
    let g = make_group(&mut net, b, c);
    let now = net.now;
    net.p(ANIA).set_group_admin(&g, b, true, now).unwrap();
    net.settle();
    assert!(only_group(net.p(BARTEK)).i_am_admin);

    // Ania odbiera Bartkowi uprawnienia, gdy Bartek jest poza zasięgiem…
    net.offline = vec![BARTEK];
    let now = net.now;
    net.p(ANIA).set_group_admin(&g, b, false, now).unwrap();
    net.settle();
    // …a Bartek w tym czasie dwa razy zmienia nazwę (nie wie o zmianie).
    net.offline = vec![ANIA, CELINA];
    let now = net.now;
    net.p(BARTEK).rename_group(&g, "Bartka", now).unwrap();
    net.p(BARTEK).rename_group(&g, "Bartka 2", now).unwrap();
    net.settle();

    net.offline.clear();
    net.settle();
    // Ania i Celina odrzucają zmiany Bartka; Bartek przyjmuje stan Ani.
    for i in [ANIA, BARTEK, CELINA] {
        assert_eq!(only_group(net.p(i)).name, "Wycieczka", "telefon {i}");
    }
    assert!(!only_group(net.p(BARTEK)).i_am_admin);
    assert!(net
        .take_events(CELINA)
        .iter()
        .any(|e| matches!(e, Event::Rejected(RejectReason::ProtocolViolation))));
    // Kolejna zmiana Ani dociera do wszystkich.
    let now = net.now;
    net.p(ANIA).rename_group(&g, "Zgoda", now).unwrap();
    net.settle();
    for i in [ANIA, BARTEK, CELINA] {
        assert_eq!(only_group(net.p(i)).name, "Zgoda");
    }
    assert!(net.p(BARTEK).rename_group(&g, "Nie", now).is_err());
}

#[test]
fn group_member_can_become_contact() {
    let (mut net, b, c) = three_strangers();
    let g = make_group(&mut net, b, c);

    // Celina skanuje kod QR Bartka.
    let now = net.now;
    let qr = net
        .p(BARTEK)
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now)
        .unwrap();
    let bartek_at_celina = net.p(CELINA).accept_invite(&qr, now).unwrap();
    net.settle();

    let events = net.take_events(BARTEK);
    let added = events.iter().find_map(|e| match e {
        Event::ContactAdded { contact_id } => Some(*contact_id),
        _ => None,
    });
    let celina_at_bartek = added.expect("Bartek dostaje Celinę jako kontakt");
    let contact = net.p(BARTEK).contact(celina_at_bartek).unwrap();
    assert_eq!(contact.state, ContactState::Active);
    assert!(contact.verified);
    assert_eq!(net.p(BARTEK).contacts().unwrap().len(), 2);
    assert_eq!(
        net.p(CELINA).contact(bartek_at_celina).unwrap().state,
        ContactState::Active
    );
    assert!(!net
        .take_events(CELINA)
        .iter()
        .any(|e| matches!(e, Event::ContactChangedDevice { .. })),);

    // Rozmowa 1:1 i grupa działają dalej.
    let now = net.now;
    net.p(CELINA)
        .send_text(bartek_at_celina, "Cześć prywatnie", None, now)
        .unwrap();
    net.p(CELINA)
        .send_group_text(&g, "Cześć wszystkim", None, now)
        .unwrap();
    net.settle();
    let private: Vec<String> = net
        .p(BARTEK)
        .messages(celina_at_bartek)
        .unwrap()
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert_eq!(private, ["Cześć prywatnie"]);
    assert_eq!(group_texts(net.p(BARTEK), &g), ["Cześć wszystkim"]);
    assert_eq!(group_texts(net.p(ANIA), &g), ["Cześć wszystkim"]);
}

#[test]
fn deleting_contact_keeps_them_in_group() {
    let (mut net, b, c) = three_strangers();
    let g = make_group(&mut net, b, c);
    let now = net.now;
    net.p(ANIA).send_text(b, "prywatnie", None, now).unwrap();
    net.p(BARTEK)
        .send_group_text(&g, "w grupie", None, now)
        .unwrap();
    net.settle();

    net.p(ANIA).delete_contact(b, false).unwrap();
    assert_eq!(net.p(ANIA).contacts().unwrap().len(), 1);
    assert!(net.p(ANIA).messages(b).unwrap().is_empty());
    assert_eq!(group_texts(net.p(ANIA), &g), ["w grupie"]);
    let member = net.p(ANIA).group_members(&g).unwrap();
    assert!(member.iter().any(|m| m.contact_id == b && !m.is_contact));

    // Grupa działa dalej w obie strony.
    let now = net.now;
    net.p(ANIA)
        .send_group_text(&g, "nadal tu", None, now)
        .unwrap();
    net.settle();
    assert_eq!(group_texts(net.p(BARTEK), &g), ["w grupie", "nadal tu"]);
}

#[test]
fn backup_skips_groups() {
    let (mut net, b, c) = three_strangers();
    let g = make_group(&mut net, b, c);
    let now = net.now;
    net.p(BARTEK)
        .send_group_text(&g, "tajne plany", None, now)
        .unwrap();
    net.settle();

    let backup = net
        .p(BARTEK)
        .export_backup("kotek-ma-12-znaków", vec![], now)
        .unwrap();
    let dir = TempDir::new().unwrap();
    let (restored, _) = Prometh::restore_backup(
        dir.path().join("r.db"),
        &[2; 32],
        &backup,
        "kotek-ma-12-znaków",
        now,
    )
    .unwrap();
    assert!(restored.groups().unwrap().is_empty());
    // Tylko Ania — Celina była członkiem grupy, nie kontaktem.
    let contacts = restored.contacts().unwrap();
    assert_eq!(contacts.len(), 1);
    assert_eq!(contacts[0].name, "Ania");
}

#[test]
fn group_limits() {
    let (mut net, b, _) = three_strangers();
    let now = net.now;
    assert!(net.p(ANIA).create_group("Pusta", &[], now).is_err());
    assert!(net.p(ANIA).create_group("", &[b], now).is_err());
    assert!(net.p(ANIA).create_group("Ok", &[999], now).is_err());
    let g = net.p(ANIA).create_group("Ok", &[b, b], now).unwrap();
    assert_eq!(net.p(ANIA).group(&g).unwrap().member_count, 2);
    assert!(net.p(ANIA).send_group_text(&g, "  ", None, now).is_err());
    assert!(matches!(
        net.p(ANIA).group(&[0; 16]),
        Err(Error::GroupNotFound)
    ));
    // Usunięcie grupy kasuje historię.
    net.p(ANIA).send_group_text(&g, "hej", None, now).unwrap();
    net.p(ANIA).delete_group(&g, now).unwrap();
    assert!(net.p(ANIA).groups().unwrap().is_empty());
    assert!(net.p(ANIA).search("hej", 10).unwrap().is_empty());
}
