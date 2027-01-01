//! What this device remembers of the account's stream, in the library
//! database (dr-store `local_state`, scope [`SYNC_STATE_SCOPE`]): one row
//! per fact, so a restored backup brings back the memory that matches its
//! data, and a document costs one row write however many there are.
//!
//! What the service has is not here but beside each document, attachment and
//! tombstone (`dr_store::sync_state`), and the records this device could not
//! use are in `dr_store::quarantine`.

use std::collections::{BTreeMap, BTreeSet};

use dr_store::{Library, ServiceInventory};

use crate::protocol::{Channel, SyncError};

pub use dr_workspace::sync::SYNC_STATE_SCOPE;
use dr_workspace::sync::{AWAITED_KEY as AWAITED, Awaited, STREAM_KEY as STREAM};

const SEQ: &str = "seq";
const AUDITED: &str = "audited";
/// The first batch of a first import was sent.
const CLAIMING: &str = "claiming";
const CURSOR: &str = "cursor/";
/// A document whose tail is long enough to fold.
const FOLD: &str = "fold/";
/// An upload that will never be taken as it is, with what it was:
/// `refused/doc/<id>`, `refused/asset/<id>/<variant>`.
const REFUSED: &str = "refused/";

/// Forgets the account a library synced with, all of it: what the service had, the
/// records set aside, and the stream. The documents and files stay as they are. A
/// library whose account was deleted has nobody to sync with, and whatever account it
/// may sync with one day starts from nothing.
///
/// Stopped halfway, or run twice, it ends the same. No engine may be at work on
/// `library`.
pub fn forget_account(library: &Library) -> Result<(), SyncError> {
    library.adopt_inventory(&ServiceInventory::default())?;
    let aside = library.quarantined()?;
    let entries = library.local_entries(SYNC_STATE_SCOPE, None)?;
    library.local_write(|tx| {
        for record in &aside {
            tx.release_quarantined(&record.object_id)?;
        }
        for entry in &entries {
            tx.remove_state(SYNC_STATE_SCOPE, &entry.key)?;
        }
        Ok(())
    })?;
    Ok(())
}

/// Whether the account `library` syncs with holds anything or ever did: a
/// deletion, or a record this build cannot read, says so too. `None` before
/// both channels were read to their end once.
pub fn account_ever_held_anything(library: &Library) -> Result<Option<bool>, SyncError> {
    let memory = Memory::load(library)?;
    let read = |channel| memory.cursor(channel).is_some();
    if !read(Channel::Docs) || !read(Channel::Assets) {
        return Ok(None);
    }
    Ok(Some(memory.seq() > 0 || !library.quarantined()?.is_empty()))
}

/// Whether the account `library` syncs with was never read to its end here:
/// its books may not all be on this device.
pub fn first_read_open(library: &Library) -> Result<bool, SyncError> {
    Ok(Memory::load(library)?.first_read_open())
}

/// The engine's memory as loaded from, and written through to, the library.
#[derive(Clone, Debug, Default)]
pub(crate) struct Memory {
    stream: Option<String>,
    cursors: BTreeMap<&'static str, String>,
    seq: u64,
    audited_ms: Option<u64>,
    claiming: bool,
    folds: BTreeSet<String>,
    refused: BTreeMap<String, String>,
    /// The bodies the account has words for that have none here, with their
    /// books and where they stand (`dr_workspace::sync::awaited`).
    awaited: BTreeMap<String, (Option<String>, String)>,
}

impl Memory {
    pub fn first_read_open(&self) -> bool {
        self.cursor(Channel::Docs).is_none()
    }

