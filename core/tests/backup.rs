//! Kopia zapasowa, przeniesienie na nowy telefon i odnowienie sesji.

use prometh_core::*;
use tempfile::TempDir;

const T0: i64 = 1_767_225_600_000;

struct Phone {
    core: Prometh,
    onion: String,
    dir: TempDir,
}

impl Phone {
    fn new(name: &str) -> Phone {
        let dir = TempDir::new().unwrap();
        let mut core = Prometh::open(dir.path().join("p.db"), &[1; 32]).unwrap();
        let onion = format!("{}{}.onion", name.to_lowercase(), "q".repeat(50));
        core.set_profile(name, &onion).unwrap();
        Phone { core, onion, dir }
    }
}

fn deliver(from: &mut Phone, to: &mut Phone, now: i64) -> Vec<Event> {
    let mut out = Vec::new();
    // Tylko ramki do tego telefonu (inne kontakty mogą mieć swoje w kolejce).
    for f in from.core.due_frames(now).unwrap() {
        if f.onion != to.onion {
            continue;
        }
        out.push(to.core.receive_frame(&f.bytes, now).unwrap());
        from.core.frame_sent(f.outbox_id, now).unwrap();
    }
    out
}

fn pair(a: &mut Phone, b: &mut Phone) -> (ContactId, ContactId) {
    let qr = a
        .core
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, T0)
        .unwrap();
    let a_in_b = b.core.accept_invite(&qr, T0).unwrap();
    for _ in 0..3 {
        deliver(b, a, T0);
        deliver(a, b, T0);
    }
    let b_in_a = a.core.contacts().unwrap()[0].id;
    (b_in_a, a_in_b)
}

fn texts(p: &Phone, c: ContactId) -> Vec<String> {
    p.core
        .messages(c)
        .unwrap()
        .into_iter()
        .map(|m| m.text)
        .collect()
}

const PASSWORD: &str = "kotek-ma-12-znaków";

