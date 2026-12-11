//! Przekazywanie przez telefony innych osób — mesh (US-5.4).
//!
//! Gdy odbiorca jest poza zasięgiem, a obok jest mój kontakt, który włączył
//! przekazywanie, ramka (już zaszyfrowana end-to-end protokołem Olm) jedzie
//! dalej w **pakiecie mesh** — telefon po telefonie, łączami Bluetooth/Wi-Fi.
//!
//! ```text
//! "PX" | wersja u8 | przeskoki u8 | wygasa i64 | id [16] | klucz jednorazowy [32] | szyfrogram
//! ```
//!
//! - Pakiet jest szyfrowany jeszcze raz — do klucza mesh odbiorcy (X25519 +
//!   ChaCha20-Poly1305, nowy klucz jednorazowy w każdym pakiecie). Pośrednik
//!   widzi tylko losowy identyfikator i szyfrogram: nie wie, kto jest nadawcą
//!   ani odbiorcą. Odbiorca rozpoznaje pakiet, bo tylko on go odszyfruje.
//! - Przekazują wyłącznie kontakty, które włączyły tę opcję; pakiet mojego
//!   autorstwa trafia tylko do nich.
//! - Najwyżej 3 przeskoki, pakiet wygasa po 24 godzinach.
//! - Duplikaty (ta sama wiadomość także przez Tor) odrzuca rdzeń.

use rusqlite::{params, OptionalExtension};
use sha2::{Digest, Sha256};
use vodozemac::{Curve25519PublicKey, Curve25519SecretKey};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::ChaCha20Poly1305;

use crate::error::{Error, Result};
use crate::frame::FRAME_SIZES;
use crate::messenger::{random_bytes, Prometh};
use crate::protocol::{Body, Envelope};
use crate::types::*;

/// Najwięcej przeskoków od nadawcy do odbiorcy.
pub const MESH_MAX_HOPS: u8 = 3;
/// Czas życia pakietu.
pub const MESH_TTL_MS: i64 = 24 * 3600 * 1000;
/// Po jakim czasie bez dostarczenia ramka jedzie też przez mesh.
const MESH_AFTER_MS: i64 = 60_000;
/// Ile cudzych pakietów pośrednik trzyma naraz.
const RELAY_CAPACITY: i64 = 500;

const MAGIC: &[u8; 2] = b"PX";
const VERSION: u8 = 1;
const HEADER_LEN: usize = 2 + 1 + 1 + 8 + 16 + 32;
const AEAD_TAG: usize = 16;
/// Największy pakiet (ramka 16 KiB + nagłówek + znacznik AEAD).
pub const MESH_MAX_PACKET: usize = HEADER_LEN + 16384 + AEAD_TAG;

/// Pakiet mesh.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Packet {
    hops: u8,
    expires_at: i64,
    id: [u8; 16],
    ephemeral: [u8; 32],
    ciphertext: Vec<u8>,
}

impl Packet {
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_LEN + self.ciphertext.len());
        out.extend_from_slice(MAGIC);
        out.push(VERSION);
        out.push(self.hops);
        out.extend_from_slice(&self.expires_at.to_be_bytes());
        out.extend_from_slice(&self.id);
        out.extend_from_slice(&self.ephemeral);
        out.extend_from_slice(&self.ciphertext);
        out
    }

    fn decode(bytes: &[u8]) -> Option<Packet> {
        if bytes.len() < HEADER_LEN + AEAD_TAG + FRAME_SIZES[0]
            || bytes.len() > MESH_MAX_PACKET
            || &bytes[..2] != MAGIC
            || bytes[2] != VERSION
        {
            return None;
        }
        Some(Packet {
            hops: bytes[3],
            expires_at: i64::from_be_bytes(bytes[4..12].try_into().ok()?),
            id: bytes[12..28].try_into().ok()?,
            ephemeral: bytes[28..60].try_into().ok()?,
            ciphertext: bytes[60..].to_vec(),
        })
    }

    /// Dane uwierzytelniane (bez licznika przeskoków, który zmieniają pośrednicy).
    fn aad(&self) -> Vec<u8> {
        let mut a = Vec::with_capacity(2 + 1 + 8 + 16 + 32);
        a.extend_from_slice(MAGIC);
        a.push(VERSION);
        a.extend_from_slice(&self.expires_at.to_be_bytes());
        a.extend_from_slice(&self.id);
        a.extend_from_slice(&self.ephemeral);
        a
    }
}

