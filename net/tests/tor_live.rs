//! Test na prawdziwej sieci Tor: trzy węzły Prometh z własnymi usługami `.onion`
//! parują się, wymieniają wiadomość i plik, a potem rozmawiają w grupie, w której
//! dwie osoby się nie znają. Wymaga internetu i trwa kilka minut,
//! więc jest wyłączony domyślnie — w CI: `cargo test -p prometh-net -- --ignored`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use prometh_core::{ContactState, Event, InviteKind, MessageStatus, Prometh, QR_INVITE_TTL_MS};
use prometh_net::{now_ms, Listener, NetPhase, NetStatus, SharedCore, TorNetwork};
use tempfile::TempDir;

struct Log {
    name: &'static str,
    /// Czy usługa choć raz zgłosiła gotowość (stan może potem chwilowo się zmieniać).
    online: AtomicBool,
    /// Czy samosprawdzenie choć raz połączyło się z własnym adresem.
    reachable: AtomicBool,
}

impl Listener for Log {
    fn on_send_failure(&self, onion: &str, error: &str) {
        eprintln!(
            "[{}] nie wysłano do {}…: {error}",
            self.name,
            &onion[..8.min(onion.len())]
        );
    }
    fn on_event(&self, e: Event) {
        eprintln!("[{}] zdarzenie: {e:?}", self.name);
    }
    fn on_status(&self, s: NetStatus) {
        if s.phase == NetPhase::Online {
            self.online.store(true, Ordering::SeqCst);
        }
        if s.reachable == Some(true) {
            self.reachable.store(true, Ordering::SeqCst);
        }
        if let Some(r) = s.reachable {
            eprintln!(
                "[{}] samosprawdzenie adresu: {}",
                self.name,
                if r { "osiągalny" } else { "NIE odpowiada" }
            );
        }
        eprintln!(
            "[{}] status: {:?} {}% {}",
            self.name, s.phase, s.bootstrap_percent, s.detail
        );
    }
}

fn node(name: &'static str, dir: &TempDir) -> (SharedCore, Arc<TorNetwork>, Arc<Log>) {
    let mut p = Prometh::open(dir.path().join("p.db"), &[7; 32]).unwrap();
    p.set_profile(name, "oczekuje-na-tor.onion").unwrap();
    let core: SharedCore = Arc::new(Mutex::new(p));
    let log = Arc::new(Log {
        name,
        online: AtomicBool::new(false),
        reachable: AtomicBool::new(false),
    });
    let net = TorNetwork::start(
        core.clone(),
        dir.path().join("tor-state"),
        dir.path().join("tor-cache"),
        log.clone(),
    )
    .unwrap();
    (core, net, log)
}

fn wait_until(what: &str, limit: Duration, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < limit, "przekroczono czas: {what}");
        std::thread::sleep(Duration::from_secs(2));
    }
    eprintln!("✓ {what} po {:?}", start.elapsed());
}

