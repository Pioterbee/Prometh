//! Łącze bezpośrednie z telefonem obok — Bluetooth albo wspólna sieć Wi-Fi
//! (US-5.1, US-5.2, US-2.5).
//!
//! Aplikacja sama znajduje telefon (radio jest po stronie Androida) i podaje
//! tu gotowy strumień bajtów. Przez łącze idą **te same zaszyfrowane ramki**
//! co przez Tor, w obie strony naraz.
//!
//! Powitanie łącza:
//!
//! ```text
//! łączący:   "PROMETHL" | 'C' | mój klucz Curve25519 [32]
//! przyjmujący: "PROMETHL" | 'C' | jego klucz Curve25519 [32]
//! ```
//!
//! Łączący zna rozmówcę (rozpoznał jego oznaczenie), więc ujawnia się
//! pierwszy; przyjmujący odpowiada tylko znanemu kontaktowi — albo komuś
//! nowemu, jeśli ma ważne zaproszenie (parowanie bez internetu). Obcy nie
//! dowie się, kim jest przyjmujący.
//!
//! Wymiana wizytówek (osoby w pobliżu, US-2.5):
//!
//! ```text
//! łączący:     "PROMETHL" | 'V' | dł. u16 | wizytówka
//! przyjmujący: "PROMETHL" | 'V' | dł. u16 | wizytówka   (tylko gdy jest widoczny)
//! ```
//!
//! Po powitaniu 'C' obie strony wysyłają rekordy:
//! `0x01 | dł. u32 | ramka` (odbiorca odpowiada `0x02 | 0x01/0x00`),
//! `0x03` — sygnał życia co 20 s,
//! `0x04 | dł. u32 | pakiet mesh` — wiadomość do przewiezienia dalej (US-5.4),
//! bez potwierdzenia (duplikaty odrzuca rdzeń). Pakiety dostają tylko kontakty,
//! które przysłały klucz mesh, czyli znają ten rekord.

use std::collections::VecDeque;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use prometh_core::{ContactId, ContactState, Event, MeshOutcome, OutboxId, Route, MESH_MAX_PACKET};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::Mutex as AsyncMutex;
use tokio::time::timeout;

use crate::engine::{now_ms, Engine};
use crate::wire::MAX_FRAME;

pub const LOCAL_MAGIC: &[u8; 8] = b"PROMETHL";
const MODE_CONTACT: u8 = b'C';
const MODE_CARD: u8 = b'V';
const REC_FRAME: u8 = 0x01;
const REC_ACK: u8 = 0x02;
const REC_PING: u8 = 0x03;
const REC_MESH: u8 = 0x04;
/// Ile ramek naraz czeka na potwierdzenie.
const WINDOW: usize = 32;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);
const PING_EVERY: Duration = Duration::from_secs(20);
/// Brak jakichkolwiek danych tak długo = telefon się oddalił.
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_CARD: usize = 2048;

/// Rola telefonu na łączu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkMode {
    /// Łączę się z rozpoznanym kontaktem.
    Contact,
    /// Wymieniam wizytówki z osobą w pobliżu (US-2.5).
    Card,
    /// Ktoś łączy się ze mną.
    Accept,
}

/// Stan jednego łącza; sprzątany także wtedy, gdy zadanie łącza zostanie przerwane.
struct LinkState {
    route: Route,
    in_flight: Arc<std::sync::Mutex<VecDeque<OutboxId>>>,
    contact: Arc<std::sync::Mutex<Option<ContactId>>>,
}