    pub fn load(library: &Library) -> Result<Self, SyncError> {
        let mut memory = Self::default();
        for entry in library.local_entries(SYNC_STATE_SCOPE, None)? {
            let (key, value) = (entry.key, entry.value);
            match key.as_str() {
                STREAM => memory.stream = Some(value),
                // An unreadable number means unknown, which is safe.
                SEQ => memory.seq = value.parse().unwrap_or(0),
                AUDITED => memory.audited_ms = value.parse().ok(),
                CLAIMING => memory.claiming = true,
                _ => {
                    if let Some(channel) = key.strip_prefix(CURSOR) {
                        for known in [Channel::Docs, Channel::Assets] {
                            if known.as_str() == channel {
                                memory.cursors.insert(known.as_str(), value.clone());
                            }
                        }
                    } else if let Some(doc) = key.strip_prefix(FOLD) {
                        memory.folds.insert(doc.to_owned());
                    } else if let Some(subject) = key.strip_prefix(REFUSED) {
                        memory.refused.insert(subject.to_owned(), value);
                    } else if let Some(doc) = key.strip_prefix(AWAITED) {
                        memory
                            .awaited
                            .insert(doc.to_owned(), (entry.book_id, value));
                    }
                }
            }
        }
        Ok(memory)
    }

    /// The stream everything here is about.
    pub fn stream(&self) -> Option<&str> {
        self.stream.as_deref()
    }

    pub fn set_stream(&mut self, library: &Library, stream: &str) -> Result<(), SyncError> {
        if self.stream.as_deref() != Some(stream) {
            library.local_set(SYNC_STATE_SCOPE, STREAM, stream, None)?;
            self.stream = Some(stream.to_owned());
        }
        Ok(())
    }

    pub fn cursor(&self, channel: Channel) -> Option<&str> {
        self.cursors.get(channel.as_str()).map(String::as_str)
    }

    /// The highest sequence number seen, for display.
    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// Everything up to `cursor` is applied or set aside.
    pub fn set_cursor(
        &mut self,
        library: &Library,
        channel: Channel,
        cursor: &str,
        seq: u64,
    ) -> Result<(), SyncError> {
        let seq = seq.max(self.seq);
        if self.cursor(channel) == Some(cursor) && self.seq == seq {
            return Ok(());
        }
        library.local_write(|tx| {
            let key = format!("{CURSOR}{}", channel.as_str());
            tx.set_state(SYNC_STATE_SCOPE, &key, cursor, None)?;
            tx.set_state(SYNC_STATE_SCOPE, SEQ, &seq.to_string(), None)
        })?;
        self.cursors.insert(channel.as_str(), cursor.to_owned());
        self.seq = seq;
        Ok(())
    }

    /// Read `channel` from its beginning next time.
    pub fn reread(&mut self, library: &Library, channel: Channel) -> Result<(), SyncError> {
        if self.cursors.remove(channel.as_str()).is_some() {
            library.local_remove(SYNC_STATE_SCOPE, &format!("{CURSOR}{}", channel.as_str()))?;
        }
        Ok(())
    }

    /// Forget everything about the stream but its name, which goes last
    /// ([`Self::set_stream`]): until then the forgetting starts over.
    pub fn restart(&mut self, library: &Library) -> Result<(), SyncError> {
        library.local_write(|tx| {
            for entry in keys(self) {
                tx.remove_state(SYNC_STATE_SCOPE, &entry)?;
            }
            Ok(())
        })?;
        *self = Self {
            stream: self.stream.take(),
            audited_ms: self.audited_ms,
            ..Self::default()
        };
        Ok(())
    }

    pub fn audited_ms(&self) -> Option<u64> {
        self.audited_ms
    }

    pub fn set_audited(&mut self, library: &Library, now_ms: u64) -> Result<(), SyncError> {
        library.local_set(SYNC_STATE_SCOPE, AUDITED, &now_ms.to_string(), None)?;
        self.audited_ms = Some(now_ms);
        Ok(())
    }

    /// Whether this library sent the first batch of a first import, whose
    /// answer it may never have had.
    pub fn claiming(&self) -> bool {
        self.claiming
    }

    pub fn set_claiming(&mut self, library: &Library, claiming: bool) -> Result<(), SyncError> {
        if claiming && !self.claiming {
            library.local_set(SYNC_STATE_SCOPE, CLAIMING, "1", None)?;
        } else if !claiming && self.claiming {
            library.local_remove(SYNC_STATE_SCOPE, CLAIMING)?;
        }
        self.claiming = claiming;
        Ok(())
    }

    /// Documents to fold when there is nothing else to do.
    pub fn folds(&self) -> Vec<String> {
        self.folds.iter().cloned().collect()
    }

