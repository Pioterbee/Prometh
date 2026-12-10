//! # prometh-net
//!
//! Transport komunikatora Prometh. Każdy telefon uruchamia własną usługę
//! cebulową Tor (przez [Arti](https://gitlab.torproject.org/tpo/core/arti)),
//! a ramki z kolejki rdzenia są wysyłane bezpośrednio na adres `.onion`
//! kontaktu — bez serwera pośredniczącego.
//!
//! - [`wire`] — protokół na strumieniu (ramki z potwierdzeniami),
//! - [`engine`] — wymiana ramek z rdzeniem, niezależna od Tora,
//! - [`local`] — łącze bezpośrednie z telefonem obok (Bluetooth, Wi-Fi),
//! - [`tor`] — uruchomienie Tora, własna usługa `.onion`, łączenie z kontaktami.

pub mod engine;
pub mod local;
pub mod reachability;
pub mod tor;
pub mod wire;

pub use engine::{
    now_ms, BoxStream, ConnectFuture, Connector, Engine, Listener, NearbyPeer, NetPhase, NetStatus,
    SharedCore,
};
pub use local::{CardSink, LinkMode};
pub use tor::{TorNetwork, SERVICE_PORT};
