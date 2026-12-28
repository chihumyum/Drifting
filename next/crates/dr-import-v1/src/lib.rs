//! Importing a Drifting 0.1.x library into 0.2 (module M10).
//!
//! The 0.2 program has no Yjs. It reads the 0.1 library's SQLite directly:
//! every authored table, the prose caches (`contentJson`) and the evidence of
//! how fresh each cache is, including the handoff stamp the last 0.1 release
//! writes (`docs/v2-handoff.md`). Plan and mapping:
//! `docs/rust-rewrite/modules/m10-import.md`.
//!
//! - [`locate`]: the 0.1 libraries on this device (the 0.1 registry rules);
//!   [`backup`]: a 0.1 whole-library backup extracted as one of them;
//! - [`staging`]: the read-only copy the import works on, migrated up to the
//!   last 0.1 schema with [`schema`] (the frozen 0.1 migrations);
//! - [`tables`]: where each of the 100 old tables goes;
//! - [`time`]: 0.1 timestamps;
//! - [`run`]: one import, start to finish, reporting [`progress`];
//! - [`meta`]: the snapshot history's metadata replayed into the book
//!   document; [`checkpoints`]: each history row an entry checkpoint the
//!   history dialog lists; [`receipt`]: what the import did;
//! - [`carry`]: what the 0.1 library kept for this device (settings,
//!   shortcuts, the Agent's working memory) that the new client takes over;
//! - [`copies`]: 0.1's display and thumbnail copies of the images the new
//!   client cannot decode itself (HEIC, HEIF, AVIF, …), carried with them;
//! - [`agent_archive`]: reading the archived 0.1 Agent conversations (M31's
//!   「0.1 的旧对话」), read only.
//!
//! The original library is never written: everything reads the staging copy
//! (and the asset files, which are only read).

pub mod agent_archive;
pub mod anchors;
pub mod backup;
pub mod book;
pub mod carry;
pub mod checkpoints;
pub mod copies;
pub mod defaults;
pub mod error;
pub mod gate;
pub mod handoff;
pub mod legacy;
pub mod locate;
pub mod meta;
pub mod progress;
pub mod prose;
pub mod receipt;
pub mod run;
pub mod schema;
pub mod staging;
pub mod tables;
pub mod time;
pub mod v3;
/// Checking an import against the 0.1 ground truth (the measurements and
/// the dev tool). Not part of the import API.
#[doc(hidden)]
pub mod verify;

pub use dr_samples::book_ids as sample_book_ids;
pub use error::{ImportError, Result};
