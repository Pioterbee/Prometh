//! Silnik wymiany ramek — niezależny od Tora, więc testowalny na symulowanej sieci.

use std::collections::BTreeMap;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use prometh_core::{ContactId, Event, OutgoingFrame, Prometh};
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
}

impl NetStatus {
    pub fn new(phase: NetPhase) -> Self {
        NetStatus {
            phase,
            bootstrap_percent: 0,
            onion: None,
            detail: String::new(),
        }
    }
}

/// Odbiorca powiadomień o zdarzeniach (nowe wiadomości, statusy).
pub trait Listener: Send + Sync + 'static {
    fn on_event(&self, event: Event);
    fn on_status(&self, status: NetStatus);
}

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
    listener: Arc<dyn Listener>,
    flush: Notify,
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
    }

    /// Obsługuje połączenie przychodzące: odbiera ramki i potwierdza każdą.
    pub async fn handle_incoming<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        mut s: S,
    ) -> io::Result<()> {
        timeout(self.io_timeout, wire::read_magic(&mut s))
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
        loop {
            let frame = match timeout(self.io_timeout, wire::read_frame(&mut s)).await {
                Ok(Ok(Some(f))) => f,
                Ok(Ok(None)) => break,
                Ok(Err(e)) => return Err(e),
                Err(_) => return Err(io::ErrorKind::TimedOut.into()),
            };
            let result = self.core().receive_frame(&frame, now_ms());
            match result {
                Ok(event) => {
                    wire::write_ack(&mut s, true).await?;
                    if let Some(contact_id) = event_contact(&event) {
                        // Kontakt właśnie do nas napisał — jest online, wysyłamy mu kolejkę.
                        let _ = self.core().contact_online(contact_id, now_ms());
                        self.request_flush();
                    }
                    if !matches!(event, Event::Duplicate) {
                        self.listener.on_event(event);
                    }
                }
                Err(_) => wire::write_ack(&mut s, false).await?,
            }
        }
        let _ = s.shutdown().await;
        Ok(())
    }

    /// Jedno przejście kolejki: wysyła wszystkie gotowe ramki, równolegle do różnych adresów.
    /// Zwraca liczbę ramek potwierdzonych przez odbiorców.
    pub async fn flush_once(&self, connector: &dyn Connector) -> usize {
        let frames = match self.core().due_frames(now_ms()) {
            Ok(f) => f,
            Err(_) => return 0,
        };
        // Grupowanie po adresie z zachowaniem kolejności nadania.
        let mut groups: BTreeMap<String, Vec<OutgoingFrame>> = BTreeMap::new();
        for f in frames {
            groups.entry(f.onion.clone()).or_default().push(f);
        }
        let sends = groups
            .into_iter()
            .map(|(onion, frames)| self.send_group(connector, onion, frames));
        futures::future::join_all(sends).await.into_iter().sum()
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
        let mut stream = match timeout(self.connect_timeout, connector.connect(&onion)).await {
            Ok(Ok(s)) => s,
            _ => {
                self.fail(&frames);
                return 0;
            }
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
                        let _ = self.core().frame_sent(f.outbox_id, now_ms());
                        acked += 1;
                    }
                    _ => break,
                }
            }
            acked
        };
        let (_, acked) = tokio::join!(write_all, read_acks);
        if acked < frames.len() {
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
    pub async fn run_flush_loop(
        self: Arc<Self>,
        connector: Arc<dyn Connector>,
        interval: Duration,
    ) {
        loop {
            // Postęp (np. kolejne okno fragmentów pliku) — od razu następna porcja.
            if self.flush_once(connector.as_ref()).await > 0 {
                tokio::task::yield_now().await;
                continue;
            }
            tokio::select! {
                _ = self.flush.notified() => {}
                _ = tokio::time::sleep(interval) => {}
            }
        }
    }
}