fn nonce_of(id: &[u8; 16]) -> [u8; 12] {
    let mut n = [0u8; 12];
    n.copy_from_slice(&id[..12]);
    n
}

fn key_for(shared: &[u8; 32], ephemeral: &[u8; 32], recipient: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"prometh-mesh-v1");
    h.update(shared);
    h.update(ephemeral);
    h.update(recipient);
    h.finalize().into()
}

/// Szyfruje ramkę dla odbiorcy o kluczu mesh `recipient`.
fn seal(frame: &[u8], recipient: &[u8; 32], now: i64) -> Result<Packet> {
    let their = Curve25519PublicKey::from_bytes(*recipient);
    let eph = Curve25519SecretKey::new();
    let eph_pub = Curve25519PublicKey::from(&eph).to_bytes();
    let shared = eph
        .diffie_hellman(&their)
        .ok_or_else(|| Error::Crypto("klucz mesh".into()))?;
    let mut packet = Packet {
        hops: MESH_MAX_HOPS,
        expires_at: now + MESH_TTL_MS,
        id: random_bytes()?,
        ephemeral: eph_pub,
        ciphertext: Vec::new(),
    };
    let key = key_for(shared.as_bytes(), &eph_pub, recipient);
    let cipher =
        ChaCha20Poly1305::new_from_slice(&key).map_err(|_| Error::Crypto("klucz mesh".into()))?;
    let aad = packet.aad();
    packet.ciphertext = cipher
        .encrypt(
            (&nonce_of(&packet.id)).into(),
            Payload {
                msg: frame,
                aad: &aad,
            },
        )
        .map_err(|_| Error::Crypto("szyfrowanie mesh".into()))?;
    Ok(packet)
}

/// Próbuje odszyfrować pakiet moim kluczem mesh; `None` — nie do mnie.
fn open(packet: &Packet, secret: &Curve25519SecretKey) -> Option<Vec<u8>> {
    let mine = Curve25519PublicKey::from(secret).to_bytes();
    let shared = secret.diffie_hellman(&Curve25519PublicKey::from_bytes(packet.ephemeral))?;
    let key = key_for(shared.as_bytes(), &packet.ephemeral, &mine);
    let cipher = ChaCha20Poly1305::new_from_slice(&key).ok()?;
    cipher
        .decrypt(
            (&nonce_of(&packet.id)).into(),
            Payload {
                msg: &packet.ciphertext,
                aad: &packet.aad(),
            },
        )
        .ok()
}

