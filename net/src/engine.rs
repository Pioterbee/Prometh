//! Silnik wymiany ramek — niezależny od Tora, więc testowalny na symulowanej sieci.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use prometh_core::{ContactId, Event, OutboxId, OutgoingFrame, Prometh, Route};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::Notify;
use tokio::time::timeout;

use crate::wire;

/// Rdzeń współdzielony przez interfejs aplikacji i transport.
pub type SharedCore = Arc<Mutex<Prometh>>;

/// Strumień dwukierunkowy (połączenie Tor albo — w testach — kanał w pamięci).
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}
pub type BoxStream = Box<dyn Stream>;

pub type ConnectFuture<'a> = Pin<Box<dyn Future<Output = io::Result<BoxStream>> + Send + 'a>>;

/// Sposób łączenia się z adresem `.onion` kontaktu.
pub trait Connector: Send + Sync + 'static {
    fn connect<'a>(&'a self, onion: &'a str) -> ConnectFuture<'a>;
}

/// Faza połączenia z siecią — do wyświetlenia w aplikacji.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetPhase {
    /// Uruchamianie.
    Starting,
    /// Łączenie z siecią Tor (procent w [`NetStatus::bootstrap_percent`]).
    Bootstrapping,
    /// Publikowanie własnej usługi `.onion`.
    Publishing,
    /// Gotowe: można wysyłać i odbierać.
    Online,
    /// Problem z siecią — ponawiamy.
    Offline,
    /// Zatrzymane.
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetStatus {
    pub phase: NetPhase,
    pub bootstrap_percent: u8,
    /// Własny adres `.onion`, gdy już znany.
    pub onion: Option<String>,
    /// Krótki opis (np. ostatni błąd) — do logów i ekranu diagnostyki.
    pub detail: String,
    /// Wynik ostatniego sprawdzenia, czy własny adres `.onion` odpowiada.
    pub reachable: Option<bool>,
    /// Kiedy sprawdzono (ms od epoki).
    pub checked_at: Option<i64>,
    /// Ostatnie pobranie z mojej skrzynki offline: kiedy i czy się udało (US-9.3).
    pub mailbox_checked_at: Option<i64>,
    pub mailbox_ok: Option<bool>,
}

impl NetStatus {
    pub fn new(phase: NetPhase) -> Self {
        NetStatus {
            phase,
            bootstrap_percent: 0,
            onion: None,
            detail: String::new(),
            reachable: None,
            checked_at: None,
            mailbox_checked_at: None,
            mailbox_ok: None,
        }
    }
}

/// Kontakt połączony bezpośrednio (Bluetooth, Wi-Fi).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NearbyPeer {
    pub contact_id: ContactId,
    pub route: Route,
}

/// Odbiorca powiadomień o zdarzeniach (nowe wiadomości, statusy).
pub trait Listener: Send + Sync + 'static {
    fn on_event(&self, event: Event);
    fn on_status(&self, status: NetStatus);
    /// Zmieniła się lista kontaktów połączonych bezpośrednio.
    fn on_nearby(&self, _peers: Vec<NearbyPeer>) {}
    /// Nie udało się wysłać ramek pod adres (diagnostyka; domyślnie nic).
    fn on_send_failure(&self, _onion: &str, _error: &str) {}
    /// Zmieniła się zawartość skrzynki offline (na urządzeniu-skrzynce)
    /// albo zakończyło się pobieranie z mojej skrzynki (US-9.1–9.3).
    fn on_mailbox(&self) {}
}

/// Ile ramek skrzynka wydaje w jednej porcji.
const FETCH_BATCH: u32 = 64;

/// Czas bieżący w ms od epoki.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn event_contact(e: &Event) -> Option<ContactId> {
    match e {
        Event::ContactAdded { contact_id }
        | Event::ContactRequest { contact_id }
        | Event::ContactAccepted { contact_id }
        | Event::MessageReceived { contact_id, .. }
        | Event::Delivered { contact_id, .. }
        | Event::Read { contact_id, .. }
        | Event::SessionRenewalRequested { contact_id }
        | Event::SessionRenewed { contact_id }
        | Event::ContactAwake { contact_id }
        | Event::ContactChangedDevice { contact_id }
        | Event::FileOffered { contact_id, .. }
        | Event::ReactionChanged { contact_id, .. }
        | Event::DisappearingChanged { contact_id, .. }
        | Event::GroupMessageReceived { contact_id, .. } => Some(*contact_id),
        // Fragmenty plików przychodzą setkami — nie ruszamy przy każdym kolejki.
        Event::FileProgress { .. } | Event::Duplicate | Event::Rejected(_) => None,
        // Zmiana grupy nie dotyczy jednego kontaktu.
        Event::GroupChanged { .. } | Event::GroupRemoved { .. } => None,
    }
}

