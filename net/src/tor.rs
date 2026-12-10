//! Transport przez sieć Tor (Arti): własna usługa `.onion` i łączenie z kontaktami.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use arti_client::config::TorClientConfigBuilder;
use arti_client::{TorClient, TorClientConfig};
use futures::StreamExt;
use safelog::DisplayRedacted;
use tor_cell::relaycell::msg::Connected;
use tor_hsservice::config::OnionServiceConfigBuilder;
use tor_hsservice::status::State as ServiceState;
use tor_hsservice::{handle_rend_requests, HsNickname};
use tor_proto::stream::IncomingStreamRequest;

use crate::engine::{
    BoxStream, ConnectFuture, Connector, Engine, Listener, NetPhase, NetStatus, SharedCore,
};
use crate::reachability::{self, Monitor, Verdict};

/// Wirtualny port usługi Prometh w adresie `.onion`.
pub const SERVICE_PORT: u16 = 4242;
/// Nazwa usługi w magazynie kluczy Arti (klucz usługi = stały adres `.onion`).
const SERVICE_NICKNAME: &str = "prometh";
/// Jak często przeglądać kolejkę, gdy nic się nie dzieje (US-4.1).
const FLUSH_INTERVAL: Duration = Duration::from_secs(30);
/// Najdłuższe łączenie z własnym adresem przy sprawdzaniu osiągalności.
const PROBE_TIMEOUT: Duration = Duration::from_secs(90);
/// Jak często telefon pobiera wiadomości ze swojej skrzynki (US-9.3).
pub const MAILBOX_FETCH_EVERY: Duration = Duration::from_secs(15 * 60);

type Client = TorClient<tor_rtcompat::PreferredRuntime>;

struct TorConnector {
    client: Arc<Client>,
}

impl Connector for TorConnector {
    fn connect<'a>(&'a self, onion: &'a str) -> ConnectFuture<'a> {
        Box::pin(async move {
            let stream = self
                .client
                .connect((onion, SERVICE_PORT))
                .await
                .map_err(|e| io::Error::other(e.to_string()))?;
            Ok(Box::new(stream) as BoxStream)
        })
    }
}

/// Działający transport Tor. Zatrzymuje się przy [`TorNetwork::stop`] lub zwolnieniu.
pub struct TorNetwork {
    runtime: Mutex<Option<tokio::runtime::Runtime>>,
    engine: Arc<Engine>,
    status: Arc<Mutex<NetStatus>>,
    shared: Arc<Shared>,
}

struct Shared {
    engine: Arc<Engine>,
    listener: Arc<dyn Listener>,
    status: Arc<Mutex<NetStatus>>,
    /// Połączenia przez Tor — dostępne po połączeniu z siecią.
    connector: Mutex<Option<Arc<dyn Connector>>>,
    /// Budzi pętlę pobierania ze skrzynki.
    fetch_now: tokio::sync::Notify,
}

impl Shared {
    fn update(&self, f: impl FnOnce(&mut NetStatus)) {
        let snapshot = {
            let mut s = self.status.lock().unwrap_or_else(|p| p.into_inner());
            f(&mut s);
            s.clone()
        };
        self.listener.on_status(snapshot);
    }
}

impl TorNetwork {
    /// Uruchamia Tor w tle. `state_dir` przechowuje klucze i stan (musi przetrwać
    /// restart — od niego zależy stały adres `.onion`), `cache_dir` — katalog sieci.
    pub fn start(
        core: SharedCore,
        state_dir: PathBuf,
        cache_dir: PathBuf,
        listener: Arc<dyn Listener>,
    ) -> io::Result<Arc<Self>> {
        // Arti używa rustls; wybieramy jawnie implementację kryptografii (ring),
        // bo bez tego rustls nie wie, którego dostawcy użyć.
        let _ = rustls::crypto::ring::default_provider().install_default();

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("prometh-net")
            .enable_all()
            .build()?;
        let engine = Engine::new(core, listener.clone());
        let status = Arc::new(Mutex::new(NetStatus::new(NetPhase::Starting)));
        let shared = Arc::new(Shared {
            engine: engine.clone(),
            listener,
            status: status.clone(),
            connector: Mutex::new(None),
            fetch_now: tokio::sync::Notify::new(),
        });
        runtime.spawn(run(shared.clone(), state_dir, cache_dir));
        Ok(Arc::new(TorNetwork {
            runtime: Mutex::new(Some(runtime)),
            engine,
            status,
            shared,
        }))
    }

