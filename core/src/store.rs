//! Zaszyfrowana baza SQLCipher: schemat i otwieranie (US-6.1).

use rusqlite::Connection;
use std::path::Path;

use crate::error::{Error, Result};

/// Wersja schematu bazy — rośnie z każdą migracją (TS-6).
pub const SCHEMA_VERSION: i64 = 2;

const SCHEMA_V1: &str = r#"
CREATE TABLE meta (
    key   TEXT PRIMARY KEY,
    value BLOB NOT NULL
);

CREATE TABLE invites (
    secret      BLOB PRIMARY KEY,
    one_time_key BLOB NOT NULL,
    kind        INTEGER NOT NULL,
    created_at  INTEGER NOT NULL,
    expires_at  INTEGER NOT NULL,
    used        INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE contacts (
    id          INTEGER PRIMARY KEY,
    curve25519  BLOB NOT NULL UNIQUE,
    ed25519     BLOB NOT NULL,
    onion       TEXT NOT NULL,
    name        TEXT NOT NULL,
    local_name  TEXT,
    state       INTEGER NOT NULL,
    verified    INTEGER NOT NULL DEFAULT 0,
    created_at  INTEGER NOT NULL
);

CREATE TABLE sessions (
    contact_id  INTEGER PRIMARY KEY REFERENCES contacts(id) ON DELETE CASCADE,
    pickle      TEXT NOT NULL
);

CREATE TABLE messages (
    id          BLOB PRIMARY KEY,
    contact_id  INTEGER NOT NULL REFERENCES contacts(id) ON DELETE CASCADE,
    outgoing    INTEGER NOT NULL,
    body        TEXT NOT NULL,
    sent_at     INTEGER NOT NULL,
    received_at INTEGER,
    status      INTEGER NOT NULL,
    reply_to    BLOB
);
CREATE INDEX messages_by_contact ON messages(contact_id, sent_at);

CREATE TABLE outbox (
    id              INTEGER PRIMARY KEY,
    contact_id      INTEGER NOT NULL REFERENCES contacts(id) ON DELETE CASCADE,
    message_id      BLOB,
    frame           BLOB NOT NULL,
    created_at      INTEGER NOT NULL,
    attempts        INTEGER NOT NULL DEFAULT 0,
    next_attempt_at INTEGER NOT NULL,
    held            INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX outbox_due ON outbox(held, next_attempt_at);

CREATE TABLE seen_frames (
    hash        BLOB PRIMARY KEY,
    seen_at     INTEGER NOT NULL
);
"#;

/// Otwiera (lub tworzy) bazę zaszyfrowaną kluczem `key` i wykonuje migracje.
pub fn open(path: &Path, key: &[u8; 32]) -> Result<Connection> {
    let conn = Connection::open(path)?;
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    // Surowy klucz 256-bitowy, bez wyprowadzania z hasła (klucz pochodzi z Keystore).
    conn.execute_batch(&format!("PRAGMA key = \"x'{hex}'\";"))?;

    // Pierwszy odczyt weryfikuje klucz: przy złym kluczu SQLCipher zwraca NotADatabase.
    let check: rusqlite::Result<i64> =
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0));
    match check {
        Ok(_) => {}
        Err(rusqlite::Error::SqliteFailure(e, _))
            if e.code == rusqlite::ErrorCode::NotADatabase =>
        {
            return Err(Error::WrongDatabaseKey)
        }
        Err(e) => return Err(e.into()),
    }

    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA journal_mode = WAL;
         PRAGMA secure_delete = ON;",
    )?;

    migrate(&conn)?;
    Ok(conn)
}

fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(Error::Encoding(format!(
            "baza z nowszej wersji aplikacji (schemat {version})"
        )));
    }
    if version < 1 {
        conn.execute_batch(&format!(
            "BEGIN; {SCHEMA_V1} PRAGMA user_version = 1; COMMIT;"
        ))?;
    }
    if version < 2 {
        // v2: dostępność kontaktu (US-4.2) i odnawianie sesji po przeniesieniu (US-6.4).
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE contacts ADD COLUMN last_seen INTEGER;
             ALTER TABLE contacts ADD COLUMN reset_nonce BLOB;
             PRAGMA user_version = 2;
             COMMIT;",
        )?;
    }
    Ok(())
}
