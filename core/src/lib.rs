//! # prometh-core
//!
//! Rdzeń komunikatora Prometh — wszystko, co nie zależy od platformy:
//!
//! - tożsamość użytkownika (konto Olm z kluczami Ed25519 i Curve25519),
//! - zaproszenia do kontaktu (kod QR i link) oraz numer bezpieczeństwa,
//! - szyfrowanie end-to-end protokołem Olm (Double Ratchet, biblioteka vodozemac),
//! - format ramek z dopełnieniem do stałych rozmiarów,
//! - zaszyfrowana baza SQLCipher z historią i kolejką wysyłki.
//!
//! Rdzeń nie wykonuje operacji sieciowych — robi to warstwa transportu
//! aplikacji (Tor, Bluetooth), korzystając z [`Prometh::due_frames`],
//! [`Prometh::frame_sent`], [`Prometh::frame_failed`] i [`Prometh::receive_frame`].
//!
//! ```no_run
//! use prometh_core::{InviteKind, Prometh, QR_INVITE_TTL_MS};
//! # fn main() -> prometh_core::Result<()> {
//! let now = 1_700_000_000_000;
//! let key = [7u8; 32]; // w aplikacji: losowy klucz z Android Keystore
//! let mut me = Prometh::open("prometh.db", &key)?;
//! me.set_profile("Ania", "abc...xyz.onion")?;
//! let qr_text = me.create_invite(InviteKind::Qr, QR_INVITE_TTL_MS, now)?;
//! # Ok(()) }
//! ```

mod backup;
mod biggroups;
mod disappearing;
mod error;
mod files;
mod frame;
mod groups;
mod invite;
mod mailbox;
mod mesh;
mod messenger;
mod nearby;
mod notice;
mod protocol;
mod safety;
mod saver;
mod search;
mod store;
mod types;

pub use backup::{is_safe_relative_path, BackupFile, MIN_BACKUP_PASSWORD_CHARS};
pub use biggroups::SENDER_KEYS_FROM;
pub use error::{Error, Result};
pub use files::sanitize_file_name;
pub use frame::{FRAME_SIZES, MAX_PAYLOAD};
pub use invite::{Invite, InviteKind, INVITE_PREFIX};
pub use mailbox::{
    parse_mailbox_code, MailboxStats, MAILBOX_CODE_PREFIX, MAILBOX_PAIRING_TTL_MS,
    MAILBOX_QUOTA_BYTES, MAILBOX_RETENTION_MS, PURPOSE_FETCH, PURPOSE_PAIR,
};
pub use mesh::{MeshOutcome, MESH_MAX_HOPS, MESH_MAX_PACKET, MESH_TTL_MS};
pub use messenger::Prometh;
pub use nearby::token_for as nearby_token_for;
pub use notice::{duration as describe_disappearing, render as render_notice, Lang, Notice};
pub use protocol::{GroupMemberWire, MessageId, PROTOCOL_VERSION};
pub use search::fold as fold_for_search;
pub use types::*;

/// Szczegóły protokołu udostępnione testom i narzędziom (fuzzing, TS-3).
#[doc(hidden)]
pub mod internals {
    pub use crate::frame::Frame;
    pub use crate::protocol::{Body, Envelope};
    pub use crate::safety::safety_number;
}