    pub fn status(&self) -> NetStatus {
        self.status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Wyślij kolejkę teraz (np. zaraz po napisaniu wiadomości).
    pub fn flush(&self) {
        self.engine.request_flush();
    }

    /// Uruchamia łącze lokalne (Bluetooth, Wi-Fi) na strumieniu podanym przez
    /// aplikację. Działa także bez internetu — Tor nie jest do tego potrzebny.
    pub fn spawn_link<S>(
        &self,
        stream: S,
        route: prometh_core::Route,
        mode: crate::local::LinkMode,
        cards: Arc<dyn crate::local::CardSink>,
    ) where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin + 'static,
    {
        if let Some(rt) = self
            .runtime
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
        {
            let engine = self.engine.clone();
            rt.spawn(async move {
                let _ = engine.run_link(stream, route, mode, cards).await;
            });
        }
    }

    /// Uchwyt środowiska wykonawczego — do zadań pomocniczych łączy lokalnych.
    pub fn runtime_handle(&self) -> Option<tokio::runtime::Handle> {
        self.runtime
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .map(|rt| rt.handle().clone())
    }

    /// Kontakty połączone teraz bezpośrednio.
    pub fn nearby(&self) -> Vec<crate::engine::NearbyPeer> {
        self.engine.nearby()
    }

    /// Widoczność dla osób w pobliżu (US-2.5): wizytówka albo None.
    pub fn set_visible_card(&self, card: Option<String>) {
        self.engine.set_visible_card(card);
    }

    /// Paruje telefon ze skrzynką offline (kod QR z jej ekranu, US-9.2).
    /// Blokuje do zakończenia — wywoływać poza wątkiem interfejsu.
    pub fn pair_mailbox(&self, code: &str) -> Result<(), String> {
        let handle = self
            .runtime_handle()
            .ok_or_else(|| "sieć zatrzymana".to_string())?;
        let connector = self
            .shared
            .connector
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or_else(|| "sieć Tor jeszcze się łączy — spróbuj za chwilę".to_string())?;
        let engine = self.engine.clone();
        let code = code.to_string();
        let result =
            handle.block_on(async move { engine.pair_mailbox(connector.as_ref(), &code).await });
        if result.is_ok() {
            self.shared.fetch_now.notify_one();
        }
        result
    }

    /// Pobierz wiadomości ze skrzynki teraz (np. po otwarciu aplikacji).
    pub fn fetch_mailbox(&self) {
        self.shared.fetch_now.notify_one();
    }

    pub fn stop(&self) {
        if let Some(rt) = self
            .runtime
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            rt.shutdown_background();
        }
        let mut s = self.status.lock().unwrap_or_else(|p| p.into_inner());
        s.phase = NetPhase::Stopped;
    }
}

