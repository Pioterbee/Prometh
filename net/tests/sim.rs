//! Transport na symulowanej sieci: telefony łączą się kanałami w pamięci,
//! a adres `.onion` wskazuje silnik odbiorcy. Testuje cały przepływ
//! z prawdziwym protokołem przewodowym, bez Tora.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use prometh_core::{ContactState, Event, InviteKind, MessageStatus, Prometh, QR_INVITE_TTL_MS};
use prometh_net::{
    now_ms, BoxStream, ConnectFuture, Connector, Engine, Listener, NetStatus, SharedCore,
};
use tempfile::TempDir;

#[derive(Default)]
struct Recorder {
    events: Mutex<Vec<Event>>,
}

impl Listener for Recorder {
    fn on_event(&self, e: Event) {
        self.events.lock().unwrap().push(e);
    }
    fn on_status(&self, _: NetStatus) {}
}

/// Sieć w pamięci: adres → silnik. Adresy z `offline` nie odpowiadają.
#[derive(Default)]
struct SimNet {
    nodes: Mutex<HashMap<String, Arc<Engine>>>,
    offline: Mutex<Vec<String>>,
    /// Adresy, z którymi łączenie trwa w nieskończoność (utknięty obwód Tora).
    hanging: Mutex<Vec<String>>,
    /// Ile najbliższych prób łączenia z adresem ma się nie udać.
    flaky: Mutex<HashMap<String, usize>>,
}

struct SimConnector(Arc<SimNet>);

impl Connector for SimConnector {
    fn connect<'a>(&'a self, onion: &'a str) -> ConnectFuture<'a> {
        Box::pin(async move {
            if self.0.offline.lock().unwrap().iter().any(|o| o == onion) {
                return Err(io::ErrorKind::ConnectionRefused.into());
            }
            if self.0.hanging.lock().unwrap().iter().any(|o| o == onion) {
                std::future::pending::<()>().await;
            }
            if let Some(n) = self.0.flaky.lock().unwrap().get_mut(onion) {
                if *n > 0 {
                    *n -= 1;
                    return Err(io::ErrorKind::TimedOut.into());
                }
            }
            let engine = self
                .0
                .nodes
                .lock()
                .unwrap()
                .get(onion)
                .cloned()
                .ok_or(io::ErrorKind::NotFound)?;
            let (client, server) = tokio::io::duplex(64 * 1024);
            tokio::spawn(async move {
                let _ = engine.handle_incoming(server).await;
            });
            Ok(Box::new(client) as BoxStream)
        })
    }
}

struct Node {
    core: SharedCore,
    engine: Arc<Engine>,
    events: Arc<Recorder>,
    connector: SimConnector,
    _dir: TempDir,
}

impl Node {
    fn new(net: &Arc<SimNet>, name: &str) -> Node {
        let dir = TempDir::new().unwrap();
        let mut p = Prometh::open(dir.path().join("p.db"), &[name.len() as u8; 32]).unwrap();
        let onion = format!("{}.onion", name.to_lowercase());
        p.set_profile(name, &onion).unwrap();
        let core: SharedCore = Arc::new(Mutex::new(p));
        let events = Arc::new(Recorder::default());
        let engine = Engine::new(core.clone(), events.clone());
        net.nodes.lock().unwrap().insert(onion, engine.clone());
        Node {
            core,
            engine,
            events,
            connector: SimConnector(net.clone()),
            _dir: dir,
        }
    }

    async fn flush(&self) {
        self.engine.flush_once(&self.connector).await;
    }

    fn core(&self) -> std::sync::MutexGuard<'_, Prometh> {
        self.core.lock().unwrap()
    }
}

/// Para kontaktów: `inviter` pokazuje kod QR, `joiner` go skanuje.
/// Zwraca identyfikator zapraszającego u dołączającego.
async fn pair(_net: &Arc<SimNet>, inviter: &Node, joiner: &Node) -> prometh_core::ContactId {
    let qr = inviter
        .core()
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now_ms())
        .unwrap();
    let id = joiner.core().accept_invite(&qr, now_ms()).unwrap();
    settle(joiner, inviter).await;
    id
}