struct LinkGuard {
    engine: Arc<Engine>,
    state: LinkState,
    sender: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for LinkGuard {
    fn drop(&mut self) {
        if let Some(s) = self.sender.take() {
            s.abort();
        }
        self.engine.cleanup(&self.state);
    }
}

/// Odbiorca wizytówki osoby w pobliżu.
pub trait CardSink: Send + Sync {
    fn on_card(&self, card: String);
}

fn bad(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

async fn write_card<S: AsyncWrite + Unpin>(s: &mut S, card: &str) -> io::Result<()> {
    if card.len() > MAX_CARD {
        return Err(bad("wizytówka za duża"));
    }
    s.write_all(LOCAL_MAGIC).await?;
    s.write_all(&[MODE_CARD]).await?;
    s.write_all(&(card.len() as u16).to_be_bytes()).await?;
    s.write_all(card.as_bytes()).await?;
    s.flush().await
}

async fn read_card_body<S: AsyncRead + Unpin>(s: &mut S) -> io::Result<String> {
    let mut len = [0u8; 2];
    s.read_exact(&mut len).await?;
    let len = u16::from_be_bytes(len) as usize;
    if len == 0 || len > MAX_CARD {
        return Err(bad("zła długość wizytówki"));
    }
    let mut buf = vec![0u8; len];
    s.read_exact(&mut buf).await?;
    String::from_utf8(buf).map_err(|_| bad("wizytówka nie jest tekstem"))
}

async fn read_header<S: AsyncRead + Unpin>(s: &mut S) -> io::Result<u8> {
    let mut magic = [0u8; 9];
    s.read_exact(&mut magic).await?;
    if &magic[..8] != LOCAL_MAGIC {
        return Err(bad("zły nagłówek łącza"));
    }
    Ok(magic[8])
}

impl Engine {
    /// Obsługuje jedno łącze lokalne do końca (rozłączenie, oddalenie się
    /// telefonu albo błąd). `cards` dostaje wizytówki osób w pobliżu.
    pub async fn run_link<S>(
        self: Arc<Self>,
        mut s: S,
        route: Route,
        mode: LinkMode,
        cards: Arc<dyn CardSink>,
    ) -> io::Result<()>
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let me = self.core().identity_key();
        let peer: [u8; 32] = match mode {
            LinkMode::Card => {
                let card = self
                    .visible_card
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone()
                    .ok_or_else(|| bad("widoczność wyłączona"))?;
                timeout(HANDSHAKE_TIMEOUT, async {
                    write_card(&mut s, &card).await?;
                    if read_header(&mut s).await? != MODE_CARD {
                        return Err(bad("oczekiwano wizytówki"));
                    }
                    cards.on_card(read_card_body(&mut s).await?);
                    Ok::<_, io::Error>(())
                })
                .await
                .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
                let _ = s.shutdown().await;
                return Ok(());
            }
            LinkMode::Contact => timeout(HANDSHAKE_TIMEOUT, async {
                s.write_all(LOCAL_MAGIC).await?;
                s.write_all(&[MODE_CONTACT]).await?;
                s.write_all(&me).await?;
                s.flush().await?;
                if read_header(&mut s).await? != MODE_CONTACT {
                    return Err(bad("oczekiwano powitania kontaktu"));
                }
                let mut peer = [0u8; 32];
                s.read_exact(&mut peer).await?;
                Ok::<_, io::Error>(peer)
            })
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??,
            LinkMode::Accept => {
                let header = timeout(HANDSHAKE_TIMEOUT, read_header(&mut s))
                    .await
                    .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
                match header {
                    MODE_CARD => {
                        let theirs = timeout(HANDSHAKE_TIMEOUT, read_card_body(&mut s))
                            .await
                            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
                        let mine = self
                            .visible_card
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .clone();
                        // Niewidoczny telefon nie odpowiada i nie zbiera cudzych wizytówek.
                        let Some(mine) = mine else {
                            return Ok(());
                        };
                        write_card(&mut s, &mine).await?;
                        cards.on_card(theirs);
                        let _ = s.shutdown().await;
                        return Ok(());
                    }
                    MODE_CONTACT => {
                        let mut peer = [0u8; 32];
                        timeout(HANDSHAKE_TIMEOUT, s.read_exact(&mut peer))
                            .await
                            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
                        if !self.accepts(&peer) {
                            return Ok(());
                        }
                        s.write_all(LOCAL_MAGIC).await?;
                        s.write_all(&[MODE_CONTACT]).await?;
                        s.write_all(&me).await?;
                        s.flush().await?;
                        peer
                    }
                    _ => return Err(bad("nieznany rodzaj łącza")),
                }
            }
        };
        self.exchange(s, route, peer).await
    }

    fn cleanup(&self, guard: &LinkState) {
        let pending: Vec<OutboxId> = guard
            .in_flight
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .drain(..)
            .collect();
        self.release(pending);
        if let Some(id) = *guard.contact.lock().unwrap_or_else(|p| p.into_inner()) {
            self.unregister(id, guard.route);
        }
    }

    /// Czy rozmawiać z tym kluczem: znany, niezablokowany kontakt albo ktoś
    /// nowy, gdy mam ważne zaproszenie.
    fn accepts(&self, peer: &[u8; 32]) -> bool {
        let core = self.core();
        match core.contact_by_key(peer) {
            Ok(Some(c)) => c.state != ContactState::Blocked,
            Ok(None) => core.has_open_invites(now_ms()).unwrap_or(false),
            Err(_) => false,
        }
    }

    fn resolve(&self, peer: &[u8; 32]) -> Option<ContactId> {
        match self.core().contact_by_key(peer) {
            Ok(Some(c)) if c.state != ContactState::Blocked => Some(c.id),
            _ => None,
        }
    }

    fn register(&self, contact_id: ContactId, route: Route) {
        {
            let mut local = self.local.lock().unwrap_or_else(|p| p.into_inner());
            local.entry(contact_id).or_default().push(route);
        }
        // Kontakt jest obok — kolejka do niego bez czekania na ponowienie.
        let _ = self.core().contact_online(contact_id, now_ms());
        self.listener.on_nearby(self.nearby());
    }

    fn unregister(&self, contact_id: ContactId, route: Route) {
        {
            let mut local = self.local.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(routes) = local.get_mut(&contact_id) {
                if let Some(i) = routes.iter().position(|r| *r == route) {
                    routes.remove(i);
                }
                if routes.is_empty() {
                    local.remove(&contact_id);
                }
            }
        }
        self.listener.on_nearby(self.nearby());
        // To, co nie doszło łączem, pójdzie przez Tor.
        self.request_flush();
    }

    /// Wymiana ramek w obie strony po powitaniu.
    async fn exchange<S>(self: Arc<Self>, s: S, route: Route, peer: [u8; 32]) -> io::Result<()>
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (mut reader, writer) = tokio::io::split(s);
        let writer = Arc::new(AsyncMutex::new(writer));
        let in_flight: Arc<std::sync::Mutex<VecDeque<OutboxId>>> = Default::default();
        let contact: Arc<std::sync::Mutex<Option<ContactId>>> =
            Arc::new(std::sync::Mutex::new(self.resolve(&peer)));
        if let Some(id) = *contact.lock().unwrap_or_else(|p| p.into_inner()) {
            self.register(id, route);
        }
        let done = Arc::new(tokio::sync::Notify::new());

        // Nadawca: ramki dla rozmówcy + sygnał życia.
        let sender = {
            let engine = self.clone();
            let writer = writer.clone();
            let in_flight = in_flight.clone();
            let contact = contact.clone();
            let done = done.clone();
            tokio::spawn(async move {
                let mut last_write = tokio::time::Instant::now();
                loop {
                    let cid = *contact.lock().unwrap_or_else(|p| p.into_inner());
                    if let Some(cid) = cid {
                        let room =
                            WINDOW.saturating_sub(in_flight.lock().map(|q| q.len()).unwrap_or(0));
                        if room > 0 {
                            let frames = engine
                                .core()
                                .due_frames_for(cid, now_ms())
                                .unwrap_or_default();
                            let frames = engine.claim_up_to(frames, room);
                            for (i, f) in frames.iter().enumerate() {
                                let mut w = writer.lock().await;
                                let r = async {
                                    w.write_all(&[REC_FRAME]).await?;
                                    w.write_all(&(f.bytes.len() as u32).to_be_bytes()).await?;
                                    w.write_all(&f.bytes).await?;
                                    w.flush().await
                                }
                                .await;
                                if r.is_err() {
                                    engine.release(frames[i..].iter().map(|f| f.outbox_id));
                                    done.notify_one();
                                    return;
                                }
                                in_flight
                                    .lock()
                                    .unwrap_or_else(|p| p.into_inner())
                                    .push_back(f.outbox_id);
                                last_write = tokio::time::Instant::now();
                            }
                        }
                        // Pakiety mesh do przewiezienia dalej albo właśnie do niego (US-5.4).
                        let packets = engine
                            .core()
                            .mesh_outgoing(cid, now_ms())
                            .unwrap_or_default();
                        for (id, packet) in packets {
                            let mut w = writer.lock().await;
                            let r = async {
                                w.write_all(&[REC_MESH]).await?;
                                w.write_all(&(packet.len() as u32).to_be_bytes()).await?;
                                w.write_all(&packet).await?;
                                w.flush().await
                            }
                            .await;
                            if r.is_err() {
                                done.notify_one();
                                return;
                            }
                            let _ = engine.core().mesh_forwarded(&id, cid);
                            last_write = tokio::time::Instant::now();
                        }
                    }
                    if last_write.elapsed() >= PING_EVERY {
                        let mut w = writer.lock().await;
                        if w.write_all(&[REC_PING]).await.is_err() || w.flush().await.is_err() {
                            done.notify_one();
                            return;
                        }
                        last_write = tokio::time::Instant::now();
                    }
                    tokio::select! {
                        _ = engine.local_flush.notified() => {}
                        _ = tokio::time::sleep(Duration::from_millis(1000)) => {}
                    }
                }
            })
        };

        // Sprzątanie (zwolnienie ramek, „w pobliżu”) przy każdym zakończeniu.
        let guard = LinkGuard {
            engine: self.clone(),
            state: LinkState {
                route,
                in_flight: in_flight.clone(),
                contact: contact.clone(),
            },
            sender: Some(sender),
        };

        // Odbiorca: ramki od rozmówcy i potwierdzenia naszych.
        let result: io::Result<()> = async {
            loop {
                let mut kind = [0u8; 1];
                let got = tokio::select! {
                    r = timeout(IDLE_TIMEOUT, reader.read_exact(&mut kind)) => r,
                    _ = done.notified() => return Ok(()),
                };
                match got {
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
                    Ok(Err(e)) => return Err(e),
                    Err(_) => return Err(io::ErrorKind::TimedOut.into()),
                }
                match kind[0] {
                    REC_PING => {}
                    REC_ACK => {
                        let mut ok = [0u8; 1];
                        reader.read_exact(&mut ok).await?;
                        let id = in_flight
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .pop_front()
                            .ok_or_else(|| bad("potwierdzenie bez ramki"))?;
                        {
                            let mut core = self.core();
                            if ok[0] == 0x01 {
                                let _ = core.frame_sent_via(id, route, now_ms());
                            } else {
                                let _ = core.frame_failed(id, now_ms());
                            }
                        }
                        self.release([id]);
                        self.local_flush.notify_waiters();
                    }
                    REC_FRAME => {
                        let mut len = [0u8; 4];
                        reader.read_exact(&mut len).await?;
                        let len = u32::from_be_bytes(len) as usize;
                        if len == 0 || len > MAX_FRAME {
                            return Err(bad("zła długość ramki"));
                        }
                        let mut frame = vec![0u8; len];
                        reader.read_exact(&mut frame).await?;
                        let result = self.core().receive_frame_via(&frame, route, now_ms());
                        {
                            let mut w = writer.lock().await;
                            w.write_all(&[REC_ACK, u8::from(result.is_ok())]).await?;
                            w.flush().await?;
                        }
                        if let Ok(event) = result {
                            // Parowanie bez internetu: po powitaniu rozmówca staje się kontaktem.
                            let known = *contact.lock().unwrap_or_else(|p| p.into_inner());
                            if known.is_none() {
                                if let Some(id) = self.resolve(&peer) {
                                    *contact.lock().unwrap_or_else(|p| p.into_inner()) = Some(id);
                                    self.register(id, route);
                                }
                            }
                            // Odpowiedź (potwierdzenie, akceptacja) od razu tym łączem.
                            self.local_flush.notify_waiters();
                            if !matches!(event, Event::Duplicate) {
                                self.listener.on_event(event);
                            }
                        }
                    }
                    REC_MESH => {
                        let mut len = [0u8; 4];
                        reader.read_exact(&mut len).await?;
                        let len = u32::from_be_bytes(len) as usize;
                        if len == 0 || len > MESH_MAX_PACKET {
                            return Err(bad("zła długość pakietu mesh"));
                        }
                        let mut packet = vec![0u8; len];
                        reader.read_exact(&mut packet).await?;
                        let from = *contact.lock().unwrap_or_else(|p| p.into_inner());
                        let Some(from) = from else { continue };
                        let outcome = self.core().mesh_receive(&packet, from, now_ms());
                        match outcome {
                            Ok(MeshOutcome::Delivered(event)) => {
                                // Odpowiedź (potwierdzenie) może pojechać tą samą drogą.
                                self.local_flush.notify_waiters();
                                self.request_flush();
                                if !matches!(event, Event::Duplicate) {
                                    self.listener.on_event(event);
                                }
                            }
                            // Pakiet do przewiezienia — inne łącza mogą go wziąć od razu.
                            Ok(MeshOutcome::Relaying) => self.local_flush.notify_waiters(),
                            _ => {}
                        }
                    }
                    _ => return Err(bad("nieznany rekord")),
                }
            }
        }
        .await;

        drop(guard);
        let _ = writer.lock().await.shutdown().await;
        result
    }
}
