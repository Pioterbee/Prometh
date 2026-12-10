//! Czaty grupowe (US-8.1–8.3).
//!
//! Bez serwera nie ma wspólnego miejsca, w którym żyje grupa — każdy członek
//! ma jej kopię. Zasady:
//!
//! - Stan grupy (nazwa, członkowie, administratorzy) ogłasza administrator
//!   wiadomością [`Body::GroupUpdate`] z pełną listą członków i rosnącym
//!   numerem wersji. Członkowie przyjmują tylko zmiany od administratorów
//!   i tylko nowsze wersje.
//! - Wiadomość grupowa jest szyfrowana i wysyłana osobno do każdego członka
//!   jego sesją Olm (fan-out). Każdy członek potwierdza odbiór, więc nadawca
//!   widzi „dostarczono do 2 z 3”.
//! - Członkowie, którzy się nie znają, dostają od administratora swoje klucze
//!   i adresy. Zapisujemy ich jako kontakty „tylko z grupy” i zakładamy z nimi
//!   sesję podpisaną prośbą o klucz (jak przy odnawianiu sesji) — inicjuje
//!   ta strona, której klucz Curve25519 jest mniejszy, żeby nie robić tego
//!   dwa razy.
//! - Gdy z grupy odejdzie ostatni administrator, administratorem zostaje
//!   członek o najmniejszym kluczu — każdy wyznacza go tak samo.
//!
//! Zakres v1: tekst i odpowiedzi. Bez plików, reakcji i znikania w grupach;
//! grupy nie trafiają do kopii zapasowej.

use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use vodozemac::olm::Session;
use vodozemac::{Curve25519PublicKey, Ed25519PublicKey};

use crate::error::{Error, Result};
use crate::frame::Frame;
use crate::messenger::{random_bytes, validate_name, Prometh};
use crate::notice::Notice;
use crate::protocol::{Body, Envelope, GroupMemberWire, MessageId};
use crate::types::*;

/// Moje klucze — potrzebne do budowania ramek poza `&self`.
#[derive(Clone, Copy)]
pub(crate) struct Me {
    pub curve: Curve25519PublicKey,
    pub ed: Ed25519PublicKey,
}

const DELIVERED: i64 = 1;

fn blob16(v: Vec<u8>) -> Option<[u8; 16]> {
    v.as_slice().try_into().ok()
}

