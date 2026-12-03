//! Szyfrowana kopia zapasowa i przenoszenie na nowy telefon (US-6.3, US-6.4).
//!
//! Kopia to jeden plik zaszyfrowany kluczem wyprowadzonym z hasła użytkownika
//! (Argon2id, 64 MiB, 3 przebiegi) szyfrem XChaCha20-Poly1305. Zawiera:
//! tożsamość (konto Olm), profil, kontakty, historię rozmów, ustawienia oraz
//! dodatkowe pliki od aplikacji (klucz adresu `.onion`, żeby adres się nie zmienił).
//!
//! Treści plików nie ma w kopii (mogłaby mieć setki MB) — wiadomość z plikiem
//! wraca jako tekst z nazwą pliku i informacją, że pliku nie ma w kopii.
//!
//! Znikających wiadomości (US-7.1) ani komunikatów systemowych nie ma w kopii.
//!
//! Sesji Olm celowo **nie** ma w kopii: stan ratchetu z kopii byłby nieaktualny.
//! Po przywróceniu rdzeń sam odnawia sesje ze wszystkimi kontaktami
//! ([`Prometh::renew_session`]), a niedostarczone wiadomości wysyła ponownie.
//!
//! ```text
//! "PRMBAK01" | m_kib u32 | t u32 | p u32 | sól [16] | nonce [24] | szyfrogram (AAD = nagłówek)
//! ```

use std::path::Path;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::XChaCha20Poly1305;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vodozemac::olm::{Account, AccountPickle};
use zeroize::Zeroizing;

use crate::error::{Error, Result};
use crate::messenger::{random_bytes, Prometh};
use crate::types::ContactState;

const MAGIC: &[u8; 8] = b"PRMBAK01";
const HEADER_LEN: usize = 8 + 4 * 3 + 16 + 24;
const BACKUP_VERSION: u8 = 1;

/// Minimalna długość hasła kopii (US-6.3).
pub const MIN_BACKUP_PASSWORD_CHARS: usize = 12;

// Argon2id: 64 MiB pamięci, 3 przebiegi, 1 wątek — ok. 0,5–1 s na telefonie.
const KDF_M_KIB: u32 = 64 * 1024;
const KDF_T: u32 = 3;
const KDF_P: u32 = 1;

/// Plik dołączany do kopii przez aplikację (ścieżka względna + zawartość).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupFile {
    pub path: String,
    pub bytes: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct BackupData {
    v: u8,
    created_at: i64,
    name: String,
    onion: String,
    read_receipts: bool,
    /// Pickle konta zaszyfrowany podkluczem kopii.
    account: String,
    contacts: Vec<BContact>,
    messages: Vec<BMessage>,
    files: Vec<BackupFile>,
}

#[derive(Serialize, Deserialize)]
struct BContact {
    curve25519: [u8; 32],
    ed25519: [u8; 32],
    onion: String,
    name: String,
    local_name: Option<String>,
    state: i64,
    verified: bool,
    created_at: i64,
    last_seen: Option<i64>,
}

#[derive(Serialize, Deserialize)]
struct BMessage {
    id: [u8; 16],
    contact: [u8; 32],
    outgoing: bool,
    body: String,
    sent_at: i64,
    received_at: Option<i64>,
    status: i64,
    reply_to: Option<[u8; 16]>,
}

fn derive_key(password: &str, salt: &[u8], m: u32, t: u32, p: u32) -> Result<Zeroizing<[u8; 32]>> {
    let params =
        Params::new(m, t, p, Some(32)).map_err(|_| Error::InvalidBackup("złe parametry"))?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, key.as_mut())
        .map_err(|_| Error::InvalidBackup("nie udało się wyprowadzić klucza"))?;
    Ok(key)
}

fn pickle_subkey(key: &[u8; 32]) -> Zeroizing<[u8; 32]> {
    let mut h = Sha256::new();
    h.update(b"prometh-backup-pickle-v1");
    h.update(key);
    Zeroizing::new(h.finalize().into())
}

fn check_password(password: &str) -> Result<()> {
    if password.chars().count() < MIN_BACKUP_PASSWORD_CHARS {
        return Err(Error::InvalidBackup(
            "hasło musi mieć co najmniej 12 znaków",
        ));
    }
    Ok(())
}

/// Ścieżka pliku z kopii musi być względna i bez `..` (żeby nie wyjść poza katalog).
pub fn is_safe_relative_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && path.split('/').all(|c| {
            !c.is_empty()
                && c != "."
                && c != ".."
                && c.chars().all(|ch| {
                    ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | '+' | '@')
                })
        })
}

