//! Łącze lokalne (Bluetooth, Wi-Fi) na symulowanym strumieniu: parowanie
//! i rozmowa bez internetu, wybór drogi, wizytówki osób w pobliżu.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use prometh_core::{
    ContactState, Event, InviteKind, MessageStatus, Prometh, Route, QR_INVITE_TTL_MS,
};
use prometh_net::{
    now_ms, BoxStream, CardSink, ConnectFuture, Connector, Engine, LinkMode, Listener, NearbyPeer,
    NetStatus, SharedCore,
};
use tempfile::TempDir;

#[derive(Default)]
struct Recorder {
    events: Mutex<Vec<Event>>,
    nearby: Mutex<Vec<NearbyPeer>>,
    cards: Mutex<Vec<String>>,
}

impl Listener for Recorder {
    fn on_event(&self, e: Event) {
        self.events.lock().unwrap().push(e);
    }
    fn on_status(&self, _: NetStatus) {}
    fn on_nearby(&self, peers: Vec<NearbyPeer>) {
        *self.nearby.lock().unwrap() = peers;
    }
}

impl CardSink for Recorder {
    fn on_card(&self, card: String) {
        self.cards.lock().unwrap().push(card);
    }
}

struct Node {
    core: SharedCore,
    engine: Arc<Engine>,
    rec: Arc<Recorder>,
    _dir: TempDir,
}

impl Node {
    fn new(name: &str) -> Node {
        let dir = TempDir::new().unwrap();
        let mut p = Prometh::open(dir.path().join("p.db"), &[9; 32]).unwrap();
        p.set_profile(name, &format!("{}.onion", name.to_lowercase()))
            .unwrap();
        let core: SharedCore = Arc::new(Mutex::new(p));
        let rec = Arc::new(Recorder::default());
        let engine = Engine::new(core.clone(), rec.clone());
        Node {
            core,
            engine,
            rec,
            _dir: dir,
        }
    }

    fn core(&self) -> std::sync::MutexGuard<'_, Prometh> {
        self.core.lock().unwrap()
    }
}

/// Łącze między dwoma telefonami: `a` łączy się (rozpoznał `b`), `b` przyjmuje.
fn link(a: &Node, b: &Node, route: Route, mode: LinkMode) -> tokio::task::JoinHandle<()> {
    let (sa, sb) = tokio::io::duplex(64 * 1024);
    let ea = a.engine.clone();
    let ra: Arc<dyn CardSink> = a.rec.clone();
    let eb = b.engine.clone();
    let rb: Arc<dyn CardSink> = b.rec.clone();
    tokio::spawn(async move {
        let _ = eb.run_link(sb, route, LinkMode::Accept, rb).await;
    });
    tokio::spawn(async move {
        let _ = ea.run_link(sa, route, mode, ra).await;
    })
}

async fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("nie doczekano się: {what}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pairing_and_chat_without_internet() {
    let ania = Node::new("Ania");
    let bartek = Node::new("Bartek");

    // Kod QR pokazany na festiwalu; Tora nie ma.
    let qr = ania
        .core()
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now_ms())
        .unwrap();
    let ania_id = bartek.core().accept_invite(&qr, now_ms()).unwrap();
    // Bartek rozpoznaje Anię w pobliżu dzięki kluczowi z zaproszenia.
    let token = ania.core().nearby_token(now_ms()).unwrap();
    assert_eq!(
        bartek.core().match_nearby_token(&token, now_ms()).unwrap(),
        Some(ania_id)
    );

    let l = link(&bartek, &ania, Route::Bluetooth, LinkMode::Contact);
    wait_until("parowanie przez Bluetooth", || {
        bartek.core().contact(ania_id).unwrap().state == ContactState::Active
    })
    .await;
    let bartek_id = ania.core().contacts().unwrap()[0].id;
    assert!(ania.core().contact(bartek_id).unwrap().verified);
    wait_until("oboje widzą się w pobliżu", || {
        ania.rec.nearby.lock().unwrap().len() == 1 && bartek.rec.nearby.lock().unwrap().len() == 1
    })
    .await;
    assert_eq!(
        ania.engine.nearby(),
        vec![NearbyPeer {
            contact_id: bartek_id,
            route: Route::Bluetooth
        }]
    );

    // Rozmowa w obie strony tym samym łączem, z potwierdzeniami.
    let id = bartek
        .core()
        .send_text(ania_id, "Gdzie jesteś?", None, now_ms())
        .unwrap();
    bartek.engine.request_flush();
    wait_until("dostarczenie", || {
        bartek
            .core()
            .messages(ania_id)
            .unwrap()
            .iter()
            .any(|m| m.id == id && m.status == MessageStatus::Delivered)
    })
    .await;
    let got = ania.core().messages(bartek_id).unwrap();
    assert_eq!(got[0].text, "Gdzie jesteś?");
    assert_eq!(got[0].route, Some(Route::Bluetooth));
    assert_eq!(
        bartek.core().messages(ania_id).unwrap()[0].route,
        Some(Route::Bluetooth)
    );

    // Seria wiadomości — więcej niż okno potwierdzeń.
    for i in 0..80 {
        ania.core()
            .send_text(bartek_id, &format!("pod sceną {i}"), None, now_ms())
            .unwrap();
    }
    ania.engine.request_flush();
    wait_until("80 wiadomości", || {
        bartek.core().messages(ania_id).unwrap().len() == 81
    })
    .await;
    let texts: Vec<String> = bartek
        .core()
        .messages(ania_id)
        .unwrap()
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert_eq!(texts[1], "pod sceną 0");
    assert_eq!(texts[80], "pod sceną 79");

    // Telefon się oddala — kontakt znika z „w pobliżu”.
    l.abort();
    wait_until("rozłączenie", || {
        ania.rec.nearby.lock().unwrap().is_empty() && bartek.rec.nearby.lock().unwrap().is_empty()
    })
    .await;
}