#[test]
#[ignore = "wymaga dostępu do sieci Tor"]
fn two_nodes_talk_over_real_tor() {
    let (da, db, dc) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let (a, net_a, log_a) = node("Ania", &da);
    let (b, net_b, log_b) = node("Bartek", &db);
    let (c, net_c, log_c) = node("Celina", &dc);

    let limit = Duration::from_secs(600);
    wait_until("Ania online", limit, || log_a.online.load(Ordering::SeqCst));
    wait_until("Bartek online", limit, || {
        log_b.online.load(Ordering::SeqCst)
    });
    let onion_a = net_a.status().onion.unwrap();
    assert!(
        onion_a.ends_with(".onion") && onion_a.len() == 62,
        "{onion_a}"
    );
    assert_eq!(a.lock().unwrap().profile().unwrap().onion, onion_a);

    // Parowanie kodem QR: Bartek skanuje kod Ani.
    let qr = a
        .lock()
        .unwrap()
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now_ms())
        .unwrap();
    let ania_id = b.lock().unwrap().accept_invite(&qr, now_ms()).unwrap();
    net_b.flush();
    wait_until("parowanie przez Tor", limit, || {
        b.lock().unwrap().contact(ania_id).unwrap().state == ContactState::Active
    });

    let mid = b
        .lock()
        .unwrap()
        .send_text(ania_id, "Cześć przez Tor!", None, now_ms())
        .unwrap();
    net_b.flush();
    wait_until("dostarczenie wiadomości", limit, || {
        let m = b.lock().unwrap().messages(ania_id).unwrap();
        m.iter()
            .any(|m| m.id == mid && m.status == MessageStatus::Delivered)
    });
    let bartek_id = a.lock().unwrap().contacts().unwrap()[0].id;
    assert_eq!(
        a.lock().unwrap().messages(bartek_id).unwrap()[0].text,
        "Cześć przez Tor!"
    );

    // Plik ~0,5 MB (43 fragmenty) przez Tor.
    let original: Vec<u8> = (0..500_000).map(|i| (i % 251) as u8).collect();
    let path = db.path().join("plik.bin");
    std::fs::write(&path, &original).unwrap();
    let fid = b
        .lock()
        .unwrap()
        .send_file(
            ania_id,
            &path,
            "plik.bin",
            "application/octet-stream",
            "",
            None,
            now_ms(),
        )
        .unwrap();
    net_b.flush();
    wait_until("dostarczenie pliku 0,5 MB", limit, || {
        let m = b.lock().unwrap().messages(ania_id).unwrap();
        m.iter()
            .any(|m| m.id == fid && m.status == MessageStatus::Delivered)
    });
    let out = da.path().join("odebrany.bin");
    a.lock().unwrap().export_file(&fid, &out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), original);

    // Grupa: Celina zna tylko Anię, Bartek też. Ania tworzy grupę i przedstawia ich sobie.
    wait_until("Celina online", limit, || {
        log_c.online.load(Ordering::SeqCst)
    });
    let qr = a
        .lock()
        .unwrap()
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now_ms())
        .unwrap();
    let ania_at_c = c.lock().unwrap().accept_invite(&qr, now_ms()).unwrap();
    net_c.flush();
    wait_until("parowanie Ania–Celina", limit, || {
        c.lock().unwrap().contact(ania_at_c).unwrap().state == ContactState::Active
    });
    let members: Vec<_> = a
        .lock()
        .unwrap()
        .contacts()
        .unwrap()
        .iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(members.len(), 2);
    let g = a
        .lock()
        .unwrap()
        .create_group("Przez Tor", &members, now_ms())
        .unwrap();
    net_a.flush();
    wait_until("Bartek i Celina połączeni w grupie", limit, || {
        let connected = |core: &SharedCore| {
            let p = core.lock().unwrap();
            let m = p.group_members(&g).unwrap_or_default();
            m.len() == 2 && m.iter().all(|m| m.connected)
        };
        connected(&b) && connected(&c)
    });
    let gid = b
        .lock()
        .unwrap()
        .send_group_text(&g, "Cześć, grupo!", None, now_ms())
        .unwrap();
    net_b.flush();
    wait_until("wiadomość grupowa dotarła do obu osób", limit, || {
        let m = b.lock().unwrap().group_messages(&g).unwrap();
        m.iter().any(|m| {
            m.id == gid
                && m.deliveries
                    .is_some_and(|d| d.delivered == 2 && d.total == 2)
        })
    });
    for core in [&a, &c] {
        let texts: Vec<String> = core
            .lock()
            .unwrap()
            .group_messages(&g)
            .unwrap()
            .into_iter()
            .filter(|m| !m.system)
            .map(|m| m.text)
            .collect();
        assert_eq!(texts, ["Cześć, grupo!"]);
    }
    // Bartek i Celina nadal nie są dla siebie kontaktami.
    assert_eq!(c.lock().unwrap().contacts().unwrap().len(), 1);

    // Każdy węzeł połączył się sam ze sobą przez Tor (pierwsze sprawdzenie
    // ok. 90 s po opublikowaniu adresu).
    wait_until("samosprawdzenie osiągalności", limit, || {
        [&log_a, &log_b, &log_c]
            .iter()
            .all(|l| l.reachable.load(Ordering::SeqCst))
    });

    net_a.stop();
    net_b.stop();
    net_c.stop();
}
