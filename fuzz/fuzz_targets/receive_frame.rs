//! Cała ścieżka odbioru w rdzeniu: ramka → sesja Olm → koperta → baza.
//! Wejście pochodzi od dowolnego nadawcy w sieci, więc nic nie może tu panikować.
#![no_main]
use std::sync::{Mutex, OnceLock};

use libfuzzer_sys::fuzz_target;
use prometh_core::{InviteKind, Prometh, QR_INVITE_TTL_MS};

struct State {
    core: Prometh,
    _dir: tempfile::TempDir,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| {
        let dir = tempfile::TempDir::new().unwrap();
        let mut core = Prometh::open(dir.path().join("f.db"), &[5; 32]).unwrap();
        core.set_profile("Fuzz", &format!("f{}.onion", "q".repeat(55)))
            .unwrap();
        // Otwarte zaproszenie — ramki „powitania” przechodzą głębiej.
        core.create_invite(InviteKind::Qr, QR_INVITE_TTL_MS * 1000, 0)
            .unwrap();
        Mutex::new(State { core, _dir: dir })
    })
}

fuzz_target!(|data: &[u8]| {
    let mut s = state().lock().unwrap();
    let _ = s.core.receive_frame(data, 1_000);
});
