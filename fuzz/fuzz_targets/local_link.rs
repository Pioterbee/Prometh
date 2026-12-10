//! Łącze lokalne (Bluetooth, Wi-Fi) od strony przyjmującej: powitanie,
//! wizytówki i rekordy ramek od dowolnego telefonu w pobliżu.
#![no_main]
use std::sync::{Arc, Mutex, OnceLock};

use libfuzzer_sys::fuzz_target;
use prometh_core::{Event, InviteKind, Prometh, Route, QR_INVITE_TTL_MS};
use prometh_net::{CardSink, Engine, LinkMode, Listener, NetStatus};
use tokio::io::AsyncWriteExt;

struct Quiet;
impl Listener for Quiet {
    fn on_event(&self, _: Event) {}
    fn on_status(&self, _: NetStatus) {}
}
impl CardSink for Quiet {
    fn on_card(&self, _: String) {}
}

fn engine() -> &'static (Arc<Engine>, tempfile::TempDir) {
    static E: OnceLock<(Arc<Engine>, tempfile::TempDir)> = OnceLock::new();
    E.get_or_init(|| {
        let dir = tempfile::TempDir::new().unwrap();
        let mut core = Prometh::open(dir.path().join("l.db"), &[8; 32]).unwrap();
        core.set_profile("Fuzz", "f.onion").unwrap();
        // Otwarte zaproszenie (nieznany telefon jest przyjmowany) i widoczność.
        let far = i64::MAX / 4;
        core.create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, far - QR_INVITE_TTL_MS)
            .unwrap();
        let card = core.nearby_card(0).unwrap();
        let engine = Engine::new(Arc::new(Mutex::new(core)), Arc::new(Quiet));
        engine.set_visible_card(Some(card));
        (engine, dir)
    })
}

fuzz_target!(|data: &[u8]| {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (mut client, server) = tokio::io::duplex(64 * 1024);
        let engine = engine().0.clone();
        let task = tokio::spawn(async move {
            engine
                .run_link(server, Route::Bluetooth, LinkMode::Accept, Arc::new(Quiet))
                .await
        });
        let _ = client.write_all(data).await;
        drop(client);
        let _ = task.await;
    });
});