/// Tor, który tylko liczy połączenia i nigdy nie łączy.
#[derive(Default)]
struct CountingTor(AtomicUsize);

impl Connector for CountingTor {
    fn connect<'a>(&'a self, _onion: &'a str) -> ConnectFuture<'a> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err::<BoxStream, _>(io::ErrorKind::ConnectionRefused.into()) })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nearby_contact_skips_tor_and_falls_back_when_gone() {
    let ania = Node::new("Ania");
    let bartek = Node::new("Bartek");
    let qr = ania
        .core()
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now_ms())
        .unwrap();
    let ania_id = bartek.core().accept_invite(&qr, now_ms()).unwrap();
    let l = link(&bartek, &ania, Route::Wifi, LinkMode::Contact);
    wait_until("parowanie przez Wi-Fi", || {
        bartek.core().contact(ania_id).unwrap().state == ContactState::Active
    })
    .await;

    // Wiadomość do kontaktu obok nie idzie przez Tor (US-5.2).
    let tor = CountingTor::default();
    bartek
        .core()
        .send_text(ania_id, "obok", None, now_ms())
        .unwrap();
    assert_eq!(bartek.engine.flush_once(&tor).await, 0);
    assert_eq!(tor.0.load(Ordering::SeqCst), 0);
    bartek.engine.request_flush();
    wait_until("dostarczenie przez Wi-Fi", || {
        bartek.core().messages(ania_id).unwrap()[0].route == Some(Route::Wifi)
    })
    .await;

    // Łącze zniknęło — następna wiadomość próbuje drogi przez Tor.
    l.abort();
    wait_until("rozłączenie", || bartek.engine.nearby().is_empty()).await;
    bartek
        .core()
        .send_text(ania_id, "już daleko", None, now_ms())
        .unwrap();
    bartek.engine.flush_once(&tor).await;
    // Jedna wysyłka = do dwóch prób połączenia.
    assert_eq!(tor.0.load(Ordering::SeqCst), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn strangers_and_blocked_get_no_answer() {
    let ania = Node::new("Ania");
    let obcy = Node::new("Obcy");
    // Obcy łączy się z Anią, która nie ma otwartych zaproszeń.
    let (sa, sb) = tokio::io::duplex(4096);
    let e = ania.engine.clone();
    let r: Arc<dyn CardSink> = ania.rec.clone();
    let acceptor =
        tokio::spawn(async move { e.run_link(sb, Route::Bluetooth, LinkMode::Accept, r).await });
    let e = obcy.engine.clone();
    let r: Arc<dyn CardSink> = obcy.rec.clone();
    let res = e.run_link(sa, Route::Bluetooth, LinkMode::Contact, r).await;
    assert!(res.is_err(), "obcy nie powinien dostać odpowiedzi");
    assert!(acceptor.await.unwrap().is_ok());
    assert!(ania.engine.nearby().is_empty());

    // Zablokowany kontakt też nie.
    let bartek = Node::new("Bartek");
    let qr = ania
        .core()
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now_ms())
        .unwrap();
    let ania_id = bartek.core().accept_invite(&qr, now_ms()).unwrap();
    let l = link(&bartek, &ania, Route::Bluetooth, LinkMode::Contact);
    wait_until("parowanie", || {
        bartek.core().contact(ania_id).unwrap().state == ContactState::Active
    })
    .await;
    l.abort();
    wait_until("rozłączenie", || ania.engine.nearby().is_empty()).await;
    let bartek_id = ania.core().contacts().unwrap()[0].id;
    ania.core().block_contact(bartek_id).unwrap();
    let (sa, sb) = tokio::io::duplex(4096);
    let e = ania.engine.clone();
    let r: Arc<dyn CardSink> = ania.rec.clone();
    tokio::spawn(async move { e.run_link(sb, Route::Bluetooth, LinkMode::Accept, r).await });
    let e = bartek.engine.clone();
    let r: Arc<dyn CardSink> = bartek.rec.clone();
    assert!(e
        .run_link(sa, Route::Bluetooth, LinkMode::Contact, r)
        .await
        .is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cards_are_exchanged_only_when_both_are_visible() {
    let ania = Node::new("Ania");
    let kasia = Node::new("Kasia");
    let kasia_card = kasia.core().nearby_card(now_ms()).unwrap();
    kasia.engine.set_visible_card(Some(kasia_card.clone()));

    // Ania niewidoczna — Kasia nic nie dostaje, Ania nic nie zbiera.
    link(&kasia, &ania, Route::Bluetooth, LinkMode::Card)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(kasia.rec.cards.lock().unwrap().is_empty());
    assert!(ania.rec.cards.lock().unwrap().is_empty());

    // Obie widoczne — wymieniają wizytówki.
    let ania_card = ania.core().nearby_card(now_ms()).unwrap();
    ania.engine.set_visible_card(Some(ania_card.clone()));
    link(&kasia, &ania, Route::Bluetooth, LinkMode::Card)
        .await
        .unwrap();
    wait_until("wizytówki", || {
        !kasia.rec.cards.lock().unwrap().is_empty() && !ania.rec.cards.lock().unwrap().is_empty()
    })
    .await;
    assert_eq!(kasia.rec.cards.lock().unwrap()[0], ania_card);
    assert_eq!(ania.rec.cards.lock().unwrap()[0], kasia_card);

    // Kasia dodaje Anię z wizytówki; prośba dociera łączem, Ania ją akceptuje.
    let ania_id = kasia.core().accept_invite(&ania_card, now_ms()).unwrap();
    let l = link(&kasia, &ania, Route::Bluetooth, LinkMode::Contact);
    wait_until("prośba o kontakt", || {
        ania.rec
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, Event::ContactRequest { .. }))
    })
    .await;
    let kasia_id = ania.core().contacts().unwrap()[0].id;
    assert_eq!(
        ania.core().contact(kasia_id).unwrap().state,
        ContactState::PendingApproval
    );
    ania.core().approve_contact(kasia_id, now_ms()).unwrap();
    ania.engine.request_flush();
    wait_until("akceptacja", || {
        kasia.core().contact(ania_id).unwrap().state == ContactState::Active
    })
    .await;
    assert_eq!(
        ania.core().safety_number(kasia_id).unwrap(),
        kasia.core().safety_number(ania_id).unwrap()
    );
    l.abort();
}