/// Wymiana ramek między rdzeniem a strumieniami sieciowymi.
pub struct Engine {
    core: SharedCore,
    pub(crate) listener: Arc<dyn Listener>,
    flush: Notify,
    /// Ramki właśnie wysyłane — żadna inna droga ich nie bierze (bez podwójnej wysyłki).
    claimed: Mutex<HashSet<OutboxId>>,
    /// Kontakty z otwartym łączem lokalnym: liczba łączy według drogi.
    /// Ich ramki idą tym łączem, nie przez Tor (US-5.2).
    pub(crate) local: Mutex<HashMap<ContactId, Vec<Route>>>,
    /// Budzi nadawców na łączach lokalnych.
    pub(crate) local_flush: Notify,
    /// Wizytówka pokazywana osobom w pobliżu (US-2.5) — tylko gdy włączona widoczność.
    pub(crate) visible_card: Mutex<Option<String>>,
    /// Adresy, do których właśnie trwa wysyłka (jedno połączenie na adres naraz).
    busy: Mutex<HashSet<String>>,
    /// Limit na zestawienie połączenia (Tor potrafi potrzebować kilkudziesięciu sekund).
    pub connect_timeout: Duration,
    /// Limit na pojedynczą operację wejścia/wyjścia na otwartym połączeniu.
    pub io_timeout: Duration,
}

impl Engine {
    pub fn new(core: SharedCore, listener: Arc<dyn Listener>) -> Arc<Self> {
        Arc::new(Engine {
            core,
            listener,
            flush: Notify::new(),
            claimed: Mutex::new(HashSet::new()),
            local: Mutex::new(HashMap::new()),
            local_flush: Notify::new(),
            visible_card: Mutex::new(None),
            busy: Mutex::new(HashSet::new()),
            connect_timeout: Duration::from_secs(90),
            io_timeout: Duration::from_secs(60),
        })
    }

    pub fn core(&self) -> MutexGuard<'_, Prometh> {
        self.core.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Prosi pętlę wysyłki o natychmiastowe przejrzenie kolejki.
    pub fn request_flush(&self) {
        self.flush.notify_one();
        self.local_flush.notify_waiters();
    }

    /// Rezerwuje ramki do wysłania; zwraca tylko te, których nikt inny nie wysyła.
    pub(crate) fn claim(&self, frames: Vec<OutgoingFrame>) -> Vec<OutgoingFrame> {
        self.claim_up_to(frames, usize::MAX)
    }

    /// Jak [`Self::claim`], ale najwyżej `limit` ramek.
    pub(crate) fn claim_up_to(
        &self,
        frames: Vec<OutgoingFrame>,
        limit: usize,
    ) -> Vec<OutgoingFrame> {
        let mut c = self.claimed.lock().unwrap_or_else(|p| p.into_inner());
        let mut out = Vec::new();
        for f in frames {
            if out.len() >= limit {
                break;
            }
            if c.insert(f.outbox_id) {
                out.push(f);
            }
        }
        out
    }

    pub(crate) fn release(&self, ids: impl IntoIterator<Item = OutboxId>) {
        let mut c = self.claimed.lock().unwrap_or_else(|p| p.into_inner());
        for id in ids {
            c.remove(&id);
        }
    }

    /// Kontakty połączone teraz bezpośrednio.
    pub fn nearby(&self) -> Vec<NearbyPeer> {
        let local = self.local.lock().unwrap_or_else(|p| p.into_inner());
        let mut out: Vec<NearbyPeer> = local
            .iter()
            .filter_map(|(id, routes)| {
                // Bluetooth i Wi-Fi naraz — pokazujemy Wi-Fi (szybsze).
                let route = if routes.contains(&Route::Wifi) {
                    Route::Wifi
                } else {
                    *routes.first()?
                };
                Some(NearbyPeer {
                    contact_id: *id,
                    route,
                })
            })
            .collect();
        out.sort_by_key(|p| p.contact_id);
        out
    }