impl Prometh {
    /// Tworzy zaszyfrowaną kopię zapasową (US-6.3). `files` to dodatkowe pliki
    /// aplikacji (np. klucz usługi `.onion`), przywracane razem z kopią.
    pub fn export_backup(
        &mut self,
        password: &str,
        files: Vec<BackupFile>,
        now: i64,
    ) -> Result<Vec<u8>> {
        check_password(password)?;
        if files.iter().any(|f| !is_safe_relative_path(&f.path)) {
            return Err(Error::InvalidBackup("niedozwolona ścieżka pliku"));
        }
        let profile = self.profile()?;
        let salt: [u8; 16] = random_bytes()?;
        let nonce: [u8; 24] = random_bytes()?;
        let key = derive_key(password, &salt, KDF_M_KIB, KDF_T, KDF_P)?;

        let conn = self.connection();
        let contacts = {
            let mut stmt = conn.prepare(
                "SELECT curve25519, ed25519, onion, name, local_name, state, verified,
                        created_at, last_seen FROM contacts WHERE state != 4 ORDER BY id",
            )?;
            let rows = stmt.query_map([], |r| {
                let curve: Vec<u8> = r.get(0)?;
                let ed: Vec<u8> = r.get(1)?;
                Ok((
                    curve,
                    ed,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (curve, ed, onion, name, local_name, state, verified, created_at, last_seen) =
                    row?;
                out.push(BContact {
                    curve25519: to32(&curve)?,
                    ed25519: to32(&ed)?,
                    onion,
                    name,
                    local_name,
                    state,
                    verified,
                    created_at,
                    last_seen,
                });
            }
            out
        };
        let messages = {
            let mut stmt = conn.prepare(
                "SELECT m.id, c.curve25519, m.outgoing,
                        CASE WHEN f.name IS NULL THEN m.body
                             WHEN m.body = '' THEN '📎 ' || f.name || ' (pliku nie ma w kopii)'
                             ELSE '📎 ' || f.name || ' (pliku nie ma w kopii): ' || m.body END,
                        m.sent_at, m.received_at, m.status, m.reply_to
                 FROM messages m JOIN contacts c ON c.id = m.contact_id
                 LEFT JOIN files f ON f.message_id = m.id
                 WHERE m.ephemeral_secs IS NULL AND m.kind != 2 AND m.group_id IS NULL
                 ORDER BY m.rowid",
            )?;
            let rows = stmt.query_map([], |r| {
                let id: Vec<u8> = r.get(0)?;
                let curve: Vec<u8> = r.get(1)?;
                let reply: Option<Vec<u8>> = r.get(7)?;
                Ok((
                    id,
                    curve,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    reply,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (id, curve, outgoing, body, sent_at, received_at, status, reply) = row?;
                out.push(BMessage {
                    id: to16(&id)?,
                    contact: to32(&curve)?,
                    outgoing,
                    body,
                    sent_at,
                    received_at,
                    status,
                    reply_to: reply.as_deref().map(to16).transpose()?,
                });
            }
            out
        };

        let data = BackupData {
            v: BACKUP_VERSION,
            created_at: now,
            name: profile.name,
            onion: profile.onion,
            read_receipts: self.read_receipts()?,
            account: self.account().pickle().encrypt(&pickle_subkey(&key)),
            contacts,
            messages,
            files,
        };
        let plaintext = Zeroizing::new(postcard::to_stdvec(&data)?);

        let mut header = Vec::with_capacity(HEADER_LEN);
        header.extend_from_slice(MAGIC);
        header.extend_from_slice(&KDF_M_KIB.to_be_bytes());
        header.extend_from_slice(&KDF_T.to_be_bytes());
        header.extend_from_slice(&KDF_P.to_be_bytes());
        header.extend_from_slice(&salt);
        header.extend_from_slice(&nonce);

        let cipher = XChaCha20Poly1305::new_from_slice(key.as_ref())
            .map_err(|_| Error::Crypto("klucz kopii".into()))?;
        let ciphertext = cipher
            .encrypt(
                (&nonce).into(),
                Payload {
                    msg: &plaintext,
                    aad: &header,
                },
            )
            .map_err(|_| Error::Crypto("szyfrowanie kopii".into()))?;

        self.connection().execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('last_backup', ?1)",
            params![now.to_string()],
        )?;
        header.extend_from_slice(&ciphertext);
        Ok(header)
    }

    /// Kiedy ostatnio zrobiono kopię zapasową (ms od epoki).
    pub fn last_backup_at(&self) -> Result<Option<i64>> {
        let v: Option<String> = self
            .connection()
            .query_row(
                "SELECT value FROM meta WHERE key = 'last_backup'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(v.and_then(|s| s.parse().ok()))
    }

    /// Przywraca konto z kopii do **nowej** bazy pod `path` (US-6.4).
    ///
    /// Zwraca otwarty rdzeń i pliki aplikacji z kopii. Sesje z kontaktami są
    /// odnawiane automatycznie — prośby o odnowienie czekają już w kolejce.
    pub fn restore_backup(
        path: impl AsRef<Path>,
        db_key: &[u8; 32],
        backup: &[u8],
        password: &str,
        now: i64,
    ) -> Result<(Prometh, Vec<BackupFile>)> {
        if backup.len() < HEADER_LEN + 16 || &backup[..8] != MAGIC {
            return Err(Error::InvalidBackup("to nie jest kopia zapasowa Prometh"));
        }
        let header = &backup[..HEADER_LEN];
        let u32_at = |i: usize| u32::from_be_bytes(header[i..i + 4].try_into().expect("4 bajty"));
        let (m, t, p) = (u32_at(8), u32_at(12), u32_at(16));
        // Ochrona przed kopią, która zażąda absurdalnej ilości pamięci.
        if m > 1024 * 1024 || t > 64 || p > 16 {
            return Err(Error::InvalidBackup("nieobsługiwane parametry"));
        }
        let salt = &header[20..36];
        let nonce: [u8; 24] = header[36..60].try_into().expect("24 bajty");
        let key = derive_key(password, salt, m, t, p)?;

        let cipher = XChaCha20Poly1305::new_from_slice(key.as_ref())
            .map_err(|_| Error::Crypto("klucz kopii".into()))?;
        let plaintext = Zeroizing::new(
            cipher
                .decrypt(
                    (&nonce).into(),
                    Payload {
                        msg: &backup[HEADER_LEN..],
                        aad: header,
                    },
                )
                .map_err(|_| Error::WrongBackupPassword)?,
        );
        let data: BackupData = postcard::from_bytes(&plaintext)?;
        if data.v != BACKUP_VERSION {
            return Err(Error::InvalidBackup("nieobsługiwana wersja kopii"));
        }
        if data.files.iter().any(|f| !is_safe_relative_path(&f.path)) {
            return Err(Error::InvalidBackup("niedozwolona ścieżka pliku"));
        }
        let account = Account::from_pickle(
            AccountPickle::from_encrypted(&data.account, &pickle_subkey(&key))
                .map_err(|_| Error::InvalidBackup("uszkodzona tożsamość"))?,
        );

        let mut core = Prometh::open_with_account(path.as_ref(), db_key, account)?;
        {
            let conn = core.connection_mut();
            let tx = conn.transaction()?;
            let existing: i64 = tx.query_row("SELECT count(*) FROM contacts", [], |r| r.get(0))?;
            if existing > 0 {
                return Err(Error::InvalidBackup("baza docelowa nie jest pusta"));
            }
            for (k, v) in [
                ("name", data.name.clone()),
                ("onion", data.onion.clone()),
                (
                    "read_receipts",
                    if data.read_receipts { "1" } else { "0" }.to_string(),
                ),
                ("last_backup", data.created_at.to_string()),
            ] {
                tx.execute(
                    "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
                    params![k, v],
                )?;
            }
            for c in &data.contacts {
                tx.execute(
                    "INSERT INTO contacts (curve25519, ed25519, onion, name, local_name, state,
                                           verified, created_at, last_seen)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        &c.curve25519[..],
                        &c.ed25519[..],
                        c.onion,
                        c.name,
                        c.local_name,
                        c.state,
                        c.verified,
                        c.created_at,
                        c.last_seen
                    ],
                )?;
            }
            for m in &data.messages {
                tx.execute(
                    "INSERT OR IGNORE INTO messages
                       (id, contact_id, outgoing, body, sent_at, received_at, status, reply_to)
                     SELECT ?1, id, ?2, ?3, ?4, ?5, ?6, ?7 FROM contacts WHERE curve25519 = ?8",
                    params![
                        &m.id[..],
                        m.outgoing,
                        m.body,
                        m.sent_at,
                        m.received_at,
                        m.status,
                        m.reply_to.as_ref().map(|r| &r[..]),
                        &m.contact[..]
                    ],
                )?;
            }
            tx.commit()?;
        }

        // Odnowienie sesji ze wszystkimi kontaktami, z którymi mieliśmy sesję.
        let ids: Vec<(i64, i64)> = {
            let mut stmt = core
                .connection()
                .prepare("SELECT id, state FROM contacts")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (id, state) in ids {
            if ContactState::from_i64(state) != ContactState::Blocked {
                core.renew_session(id, now)?;
            }
        }
        // Wiadomości „w drodze” w chwili kopii wyślą się ponownie po odnowieniu sesji.
        Ok((core, data.files))
    }
}

fn to32(v: &[u8]) -> Result<[u8; 32]> {
    v.try_into().map_err(|_| Error::Encoding("klucz".into()))
}

fn to16(v: &[u8]) -> Result<[u8; 16]> {
    v.try_into()
        .map_err(|_| Error::Encoding("identyfikator".into()))
}
