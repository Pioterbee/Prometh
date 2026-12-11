//! Zaszyfrowana baza SQLCipher: schemat i otwieranie (US-6.1).

use rusqlite::Connection;
use std::path::Path;

use crate::error::{Error, Result};

/// Wersja schematu bazy — rośnie z każdą migracją (TS-6).
pub const SCHEMA_VERSION: i64 = 9;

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

    // Funkcja ujednolicająca tekst do wyszukiwania (używana w wyzwalaczach indeksu).
    conn.create_scalar_function(
        "prometh_fold",
        1,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8
            | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| Ok(crate::search::fold(&ctx.get::<String>(0)?)),
    )?;

    migrate(&conn)?;
    Ok(conn)
}

fn migrate(conn: &Connection) -> Result<()> {
    migrate_to(conn, SCHEMA_VERSION)
}

/// Migracje do wersji `target` (w testach — także do wersji pośrednich).
fn migrate_to(conn: &Connection, target: i64) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(Error::Encoding(format!(
            "baza z nowszej wersji aplikacji (schemat {version})"
        )));
    }
    if version < 1 && target >= 1 {
        conn.execute_batch(&format!(
            "BEGIN; {SCHEMA_V1} PRAGMA user_version = 1; COMMIT;"
        ))?;
    }
    if version < 2 && target >= 2 {
        // v2: dostępność kontaktu (US-4.2) i odnawianie sesji po przeniesieniu (US-6.4).
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE contacts ADD COLUMN last_seen INTEGER;
             ALTER TABLE contacts ADD COLUMN reset_nonce BLOB;
             PRAGMA user_version = 2;
             COMMIT;",
        )?;
    }
    if version < 3 && target >= 3 {
        // v3: pliki we fragmentach (US-3.4) i reakcje (US-3.5).
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE messages ADD COLUMN kind INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE outbox ADD COLUMN seq INTEGER;
             CREATE TABLE files (
                 message_id      BLOB PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
                 name            TEXT NOT NULL,
                 mime            TEXT NOT NULL,
                 size            INTEGER NOT NULL,
                 chunk_count     INTEGER NOT NULL,
                 sha256          BLOB NOT NULL,
                 received_chunks INTEGER NOT NULL DEFAULT 0,
                 next_chunk      INTEGER NOT NULL DEFAULT 0,
                 complete        INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE file_chunks (
                 message_id BLOB NOT NULL REFERENCES files(message_id) ON DELETE CASCADE,
                 idx        INTEGER NOT NULL,
                 data       BLOB NOT NULL,
                 PRIMARY KEY (message_id, idx)
             );
             CREATE TABLE reactions (
                 message_id BLOB NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                 from_me    INTEGER NOT NULL,
                 emoji      TEXT NOT NULL,
                 PRIMARY KEY (message_id, from_me)
             );
             CREATE INDEX outbox_by_message ON outbox(message_id);
             PRAGMA user_version = 3;
             COMMIT;",
        )?;
    }
    if version < 4 && target >= 4 {
        // v4: znikające wiadomości (US-7.1) i wyszukiwanie pełnotekstowe (US-6.2).
        // Indeks trzyma tekst po ujednoliceniu (małe litery, bez polskich znaków)
        // — w zaszyfrowanej bazie, jak wszystko inne.
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE contacts ADD COLUMN disappear_secs INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE messages ADD COLUMN ephemeral_secs INTEGER;
             ALTER TABLE messages ADD COLUMN expire_at INTEGER;
             CREATE INDEX messages_expiry ON messages(expire_at) WHERE expire_at IS NOT NULL;
             CREATE VIRTUAL TABLE messages_fts USING fts5(
                 text, mid UNINDEXED, tokenize = 'unicode61 remove_diacritics 2'
             );
             -- Znikanie: wiadomość zapamiętuje czas obowiązujący w rozmowie w chwili zapisu.
             CREATE TRIGGER messages_ephemeral AFTER INSERT ON messages WHEN new.kind != 2 BEGIN
                 UPDATE messages SET ephemeral_secs =
                     (SELECT nullif(disappear_secs, 0) FROM contacts WHERE id = new.contact_id)
                 WHERE id = new.id;
             END;
             CREATE TRIGGER messages_fts_insert AFTER INSERT ON messages WHEN new.kind != 2 BEGIN
                 INSERT INTO messages_fts (text, mid) VALUES (prometh_fold(new.body), new.id);
             END;
             CREATE TRIGGER messages_fts_delete AFTER DELETE ON messages BEGIN
                 DELETE FROM messages_fts WHERE mid = old.id;
             END;
             CREATE TRIGGER files_fts_insert AFTER INSERT ON files BEGIN
                 DELETE FROM messages_fts WHERE mid = new.message_id;
                 INSERT INTO messages_fts (text, mid)
                     SELECT prometh_fold(m.body || ' ' || new.name), m.id
                     FROM messages m WHERE m.id = new.message_id;
             END;
             INSERT INTO messages_fts (text, mid)
                 SELECT prometh_fold(m.body || ' ' || coalesce(f.name, '')), m.id
                 FROM messages m LEFT JOIN files f ON f.message_id = m.id;
             PRAGMA user_version = 4;
             COMMIT;",
        )?;
    }
    if version < 5 && target >= 5 {
        // v5: czaty grupowe (US-8.1–8.3). Wiadomości dostają group_id, a contact_id
        // może być pusty (wychodząca wiadomość grupowa ma wielu odbiorców). SQLite nie
        // zmienia NOT NULL w miejscu — tabela jest przebudowywana. Klucze obce są na
        // ten czas wyłączone, żeby usunięcie starej tabeli nie skasowało plików i reakcji.
        conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
        let result = conn.execute_batch(
            "BEGIN;
             CREATE TABLE groups (
                 id          BLOB PRIMARY KEY,
                 name        TEXT NOT NULL,
                 created_at  INTEGER NOT NULL,
                 version     INTEGER NOT NULL,
                 i_am_admin  INTEGER NOT NULL DEFAULT 0,
                 left_at     INTEGER
             );
             CREATE TABLE group_members (
                 group_id   BLOB NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
                 contact_id INTEGER NOT NULL REFERENCES contacts(id) ON DELETE CASCADE,
                 admin      INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY (group_id, contact_id)
             );
             CREATE TABLE messages_new (
                 id             BLOB PRIMARY KEY,
                 contact_id     INTEGER REFERENCES contacts(id) ON DELETE CASCADE,
                 outgoing       INTEGER NOT NULL,
                 body           TEXT NOT NULL,
                 sent_at        INTEGER NOT NULL,
                 received_at    INTEGER,
                 status         INTEGER NOT NULL,
                 reply_to       BLOB,
                 kind           INTEGER NOT NULL DEFAULT 0,
                 ephemeral_secs INTEGER,
                 expire_at      INTEGER,
                 group_id       BLOB REFERENCES groups(id) ON DELETE CASCADE
             );
             INSERT INTO messages_new
                 SELECT id, contact_id, outgoing, body, sent_at, received_at, status, reply_to,
                        kind, ephemeral_secs, expire_at, NULL
                 FROM messages;
             DROP TRIGGER files_fts_insert;
             DROP TABLE messages;
             ALTER TABLE messages_new RENAME TO messages;
             CREATE TRIGGER files_fts_insert AFTER INSERT ON files BEGIN
                 DELETE FROM messages_fts WHERE mid = new.message_id;
                 INSERT INTO messages_fts (text, mid)
                     SELECT prometh_fold(m.body || ' ' || new.name), m.id
                     FROM messages m WHERE m.id = new.message_id;
             END;
             CREATE INDEX messages_by_contact ON messages(contact_id, sent_at);
             CREATE INDEX messages_by_group ON messages(group_id, sent_at) WHERE group_id IS NOT NULL;
             CREATE INDEX messages_expiry ON messages(expire_at) WHERE expire_at IS NOT NULL;
             CREATE TRIGGER messages_ephemeral AFTER INSERT ON messages
                 WHEN new.kind != 2 AND new.group_id IS NULL BEGIN
                 UPDATE messages SET ephemeral_secs =
                     (SELECT nullif(disappear_secs, 0) FROM contacts WHERE id = new.contact_id)
                 WHERE id = new.id;
             END;
             CREATE TRIGGER messages_fts_insert AFTER INSERT ON messages WHEN new.kind != 2 BEGIN
                 INSERT INTO messages_fts (text, mid) VALUES (prometh_fold(new.body), new.id);
             END;
             CREATE TRIGGER messages_fts_delete AFTER DELETE ON messages BEGIN
                 DELETE FROM messages_fts WHERE mid = old.id;
             END;
             CREATE TABLE group_deliveries (
                 message_id BLOB NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                 contact_id INTEGER NOT NULL REFERENCES contacts(id) ON DELETE CASCADE,
                 status     INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY (message_id, contact_id)
             );
             ALTER TABLE contacts ADD COLUMN reset_requested_at INTEGER;
             PRAGMA user_version = 5;
             COMMIT;",
        );
        if result.is_err() {
            let _ = conn.execute_batch("ROLLBACK;");
        }
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        result?;
    }
    if version < 6 && target >= 6 {
        // v6: tryb lokalny (US-5.1–5.3, US-2.5). Klucz, z którego kontakt wylicza
        // zmieniające się co 15 min oznaczenie w pobliżu, i droga każdej wiadomości.
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE contacts ADD COLUMN nearby_key BLOB;
             ALTER TABLE contacts ADD COLUMN nearby_sent INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE messages ADD COLUMN route INTEGER;
             PRAGMA user_version = 6;
             COMMIT;",
        )?;
    }
    if version < 7 && target >= 7 {
        // v7: skrzynka offline (US-9.1–9.3). Ramki przechowywane dla właściciela
        // (na urządzeniu-skrzynce), adresy skrzynek kontaktów i co im wysłałem.
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE mailbox_frames (
                 id INTEGER PRIMARY KEY,
                 received_at INTEGER NOT NULL,
                 frame BLOB NOT NULL
             );
             ALTER TABLE contacts ADD COLUMN mailbox TEXT;
             ALTER TABLE contacts ADD COLUMN mailbox_sent TEXT;
             PRAGMA user_version = 7;
             COMMIT;",
        )?;
    }
    if version < 8 && target >= 8 {
        // v8: mesh (US-5.4). Klucze mesh kontaktów, pakiety w drodze (własne
        // i cudze), komu który pakiet już przekazano, odebrane identyfikatory.
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE contacts ADD COLUMN mesh_key BLOB;
             ALTER TABLE contacts ADD COLUMN mesh_relay INTEGER;
             ALTER TABLE contacts ADD COLUMN mesh_sent TEXT;
             ALTER TABLE outbox ADD COLUMN meshed INTEGER NOT NULL DEFAULT 0;
             CREATE TABLE mesh_packets (
                 id BLOB PRIMARY KEY,
                 packet BLOB NOT NULL,
                 hops INTEGER NOT NULL,
                 expires_at INTEGER NOT NULL,
                 created_at INTEGER NOT NULL,
                 own INTEGER NOT NULL
             );
             CREATE TABLE mesh_forwarded (
                 packet_id BLOB NOT NULL,
                 contact_id INTEGER NOT NULL,
                 PRIMARY KEY (packet_id, contact_id)
             );
             CREATE TABLE mesh_seen (id BLOB PRIMARY KEY, seen_at INTEGER NOT NULL);
             PRAGMA user_version = 8;
             COMMIT;",
        )?;
    }
    if version < 9 && target >= 9 {
        // v9: duże grupy (US-8.4). Części stanu grupy w drodze, moja sesja
        // Megolm w grupie, komu już dałem jej klucz, sesje Megolm członków.
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE group_update_parts (
                 group_id BLOB NOT NULL,
                 sender INTEGER NOT NULL,
                 version INTEGER NOT NULL,
                 part INTEGER NOT NULL,
                 parts INTEGER NOT NULL,
                 name TEXT NOT NULL,
                 members BLOB NOT NULL,
                 PRIMARY KEY (group_id, sender, version, part)
             );
             CREATE TABLE group_outbound (
                 group_id BLOB PRIMARY KEY,
                 pickle TEXT NOT NULL,
                 created_at INTEGER NOT NULL,
                 messages INTEGER NOT NULL
             );
             CREATE TABLE group_key_shared (
                 group_id BLOB NOT NULL,
                 contact_id INTEGER NOT NULL,
                 PRIMARY KEY (group_id, contact_id)
             );
             CREATE TABLE group_inbound (
                 group_id BLOB NOT NULL,
                 contact_id INTEGER NOT NULL,
                 pickle TEXT NOT NULL,
                 PRIMARY KEY (group_id, contact_id)
             );
             PRAGMA user_version = 9;
             COMMIT;",
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn_with_fold() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.create_scalar_function(
            "prometh_fold",
            1,
            rusqlite::functions::FunctionFlags::SQLITE_UTF8,
            |ctx| Ok(crate::search::fold(&ctx.get::<String>(0)?)),
        )
        .unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        conn
    }

    /// Migracja v4 → v5 przebudowuje tabelę wiadomości — nic nie może zginąć.
    #[test]
    fn v5_migration_keeps_messages_files_and_reactions() {
        let conn = conn_with_fold();
        migrate_to(&conn, 4).unwrap();
        conn.execute_batch(
            "INSERT INTO contacts (id, curve25519, ed25519, onion, name, state, created_at)
                 VALUES (1, x'01', x'02', 'a.onion', 'Ania', 2, 0);
             INSERT INTO messages (id, contact_id, outgoing, body, sent_at, status, kind)
                 VALUES (x'aa', 1, 0, 'Żółw w Łodzi', 5, 1, 0),
                        (x'bb', 1, 1, 'zdjęcie', 6, 1, 1);
             INSERT INTO files (message_id, name, mime, size, chunk_count, sha256, complete)
                 VALUES (x'bb', 'wakacje.jpg', 'image/jpeg', 3, 1, x'00', 1);
             INSERT INTO file_chunks (message_id, idx, data) VALUES (x'bb', 0, x'010203');
             INSERT INTO reactions (message_id, from_me, emoji) VALUES (x'aa', 1, '❤️');
             INSERT INTO outbox (contact_id, message_id, frame, created_at, next_attempt_at)
                 VALUES (1, x'bb', x'00', 0, 0);",
        )
        .unwrap();

        migrate_to(&conn, 5).unwrap();

        let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(count("PRAGMA user_version"), 5);
        assert_eq!(count("SELECT count(*) FROM messages"), 2);
        assert_eq!(count("SELECT count(*) FROM files"), 1);
        assert_eq!(count("SELECT count(*) FROM file_chunks"), 1);
        assert_eq!(count("SELECT count(*) FROM reactions"), 1);
        assert_eq!(count("SELECT count(*) FROM outbox"), 1);
        assert_eq!(
            count("SELECT count(*) FROM messages WHERE group_id IS NULL"),
            2
        );
        // Indeks wyszukiwania działa po przebudowie (stare i nowe wpisy).
        assert_eq!(
            count("SELECT count(*) FROM messages_fts WHERE messages_fts MATCH 'zolw'"),
            1
        );
        conn.execute(
            "INSERT INTO messages (id, contact_id, outgoing, body, sent_at, status) VALUES (x'cc', 1, 0, 'nowa', 7, 1)",
            [],
        )
        .unwrap();
        assert_eq!(
            count("SELECT count(*) FROM messages_fts WHERE messages_fts MATCH 'nowa'"),
            1
        );
        // Klucze obce nadal działają: usunięcie wiadomości usuwa plik i reakcję.
        conn.execute("DELETE FROM messages WHERE id IN (x'aa', x'bb')", [])
            .unwrap();
        assert_eq!(count("SELECT count(*) FROM files"), 0);
        assert_eq!(count("SELECT count(*) FROM reactions"), 0);
        assert_eq!(count("PRAGMA foreign_keys"), 1);
    }
}