/// Nazwa kontaktu do komunikatów systemowych (lokalna, jeśli nadana).
fn display_name(conn: &Connection, contact_id: ContactId) -> Result<String> {
    Ok(conn
        .query_row(
            "SELECT coalesce(local_name, name) FROM contacts WHERE id = ?1",
            params![contact_id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_else(|| "?".into()))
}

/// Komunikat systemowy w czacie grupowym („Ania dodaje: Bartek”).
fn system_message(
    tx: &Transaction,
    group_id: &GroupId,
    text: &str,
    by_me: bool,
    now: i64,
) -> Result<()> {
    let id: MessageId = random_bytes()?;
    tx.execute(
        "INSERT INTO messages (id, contact_id, outgoing, body, sent_at, received_at, status, kind, group_id)
         VALUES (?1, NULL, ?2, ?3, ?4, ?4, ?5, 2, ?6)",
        params![
            &id[..],
            by_me,
            text,
            now,
            MessageStatus::Read.to_i64(),
            &group_id[..]
        ],
    )?;
    Ok(())
}

fn member_ids(conn: &Connection, group_id: &GroupId) -> Result<Vec<ContactId>> {
    let mut stmt = conn
        .prepare("SELECT contact_id FROM group_members WHERE group_id = ?1 ORDER BY contact_id")?;
    let rows = stmt.query_map(params![&group_id[..]], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Członek ma z nami działającą sesję (nie trwa jej odnawianie).
fn connected(conn: &Connection, contact_id: ContactId) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM contacts c JOIN sessions s ON s.contact_id = c.id
             WHERE c.id = ?1 AND c.reset_nonce IS NULL AND c.state != ?2",
            params![contact_id, ContactState::Blocked.to_i64()],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Pełny stan grupy do wysłania członkom (razem ze mną).
pub(crate) fn build_update(conn: &Connection, me: &Me, group_id: &GroupId) -> Result<Body> {
    let (name, version, i_am_admin): (String, i64, bool) = conn.query_row(
        "SELECT name, version, i_am_admin FROM groups WHERE id = ?1",
        params![&group_id[..]],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let meta = |key: &str| -> Result<String> {
        Ok(conn
            .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()?
            .unwrap_or_default())
    };
    let mut members = vec![GroupMemberWire {
        curve25519: me.curve.to_bytes(),
        ed25519: *me.ed.as_bytes(),
        onion: meta("onion")?,
        name: meta("name")?,
        admin: i_am_admin,
    }];
    let mut stmt = conn.prepare(
        "SELECT c.curve25519, c.ed25519, c.onion, c.name, m.admin
         FROM group_members m JOIN contacts c ON c.id = m.contact_id
         WHERE m.group_id = ?1 ORDER BY c.id",
    )?;
    let rows = stmt.query_map(params![&group_id[..]], |r| {
        Ok((
            r.get::<_, Vec<u8>>(0)?,
            r.get::<_, Vec<u8>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, bool>(4)?,
        ))
    })?;
    for row in rows {
        let (curve, ed, onion, name, admin) = row?;
        let (Ok(curve25519), Ok(ed25519)) = (curve.try_into(), ed.try_into()) else {
            continue;
        };
        members.push(GroupMemberWire {
            curve25519,
            ed25519,
            onion,
            name,
            admin,
        });
    }
    Ok(Body::GroupUpdate {
        group_id: *group_id,
        version: version as u64,
        name,
        members,
    })
}

/// Szyfruje kopertę sesją członka i dodaje ramkę do kolejki.
#[allow(clippy::too_many_arguments)]
fn send_to(
    tx: &Transaction,
    me: &Me,
    pickle_key: &[u8; 32],
    contact_id: ContactId,
    session: &mut Session,
    body: Body,
    message_id: Option<&MessageId>,
    now: i64,
) -> Result<()> {
    let frame = Frame::olm(me.curve, session.encrypt(Envelope::new(body).to_bytes()?)?).encode()?;
    Prometh::save_session(tx, pickle_key, contact_id, session)?;
    Prometh::enqueue(tx, contact_id, message_id, &frame, now, false)?;
    Ok(())
}

/// Po założeniu lub wymianie sesji z kontaktem: wysyła mu stan grup, którymi
/// administruję, i wiadomości grupowe, które jeszcze do niego nie dotarły.
pub(crate) fn requeue(
    tx: &Transaction,
    me: &Me,
    pickle_key: &[u8; 32],
    contact_id: ContactId,
    session: &mut Session,
    now: i64,
) -> Result<()> {
    let admin_of: Vec<Vec<u8>> = {
        let mut stmt = tx.prepare(
            "SELECT g.id FROM groups g JOIN group_members m ON m.group_id = g.id
             WHERE m.contact_id = ?1 AND g.i_am_admin = 1 AND g.left_at IS NULL",
        )?;
        let rows = stmt.query_map(params![contact_id], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    // Nowa sesja Olm: kontakt mógł stracić moje klucze grupowe — dostanie je znów.
    crate::biggroups::forget_shared_with(tx, contact_id)?;
    for g in admin_of {
        let Some(group_id) = blob16(g) else { continue };
        for update in crate::biggroups::update_bodies(tx, me, &group_id)? {
            send_to(tx, me, pickle_key, contact_id, session, update, None, now)?;
        }
    }

    type Row = (Vec<u8>, Vec<u8>, String, i64, Option<Vec<u8>>);
    let pending: Vec<Row> = {
        let mut stmt = tx.prepare(
            "SELECT m.id, m.group_id, m.body, m.sent_at, m.reply_to
             FROM group_deliveries d
             JOIN messages m ON m.id = d.message_id
             JOIN groups g ON g.id = m.group_id
             WHERE d.contact_id = ?1 AND d.status = 0 AND g.left_at IS NULL
             ORDER BY m.sent_at, m.rowid",
        )?;
        let rows = stmt.query_map(params![contact_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (id, group, text, sent_at, reply_to) in pending {
        let (Some(id), Some(group_id)) = (blob16(id), blob16(group)) else {
            continue;
        };
        let body = Body::GroupText {
            group_id,
            id,
            sent_at,
            text,
            reply_to: reply_to.and_then(blob16),
        };
        send_to(
            tx,
            me,
            pickle_key,
            contact_id,
            session,
            body,
            Some(&id),
            now,
        )?;
    }
    Ok(())
}

/// Potwierdzenia dostarczenia od członka. Wiadomość jest „dostarczona”,
/// gdy dotarła do wszystkich.
pub(crate) fn delivered(tx: &Transaction, contact_id: ContactId, ids: &[MessageId]) -> Result<()> {
    for id in ids {
        let n = tx.execute(
            "UPDATE group_deliveries SET status = ?1
             WHERE message_id = ?2 AND contact_id = ?3 AND status = 0",
            params![DELIVERED, &id[..], contact_id],
        )?;
        if n > 0 {
            tx.execute(
                "UPDATE messages SET status = ?1
                 WHERE id = ?2 AND status IN (?3, ?4) AND NOT EXISTS
                     (SELECT 1 FROM group_deliveries WHERE message_id = ?2 AND status = 0)",
                params![
                    MessageStatus::Delivered.to_i64(),
                    &id[..],
                    MessageStatus::Pending.to_i64(),
                    MessageStatus::Failed.to_i64()
                ],
            )?;
        }
    }
    Ok(())
}

/// Wynik odebrania stanu grupy: zdarzenie i nowi członkowie, z którymi
/// to my zakładamy sesję.
pub(crate) struct UpdateOutcome {
    pub event: Event,
    pub renew: Vec<ContactId>,
}

fn rejected() -> Result<UpdateOutcome> {
    Ok(UpdateOutcome {
        event: Event::Rejected(RejectReason::ProtocolViolation),
        renew: Vec::new(),
    })
}

/// Stan grupy od administratora.
#[allow(clippy::too_many_arguments)]
pub(crate) fn receive_update(
    tx: &Transaction,
    me: &Me,
    sender: ContactId,
    group_id: GroupId,
    version: u64,
    name: String,
    members: Vec<GroupMemberWire>,
    now: i64,
) -> Result<UpdateOutcome> {
    let Ok(name) = validate_name(&name) else {
        return rejected();
    };
    if members.len() > MAX_GROUP_MEMBERS || version == 0 || version > i64::MAX as u64 {
        return rejected();
    }
    let sender_curve: Vec<u8> = tx.query_row(
        "SELECT curve25519 FROM contacts WHERE id = ?1",
        params![sender],
        |r| r.get(0),
    )?;
    let my_curve = me.curve.to_bytes();
    let mut seen = HashSet::new();
    for m in &members {
        if !seen.insert(m.curve25519)
            || validate_name(&m.name).is_err()
            || m.onion.is_empty()
            || m.onion.len() > 128
        {
            return rejected();
        }
    }
    let me_in = members.iter().find(|m| m.curve25519 == my_curve);
    let sender_in = members
        .iter()
        .find(|m| m.curve25519.as_slice() == sender_curve.as_slice());

    let existing: Option<(i64, Option<i64>)> = tx
        .query_row(
            "SELECT version, left_at FROM groups WHERE id = ?1",
            params![&group_id[..]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let sender_name = display_name(tx, sender)?;
    let is_new = existing.is_none();
    match existing {
        None => {
            // Nowa grupa: zaprasza administrator, a ja muszę być na liście.
            if me_in.is_none() || !sender_in.is_some_and(|m| m.admin) {
                return rejected();
            }
            tx.execute(
                "INSERT INTO groups (id, name, created_at, version, i_am_admin)
                 VALUES (?1, ?2, ?3, 0, 0)",
                params![&group_id[..], name, now],
            )?;
        }
        Some((current, left_at)) => {
            if left_at.is_some() {
                return Ok(UpdateOutcome {
                    event: Event::Duplicate,
                    renew: Vec::new(),
                });
            }
            // Starsza wersja zwykle oznacza powtórkę. Wyjątek: administrator
            // odebrał mi uprawnienia, zanim dotarły do niego moje zmiany —
            // wtedy przyjmuję jego stan (z jego numerem wersji), żeby nie
            // rozjechać się z resztą grupy.
            let i_am_admin: bool = tx.query_row(
                "SELECT i_am_admin FROM groups WHERE id = ?1",
                params![&group_id[..]],
                |r| r.get(0),
            )?;
            let demotes_me = i_am_admin && !me_in.is_some_and(|m| m.admin);
            if version as i64 <= current && !demotes_me {
                return Ok(UpdateOutcome {
                    event: Event::Duplicate,
                    renew: Vec::new(),
                });
            }
            let sender_is_admin: bool = tx
                .query_row(
                    "SELECT admin FROM group_members WHERE group_id = ?1 AND contact_id = ?2",
                    params![&group_id[..], sender],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(false);
            if !sender_is_admin {
                return rejected();
            }
        }
    }

    // Członkowie → kontakty. Nieznanych zapisujemy jako „tylko z grupy”.
    let mut new_members: Vec<(ContactId, bool)> = Vec::new();
    let mut renew = Vec::new();
    for m in &members {
        if m.curve25519 == my_curve {
            continue;
        }
        let known: Option<(ContactId, Vec<u8>)> = tx
            .query_row(
                "SELECT id, ed25519 FROM contacts WHERE curve25519 = ?1",
                params![&m.curve25519[..]],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let id = match known {
            Some((id, ed)) => {
                if ed.as_slice() != m.ed25519.as_slice() {
                    // Ktoś podaje cudzy klucz Curve25519 z innym Ed25519.
                    return rejected();
                }
                id
            }
            None => {
                if Ed25519PublicKey::from_slice(&m.ed25519).is_err() {
                    return rejected();
                }
                tx.execute(
                    "INSERT INTO contacts (curve25519, ed25519, onion, name, state, verified, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)",
                    params![
                        &m.curve25519[..],
                        &m.ed25519[..],
                        m.onion,
                        validate_name(&m.name)?,
                        ContactState::GroupOnly.to_i64(),
                        now
                    ],
                )?;
                let id = tx.last_insert_rowid();
                // Sesję zakłada strona z mniejszym kluczem.
                if my_curve < m.curve25519 {
                    renew.push(id);
                }
                id
            }
        };
        new_members.push((id, m.admin));
    }

    let before: HashSet<ContactId> = member_ids(tx, &group_id)?.into_iter().collect();
    let old_name: String = tx.query_row(
        "SELECT name FROM groups WHERE id = ?1",
        params![&group_id[..]],
        |r| r.get(0),
    )?;

    let Some(me_entry) = me_in else {
        // Administrator usunął mnie z grupy — historia zostaje do odczytu.
        tx.execute(
            "UPDATE groups SET left_at = ?1, version = ?2, i_am_admin = 0 WHERE id = ?3",
            params![now, version as i64, &group_id[..]],
        )?;
        crate::biggroups::forget_group(tx, &group_id)?;
        system_message(
            tx,
            &group_id,
            &Notice::RemovedYou {
                by: sender_name.clone(),
            }
            .encode(),
            false,
            now,
        )?;
        return Ok(UpdateOutcome {
            event: Event::GroupRemoved { group_id },
            renew,
        });
    };

    tx.execute(
        "UPDATE groups SET name = ?1, version = ?2, i_am_admin = ?3 WHERE id = ?4",
        params![name, version as i64, me_entry.admin, &group_id[..]],
    )?;
    tx.execute(
        "DELETE FROM group_members WHERE group_id = ?1",
        params![&group_id[..]],
    )?;
    for (id, admin) in &new_members {
        tx.execute(
            "INSERT OR REPLACE INTO group_members (group_id, contact_id, admin) VALUES (?1, ?2, ?3)",
            params![&group_id[..], id, admin],
        )?;
    }

    if is_new {
        system_message(
            tx,
            &group_id,
            &Notice::AddedYou {
                by: sender_name.clone(),
            }
            .encode(),
            false,
            now,
        )?;
    } else {
        if old_name != name {
            system_message(
                tx,
                &group_id,
                &Notice::Renamed {
                    by: Some(sender_name.clone()),
                    name: name.clone(),
                }
                .encode(),
                false,
                now,
            )?;
        }
        let after: HashSet<ContactId> = new_members.iter().map(|(id, _)| *id).collect();
        let mut added = Vec::new();
        for (id, _) in &new_members {
            if !before.contains(id) && *id != sender {
                added.push(display_name(tx, *id)?);
            }
        }
        let mut removed = Vec::new();
        for id in before.difference(&after) {
            removed.push(display_name(tx, *id)?);
        }
        if !added.is_empty() {
            system_message(
                tx,
                &group_id,
                &Notice::Added {
                    by: Some(sender_name.clone()),
                    names: added.join(", "),
                }
                .encode(),
                false,
                now,
            )?;
        }
        if !removed.is_empty() {
            crate::biggroups::rotate(tx, &group_id)?;
            removed.sort();
            system_message(
                tx,
                &group_id,
                &Notice::Removed {
                    by: Some(sender_name.clone()),
                    names: removed.join(", "),
                }
                .encode(),
                false,
                now,
            )?;
        }
    }
    ensure_admin(tx, me, &group_id)?;
    Ok(UpdateOutcome {
        event: Event::GroupChanged { group_id },
        renew,
    })
}

/// Wiadomość w grupie od członka. Potwierdzamy ją jego sesją.
#[allow(clippy::too_many_arguments)]
pub(crate) fn receive_text(
    tx: &Transaction,
    me: &Me,
    session: &mut Session,
    sender: ContactId,
    group_id: GroupId,
    id: MessageId,
    sent_at: i64,
    text: String,
    reply_to: Option<MessageId>,
    now: i64,
) -> Result<Event> {
    let member: bool = tx
        .query_row(
            "SELECT 1 FROM group_members m JOIN groups g ON g.id = m.group_id
             WHERE m.group_id = ?1 AND m.contact_id = ?2 AND g.left_at IS NULL",
            params![&group_id[..], sender],
            |_| Ok(true),
        )
        .optional()?
        .unwrap_or(false);
    if !member || text.trim().is_empty() || text.chars().count() > MAX_TEXT_CHARS {
        return Ok(Event::Rejected(RejectReason::ProtocolViolation));
    }
    let inserted = tx.execute(
        "INSERT OR IGNORE INTO messages
         (id, contact_id, outgoing, body, sent_at, received_at, status, reply_to, group_id)
         VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            &id[..],
            sender,
            text,
            sent_at,
            now,
            MessageStatus::Delivered.to_i64(),
            reply_to.as_ref().map(|r| &r[..]),
            &group_id[..]
        ],
    )?;
    // Potwierdzenie także dla duplikatu — nadawca mógł nie dostać poprzedniego.
    let ack = Frame::olm(
        me.curve,
        session.encrypt(Envelope::new(Body::Delivered { ids: vec![id] }).to_bytes()?)?,
    )
    .encode()?;
    Prometh::enqueue(tx, sender, None, &ack, now, false)?;
    Ok(if inserted == 0 {
        Event::Duplicate
    } else {
        Event::GroupMessageReceived {
            group_id,
            contact_id: sender,
            message_id: id,
        }
    })
}

/// Członek opuszcza grupę.
pub(crate) fn receive_leave(
    tx: &Transaction,
    me: &Me,
    sender: ContactId,
    group_id: GroupId,
    now: i64,
) -> Result<Event> {
    let n = tx.execute(
        "DELETE FROM group_members WHERE group_id = ?1 AND contact_id = ?2
         AND EXISTS (SELECT 1 FROM groups WHERE id = ?1 AND left_at IS NULL)",
        params![&group_id[..], sender],
    )?;
    if n == 0 {
        return Ok(Event::Duplicate);
    }
    crate::biggroups::rotate(tx, &group_id)?;
    let name = display_name(tx, sender)?;
    system_message(
        tx,
        &group_id,
        &Notice::MemberLeft { name: name.clone() }.encode(),
        false,
        now,
    )?;
    ensure_admin(tx, me, &group_id)?;
    Ok(Event::GroupChanged { group_id })
}

/// Grupa bez administratora: zostaje nim członek o najmniejszym kluczu
/// (każdy członek wybierze tego samego).
fn ensure_admin(tx: &Transaction, me: &Me, group_id: &GroupId) -> Result<()> {
    let (i_am_admin, left): (bool, bool) = tx.query_row(
        "SELECT i_am_admin, left_at IS NOT NULL FROM groups WHERE id = ?1",
        params![&group_id[..]],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if left || i_am_admin {
        return Ok(());
    }
    let admins: i64 = tx.query_row(
        "SELECT count(*) FROM group_members WHERE group_id = ?1 AND admin = 1",
        params![&group_id[..]],
        |r| r.get(0),
    )?;
    if admins > 0 {
        return Ok(());
    }
    let lowest: Option<(ContactId, Vec<u8>)> = tx
        .query_row(
            "SELECT c.id, c.curve25519 FROM group_members m JOIN contacts c ON c.id = m.contact_id
             WHERE m.group_id = ?1 ORDER BY c.curve25519 LIMIT 1",
            params![&group_id[..]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match lowest {
        Some((id, curve)) if curve.as_slice() < me.curve.as_bytes().as_slice() => {
            tx.execute(
                "UPDATE group_members SET admin = 1 WHERE group_id = ?1 AND contact_id = ?2",
                params![&group_id[..], id],
            )?;
        }
        _ => {
            tx.execute(
                "UPDATE groups SET i_am_admin = 1 WHERE id = ?1",
                params![&group_id[..]],
            )?;
        }
    }
    Ok(())
}

// ----------------------------------------------------------------------
// API dla aplikacji
// ----------------------------------------------------------------------

impl Prometh {
    fn me(&self) -> Me {
        Me {
            curve: self.account().curve25519_key(),
            ed: self.account().ed25519_key(),
        }
    }

    /// Sesje członków, do których można teraz pisać.
    fn member_sessions(&self, ids: &[ContactId]) -> Result<HashMap<ContactId, Session>> {
        let mut out = HashMap::new();
        for id in ids {
            if connected(self.connection(), *id)? {
                out.insert(*id, self.load_session(*id)?);
            }
        }
        Ok(out)
    }

    fn group_row(&self, group_id: &GroupId) -> Result<(bool, bool)> {
        self.connection()
            .query_row(
                "SELECT i_am_admin, left_at IS NOT NULL FROM groups WHERE id = ?1",
                params![&group_id[..]],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(Error::GroupNotFound)
    }

    /// Zmiana stanu grupy przez administratora: `change` modyfikuje bazę,
    /// potem nowa wersja trafia do członków sprzed zmiany i po niej
    /// (usunięci dowiadują się, że ich usunięto).
    fn admin_change(
        &mut self,
        group_id: &GroupId,
        added: &[ContactId],
        now: i64,
        change: impl FnOnce(&Transaction) -> Result<()>,
    ) -> Result<()> {
        let (admin, left) = self.group_row(group_id)?;
        if left {
            return Err(Error::InvalidGroup("nie należysz już do tej grupy"));
        }
        if !admin {
            return Err(Error::InvalidGroup(
                "tylko administrator może zmieniać grupę",
            ));
        }
        let mut recipients = member_ids(self.connection(), group_id)?;
        recipients.extend_from_slice(added);
        recipients.sort_unstable();
        recipients.dedup();
        let mut sessions = self.member_sessions(&recipients)?;
        let me = self.me();
        let pickle_key = *self.pickle_key();
        let tx = self.connection_mut().transaction()?;
        change(&tx)?;
        tx.execute(
            "UPDATE groups SET version = version + 1 WHERE id = ?1",
            params![&group_id[..]],
        )?;
        let updates = crate::biggroups::update_bodies(&tx, &me, group_id)?;
        for id in recipients {
            if let Some(session) = sessions.get_mut(&id) {
                for update in &updates {
                    send_to(
                        &tx,
                        &me,
                        &pickle_key,
                        id,
                        session,
                        update.clone(),
                        None,
                        now,
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Kontakty, które można dodać do grupy: aktywne albo już poznani członkowie.
    fn check_new_members(&self, ids: &[ContactId]) -> Result<()> {
        for id in ids {
            match self.contact(*id)?.state {
                ContactState::Active | ContactState::GroupOnly => {}
                _ => {
                    return Err(Error::InvalidGroup(
                        "do grupy można dodać tylko aktywne kontakty",
                    ))
                }
            }
        }
        Ok(())
    }

    /// Tworzy grupę z wybranymi kontaktami; jestem jej administratorem (US-8.1).
    pub fn create_group(&mut self, name: &str, members: &[ContactId], now: i64) -> Result<GroupId> {
        let name = validate_name(name)?;
        let mut members = members.to_vec();
        members.sort_unstable();
        members.dedup();
        if members.is_empty() {
            return Err(Error::InvalidGroup("wybierz co najmniej jedną osobę"));
        }
        if members.len() + 1 > MAX_GROUP_MEMBERS {
            return Err(Error::InvalidGroup("grupa może mieć najwyżej 500 osób"));
        }
        self.check_new_members(&members)?;
        let group_id: GroupId = random_bytes()?;
        self.connection().execute(
            "INSERT INTO groups (id, name, created_at, version, i_am_admin) VALUES (?1, ?2, ?3, 0, 1)",
            params![&group_id[..], name, now],
        )?;
        let result = self.admin_change(&group_id, &members, now, |tx| {
            for id in &members {
                tx.execute(
                    "INSERT INTO group_members (group_id, contact_id, admin) VALUES (?1, ?2, 0)",
                    params![&group_id[..], id],
                )?;
            }
            system_message(tx, &group_id, &Notice::GroupCreated.encode(), true, now)
        });
        if let Err(e) = result {
            self.connection()
                .execute("DELETE FROM groups WHERE id = ?1", params![&group_id[..]])?;
            return Err(e);
        }
        Ok(group_id)
    }

    /// Dodaje osoby do grupy (administrator).
    pub fn add_group_members(
        &mut self,
        group_id: &GroupId,
        members: &[ContactId],
        now: i64,
    ) -> Result<()> {
        let current: HashSet<ContactId> = member_ids(self.connection(), group_id)?
            .into_iter()
            .collect();
        let mut added: Vec<ContactId> = members
            .iter()
            .copied()
            .filter(|id| !current.contains(id))
            .collect();
        added.sort_unstable();
        added.dedup();
        if added.is_empty() {
            return Ok(());
        }
        if current.len() + added.len() + 1 > MAX_GROUP_MEMBERS {
            return Err(Error::InvalidGroup("grupa może mieć najwyżej 500 osób"));
        }
        self.check_new_members(&added)?;
        let group = *group_id;
        let names = added
            .iter()
            .map(|id| display_name(self.connection(), *id))
            .collect::<Result<Vec<_>>>()?;
        let list = added.clone();
        self.admin_change(group_id, &added, now, move |tx| {
            for id in &list {
                tx.execute(
                    "INSERT INTO group_members (group_id, contact_id, admin) VALUES (?1, ?2, 0)",
                    params![&group[..], id],
                )?;
            }
            system_message(
                tx,
                &group,
                &Notice::Added {
                    by: None,
                    names: names.join(", "),
                }
                .encode(),
                true,
                now,
            )
        })
    }

    /// Usuwa osobę z grupy (administrator).
    pub fn remove_group_member(
        &mut self,
        group_id: &GroupId,
        contact_id: ContactId,
        now: i64,
    ) -> Result<()> {
        if !member_ids(self.connection(), group_id)?.contains(&contact_id) {
            return Err(Error::InvalidGroup("tej osoby nie ma w grupie"));
        }
        let name = display_name(self.connection(), contact_id)?;
        let group = *group_id;
        self.admin_change(group_id, &[], now, move |tx| {
            tx.execute(
                "DELETE FROM group_members WHERE group_id = ?1 AND contact_id = ?2",
                params![&group[..], contact_id],
            )?;
            crate::biggroups::rotate(tx, &group)?;
            system_message(
                tx,
                &group,
                &Notice::Removed {
                    by: None,
                    names: name.clone(),
                }
                .encode(),
                true,
                now,
            )
        })
    }

    /// Nadaje lub odbiera uprawnienia administratora (administrator).
    pub fn set_group_admin(
        &mut self,
        group_id: &GroupId,
        contact_id: ContactId,
        admin: bool,
        now: i64,
    ) -> Result<()> {
        if !member_ids(self.connection(), group_id)?.contains(&contact_id) {
            return Err(Error::InvalidGroup("tej osoby nie ma w grupie"));
        }
        let name = display_name(self.connection(), contact_id)?;
        let group = *group_id;
        self.admin_change(group_id, &[], now, move |tx| {
            tx.execute(
                "UPDATE group_members SET admin = ?1 WHERE group_id = ?2 AND contact_id = ?3",
                params![admin, &group[..], contact_id],
            )?;
            let text = Notice::Admin {
                name: name.clone(),
                granted: admin,
            }
            .encode();
            system_message(tx, &group, &text, true, now)
        })
    }

    /// Zmienia nazwę grupy (administrator).
    pub fn rename_group(&mut self, group_id: &GroupId, name: &str, now: i64) -> Result<()> {
        let name = validate_name(name)?;
        let group = *group_id;
        self.admin_change(group_id, &[], now, move |tx| {
            tx.execute(
                "UPDATE groups SET name = ?1 WHERE id = ?2",
                params![name, &group[..]],
            )?;
            system_message(
                tx,
                &group,
                &Notice::Renamed {
                    by: None,
                    name: name.clone(),
                }
                .encode(),
                true,
                now,
            )
        })
    }

    /// Opuszcza grupę: członkowie dostają informację, historia zostaje.
    pub fn leave_group(&mut self, group_id: &GroupId, now: i64) -> Result<()> {
        let (_, left) = self.group_row(group_id)?;
        if left {
            return Ok(());
        }
        let members = member_ids(self.connection(), group_id)?;
        let mut sessions = self.member_sessions(&members)?;
        let me = self.me();
        let pickle_key = *self.pickle_key();
        let tx = self.connection_mut().transaction()?;
        for id in members {
            if let Some(session) = sessions.get_mut(&id) {
                let body = Body::GroupLeave {
                    group_id: *group_id,
                };
                send_to(&tx, &me, &pickle_key, id, session, body, None, now)?;
            }
        }
        tx.execute(
            "UPDATE groups SET left_at = ?1, i_am_admin = 0 WHERE id = ?2",
            params![now, &group_id[..]],
        )?;
        // Niedostarczone wiadomości do tej grupy już nie wyjdą.
        tx.execute(
            "DELETE FROM outbox WHERE message_id IN (SELECT id FROM messages WHERE group_id = ?1)",
            params![&group_id[..]],
        )?;
        system_message(&tx, group_id, &Notice::YouLeft.encode(), true, now)?;
        crate::biggroups::forget_group(&tx, group_id)?;
        tx.commit()?;
        Ok(())
    }

    /// Usuwa grupę z tego telefonu razem z historią (po opuszczeniu, jeśli trzeba).
    pub fn delete_group(&mut self, group_id: &GroupId, now: i64) -> Result<()> {
        self.leave_group(group_id, now)?;
        self.connection()
            .execute("DELETE FROM groups WHERE id = ?1", params![&group_id[..]])?;
        Ok(())
    }

    /// Wysyła wiadomość do grupy — osobno do każdego członka (US-8.3).
    /// Członkowie, z którymi sesja jeszcze powstaje, dostaną ją później.
    pub fn send_group_text(
        &mut self,
        group_id: &GroupId,
        text: &str,
        reply_to: Option<MessageId>,
        now: i64,
    ) -> Result<MessageId> {
        if text.trim().is_empty() {
            return Err(Error::InvalidMessage("pusta wiadomość"));
        }
        if text.chars().count() > MAX_TEXT_CHARS || text.len() > MAX_TEXT_BYTES {
            return Err(Error::InvalidMessage("wiadomość jest za długa"));
        }
        let (_, left) = self.group_row(group_id)?;
        if left {
            return Err(Error::InvalidGroup("nie należysz już do tej grupy"));
        }
        let members: Vec<ContactId> = {
            let mut stmt = self.connection().prepare(
                "SELECT m.contact_id FROM group_members m JOIN contacts c ON c.id = m.contact_id
                 WHERE m.group_id = ?1 AND c.state != ?2",
            )?;
            let rows = stmt.query_map(
                params![&group_id[..], ContactState::Blocked.to_i64()],
                |r| r.get(0),
            )?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut sessions = self.member_sessions(&members)?;
        let me = self.me();
        let pickle_key = *self.pickle_key();
        let id: MessageId = random_bytes()?;
        let tx = self.connection_mut().transaction()?;
        let status = if members.is_empty() {
            MessageStatus::Delivered
        } else {
            MessageStatus::Pending
        };
        tx.execute(
            "INSERT INTO messages (id, contact_id, outgoing, body, sent_at, status, reply_to, group_id)
             VALUES (?1, NULL, 1, ?2, ?3, ?4, ?5, ?6)",
            params![
                &id[..],
                text,
                now,
                status.to_i64(),
                reply_to.as_ref().map(|r| &r[..]),
                &group_id[..]
            ],
        )?;
        let large = members.len() > crate::biggroups::SENDER_KEYS_FROM;
        if large {
            // Duża grupa: jedna wiadomość Megolm dla wszystkich (US-8.4).
            let body = Body::GroupText {
                group_id: *group_id,
                id,
                sent_at: now,
                text: text.to_owned(),
                reply_to,
            };
            crate::biggroups::send_with_sender_key(
                &tx,
                &me,
                &pickle_key,
                group_id,
                &mut sessions,
                body,
                &id,
                now,
            )?;
        }
        for member in members {
            tx.execute(
                "INSERT INTO group_deliveries (message_id, contact_id, status) VALUES (?1, ?2, 0)",
                params![&id[..], member],
            )?;
            if large {
                continue;
            }
            if let Some(session) = sessions.get_mut(&member) {
                let body = Body::GroupText {
                    group_id: *group_id,
                    id,
                    sent_at: now,
                    text: text.to_owned(),
                    reply_to,
                };
                send_to(&tx, &me, &pickle_key, member, session, body, Some(&id), now)?;
            }
        }
        tx.commit()?;
        Ok(id)
    }

    /// Ponawia wiadomość grupową oznaczoną jako nieudana — tylko do członków,
    /// do których nie dotarła.
    pub(crate) fn retry_group_message(&mut self, message_id: &MessageId, now: i64) -> Result<()> {
        type Row = (Vec<u8>, String, Option<Vec<u8>>);
        let (group, text, reply_to): Row = self.connection().query_row(
            "SELECT group_id, body, reply_to FROM messages WHERE id = ?1",
            params![&message_id[..]],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let group_id = blob16(group).ok_or(Error::GroupNotFound)?;
        let waiting: Vec<ContactId> = {
            let mut stmt = self.connection().prepare(
                "SELECT contact_id FROM group_deliveries WHERE message_id = ?1 AND status = 0",
            )?;
            let rows = stmt.query_map(params![&message_id[..]], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut sessions = self.member_sessions(&waiting)?;
        let me = self.me();
        let pickle_key = *self.pickle_key();
        let tx = self.connection_mut().transaction()?;
        tx.execute(
            "DELETE FROM outbox WHERE message_id = ?1",
            params![&message_id[..]],
        )?;
        tx.execute(
            "UPDATE messages SET status = ?1 WHERE id = ?2",
            params![MessageStatus::Pending.to_i64(), &message_id[..]],
        )?;
        for member in waiting {
            if let Some(session) = sessions.get_mut(&member) {
                let body = Body::GroupText {
                    group_id,
                    id: *message_id,
                    sent_at: now,
                    text: text.clone(),
                    reply_to: reply_to.clone().and_then(blob16),
                };
                send_to(
                    &tx,
                    &me,
                    &pickle_key,
                    member,
                    session,
                    body,
                    Some(message_id),
                    now,
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Odczyt
    // ------------------------------------------------------------------

    /// Grupy, od ostatnio aktywnej.
    pub fn groups(&self) -> Result<Vec<Group>> {
        let mut stmt = self.connection().prepare(
            "SELECT g.id, g.name, g.created_at, g.i_am_admin, g.left_at IS NOT NULL,
                    (SELECT count(*) FROM group_members m WHERE m.group_id = g.id),
                    (SELECT max(sent_at) FROM messages WHERE group_id = g.id AND kind != 2)
             FROM groups g
             ORDER BY coalesce((SELECT max(sent_at) FROM messages WHERE group_id = g.id), g.created_at) DESC",
        )?;
        let rows = stmt.query_map([], Self::row_to_group)?;
        let mut out = Vec::new();
        for g in rows {
            if let Some(g) = g? {
                out.push(g);
            }
        }
        Ok(out)
    }

    pub fn group(&self, group_id: &GroupId) -> Result<Group> {
        self.connection()
            .query_row(
                "SELECT g.id, g.name, g.created_at, g.i_am_admin, g.left_at IS NOT NULL,
                        (SELECT count(*) FROM group_members m WHERE m.group_id = g.id),
                        (SELECT max(sent_at) FROM messages WHERE group_id = g.id AND kind != 2)
                 FROM groups g WHERE g.id = ?1",
                params![&group_id[..]],
                Self::row_to_group,
            )
            .optional()?
            .flatten()
            .ok_or(Error::GroupNotFound)
    }

    fn row_to_group(r: &rusqlite::Row) -> rusqlite::Result<Option<Group>> {
        let id: Vec<u8> = r.get(0)?;
        let left: bool = r.get(4)?;
        let count: i64 = r.get(5)?;
        Ok(blob16(id).map(|id| Group {
            id,
            name: r.get(1).unwrap_or_default(),
            created_at: r.get(2).unwrap_or_default(),
            i_am_admin: r.get(3).unwrap_or_default(),
            left,
            member_count: (count + i64::from(!left)) as u32,
            last_activity: r.get(6).unwrap_or_default(),
        }))
    }

    /// Członkowie grupy (beze mnie), administratorzy najpierw.
    pub fn group_members(&self, group_id: &GroupId) -> Result<Vec<GroupMember>> {
        let mut stmt = self.connection().prepare(
            "SELECT c.id, coalesce(c.local_name, c.name), m.admin, c.state, c.verified,
                    EXISTS (SELECT 1 FROM sessions s WHERE s.contact_id = c.id)
                        AND c.reset_nonce IS NULL
             FROM group_members m JOIN contacts c ON c.id = m.contact_id
             WHERE m.group_id = ?1
             ORDER BY m.admin DESC, coalesce(c.local_name, c.name) COLLATE NOCASE",
        )?;
        let rows = stmt.query_map(params![&group_id[..]], |r| {
            Ok(GroupMember {
                contact_id: r.get(0)?,
                name: r.get(1)?,
                admin: r.get(2)?,
                is_contact: ContactState::from_i64(r.get(3)?) != ContactState::GroupOnly,
                verified: r.get(4)?,
                connected: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Historia czatu grupowego.
    pub fn group_messages(&self, group_id: &GroupId) -> Result<Vec<Message>> {
        self.load_messages("m.group_id = ?1", &group_id.to_vec())
    }

    /// Liczba nieprzeczytanych wiadomości w grupie.
    pub fn group_unread(&self, group_id: &GroupId) -> Result<u32> {
        let n: i64 = self.connection().query_row(
            "SELECT count(*) FROM messages
             WHERE group_id = ?1 AND outgoing = 0 AND kind != 2 AND status != ?2",
            params![&group_id[..], MessageStatus::Read.to_i64()],
            |r| r.get(0),
        )?;
        Ok(n as u32)
    }

    /// Oznacza wiadomości grupy jako przeczytane — tylko u mnie
    /// (w grupach nie wysyłamy potwierdzeń przeczytania).
    pub fn mark_group_read(&mut self, group_id: &GroupId) -> Result<()> {
        self.connection().execute(
            "UPDATE messages SET status = ?1
             WHERE group_id = ?2 AND outgoing = 0 AND status != ?1",
            params![MessageStatus::Read.to_i64(), &group_id[..]],
        )?;
        Ok(())
    }

    /// Do kogo dotarła moja wiadomość grupowa.
    pub fn group_message_deliveries(&self, message_id: &MessageId) -> Result<Vec<GroupDelivery>> {
        let mut stmt = self.connection().prepare(
            "SELECT c.id, coalesce(c.local_name, c.name), d.status > 0
             FROM group_deliveries d JOIN contacts c ON c.id = d.contact_id
             WHERE d.message_id = ?1
             ORDER BY d.status DESC, coalesce(c.local_name, c.name) COLLATE NOCASE",
        )?;
        let rows = stmt.query_map(params![&message_id[..]], |r| {
            Ok(GroupDelivery {
                contact_id: r.get(0)?,
                name: r.get(1)?,
                delivered: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