    pub fn set_fold(
        &mut self,
        library: &Library,
        doc_id: &str,
        fold: bool,
    ) -> Result<(), SyncError> {
        if fold && self.folds.insert(doc_id.to_owned()) {
            library.local_set(SYNC_STATE_SCOPE, &format!("{FOLD}{doc_id}"), "1", None)?;
        } else if !fold && self.folds.remove(doc_id) {
            library.local_remove(SYNC_STATE_SCOPE, &format!("{FOLD}{doc_id}"))?;
        }
        Ok(())
    }

    /// Whether some upload of this subject was refused.
    pub fn has_refused(&self, subject: &str) -> bool {
        self.refused.contains_key(subject)
    }

    /// Whether a document's upload was refused.
    pub fn has_refused_docs(&self) -> bool {
        self.refused
            .keys()
            .any(|subject| subject.starts_with("doc/"))
    }

    /// Whether exactly this upload was refused before.
    pub fn is_refused(&self, subject: &str, what: &str) -> bool {
        self.refused.get(subject).is_some_and(|w| w == what)
    }

    pub fn refused_count(&self) -> usize {
        self.refused.len()
    }

    pub fn refuse(
        &mut self,
        library: &Library,
        subject: &str,
        what: &str,
    ) -> Result<(), SyncError> {
        library.local_set(SYNC_STATE_SCOPE, &format!("{REFUSED}{subject}"), what, None)?;
        self.refused.insert(subject.to_owned(), what.to_owned());
        Ok(())
    }

    pub fn accept(&mut self, library: &Library, subject: &str) -> Result<(), SyncError> {
        if self.refused.remove(subject).is_some() {
            library.local_remove(SYNC_STATE_SCOPE, &format!("{REFUSED}{subject}"))?;
        }
        Ok(())
    }

    /// The bodies waited for, with their books.
    pub fn awaited(&self) -> Vec<(String, Option<String>)> {
        self.awaited
            .iter()
            .map(|(doc, (book, _))| (doc.clone(), book.clone()))
            .collect()
    }

    /// Of `docs`, these are waited for (`None`: no longer), in one write.
    pub fn set_awaited(
        &mut self,
        library: &Library,
        docs: Vec<(String, Option<String>, Option<Awaited>)>,
    ) -> Result<(), SyncError> {
        let changed: Vec<_> = docs
            .into_iter()
            .filter(|(doc, _, state)| {
                self.awaited.get(doc).map(|(_, now)| now.as_str()) != state.map(Awaited::as_str)
            })
            .collect();
        if changed.is_empty() {
            return Ok(());
        }
        library.local_write(|tx| {
            for (doc, book, state) in &changed {
                let key = format!("{AWAITED}{doc}");
                match state {
                    Some(state) => {
                        tx.set_state(SYNC_STATE_SCOPE, &key, state.as_str(), book.as_deref())?;
                    }
                    None => {
                        tx.remove_state(SYNC_STATE_SCOPE, &key)?;
                    }
                }
            }
            Ok(())
        })?;
        for (doc, book, state) in changed {
            match state {
                Some(state) => self.awaited.insert(doc, (book, state.as_str().to_owned())),
                None => self.awaited.remove(&doc),
            };
        }
        Ok(())
    }

    /// Try every refused upload once more.
    pub fn accept_all(&mut self, library: &Library) -> Result<(), SyncError> {
        let subjects: Vec<String> = self.refused.keys().cloned().collect();
        subjects.iter().try_for_each(|s| self.accept(library, s))
    }
}

/// Every key but the stream's and the audit's.
fn keys(memory: &Memory) -> Vec<String> {
    let mut keys = vec![SEQ.to_owned()];
    keys.extend(memory.cursors.keys().map(|c| format!("{CURSOR}{c}")));
    keys.extend(memory.folds.iter().map(|d| format!("{FOLD}{d}")));
    keys.extend(memory.refused.keys().map(|s| format!("{REFUSED}{s}")));
    keys.extend(memory.awaited.keys().map(|d| format!("{AWAITED}{d}")));
    keys
}