impl Drop for TorNetwork {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn run(shared: Arc<Shared>, state_dir: PathBuf, cache_dir: PathBuf) {
    // Uruchamianie z ponawianiem: brak sieci przy starcie nie jest błędem trwałym.
    let mut delay = Duration::from_secs(5);
    loop {
        match start_once(&shared, &state_dir, &cache_dir).await {
            Ok(()) => return,
            Err(e) => {
                shared.update(|s| {
                    s.phase = NetPhase::Offline;
                    s.detail = e;
                });
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(Duration::from_secs(300));
            }
        }
    }
}

fn config(state_dir: &PathBuf, cache_dir: &PathBuf) -> Result<TorClientConfig, String> {
    let mut b = TorClientConfigBuilder::from_directories(state_dir, cache_dir);
    // Katalogi aplikacji na Androidzie są prywatne (piaskownica), ale ich
    // uprawnienia nie zawsze spełniają uniksowe reguły Arti — ufamy piaskownicy.
    b.storage().permissions().dangerously_trust_everyone();
    b.build().map_err(|e| format!("konfiguracja Tor: {e}"))
}

async fn start_once(
    shared: &Arc<Shared>,
    state_dir: &PathBuf,
    cache_dir: &PathBuf,
) -> Result<(), String> {
    shared.update(|s| {
        s.phase = NetPhase::Bootstrapping;
        s.detail = "Łączenie z siecią Tor".into();
    });

    let client = TorClient::builder()
        .config(config(state_dir, cache_dir)?)
        .create_unbootstrapped()
        .map_err(|e| format!("Tor: {e}"))?;

    // Postęp łączenia.
    let progress = shared.clone();
    let mut events = client.bootstrap_events();
    tokio::spawn(async move {
        while let Some(st) = events.next().await {
            let pct = (st.as_frac() * 100.0).clamp(0.0, 100.0) as u8;
            progress.update(|s| {
                if s.phase == NetPhase::Bootstrapping {
                    s.bootstrap_percent = pct;
                }
            });
        }
    });

    client
        .bootstrap()
        .await
        .map_err(|e| format!("nie udało się połączyć z siecią Tor: {e}"))?;

    // Wysyłka kolejki — niezależnie od stanu własnej usługi.
    let connector: Arc<dyn Connector> = Arc::new(TorConnector {
        client: client.clone(),
    });
    *shared.connector.lock().unwrap_or_else(|p| p.into_inner()) = Some(connector.clone());
    tokio::spawn(mailbox_loop(shared.clone(), connector.clone()));
    tokio::spawn(
        shared
            .engine
            .clone()
            .run_flush_loop(connector.clone(), FLUSH_INTERVAL),
    );

    // Własna usługa .onion pod nadzorem osiągalności.
    let first = launch_service(shared, &client).await?;
    tokio::spawn(supervise(shared.clone(), client, connector, first));
    Ok(())
}

/// Uruchomiona usługa: adres i zadania, które ją obsługują (porzucenie ich
/// zamyka usługę).
struct ServiceHandle {
    onion: String,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for ServiceHandle {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

/// Publikuje usługę `.onion` (adres wynika z klucza zapisanego w state_dir,
/// więc każda ponowna publikacja daje ten sam adres).
async fn launch_service(
    shared: &Arc<Shared>,
    client: &Arc<Client>,
) -> Result<ServiceHandle, String> {
    shared.update(|s| {
        s.phase = NetPhase::Publishing;
        s.bootstrap_percent = 100;
        s.detail = "Publikowanie adresu .onion".into();
    });
    let nickname: HsNickname = SERVICE_NICKNAME.parse().map_err(|e| format!("{e}"))?;
    let svc_config = OnionServiceConfigBuilder::default()
        .nickname(nickname)
        .build()
        .map_err(|e| format!("konfiguracja usługi: {e}"))?;
    let (service, rend_requests) = client
        .launch_onion_service(svc_config)
        .map_err(|e| format!("uruchomienie usługi onion: {e}"))?
        .ok_or("usługa onion wyłączona w konfiguracji")?;

    let onion = service
        .onion_address()
        .map(|id| id.display_unredacted().to_string())
        .ok_or("brak adresu onion")?;
    let _ = shared.engine.core().set_onion(&onion);
    shared.update(|s| s.onion = Some(onion.clone()));

    // Stan usługi → status aplikacji.
    let watcher = shared.clone();
    let svc = service.clone();
    let status_task = tokio::spawn(async move {
        let mut events = svc.status_events();
        // Po pierwszym udanym opublikowaniu Arti okresowo odświeża punkty
        // wprowadzające i deskryptor (stan „Bootstrapping”) — usługa jest wtedy
        // nadal osiągalna, więc nie pokazujemy tego jako utraty połączenia.
        let mut was_online = false;
        while let Some(st) = events.next().await {
            let (phase, detail) = match st.state() {
                ServiceState::Running | ServiceState::DegradedReachable => {
                    was_online = true;
                    (NetPhase::Online, "Połączono".to_string())
                }
                ServiceState::Bootstrapping | ServiceState::Recovering if was_online => (
                    NetPhase::Online,
                    "Połączono (odświeżanie adresu)".to_string(),
                ),
                ServiceState::Bootstrapping => (
                    NetPhase::Publishing,
                    "Publikowanie adresu .onion".to_string(),
                ),
                other => (NetPhase::Offline, format!("{other:?}")),
            };
            watcher.update(|s| {
                s.phase = phase;
                s.detail = detail;
            });
        }
    });

    // Połączenia przychodzące.
    let engine = shared.engine.clone();
    let accept_task = tokio::spawn(async move {
        let _keep_service = service;
        let mut requests = Box::pin(handle_rend_requests(rend_requests));
        while let Some(req) = requests.next().await {
            let accept = matches!(
                req.request(),
                IncomingStreamRequest::Begin(b) if b.port() == SERVICE_PORT
            );
            if !accept {
                let _ = req.shutdown_circuit();
                continue;
            }
            let engine = engine.clone();
            tokio::spawn(async move {
                if let Ok(stream) = req.accept(Connected::new_empty()).await {
                    let _ = engine.handle_incoming(stream).await;
                }
            });
        }
    });

    Ok(ServiceHandle {
        onion,
        tasks: vec![status_task, accept_task],
    })
}

/// Co jakiś czas łączy się z własnym adresem przez Tor; gdy adres jest
/// nieosiągalny, publikuje usługę od nowa (zob. [`crate::reachability`]).
async fn supervise(
    shared: Arc<Shared>,
    client: Arc<Client>,
    connector: Arc<dyn Connector>,
    mut service: ServiceHandle,
) {
    let mut monitor = Monitor::default();
    let mut wait = reachability::FIRST_CHECK;
    loop {
        tokio::time::sleep(wait).await;
        let reachable = matches!(
            tokio::time::timeout(PROBE_TIMEOUT, connector.connect(&service.onion)).await,
            Ok(Ok(_))
        );
        let now = crate::engine::now_ms();
        shared.update(|s| {
            s.reachable = Some(reachable);
            s.checked_at = Some(now);
        });
        wait = match monitor.record(reachable, now) {
            Verdict::Healthy => reachability::CHECK_EVERY,
            Verdict::CheckAgain(d) => d,
            Verdict::Relaunch => {
                shared.update(|s| {
                    s.detail = "Adres .onion nieosiągalny — publikowanie od nowa".into();
                });
                drop(service);
                // Chwila na zamknięcie poprzedniej usługi w Arti.
                tokio::time::sleep(Duration::from_secs(5)).await;
                loop {
                    match launch_service(&shared, &client).await {
                        Ok(s) => break service = s,
                        Err(e) => {
                            shared.update(|s| {
                                s.phase = NetPhase::Offline;
                                s.detail = e;
                            });
                            tokio::time::sleep(Duration::from_secs(30)).await;
                        }
                    }
                }
                reachability::FIRST_CHECK
            }
        };
    }
}

/// Pobiera wiadomości z mojej skrzynki przy starcie, co 15 minut i na żądanie.
async fn mailbox_loop(shared: Arc<Shared>, connector: Arc<dyn Connector>) {
    loop {
        let has_mailbox = shared.engine.core().my_mailbox().ok().flatten().is_some();
        if has_mailbox {
            let ok = match shared.engine.fetch_mailbox(connector.as_ref()).await {
                Ok(_) => true,
                Err(e) => {
                    shared
                        .listener
                        .on_send_failure("skrzynka", &format!("pobieranie: {e}"));
                    false
                }
            };
            let now = crate::engine::now_ms();
            shared.update(|s| {
                s.mailbox_checked_at = Some(now);
                s.mailbox_ok = Some(ok);
            });
        }
        tokio::select! {
            _ = shared.fetch_now.notified() => {}
            _ = tokio::time::sleep(MAILBOX_FETCH_EVERY) => {}
        }
    }
}