/// Kilka rund wysyłki po obu stronach (odpowiedzi, potwierdzenia).
async fn settle(a: &Node, b: &Node) {
    for _ in 0..4 {
        a.flush().await;
        b.flush().await;
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn pairing_and_conversation_over_wire_protocol() {
    let net = Arc::new(SimNet::default());
    let ania = Node::new(&net, "Ania");
    let bartek = Node::new(&net, "Bartek");

    let qr = ania
        .core()
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now_ms())
        .unwrap();
    let ania_id = bartek.core().accept_invite(&qr, now_ms()).unwrap();
    settle(&bartek, &ania).await;

    assert_eq!(
        bartek.core().contact(ania_id).unwrap().state,
        ContactState::Active
    );
    let bartek_id = ania.core().contacts().unwrap()[0].id;
    assert!(ania
        .events
        .events
        .lock()
        .unwrap()
        .contains(&Event::ContactAdded {
            contact_id: bartek_id
        }));

    let mid = bartek
        .core()
        .send_text(ania_id, "Cześć przez sieć!", None, now_ms())
        .unwrap();
    settle(&bartek, &ania).await;

    assert_eq!(
        ania.core().messages(bartek_id).unwrap()[0].text,
        "Cześć przez sieć!"
    );
    assert_eq!(
        bartek.core().messages(ania_id).unwrap()[0].status,
        MessageStatus::Delivered
    );
    assert!(ania
        .events
        .events
        .lock()
        .unwrap()
        .contains(&Event::MessageReceived {
            contact_id: bartek_id,
            message_id: mid
        }));
    // Kolejki puste po obu stronach.
    assert!(ania
        .core()
        .due_frames(now_ms() + 3_600_000)
        .unwrap()
        .is_empty());
    assert!(bartek
        .core()
        .due_frames(now_ms() + 3_600_000)
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn offline_recipient_gets_messages_after_coming_back() {
    let net = Arc::new(SimNet::default());
    let ania = Node::new(&net, "Ania");
    let bartek = Node::new(&net, "Bartek");
    let qr = ania
        .core()
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now_ms())
        .unwrap();
    let ania_id = bartek.core().accept_invite(&qr, now_ms()).unwrap();
    settle(&bartek, &ania).await;

    net.offline.lock().unwrap().push("ania.onion".into());
    bartek
        .core()
        .send_text(ania_id, "jesteś?", None, now_ms())
        .unwrap();
    bartek.flush().await;
    // Nieudana próba: ramka czeka z odroczoną wysyłką.
    assert!(bartek.core().due_frames(now_ms()).unwrap().is_empty());
    assert_eq!(
        bartek.core().due_frames(now_ms() + 31_000).unwrap().len(),
        1
    );

    net.offline.lock().unwrap().clear();
    bartek.core().contact_online(ania_id, now_ms()).unwrap();
    settle(&bartek, &ania).await;
    let bartek_id = ania.core().contacts().unwrap()[0].id;
    assert_eq!(ania.core().messages(bartek_id).unwrap()[0].text, "jesteś?");
}

#[tokio::test]
async fn incoming_message_triggers_reply_queue_immediately() {
    let net = Arc::new(SimNet::default());
    let ania = Node::new(&net, "Ania");
    let bartek = Node::new(&net, "Bartek");
    let qr = ania
        .core()
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now_ms())
        .unwrap();
    let ania_id = bartek.core().accept_invite(&qr, now_ms()).unwrap();
    settle(&bartek, &ania).await;
    let bartek_id = ania.core().contacts().unwrap()[0].id;

    // Ania pisze, gdy Bartek jest offline — próba się nie udaje i czeka 30 s.
    net.offline.lock().unwrap().push("bartek.onion".into());
    ania.core()
        .send_text(bartek_id, "odezwij się", None, now_ms())
        .unwrap();
    ania.flush().await;
    assert!(ania.core().due_frames(now_ms()).unwrap().is_empty());

    // Bartek wraca i pisze do Ani — Ania od razu wie, że jest online.
    net.offline.lock().unwrap().clear();
    bartek
        .core()
        .send_text(ania_id, "jestem", None, now_ms())
        .unwrap();
    bartek.flush().await;
    assert!(!ania.core().due_frames(now_ms()).unwrap().is_empty());
    ania.flush().await;
    let texts: Vec<_> = bartek
        .core()
        .messages(ania_id)
        .unwrap()
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert!(texts.contains(&"odezwij się".to_string()));
}

#[tokio::test]
async fn garbage_connection_is_rejected_without_crashing() {
    use tokio::io::AsyncWriteExt;
    let net = Arc::new(SimNet::default());
    let ania = Node::new(&net, "Ania");
    let (mut client, server) = tokio::io::duplex(1024);
    let engine = ania.engine.clone();
    let h = tokio::spawn(async move { engine.handle_incoming(server).await });
    client.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
    let r = tokio::time::timeout(Duration::from_secs(5), h)
        .await
        .unwrap()
        .unwrap();
    assert!(r.is_err());
}

#[tokio::test]
async fn file_streams_over_wire_protocol_in_windows() {
    let net = Arc::new(SimNet::default());
    let ania = Node::new(&net, "Ania");
    let bartek = Node::new(&net, "Bartek");
    let qr = ania
        .core()
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now_ms())
        .unwrap();
    let ania_id = bartek.core().accept_invite(&qr, now_ms()).unwrap();
    settle(&bartek, &ania).await;

    let dir = TempDir::new().unwrap();
    let original: Vec<u8> = (0..100 * prometh_core::FILE_CHUNK_SIZE)
        .map(|i| (i % 253) as u8)
        .collect();
    let path = dir.path().join("f.bin");
    std::fs::write(&path, &original).unwrap();
    let fid = bartek
        .core()
        .send_file(
            ania_id,
            &path,
            "f.bin",
            "application/octet-stream",
            "",
            None,
            now_ms(),
        )
        .unwrap();

    // Każde przejście wysyła co najwyżej okno; liczba przejść ~ 100/32 + potwierdzenia.
    let mut rounds = 0;
    loop {
        let sent = bartek.engine.flush_once(&bartek.connector).await;
        ania.engine.flush_once(&ania.connector).await;
        rounds += 1;
        let done = bartek.core().messages(ania_id).unwrap()[0].status == MessageStatus::Delivered;
        if done || rounds > 20 {
            break;
        }
        assert!(sent > 0 || rounds > 1, "brak postępu");
    }
    assert!(rounds <= 8, "za dużo przejść: {rounds}");
    let out = dir.path().join("out.bin");
    ania.core().export_file(&fid, &out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), original);
}

