//! Parser ramki (nagłówek, typ, klucz nadawcy, długość, dopełnienie).
#![no_main]
use libfuzzer_sys::fuzz_target;
use prometh_core::internals::Frame;

fuzz_target!(|data: &[u8]| {
    if let Ok(frame) = Frame::decode(data) {
        // Poprawna ramka musi dać się zakodować i odczytać tak samo.
        let again = frame.encode().expect("ponowne kodowanie poprawnej ramki");
        let back = Frame::decode(&again).expect("odczyt własnego kodowania");
        assert_eq!(back.encode().unwrap(), again);
    }
});
