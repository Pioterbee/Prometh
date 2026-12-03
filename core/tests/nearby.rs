//! Tryb lokalny w rdzeniu (US-5.1–5.3, US-2.5): rozpoznawanie kontaktów
//! w pobliżu, kolejka dla łącza lokalnego i zapis drogi wiadomości.

use prometh_core::*;
use tempfile::TempDir;

const T0: i64 = 1_767_225_600_000;

struct Phone {
    core: Prometh,
    onion: String,
    _dir: TempDir,
}

fn phone(name: &str) -> Phone {
    let dir = TempDir::new().unwrap();
    let mut core = Prometh::open(dir.path().join("p.db"), &[3; 32]).unwrap();
    let onion = format!("{}{}.onion", name.to_lowercase(), "q".repeat(50));
    core.set_profile(name, &onion).unwrap();
    Phone {
        core,
        onion,
        _dir: dir,
    }
}

/// Wymienia ramki aż do ciszy, zapisując drogę.
fn settle(phones: &mut [&mut Phone], now: i64, route: Route) {
    loop {
        let mut sent = 0;
        for i in 0..phones.len() {
            let frames = phones[i].core.due_frames(now).unwrap();
            for f in frames {
                let to = phones.iter().position(|p| p.onion == f.onion).unwrap();
                phones[to]
                    .core
                    .receive_frame_via(&f.bytes, route, now)
                    .unwrap();
                phones[i]
                    .core
                    .frame_sent_via(f.outbox_id, route, now)
                    .unwrap();
                sent += 1;
            }
        }
        if sent == 0 {
            break;
        }
    }
}

fn pair(a: &mut Phone, b: &mut Phone, now: i64) -> (ContactId, ContactId) {
    let qr = a
        .core
        .create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now)
        .unwrap();
    let a_in_b = b.core.accept_invite(&qr, now).unwrap();
    settle(&mut [a, b], now, Route::Tor);
    let b_in_a = a.core.contacts().unwrap().last().unwrap().id;
    (b_in_a, a_in_b)
}

#[test]
fn contacts_recognise_each_other_nearby_but_strangers_do_not() {
    let mut ania = phone("Ania");
    let mut bartek = phone("Bartek");
    let obcy = phone("Obcy");
    let (bartek_id, ania_id) = pair(&mut ania, &mut bartek, T0);

    // Klucze przyszły w zaproszeniu i powitaniu — bez dodatkowych ramek.
    assert!(ania.core.due_frames(T0).unwrap().is_empty());
    assert!(bartek.core.due_frames(T0).unwrap().is_empty());

    let t = ania.core.nearby_token(T0).unwrap();
    assert_eq!(
        bartek.core.match_nearby_token(&t, T0).unwrap(),
        Some(ania_id)
    );
    let t = bartek.core.nearby_token(T0).unwrap();
    assert_eq!(
        ania.core.match_nearby_token(&t, T0).unwrap(),
        Some(bartek_id)
    );
    assert_eq!(obcy.core.match_nearby_token(&t, T0).unwrap(), None);
    assert_eq!(ania.core.match_nearby_token(&[1, 2, 3], T0).unwrap(), None);

    // Oznaczenie zmienia się co 15 min; sąsiedni okres jest jeszcze rozpoznawany
    // (różnica zegarów), dalszy już nie.
    let later = bartek.core.nearby_token(T0 + NEARBY_EPOCH_MS).unwrap();
    assert_ne!(later, t);
    assert_eq!(
        ania.core.match_nearby_token(&later, T0).unwrap(),
        Some(bartek_id)
    );
    let much_later = bartek.core.nearby_token(T0 + 3 * NEARBY_EPOCH_MS).unwrap();
    assert_eq!(ania.core.match_nearby_token(&much_later, T0).unwrap(), None);

    // Zablokowany kontakt nie jest rozpoznawany.
    ania.core.block_contact(bartek_id).unwrap();
    assert_eq!(ania.core.match_nearby_token(&t, T0).unwrap(), None);

    // Klucz tożsamości wskazuje kontakt (pierwsza wiadomość łącza lokalnego).
    let key = ania.core.identity_key();
    let c = bartek.core.contact_by_key(&key).unwrap().unwrap();
    assert_eq!(c.id, ania_id);
    assert!(obcy.core.contact_by_key(&key).unwrap().is_none());
    let _ = obcy.core.nearby_token(T0).unwrap();
}

#[test]
fn group_members_learn_nearby_keys_through_messages() {
    let mut ania = phone("Ania");
    let mut bartek = phone("Bartek");
    let mut celina = phone("Celina");
    let (b, _) = pair(&mut ania, &mut bartek, T0);
    let (c, _) = pair(&mut ania, &mut celina, T0);
    let g = ania.core.create_group("Obok", &[b, c], T0).unwrap();
    // Sesja między nieznajomymi powstaje z ponowieniem prośby.
    for i in 0..4 {
        settle(
            &mut [&mut ania, &mut bartek, &mut celina],
            T0 + i * (RENEWAL_RETRY_MS + 1),
            Route::Tor,
        );
    }
    let celina_at_bartek = bartek
        .core
        .group_members(&g)
        .unwrap()
        .into_iter()
        .find(|m| m.name == "Celina")
        .unwrap();
    assert!(celina_at_bartek.connected);
    let t = celina.core.nearby_token(T0).unwrap();
    assert_eq!(
        bartek.core.match_nearby_token(&t, T0).unwrap(),
        Some(celina_at_bartek.contact_id)
    );
}