/// Wynik odebrania pakietu mesh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeshOutcome {
    /// Pakiet był do mnie — zdarzenie z ramki w środku.
    Delivered(Event),
    /// Nie do mnie: zapamiętany do przekazania dalej.
    Relaying,
    /// Odrzucony (duplikat, wygasły, nieczytelny, nie przekazuję).
    Dropped,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl Prometh {
    /// Mój tajny klucz mesh (tworzony przy pierwszym użyciu).
    fn mesh_secret(&self) -> Result<Curve25519SecretKey> {
        let stored: Option<Vec<u8>> = self
            .connection()
            .query_row(
                "SELECT value FROM meta WHERE key = 'mesh_secret'",
                [],
                |r| r.get::<_, String>(0).map(|s| s.into_bytes()),
            )
            .optional()?;
        if let Some(hexed) = stored {
            let s = String::from_utf8(hexed).unwrap_or_default();
            if s.len() == 64 {
                let mut b = [0u8; 32];
                for (i, o) in b.iter_mut().enumerate() {
                    *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap_or(0);
                }
                return Ok(Curve25519SecretKey::from_slice(&b));
            }
        }
        let b: [u8; 32] = random_bytes()?;
        self.connection().execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('mesh_secret', ?1)",
            params![hex(&b)],
        )?;
        Ok(Curve25519SecretKey::from_slice(&b))
    }

    /// Czy przekazuję cudze wiadomości (opcja w ustawieniach, domyślnie wyłączona).
    pub fn mesh_relay(&self) -> Result<bool> {
        Ok(self
            .connection()
            .query_row("SELECT value FROM meta WHERE key = 'mesh_relay'", [], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
            .as_deref()
            == Some("1"))
    }

    /// Włącza albo wyłącza przekazywanie; kontakty dostaną zmianę.
    pub fn set_mesh_relay(&mut self, on: bool) -> Result<()> {
        self.connection().execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('mesh_relay', ?1)",
            params![if on { "1" } else { "0" }],
        )?;
        if !on {
            // Cudze pakiety nie są już moją sprawą.
            self.connection()
                .execute("DELETE FROM mesh_packets WHERE own = 0", [])?;
        }
        Ok(())
    }

    /// Czy kontakt przekazuje wiadomości (do wyświetlenia).
    pub fn contact_relays(&self, contact_id: ContactId) -> Result<bool> {
        Ok(self
            .connection()
            .query_row(
                "SELECT coalesce(mesh_relay, 0) FROM contacts WHERE id = ?1",
                params![contact_id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(false))
    }

    /// Wysyła kontaktom mój klucz mesh i to, czy przekazuję (US-5.4).
    pub(crate) fn share_mesh_key(&mut self, now: i64) -> Result<()> {
        let relay = self.mesh_relay()?;
        let state = if relay { "1" } else { "0" };
        let targets: Vec<ContactId> = {
            let mut stmt = self.connection().prepare(
                "SELECT c.id FROM contacts c JOIN sessions s ON s.contact_id = c.id
                 WHERE c.reset_nonce IS NULL AND c.state IN (?1, ?2)
                   AND coalesce(c.mesh_sent, '') != ?3",
            )?;
            let rows = stmt.query_map(
                params![
                    ContactState::Active.to_i64(),
                    ContactState::GroupOnly.to_i64(),
                    state
                ],
                |r| r.get(0),
            )?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if targets.is_empty() {
            return Ok(());
        }
        let key = Curve25519PublicKey::from(&self.mesh_secret()?).to_bytes();
        let me = self.account().curve25519_key();
        let pickle_key = *self.pickle_key();
        let mut sealed = Vec::new();
        for id in targets {
            let mut session = self.load_session(id)?;
            let message =
                session.encrypt(Envelope::new(Body::MeshKey { key, relay }).to_bytes()?)?;
            sealed.push((id, session, crate::frame::Frame::olm(me, message).encode()?));
        }
        let tx = self.connection_mut().transaction()?;
        for (id, session, frame) in sealed {
            Prometh::save_session(&tx, &pickle_key, id, &session)?;
            Prometh::enqueue(&tx, id, None, &frame, now, false)?;
            tx.execute(
                "UPDATE contacts SET mesh_sent = ?1 WHERE id = ?2",
                params![state, id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Pakiety do wysłania kontaktowi połączonemu teraz łączem lokalnym:
    /// (identyfikator, bajty). Po wysłaniu — [`Prometh::mesh_forwarded`].
    pub fn mesh_outgoing(&mut self, peer: ContactId, now: i64) -> Result<Vec<([u8; 16], Vec<u8>)>> {
        let (peer_key, peer_relays): (Option<Vec<u8>>, bool) = self
            .connection()
            .query_row(
                "SELECT mesh_key, coalesce(mesh_relay, 0) FROM contacts WHERE id = ?1 AND state = ?2",
                params![peer, ContactState::Active.to_i64()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or((None, false));
        if peer_key.is_none() {
            return Ok(Vec::new()); // starsza wersja aplikacji — nie zna pakietów mesh
        }
        self.mesh_purge(now)?;
        if peer_relays {
            self.mesh_pack_own(peer, now)?;
        }
        let mut stmt = self.connection().prepare(
            "SELECT p.id, p.packet, p.own FROM mesh_packets p
             WHERE p.hops > 0 AND p.expires_at > ?1
               AND NOT EXISTS (SELECT 1 FROM mesh_forwarded f
                               WHERE f.packet_id = p.id AND f.contact_id = ?2)
             ORDER BY p.created_at LIMIT 32",
        )?;
        let rows = stmt.query_map(params![now, peer], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, bool>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, packet, own) = row?;
            // Własne pakiety tylko do kontaktów, które przekazują.
            if own && !peer_relays {
                continue;
            }
            if let Ok(id) = <[u8; 16]>::try_from(id.as_slice()) {
                out.push((id, packet));
            }
        }
        Ok(out)
    }

    /// Ramki czekające na kontakty poza zasięgiem (nieudana próba wprost albo
    /// minuta czekania — bez internetu prób nie ma) → pakiety mesh, raz na ramkę.
    fn mesh_pack_own(&mut self, via: ContactId, now: i64) -> Result<()> {
        let pending: Vec<(OutboxId, Vec<u8>, Vec<u8>)> = {
            let mut stmt = self.connection().prepare(
                "SELECT o.id, o.frame, c.mesh_key FROM outbox o JOIN contacts c ON c.id = o.contact_id
                 WHERE o.held = 0 AND o.meshed = 0
                   AND (o.attempts >= 1 OR o.created_at <= ?2)
                   AND c.mesh_key IS NOT NULL AND c.id != ?1
                 ORDER BY o.id LIMIT 32",
            )?;
            let rows = stmt.query_map(params![via, now - MESH_AFTER_MS], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (outbox_id, frame, key) in pending {
            let Ok(key) = <[u8; 32]>::try_from(key.as_slice()) else {
                continue;
            };
            let packet = seal(&frame, &key, now)?;
            let tx = self.connection_mut().transaction()?;
            tx.execute(
                "INSERT INTO mesh_packets (id, packet, hops, expires_at, created_at, own)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1)",
                params![
                    &packet.id[..],
                    packet.encode(),
                    packet.hops,
                    packet.expires_at,
                    now
                ],
            )?;
            // Ramka zostaje w kolejce — dojdzie też wprost, gdy odbiorca się pojawi.
            tx.execute(
                "UPDATE outbox SET meshed = 1 WHERE id = ?1",
                params![outbox_id],
            )?;
            tx.execute(
                "UPDATE messages SET route = ?1
                 WHERE id = (SELECT message_id FROM outbox WHERE id = ?2) AND outgoing = 1",
                params![Route::Mesh.to_i64(), outbox_id],
            )?;
            tx.commit()?;
        }
        Ok(())
    }

    /// Pakiet poszedł do kontaktu — nie wysyłamy mu go drugi raz.
    pub fn mesh_forwarded(&mut self, packet_id: &[u8; 16], contact_id: ContactId) -> Result<()> {
        self.connection().execute(
            "INSERT OR IGNORE INTO mesh_forwarded (packet_id, contact_id) VALUES (?1, ?2)",
            params![&packet_id[..], contact_id],
        )?;
        Ok(())
    }

    /// Odbiera pakiet mesh od kontaktu `from` połączonego łączem lokalnym.
    pub fn mesh_receive(&mut self, bytes: &[u8], from: ContactId, now: i64) -> Result<MeshOutcome> {
        let Some(packet) = Packet::decode(bytes) else {
            return Ok(MeshOutcome::Dropped);
        };
        if packet.expires_at <= now || packet.hops == 0 || packet.hops > MESH_MAX_HOPS {
            return Ok(MeshOutcome::Dropped);
        }
        let seen: bool = self
            .connection()
            .query_row(
                "SELECT 1 FROM mesh_packets WHERE id = ?1
                 UNION SELECT 1 FROM mesh_seen WHERE id = ?1",
                params![&packet.id[..]],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if seen {
            return Ok(MeshOutcome::Dropped);
        }
        if let Some(frame) = open(&packet, &self.mesh_secret()?) {
            self.connection().execute(
                "INSERT OR IGNORE INTO mesh_seen (id, seen_at) VALUES (?1, ?2)",
                params![&packet.id[..], now],
            )?;
            let event = self.receive_frame_via(&frame, Route::Mesh, now)?;
            return Ok(MeshOutcome::Delivered(event));
        }
        if !self.mesh_relay()? || packet.hops <= 1 {
            return Ok(MeshOutcome::Dropped);
        }
        let mut forward = packet.clone();
        forward.hops -= 1;
        // Pośrednik nie przedłuża życia pakietu.
        forward.expires_at = packet.expires_at.min(now + MESH_TTL_MS);
        let tx = self.connection_mut().transaction()?;
        tx.execute(
            "INSERT INTO mesh_packets (id, packet, hops, expires_at, created_at, own)
             VALUES (?1, ?2, ?3, ?4, ?5, 0)",
            params![
                &forward.id[..],
                forward.encode(),
                forward.hops,
                forward.expires_at,
                now
            ],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO mesh_forwarded (packet_id, contact_id) VALUES (?1, ?2)",
            params![&forward.id[..], from],
        )?;
        // Ograniczona pamięć pośrednika: najstarsze cudze pakiety wypadają.
        tx.execute(
            "DELETE FROM mesh_packets WHERE own = 0 AND id NOT IN
             (SELECT id FROM mesh_packets WHERE own = 0 ORDER BY created_at DESC LIMIT ?1)",
            params![RELAY_CAPACITY],
        )?;
        tx.commit()?;
        Ok(MeshOutcome::Relaying)
    }

    /// Usuwa wygasłe pakiety i stare ślady.
    pub fn mesh_purge(&mut self, now: i64) -> Result<()> {
        let tx = self.connection_mut().transaction()?;
        tx.execute(
            "DELETE FROM mesh_forwarded WHERE packet_id IN
             (SELECT id FROM mesh_packets WHERE expires_at <= ?1)",
            params![now],
        )?;
        tx.execute(
            "DELETE FROM mesh_packets WHERE expires_at <= ?1",
            params![now],
        )?;
        tx.execute(
            "DELETE FROM mesh_seen WHERE seen_at < ?1",
            params![now - 2 * MESH_TTL_MS],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Liczba cudzych pakietów, które teraz przewożę (do ustawień).
    pub fn mesh_carrying(&self) -> Result<u32> {
        Ok(self.connection().query_row(
            "SELECT count(*) FROM mesh_packets WHERE own = 0",
            [],
            |r| r.get::<_, i64>(0),
        )? as u32)
    }
}

/// Zapisuje klucz mesh kontaktu (z wiadomości [`Body::MeshKey`]).
pub(crate) fn receive_mesh_key(
    tx: &rusqlite::Transaction,
    contact_id: ContactId,
    key: &[u8; 32],
    relay: bool,
) -> Result<()> {
    tx.execute(
        "UPDATE contacts SET mesh_key = ?1, mesh_relay = ?2 WHERE id = ?3",
        params![&key[..], relay, contact_id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_open_round_trip_and_tamper() {
        let secret = Curve25519SecretKey::new();
        let public = Curve25519PublicKey::from(&secret).to_bytes();
        let frame = vec![7u8; 1024];
        let p = seal(&frame, &public, 1_000).unwrap();
        let decoded = Packet::decode(&p.encode()).unwrap();
        assert_eq!(decoded, p);
        assert_eq!(open(&decoded, &secret).unwrap(), frame);

        // Ktoś inny nie odczyta.
        assert!(open(&decoded, &Curve25519SecretKey::new()).is_none());
        // Zmiana licznika przeskoków nie psuje pakietu, zmiana terminu — tak.
        let mut hop = decoded.clone();
        hop.hops = 1;
        assert!(open(&hop, &secret).is_some());
        let mut late = decoded.clone();
        late.expires_at += 1;
        assert!(open(&late, &secret).is_none());
        let mut flipped = decoded;
        flipped.ciphertext[5] ^= 1;
        assert!(open(&flipped, &secret).is_none());
    }

    #[test]
    fn garbage_is_not_a_packet() {
        assert!(Packet::decode(&[]).is_none());
        assert!(Packet::decode(&[0u8; 2000]).is_none());
        assert!(Packet::decode(&vec![0u8; MESH_MAX_PACKET + 1]).is_none());
        let mut p = seal(&[1u8; 1024], &[9u8; 32], 0).unwrap().encode();
        p[2] = 9; // nieznana wersja
        assert!(Packet::decode(&p).is_none());
    }
}
