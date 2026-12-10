//! Treść po odszyfrowaniu (koperta postcard: wersja + rodzaj wiadomości).
#![no_main]
use libfuzzer_sys::fuzz_target;
use prometh_core::internals::Envelope;

fuzz_target!(|data: &[u8]| {
    if let Ok(env) = Envelope::from_bytes(data) {
        let again = env.to_bytes().expect("ponowne kodowanie poprawnej koperty");
        let back = Envelope::from_bytes(&again).expect("odczyt własnego kodowania");
        assert_eq!(back.to_bytes().unwrap(), again);
    }
});