#[test]
fn route_is_remembered_for_both_sides() {
    let mut ania = phone("Ania");
    let mut bartek = phone("Bartek");
    let (bartek_id, ania_id) = pair(&mut ania, &mut bartek, T0);

    let id = bartek
        .core
        .send_text(ania_id, "przez Bluetooth", None, T0 + 1)
        .unwrap();
    settle(&mut [&mut ania, &mut bartek], T0 + 1, Route::Bluetooth);
    let sent = bartek.core.messages(ania_id).unwrap();
    assert_eq!(sent[0].id, id);
    assert_eq!(sent[0].route, Some(Route::Bluetooth));
    assert_eq!(sent[0].status, MessageStatus::Delivered);
    let got = ania.core.messages(bartek_id).unwrap();
    assert_eq!(got[0].route, Some(Route::Bluetooth));

    ania.core
        .send_text(bartek_id, "przez Wi-Fi", None, T0 + 2)
        .unwrap();
    settle(&mut [&mut ania, &mut bartek], T0 + 2, Route::Wifi);
    assert_eq!(
        bartek.core.messages(ania_id).unwrap()[1].route,
        Some(Route::Wifi)
    );

    // Ta sama ramka drugą drogą — wiadomość jest jedna (US-5.2).
    let id = ania
        .core
        .send_text(bartek_id, "dwiema drogami", None, T0 + 3)
        .unwrap();
    let f = ania.core.due_frames(T0 + 3).unwrap().remove(0);
    let first = bartek
        .core
        .receive_frame_via(&f.bytes, Route::Wifi, T0 + 3)
        .unwrap();
    assert!(matches!(first, Event::MessageReceived { message_id, .. } if message_id == id));
    let second = bartek
        .core
        .receive_frame_via(&f.bytes, Route::Tor, T0 + 3)
        .unwrap();
    assert_eq!(second, Event::Duplicate);
    let all = bartek.core.messages(ania_id).unwrap();
    assert_eq!(all.iter().filter(|m| m.id == id).count(), 1);
    assert_eq!(all.last().unwrap().route, Some(Route::Wifi));
}

#[test]
fn local_queue_ignores_backoff_and_is_per_contact() {
    let mut ania = phone("Ania");
    let mut bartek = phone("Bartek");
    let mut celina = phone("Celina");
    let (_, ania_at_b) = pair(&mut ania, &mut bartek, T0);
    let (celina_at_b, _) = pair(&mut bartek, &mut celina, T0);

    bartek
        .core
        .send_text(ania_at_b, "do Ani", None, T0)
        .unwrap();
    bartek
        .core
        .send_text(celina_at_b, "do Celiny", None, T0)
        .unwrap();
    // Tor zawiódł — następna próba dopiero za chwilę.
    for f in bartek.core.due_frames(T0).unwrap() {
        bartek.core.frame_failed(f.outbox_id, T0).unwrap();
    }
    assert!(bartek.core.due_frames(T0 + 1).unwrap().is_empty());
    // Ania jest obok: łącze lokalne bierze jej ramki od razu, tylko jej.
    let local = bartek.core.due_frames_for(ania_at_b, T0 + 1).unwrap();
    assert_eq!(local.len(), 1);
    assert!(local.iter().all(|f| f.contact_id == ania_at_b));
}

#[test]
fn nearby_card_is_short_lived_link_invite() {
    let mut ania = phone("Ania");
    let mut kasia = phone("Kasia");
    assert!(!ania.core.has_open_invites(T0).unwrap());
    let card = ania.core.nearby_card(T0).unwrap();
    assert!(ania.core.has_open_invites(T0).unwrap());
    assert!(!ania
        .core
        .has_open_invites(T0 + NEARBY_CARD_TTL_MS + 1)
        .unwrap());

    let invite = Invite::decode(&card).unwrap();
    assert_eq!(invite.kind, InviteKind::Link);
    assert_eq!(invite.name, "Ania");
    assert!(invite.nearby_key.is_some());

    // Dodanie z wizytówki wymaga akceptacji drugiej strony (US-2.5).
    let ania_at_k = kasia.core.accept_invite(&card, T0 + 1).unwrap();
    let t = ania.core.nearby_token(T0 + 1).unwrap();
    assert_eq!(
        kasia.core.match_nearby_token(&t, T0 + 1).unwrap(),
        Some(ania_at_k)
    );
    let f = kasia.core.due_frames(T0 + 1).unwrap().remove(0);
    let e = ania
        .core
        .receive_frame_via(&f.bytes, Route::Bluetooth, T0 + 1)
        .unwrap();
    let Event::ContactRequest { contact_id } = e else {
        panic!("{e:?}")
    };
    assert_eq!(
        ania.core.contact(contact_id).unwrap().state,
        ContactState::PendingApproval
    );
    // Ania rozpozna Kasię w pobliżu — klucz był w powitaniu.
    let t = kasia.core.nearby_token(T0 + 1).unwrap();
    assert_eq!(
        ania.core.match_nearby_token(&t, T0 + 1).unwrap(),
        Some(contact_id)
    );
}