    fn is_local(&self, contact_id: ContactId) -> bool {
        self.local
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&contact_id)
            .is_some_and(|r| !r.is_empty())
    }

    /// Włącza (Some) albo wyłącza (None) widoczność dla osób w pobliżu (US-2.5).
    pub fn set_visible_card(&self, card: Option<String>) {
        *self.visible_card.lock().unwrap_or_else(|p| p.into_inner()) = card;
    }

    /// Obsługuje połączenie przychodzące: zwykłe ramki od kontaktów albo —
    /// na urządzeniu w trybie skrzynki — zostawianie, pobieranie i parowanie.
    pub async fn handle_incoming<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        mut s: S,
    ) -> io::Result<()> {
        let kind = timeout(self.io_timeout, wire::read_kind(&mut s))
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
        match kind {
            wire::Kind::Frames => self.receive_frames(s).await,
            wire::Kind::Deposit => self.mailbox_accept_deposit(s).await,
            wire::Kind::Fetch => self.mailbox_serve_fetch(s).await,
            wire::Kind::Pair => self.mailbox_serve_pair(s).await,
        }
    }

    /// Przetwarza ramkę od kontaktu; `false` — chwilowy problem (odbiorca ponowi).
    fn process_frame(&self, frame: &[u8], route: Route) -> bool {
        let result = self.core().receive_frame_via(frame, route, now_ms());
        match result {
            Ok(event) => {
                if let Some(contact_id) = event_contact(&event) {
                    // Kontakt właśnie do nas napisał — jest online, wysyłamy mu kolejkę.
                    let _ = self.core().contact_online(contact_id, now_ms());
                    self.request_flush();
                }
                if !matches!(event, Event::Duplicate) {
                    self.listener.on_event(event);
                }
                true
            }
            Err(_) => false,
        }
    }

    async fn read_timed<T>(&self, f: impl Future<Output = io::Result<T>>) -> io::Result<T> {
        timeout(self.io_timeout, f)
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
    }

    /// Ramki od kontaktu — każda potwierdzana po przetworzeniu.
    async fn receive_frames<S: AsyncRead + AsyncWrite + Unpin>(&self, mut s: S) -> io::Result<()> {
        loop {
            let frame = match timeout(self.io_timeout, wire::read_frame(&mut s)).await {
                Ok(Ok(Some(f))) => f,
                Ok(Ok(None)) => break,
                Ok(Err(e)) => return Err(e),
                Err(_) => return Err(io::ErrorKind::TimedOut.into()),
            };
            let ok = self.process_frame(&frame, Route::Tor);
            wire::write_ack(&mut s, ok).await?;
        }
        let _ = s.shutdown().await;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Skrzynka offline (US-9.1–9.3) — strona skrzynki
    // ------------------------------------------------------------------

    /// Nadawca zostawia ramki dla właściciela skrzynki.
    async fn mailbox_accept_deposit<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        mut s: S,
    ) -> io::Result<()> {
        let mut stored = 0;
        loop {
            let Some(frame) = self.read_timed(wire::read_frame(&mut s)).await? else {
                break;
            };
            let ok = self.core().mailbox_store(&frame, now_ms()).unwrap_or(false);
            stored += ok as usize;
            wire::write_ack(&mut s, ok).await?;
        }
        if stored > 0 {
            self.listener.on_mailbox();
        }
        let _ = s.shutdown().await;
        Ok(())
    }

    /// Właściciel pobiera ramki: podpisuje wyzwanie, potem porcje ramek,
    /// z których każda potwierdzona znika ze skrzynki.
    async fn mailbox_serve_fetch<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        mut s: S,
    ) -> io::Result<()> {
        let challenge = self
            .core()
            .mailbox_challenge()
            .map_err(|e| io::Error::other(e.to_string()))?;
        wire::write_fixed(&mut s, &challenge).await?;
        let ed: [u8; 32] = self.read_timed(wire::read_fixed(&mut s)).await?;
        let sig: [u8; 64] = self.read_timed(wire::read_fixed(&mut s)).await?;
        let owner = self
            .core()
            .mailbox_verify_owner(&challenge, &ed, &sig)
            .unwrap_or(false);
        wire::write_ack(&mut s, owner).await?;
        if !owner {
            let _ = s.shutdown().await;
            return Ok(());
        }
        let mut removed = 0;
        loop {
            let batch = self
                .core()
                .mailbox_frames(now_ms(), FETCH_BATCH)
                .map_err(|e| io::Error::other(e.to_string()))?;
            wire::write_count(&mut s, batch.len() as u32).await?;
            if batch.is_empty() {
                break;
            }
            for (_, frame) in &batch {
                wire::write_frame(&mut s, frame).await?;
            }
            let mut all_ok = true;
            for (id, _) in &batch {
                if self.read_timed(wire::read_ack(&mut s)).await? {
                    let _ = self.core().mailbox_remove(*id);
                    removed += 1;
                } else {
                    all_ok = false;
                }
            }
            if !all_ok {
                // Telefon nie przetworzył części ramek — zostają na następny raz.
                wire::write_count(&mut s, 0).await?;
                break;
            }
        }
        if removed > 0 {
            self.listener.on_mailbox();
        }
        let _ = s.shutdown().await;
        Ok(())
    }

    /// Telefon właściciela paruje się kodem z ekranu skrzynki.
    async fn mailbox_serve_pair<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        mut s: S,
    ) -> io::Result<()> {
        let secret: [u8; 32] = self.read_timed(wire::read_fixed(&mut s)).await?;
        let ed: [u8; 32] = self.read_timed(wire::read_fixed(&mut s)).await?;
        let sig: [u8; 64] = self.read_timed(wire::read_fixed(&mut s)).await?;
        let ok = self
            .core()
            .mailbox_accept_pairing(&secret, &ed, &sig, now_ms())
            .unwrap_or(false);
        wire::write_ack(&mut s, ok).await?;
        if ok {
            self.listener.on_mailbox();
        }
        let _ = s.shutdown().await;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Skrzynka offline — strona telefonu
    // ------------------------------------------------------------------

    async fn connect_with_retry(
        &self,
        connector: &dyn Connector,
        onion: &str,
    ) -> io::Result<BoxStream> {
        let mut last = io::Error::from(io::ErrorKind::TimedOut);
        for _ in 0..2 {
            match timeout(self.connect_timeout, connector.connect(onion)).await {
                Ok(Ok(s)) => return Ok(s),
                Ok(Err(e)) => last = e,
                Err(_) => last = io::Error::from(io::ErrorKind::TimedOut),
            }
        }
        Err(last)
    }

    /// Paruje telefon ze skrzynką (kod z jej ekranu). Po sukcesie kontakty
    /// dostaną adres skrzynki przy najbliższej wysyłce.
    pub async fn pair_mailbox(&self, connector: &dyn Connector, code: &str) -> Result<(), String> {
        let (onion, secret) = prometh_core::parse_mailbox_code(code).map_err(|e| e.to_string())?;
        let mut s = self
            .connect_with_retry(connector, &onion)
            .await
            .map_err(|e| format!("skrzynka nieosiągalna: {e}"))?;
        let (ed, sig) = self
            .core()
            .mailbox_sign(prometh_core::PURPOSE_PAIR, &secret);
        let exchange = async {
            wire::write_header(&mut s, wire::MAGIC_PAIR).await?;
            wire::write_fixed(&mut s, &secret).await?;
            wire::write_fixed(&mut s, &ed).await?;
            wire::write_fixed(&mut s, &sig).await?;
            self.read_timed(wire::read_ack(&mut s)).await
        };
        let ok = exchange.await.map_err(|e| e.to_string())?;
        let _ = s.shutdown().await;
        if !ok {
            return Err("skrzynka odrzuciła kod (wygasł albo został już użyty)".into());
        }
        self.core()
            .set_my_mailbox(Some(&onion))
            .map_err(|e| e.to_string())?;
        self.request_flush();
        self.listener.on_mailbox();
        Ok(())
    }

    /// Pobiera wiadomości z mojej skrzynki (US-9.3). Zwraca liczbę ramek.
    pub async fn fetch_mailbox(&self, connector: &dyn Connector) -> io::Result<usize> {
        let Some(onion) = self.core().my_mailbox().ok().flatten() else {
            return Ok(0);
        };
        let mut s = self.connect_with_retry(connector, &onion).await?;
        wire::write_header(&mut s, wire::MAGIC_FETCH).await?;
        let challenge: [u8; 32] = self.read_timed(wire::read_fixed(&mut s)).await?;
        let (ed, sig) = self
            .core()
            .mailbox_sign(prometh_core::PURPOSE_FETCH, &challenge);
        wire::write_fixed(&mut s, &ed).await?;
        wire::write_fixed(&mut s, &sig).await?;
        if !self.read_timed(wire::read_ack(&mut s)).await? {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "skrzynka nie rozpoznała właściciela",
            ));
        }
        let mut received = 0;
        loop {
            let n = self.read_timed(wire::read_count(&mut s)).await?;
            if n == 0 || n > FETCH_BATCH {
                break;
            }
            let mut frames = Vec::with_capacity(n as usize);
            for _ in 0..n {
                match self.read_timed(wire::read_frame(&mut s)).await? {
                    Some(f) => frames.push(f),
                    None => return Err(io::ErrorKind::UnexpectedEof.into()),
                }
            }
            for f in &frames {
                let ok = self.process_frame(f, Route::Mailbox);
                received += ok as usize;
                wire::write_ack(&mut s, ok).await?;
            }
        }
        let _ = s.shutdown().await;
        self.listener.on_mailbox();
        Ok(received)
    }

    /// Zostawia ramki w skrzynce odbiorcy (gdy sam odbiorca nie odpowiada).
    async fn deposit(
        &self,
        connector: &dyn Connector,
        mailbox: &str,
        frames: &[OutgoingFrame],
    ) -> usize {
        let Ok(mut stream) = self.connect_with_retry(connector, mailbox).await else {
            self.listener
                .on_send_failure(mailbox, "skrzynka nieosiągalna");
            return 0;
        };
        let mut done = 0;
        let result = async {
            wire::write_header(&mut stream, wire::MAGIC_DEPOSIT).await?;
            for f in frames {
                wire::write_frame(&mut stream, &f.bytes).await?;
                if !self.read_timed(wire::read_ack(&mut stream)).await? {
                    break;
                }
                let _ = self.core().frame_deposited(f.outbox_id, now_ms());
                done += 1;
            }
            Ok::<_, io::Error>(())
        }
        .await;
        if let Err(e) = result {
            self.listener
                .on_send_failure(mailbox, &format!("skrzynka: {e}"));
        }
        let _ = stream.shutdown().await;
        done
    }

    /// Jedno przejście kolejki: wysyła wszystkie gotowe ramki, równolegle do różnych adresów.
    /// Zwraca liczbę ramek potwierdzonych przez odbiorców.
    pub async fn flush_once(&self, connector: &dyn Connector) -> usize {
        let frames = match self.core().due_frames(now_ms()) {
            Ok(f) => f,
            Err(_) => return 0,
        };
        // Kontakty w pobliżu obsługuje łącze lokalne.
        let frames: Vec<OutgoingFrame> = frames
            .into_iter()
            .filter(|f| !self.is_local(f.contact_id))
            .collect();
        let frames = self.claim(frames);
        let ids: Vec<OutboxId> = frames.iter().map(|f| f.outbox_id).collect();
        // Grupowanie po adresie z zachowaniem kolejności nadania.
        let mut groups: BTreeMap<String, Vec<OutgoingFrame>> = BTreeMap::new();
        for f in frames {
            groups.entry(f.onion.clone()).or_default().push(f);
        }
        let sends = groups
            .into_iter()
            .map(|(onion, frames)| self.send_group(connector, onion, frames));
        let sent = futures::future::join_all(sends).await.into_iter().sum();
        self.release(ids);
        sent
    }

    /// Wysyła ramki jednym połączeniem. Ramki idą strumieniowo (bez czekania
    /// na potwierdzenie każdej), a potwierdzenia są odczytywane po kolei —
    /// przez Tor to kilkadziesiąt razy szybciej niż ramka po ramce.
    async fn send_group(
        &self,
        connector: &dyn Connector,
        onion: String,
        frames: Vec<OutgoingFrame>,
    ) -> usize {
        // Połączenie z adresem .onion czasem utyka na pierwszym obwodzie,
        // a druga próba (nowe obwody) się udaje. Bez niej kolejna próba byłaby
        // dopiero po odstępie ponawiania (30 s, 2 min, 10 min…).
        let mut stream = None;
        for _ in 0..2 {
            match timeout(self.connect_timeout, connector.connect(&onion)).await {
                Ok(Ok(s)) => {
                    stream = Some(s);
                    break;
                }
                Ok(Err(e)) => self.listener.on_send_failure(&onion, &e.to_string()),
                Err(_) => self
                    .listener
                    .on_send_failure(&onion, "przekroczono czas łączenia"),
            }
        }
        let Some(mut stream) = stream else {
            // Odbiorca nie odpowiada. Ramki, które już raz się nie udały, a odbiorca
            // ma skrzynkę, zostawiamy w niej (US-9.2); resztę ponowimy później.
            let mut deposited = HashSet::new();
            let mut by_mailbox: BTreeMap<String, Vec<OutgoingFrame>> = BTreeMap::new();
            for f in &frames {
                if let Some(m) = &f.mailbox {
                    by_mailbox.entry(m.clone()).or_default().push(f.clone());
                }
            }
            for (mailbox, list) in by_mailbox {
                let n = self.deposit(connector, &mailbox, &list).await;
                deposited.extend(list[..n].iter().map(|f| f.outbox_id));
            }
            let rest: Vec<OutgoingFrame> = frames
                .into_iter()
                .filter(|f| !deposited.contains(&f.outbox_id))
                .collect();
            self.fail(&rest);
            return 0;
        };
        let (mut reader, mut writer) = tokio::io::split(&mut stream);
        let write_all = async {
            wire::write_magic(&mut writer).await?;
            for f in &frames {
                wire::write_frame(&mut writer, &f.bytes).await?;
            }
            Ok::<_, io::Error>(())
        };
        // Zapis i odczyt potwierdzeń równolegle: odbiorca potwierdza na bieżąco.
        let read_acks = async {
            let mut acked = 0usize;
            for f in &frames {
                match timeout(self.io_timeout, wire::read_ack(&mut reader)).await {
                    Ok(Ok(true)) => {
                        let _ = self
                            .core()
                            .frame_sent_via(f.outbox_id, Route::Tor, now_ms());
                        acked += 1;
                    }
                    _ => break,
                }
            }
            acked
        };
        let (written, acked) = tokio::join!(write_all, read_acks);
        if acked < frames.len() {
            let why = match written {
                Err(e) => format!("zapis: {e}"),
                Ok(()) => format!("potwierdzono {acked} z {}", frames.len()),
            };
            self.listener.on_send_failure(&onion, &why);
            self.fail(&frames[acked..]);
        }
        let _ = writer.shutdown().await;
        acked
    }

    fn fail(&self, frames: &[OutgoingFrame]) {
        let now = now_ms();
        let mut core = self.core();
        for f in frames {
            let _ = core.frame_failed(f.outbox_id, now);
        }
    }

    /// Pętla wysyłki: przegląda kolejkę co `interval` albo na żądanie.
    ///
    /// Każdy adres ma własne zadanie: wolny albo niedostępny odbiorca (łączenie
    /// trwa do 90 s) nie wstrzymuje wiadomości do pozostałych (US-3.1).
    pub async fn run_flush_loop(
        self: Arc<Self>,
        connector: Arc<dyn Connector>,
        interval: Duration,
    ) {
        loop {
            self.spawn_sends(&connector);
            tokio::select! {
                _ = self.flush.notified() => {}
                _ = tokio::time::sleep(interval) => {}
            }
        }
    }

    /// Uruchamia wysyłkę do każdego adresu, do którego nic teraz nie idzie.
    pub fn spawn_sends(self: &Arc<Self>, connector: &Arc<dyn Connector>) {
        let frames = match self.core().due_frames(now_ms()) {
            Ok(f) => f,
            Err(_) => return,
        };
        let frames: Vec<OutgoingFrame> = frames
            .into_iter()
            .filter(|f| !self.is_local(f.contact_id))
            .collect();
        let mut groups: BTreeMap<String, Vec<OutgoingFrame>> = BTreeMap::new();
        for f in frames {
            groups.entry(f.onion.clone()).or_default().push(f);
        }
        for (onion, frames) in groups {
            let fresh = self
                .busy
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(onion.clone());
            if !fresh {
                continue;
            }
            let frames = self.claim(frames);
            if frames.is_empty() {
                self.busy
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .remove(&onion);
                continue;
            }
            let engine = self.clone();
            let connector = connector.clone();
            tokio::spawn(async move {
                let ids: Vec<OutboxId> = frames.iter().map(|f| f.outbox_id).collect();
                let acked = engine
                    .send_group(connector.as_ref(), onion.clone(), frames)
                    .await;
                engine.release(ids);
                engine
                    .busy
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .remove(&onion);
                // Postęp (np. kolejne okno fragmentów pliku) — od razu następna porcja.
                if acked > 0 {
                    engine.flush.notify_one();
                }
            });
        }
    }
}
