//! Zaproszenie z kodu QR albo linku (tekst od obcej osoby).
#![no_main]
use libfuzzer_sys::fuzz_target;
use prometh_core::{Invite, INVITE_PREFIX};

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = Invite::decode(text);
        let _ = Invite::decode(&format!("{INVITE_PREFIX}{text}"));
    }
});
