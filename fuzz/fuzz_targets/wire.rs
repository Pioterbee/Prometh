//! Połączenie przychodzące przez Tor: nagłówek PROMETH1, długości ramek, potwierdzenia.
#![no_main]
use std::sync::{Arc, Mutex, OnceLock};

use libfuzzer_sys::fuzz_target;
use prometh_core::{Event, Prometh};
use prometh_net::{Engine, Listener, NetStatus};
use tokio::io::AsyncWriteExt;

struct Quiet;
impl Listener for Quiet {
    fn on_event(&self, _: Event) {}
    fn on_status(&self, _: NetStatus) {}
}

fn engine() -> &'static (Arc<Engine>, tempfile::TempDir) {
    static E: OnceLock<(Arc<Engine>, tempfile::TempDir)> = OnceLock::new();
    E.get_or_init(|| {
        let dir = tempfile::TempDir::new().unwrap();
        let mut core = Prometh::open(dir.path().join("w.db"), &[6; 32]).unwrap();
        core.set_profile("Fuzz", "f.onion").unwrap();
        (
            Engine::new(Arc::new(Mutex::new(core)), Arc::new(Quiet)),
            dir,
        )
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
        let task = tokio::spawn(async move { engine.handle_incoming(server).await });
        let _ = client.write_all(data).await;
        drop(client);
        let _ = task.await;
    });
});