#[test]
fn move_to_new_phone_and_keep_talking() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair(&mut ania, &mut bartek);

    bartek
        .core
        .send_text(ania_id, "przed kopią", None, T0 + 1)
        .unwrap();
    deliver(&mut bartek, &mut ania, T0 + 1);
    deliver(&mut ania, &mut bartek, T0 + 1);
    ania.core.rename_contact(bartek_id, Some("Bartuś")).unwrap();

    let onion_key = BackupFile {
        path: "keystore/hss/prometh/ks_hs_id.ed25519_expanded_private".into(),
        bytes: vec![42; 64],
    };
    let backup = ania
        .core
        .export_backup(PASSWORD, vec![onion_key.clone()], T0 + 2)
        .unwrap();
    assert_eq!(ania.core.last_backup_at().unwrap(), Some(T0 + 2));

    // Rozmowa toczy się dalej po zrobieniu kopii — ratchet idzie naprzód.
    ania.core
        .send_text(bartek_id, "po kopii", None, T0 + 3)
        .unwrap();
    deliver(&mut ania, &mut bartek, T0 + 3);
    deliver(&mut bartek, &mut ania, T0 + 3);
    let profile_before = ania.core.profile().unwrap();
    let safety_before = bartek.core.safety_number(ania_id).unwrap();

    // Telefon Ani ginie. Nowy telefon, nowy klucz bazy, kopia z pliku.
    drop(ania);
    let dir = TempDir::new().unwrap();
    let (core, files) = Prometh::restore_backup(
        dir.path().join("nowy.db"),
        &[9; 32],
        &backup,
        PASSWORD,
        T0 + 10,
    )
    .unwrap();
    assert_eq!(files, vec![onion_key]);
    let mut ania2 = Phone {
        core,
        onion: profile_before.onion.clone(),
        dir,
    };

    // Ta sama tożsamość, adres, kontakty i historia (do chwili kopii).
    assert_eq!(ania2.core.profile().unwrap(), profile_before);
    let c = ania2.core.contact(bartek_id).unwrap();
    assert_eq!(c.display_name(), "Bartuś");
    assert!(c.verified && c.renewing_session);
    assert_eq!(texts(&ania2, bartek_id), ["przed kopią"]);
    assert_eq!(ania2.core.safety_number(bartek_id).unwrap(), safety_before);

    // Pisze w trakcie odnawiania — wiadomość czeka na nową sesję.
    ania2
        .core
        .send_text(bartek_id, "mam nowy telefon", None, T0 + 11)
        .unwrap();

    // Odnowienie: prośba → oferta klucza → nowa sesja.
    let ev = deliver(&mut ania2, &mut bartek, T0 + 12);
    assert_eq!(
        ev,
        vec![Event::SessionRenewalRequested {
            contact_id: ania_id
        }]
    );
    let ev = deliver(&mut bartek, &mut ania2, T0 + 13);
    assert_eq!(
        ev,
        vec![Event::SessionRenewed {
            contact_id: bartek_id
        }]
    );
    assert!(!ania2.core.contact(bartek_id).unwrap().renewing_session);

    let ev = deliver(&mut ania2, &mut bartek, T0 + 14);
    assert_eq!(
        ev[0],
        Event::ContactChangedDevice {
            contact_id: ania_id
        }
    );
    // Dalej wiadomości i (bez śladu w historii) klucz w pobliżu z nowego telefonu.
    assert!(ev[1..]
        .iter()
        .all(|e| matches!(e, Event::MessageReceived { .. } | Event::Duplicate)));
    assert!(texts(&bartek, ania_id).contains(&"mam nowy telefon".to_string()));

    // Rozmowa w obie strony działa dalej.
    bartek
        .core
        .send_text(ania_id, "witaj z powrotem", None, T0 + 15)
        .unwrap();
    deliver(&mut bartek, &mut ania2, T0 + 15);
    deliver(&mut ania2, &mut bartek, T0 + 15);
    assert!(texts(&ania2, bartek_id).contains(&"witaj z powrotem".to_string()));
    let mine = ania2.core.messages(bartek_id).unwrap();
    let sent = mine.iter().find(|m| m.text == "mam nowy telefon").unwrap();
    assert_eq!(sent.status, MessageStatus::Delivered);
}

#[test]
fn contact_messages_waiting_for_old_session_are_resent() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair(&mut ania, &mut bartek);
    let backup = ania.core.export_backup(PASSWORD, vec![], T0).unwrap();
    drop(ania);

    // Bartek pisze do Ani, zanim ta przywróci kopię — ramka dla starej sesji.
    bartek
        .core
        .send_text(ania_id, "halo?", None, T0 + 1)
        .unwrap();

    let dir = TempDir::new().unwrap();
    let (core, _) =
        Prometh::restore_backup(dir.path().join("n.db"), &[5; 32], &backup, PASSWORD, T0 + 2)
            .unwrap();
    let mut ania2 = Phone {
        core,
        onion: bartek.core.contact(ania_id).unwrap().onion,
        dir,
    };
    // Stara ramka Bartka nie da się odszyfrować na nowym telefonie…
    let stale = bartek.core.due_frames(T0 + 2).unwrap();
    assert!(matches!(
        ania2.core.receive_frame(&stale[0].bytes, T0 + 2).unwrap(),
        Event::Rejected(_)
    ));
    // …ale po odnowieniu sesji Bartek szyfruje ją od nowa i dociera.
    deliver(&mut ania2, &mut bartek, T0 + 3);
    deliver(&mut bartek, &mut ania2, T0 + 4);
    deliver(&mut ania2, &mut bartek, T0 + 5);
    deliver(&mut bartek, &mut ania2, T0 + 6);
    assert_eq!(texts(&ania2, bartek_id), ["halo?"]);
}