/// Parowanie i wymiana kluczy „przez internet” (bez łączy) — przygotowanie testu.
fn pair_direct(a: &Node, b: &Node) {
    let qr = a
        .core()
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now_ms())
        .unwrap();
    b.core().accept_invite(&qr, now_ms()).unwrap();
    settle_direct(a, b);
}

fn settle_direct(a: &Node, b: &Node) {
    let onion = |n: &Node| n.core().profile().unwrap().onion;
    for _ in 0..10 {
        let mut moved = 0;
        for (from, to) in [(a, b), (b, a)] {
            let target = onion(to);
            let frames = from.core().due_frames(now_ms()).unwrap();
            for f in frames.into_iter().filter(|f| f.onion == target) {
                to.core().receive_frame(&f.bytes, now_ms()).unwrap();
                from.core().frame_sent(f.outbox_id, now_ms()).unwrap();
                moved += 1;
            }
        }
        if moved == 0 {
            break;
        }
    }
}

/// Mesh (US-5.4): Ania → Bartek (przekazuje) → Celina, tylko łączami lokalnymi.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn message_hops_through_a_relay_over_local_links() {
    let ania = Node::new("Ania");
    let bartek = Node::new("Bartek");
    let celina = Node::new("Celina");
    pair_direct(&ania, &celina);
    pair_direct(&ania, &bartek);
    pair_direct(&bartek, &celina);
    bartek.core().set_mesh_relay(true).unwrap();
    settle_direct(&bartek, &ania);
    settle_direct(&bartek, &celina);

    let celina_in_a = ania
        .core()
        .contacts()
        .unwrap()
        .into_iter()
        .find(|c| c.name == "Celina")
        .unwrap()
        .id;
    ania.core()
        .send_text(celina_in_a, "Spotkajmy się przy bramie", None, now_ms())
        .unwrap();
    // Próba przez internet się nie udała (Tora nie ma).
    let frames = ania.core().due_frames(now_ms()).unwrap();
    for f in frames {
        ania.core().frame_failed(f.outbox_id, now_ms()).unwrap();
    }

    // Ania spotyka Bartka.
    let l1 = link(&ania, &bartek, Route::Bluetooth, LinkMode::Contact);
    wait_until("Bartek przewozi pakiet", || {
        bartek.core().mesh_carrying().unwrap() == 1
    })
    .await;
    l1.abort();

    // Bartek spotyka Celinę.
    let l2 = link(&bartek, &celina, Route::Wifi, LinkMode::Contact);
    let ania_in_c = celina
        .core()
        .contacts()
        .unwrap()
        .into_iter()
        .find(|c| c.name == "Ania")
        .unwrap()
        .id;
    wait_until("wiadomość u Celiny", || {
        celina
            .core()
            .messages(ania_in_c)
            .unwrap()
            .iter()
            .any(|m| m.text == "Spotkajmy się przy bramie" && m.route == Some(Route::Mesh))
    })
    .await;
    assert!(celina
        .rec
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, Event::MessageReceived { .. })));
    l2.abort();
}