/// Tryb oszczędzania baterii (US-4.4): telefon budzi się, daje znać,
/// a kontakt od razu oddaje zaległe wiadomości — bez czekania na ponowienie.
#[tokio::test]
async fn saver_wakeup_pulls_waiting_messages() {
    let net = Arc::new(SimNet::default());
    let ania = Node::new(&net, "Ania");
    let bartek = Node::new(&net, "Bartek");
    let qr = ania
        .core()
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now_ms())
        .unwrap();
    let ania_id = bartek.core().accept_invite(&qr, now_ms()).unwrap();
    settle(&bartek, &ania).await;
    let bartek_id = ania.core().contacts().unwrap()[0].id;
    bartek
        .core()
        .send_text(ania_id, "rozmawialiśmy", None, now_ms())
        .unwrap();
    settle(&bartek, &ania).await;

    // Ania śpi (tryb oszczędny); Bartek pisze, próba się nie udaje.
    net.offline.lock().unwrap().push("ania.onion".into());
    bartek
        .core()
        .send_text(ania_id, "jesteś?", None, now_ms())
        .unwrap();
    bartek.flush().await;
    assert!(bartek.core().due_frames(now_ms()).unwrap().is_empty());

    // Ania się budzi i daje znać — Bartek od razu wysyła kolejkę.
    net.offline.lock().unwrap().clear();
    assert_eq!(ania.core().announce_awake(now_ms()).unwrap(), 1);
    ania.flush().await;
    assert!(!bartek.core().due_frames(now_ms()).unwrap().is_empty());
    bartek.flush().await;
    let texts: Vec<_> = ania
        .core()
        .messages(bartek_id)
        .unwrap()
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert_eq!(texts, ["rozmawialiśmy", "jesteś?"]);
}