#[test]
fn backup_password_and_integrity() {
    let mut ania = Phone::new("Ania");
    assert!(matches!(
        ania.core.export_backup("krótkie", vec![], T0),
        Err(Error::InvalidBackup(_))
    ));
    assert!(matches!(
        ania.core.export_backup(
            PASSWORD,
            vec![BackupFile {
                path: "../../etc/passwd".into(),
                bytes: vec![]
            }],
            T0
        ),
        Err(Error::InvalidBackup(_))
    ));
    let backup = ania.core.export_backup(PASSWORD, vec![], T0).unwrap();
    let dir = TempDir::new().unwrap();

    assert!(matches!(
        Prometh::restore_backup(
            dir.path().join("a.db"),
            &[1; 32],
            &backup,
            "złe-hasło-123456",
            T0
        ),
        Err(Error::WrongBackupPassword)
    ));
    let mut tampered = backup.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 1;
    assert!(matches!(
        Prometh::restore_backup(dir.path().join("b.db"), &[1; 32], &tampered, PASSWORD, T0),
        Err(Error::WrongBackupPassword)
    ));
    assert!(matches!(
        Prometh::restore_backup(
            dir.path().join("c.db"),
            &[1; 32],
            b"cokolwiek",
            PASSWORD,
            T0
        ),
        Err(Error::InvalidBackup(_))
    ));
    // Nie nadpisujemy istniejącego konta.
    assert!(Prometh::restore_backup(
        ania.dir.path().join("p.db"),
        &[1; 32],
        &backup,
        PASSWORD,
        T0
    )
    .is_err());
    // Poprawne przywrócenie.
    assert!(
        Prometh::restore_backup(dir.path().join("d.db"), &[1; 32], &backup, PASSWORD, T0).is_ok()
    );
}

#[test]
fn safe_paths() {
    assert!(is_safe_relative_path(
        "keystore/hss/prometh/ks_hs_id.ed25519_expanded_private"
    ));
    for bad in ["", "/etc/x", "a/../b", "a//b", "./a", "a\\b", "a/b/"] {
        assert!(!is_safe_relative_path(bad), "{bad}");
    }
}

#[test]
fn forged_or_unexpected_control_frames_are_rejected() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let mut celina = Phone::new("Celina");
    let (bartek_id, ania_id) = pair(&mut ania, &mut bartek);
    let (_, _) = pair(&mut celina, &mut bartek);

    // Bartek prosi o odnowienie; ramka trafia do Celiny zamiast do Ani —
    // Celina nie zna go pod tym kluczem jako… zna, ale podpis jest dla Ani.
    bartek.core.renew_session(ania_id, T0).unwrap();
    let req = bartek.core.due_frames(T0).unwrap().remove(0);
    let celina_sees = celina.core.receive_frame(&req.bytes, T0).unwrap();
    assert_eq!(celina_sees, Event::Rejected(RejectReason::BadHello));

    // Ania dostaje prośbę i odpowiada; oferta z innym nonce byłaby odrzucona.
    assert_eq!(
        ania.core.receive_frame(&req.bytes, T0).unwrap(),
        Event::SessionRenewalRequested {
            contact_id: bartek_id
        }
    );
    let offer = ania.core.due_frames(T0).unwrap().pop().unwrap();
    bartek.core.renew_session(ania_id, T0 + 1).unwrap(); // nowy nonce
    assert_eq!(
        bartek.core.receive_frame(&offer.bytes, T0 + 1).unwrap(),
        Event::Rejected(RejectReason::ProtocolViolation)
    );
}

#[test]
fn last_seen_tracks_successful_contact() {
    let mut ania = Phone::new("Ania");
    let mut bartek = Phone::new("Bartek");
    let (bartek_id, ania_id) = pair(&mut ania, &mut bartek);
    let t = T0 + 1_000_000;
    bartek.core.send_text(ania_id, "hej", None, t).unwrap();
    deliver(&mut bartek, &mut ania, t);
    let c = ania.core.contact(bartek_id).unwrap();
    assert_eq!(c.last_seen, Some(t));
    assert!(c.reachable(t + 60_000));
    assert!(!c.reachable(t + REACHABLE_WINDOW_MS + 1));
    // Udana wysyłka też oznacza osiągalność.
    assert_eq!(bartek.core.contact(ania_id).unwrap().last_seen, Some(t));
}