/// Niedostępny odbiorca (łączenie wisi do 90 s) nie wstrzymuje wiadomości
/// do pozostałych — każdy adres ma własne zadanie wysyłki (US-3.1).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_peer_does_not_block_others() {
    let net = Arc::new(SimNet::default());
    let ania = Node::new(&net, "Ania");
    let bartek = Node::new(&net, "Bartek");
    let celina = Node::new(&net, "Celina");
    let ania_id = pair(&net, &ania, &bartek).await;
    let celina_id = pair(&net, &celina, &bartek).await;

    net.hanging.lock().unwrap().push("celina.onion".into());
    let connector: Arc<dyn Connector> = Arc::new(SimConnector(net.clone()));
    tokio::spawn(
        bartek
            .engine
            .clone()
            .run_flush_loop(connector, Duration::from_secs(30)),
    );
    bartek
        .core()
        .send_text(celina_id, "do Celiny (utknie)", None, now_ms())
        .unwrap();
    bartek.engine.request_flush();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let id = bartek
        .core()
        .send_text(ania_id, "do Ani", None, now_ms())
        .unwrap();
    bartek.engine.request_flush();
    let bartek_at_ania = ania.core().contacts().unwrap()[0].id;
    let start = std::time::Instant::now();
    loop {
        let delivered = ania
            .core()
            .messages(bartek_at_ania)
            .unwrap()
            .iter()
            .any(|m| m.id == id);
        if delivered {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "wiadomość do Ani czeka na Celinę"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Pierwsza próba połączenia utknęła — druga w tej samej wysyłce się udaje,
/// bez czekania na odstęp ponawiania.
#[tokio::test]
async fn connect_is_retried_once_within_a_send() {
    let net = Arc::new(SimNet::default());
    let ania = Node::new(&net, "Ania");
    let bartek = Node::new(&net, "Bartek");
    let ania_id = pair(&net, &ania, &bartek).await;
    net.flaky.lock().unwrap().insert("ania.onion".into(), 1);
    bartek
        .core()
        .send_text(ania_id, "za drugim razem", None, now_ms())
        .unwrap();
    assert_eq!(bartek.engine.flush_once(&bartek.connector).await, 1);
    let bartek_at_ania = ania.core().contacts().unwrap()[0].id;
    assert_eq!(
        ania.core().messages(bartek_at_ania).unwrap()[0].text,
        "za drugim razem"
    );
    // Dwie nieudane próby z rzędu — dopiero wtedy odstęp ponawiania.
    net.flaky.lock().unwrap().insert("ania.onion".into(), 2);
    bartek
        .core()
        .send_text(ania_id, "nie teraz", None, now_ms())
        .unwrap();
    assert_eq!(bartek.engine.flush_once(&bartek.connector).await, 0);
    assert!(bartek.core().due_frames(now_ms()).unwrap().is_empty());
}

/// Skrzynka offline (US-9.1–9.3): wiadomość do wyłączonego telefonu czeka
/// w jego skrzynce i dochodzi po włączeniu — przez prawdziwy protokół.
#[tokio::test]
async fn offline_recipient_gets_message_from_mailbox() {
    let net = Arc::new(SimNet::default());
    let ania = Node::new(&net, "Ania");
    let marek = Node::new(&net, "Marek");
    let skrzynka = Node::new(&net, "Skrzynka");
    skrzynka.core().set_mailbox_mode(true).unwrap();
    let marek_in_a = pair(&net, &marek, &ania).await;

    // Parowanie kodem z ekranu skrzynki; zły kod jest odrzucany.
    let code = skrzynka.core().mailbox_pairing_code(now_ms()).unwrap();
    let wrong = format!("{}{}", &code[..code.len() - 64], "0".repeat(64));
    assert!(marek
        .engine
        .pair_mailbox(&marek.connector, &wrong)
        .await
        .is_err());
    marek
        .engine
        .pair_mailbox(&marek.connector, &code)
        .await
        .unwrap();
    assert_eq!(
        marek.core().my_mailbox().unwrap().as_deref(),
        Some("skrzynka.onion")
    );
    settle(&marek, &ania).await;
    assert_eq!(
        ania.core().contact_mailbox(marek_in_a).unwrap().as_deref(),
        Some("skrzynka.onion")
    );

    // Marek wyłącza telefon.
    net.offline.lock().unwrap().push("marek.onion".into());
    let id = ania
        .core()
        .send_text(marek_in_a, "Kup chleb", None, now_ms())
        .unwrap();
    ania.flush().await; // pierwsza próba — tylko wprost
    assert_eq!(skrzynka.core().mailbox_stats().unwrap().frames, 0);
    ania.core().contact_online(marek_in_a, now_ms()).unwrap(); // pora na ponowienie
    ania.flush().await; // druga próba — do skrzynki
    assert_eq!(skrzynka.core().mailbox_stats().unwrap().frames, 1);
    assert!(ania
        .core()
        .due_frames(now_ms() + 3_600_000)
        .unwrap()
        .is_empty());

    // Obcy nie pobierze ramek ze skrzynki Marka.
    let obcy = Node::new(&net, "Obcy");
    obcy.core().set_my_mailbox(Some("skrzynka.onion")).unwrap();
    let denied = obcy.engine.fetch_mailbox(&obcy.connector).await;
    assert_eq!(denied.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(skrzynka.core().mailbox_stats().unwrap().frames, 1);

    // Marek włącza telefon i pobiera skrzynkę.
    net.offline.lock().unwrap().clear();
    let got = marek.engine.fetch_mailbox(&marek.connector).await.unwrap();
    assert_eq!(got, 1);
    assert_eq!(skrzynka.core().mailbox_stats().unwrap().frames, 0);
    let ania_in_m = marek.core().contacts().unwrap()[0].id;
    let texts: Vec<String> = marek
        .core()
        .messages(ania_in_m)
        .unwrap()
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert!(texts.contains(&"Kup chleb".to_string()));
    assert!(marek
        .events
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, Event::MessageReceived { .. })));

    // Potwierdzenie dostarczenia wraca wprost do Ani.
    settle(&marek, &ania).await;
    let status = ania
        .core()
        .messages(marek_in_a)
        .unwrap()
        .into_iter()
        .find(|m| m.id == id)
        .unwrap()
        .status;
    assert_eq!(status, MessageStatus::Delivered);
}
