//! Keeping the service's copy whole: taking up a stream, comparing with its
//! inventory, folding long tails and answering for damaged documents.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::SystemTime;

use dr_store::asset::Variant;
use dr_store::{Library, ServiceInventory, StoreError, SyncChannel};
use dr_workspace::sync::is_blank_body;

use crate::client::Outgoing;
use crate::engine::{Cycle, SyncEngine};
use crate::protocol::{
    Channel, CommitStatus, FeedRecord, MAX_INVENTORY_PAGE, SyncError, decode_vv,
};
use crate::push::DocUpload;

/// How often everything is compared with the service's inventory.
const AUDIT_EVERY_MS: u64 = 24 * 60 * 60 * 1000;
/// A document changed more recently than this is still being typed in.
pub(crate) const FOLD_QUIET_MS: u64 = 2 * 60 * 1000;
/// Folds in one cycle: each exports and checks a whole document.
const FOLDS_PER_CYCLE: usize = 2;

/// A file's size and when it was written; `None` while there is none.
pub(crate) type FileStamp = Option<(u64, Option<SystemTime>)>;

fn stamp(path: &Path) -> FileStamp {
    let file = std::fs::symlink_metadata(path).ok()?;
    Some((file.len(), file.modified().ok()))
}

impl SyncEngine {
    /// Everything the service holds, and the stream it is of.
    fn inventory(&mut self, cycle: &Cycle<'_>) -> Result<(String, ServiceInventory), SyncError> {
        let docs = self
            .client
            .inventory(cycle.token, Channel::Docs, MAX_INVENTORY_PAGE)?;
        // From here on the two halves must be of one stream.
        self.client.set_stream(Some(docs.stream.clone()));
        let assets = self
            .client
            .inventory(cycle.token, Channel::Assets, MAX_INVENTORY_PAGE)?;
        let mut held = ServiceInventory {
            purged_books: docs.books.into_iter().map(|b| b.book_id).collect(),
            ..ServiceInventory::default()
        };
        for doc in docs.docs {
            let gone = doc.purged
                || doc
                    .book_id
                    .as_ref()
                    .is_some_and(|b| held.purged_books.contains(b));
            if gone {
                held.purged_docs.insert(doc.doc_id);
            } else {
                held.docs.insert(doc.doc_id, decode_vv(&doc.vv)?);
            }
        }
        for asset in assets.assets {
            match asset.variant.as_deref().map(Variant::parse) {
                Some(Some(variant)) if !asset.purged => {
                    held.assets.insert((asset.asset_id, variant));
                }
                // Of a kind a later version made.
                Some(None) => {}
                _ => {
                    held.purged_assets.insert(asset.asset_id);
                }
            }
        }
        Ok((docs.stream, held))
    }

    /// Makes this device's memory about the stream the service has now:
    /// after a backup was restored there (`STREAM_RESTORED`), or when there
    /// is no memory of a stream but one of uploads. Everything believed is
    /// replaced by the inventory; both channels start over. The stream's
    /// name is stored last, so an interrupted run starts over too.
    pub(crate) fn adopt_stream(
        &mut self,
        cycle: &Cycle<'_>,
        stream: Option<String>,
    ) -> Result<(), SyncError> {
        log::info!("sync: comparing with the service's inventory");
        self.client.set_stream(stream);
        let (stream, held) = self.inventory(cycle)?;
        let library = cycle.library;
        self.memory.restart(library)?;
        // Whatever of these is still there is listed again.
        for aside in library.quarantined()? {
            library.release_quarantined(&aside.object_id)?;
        }
        library.adopt_inventory(&held)?;
        self.memory.set_audited(library, cycle.now_ms)?;
        self.memory.set_stream(library, &stream)
    }

    /// Compares every document, attachment and tombstone with what the
    /// service holds, whatever is remembered: what it lacks is uploaded
    /// again, a channel that lost something on the way here is read again.
    /// Whether there is anything to do now.
    pub(crate) fn audit(&mut self, cycle: &Cycle<'_>) -> Result<bool, SyncError> {
        let library = cycle.library;
        let (_, held) = self.inventory(cycle)?;
        let corrected = library.adopt_inventory(&held)?;
        log::info!("sync: compared with the service's inventory: {corrected:?} corrected");
        self.memory.accept_all(library)?;
        let docs = unseen_docs(library, &held)?;
        let assets = unseen_assets(library, &held)?;
        if docs {
            self.memory.reread(library, Channel::Docs)?;
        }
        if assets {
            self.memory.reread(library, Channel::Assets)?;
        }
        self.memory.set_audited(library, cycle.now_ms)?;
        Ok(docs || assets || self.has_pending_uploads(library)?)
    }

    /// What can wait until nothing else is left to do. Whether another round
    /// has something to do now.
    pub(crate) fn tidy(&mut self, cycle: &mut Cycle<'_>) -> Result<bool, SyncError> {
        self.answer_wanted(cycle)?;
        self.fold(cycle)?;
        match self.memory.audited_ms() {
            None => self.memory.set_audited(cycle.library, cycle.now_ms)?,
            Some(last) if cycle.now_ms.saturating_sub(last) >= AUDIT_EVERY_MS => {
                return self.audit(cycle);
            }
            Some(_) => {}
        }
        Ok(false)
    }

    /// Compares the files of `asset`, which is about to be shown, with what
    /// is recorded (SYN-021). One that is not the same, and that the service
    /// has, is set aside, and the channel read again for it: without this it
    /// would wait for the daily [`Self::audit`]. Whether there is something
    /// to fetch. A file is looked at once as it is, and one whose download
    /// failed keeps to its own times.
    pub(crate) fn check_shown(
        &mut self,
        library: &Library,
        asset: &str,
    ) -> Result<bool, SyncError> {
        let mut broken = false;
        for variant in [Variant::Source, Variant::Display, Variant::Thumbnail] {
            let Some(record) = library.asset(asset, variant)? else {
                continue;
            };
            let key = (asset.to_owned(), variant);
            let now = stamp(&record.path);
            if record.uploaded_ms.is_none() || self.looked_at.get(&key) == Some(&now) {
                continue;
            }
            if now.is_some() && library.asset_file_is_whole(&record) {
                self.looked_at.insert(key, now);
                continue;
            }
            if now.is_some() {
                library.set_asset_file_aside(&record)?;
            }
            self.looked_at.insert(key, None);
            broken |= !library
                .quarantined_of(SyncChannel::Assets, asset)?
                .iter()
                .filter_map(|aside| serde_json::from_str::<FeedRecord>(&aside.record_json).ok())
                .any(|record| record.text("variant") == Some(variant.as_str()));
        }
        if broken {
            log::info!("sync: a file of {asset} is not the one recorded and is fetched again");
            self.memory.reread(library, Channel::Assets)?;
        }
        Ok(broken)
    }

    /// Uploads the complete history of the documents the service asks for,
    /// where this device has all the service has. Not one some of whose
    /// updates it could not use: what it has is known to lack something, and
    /// the service would stop asking the devices that have it all.
    fn answer_wanted(&mut self, cycle: &mut Cycle<'_>) -> Result<(), SyncError> {
        for wanted in std::mem::take(&mut self.wanted) {
            let answered = self.answered.get(&wanted.doc_id) == Some(&wanted.vv);
            let Some(info) = cycle.library.doc_info(&wanted.doc_id)? else {
                continue;
            };
            let Some(head) = cycle.library.head(&wanted.doc_id)? else {
                continue;
            };
            if answered
                || cycle.library.is_local_doc(&wanted.doc_id)?
                || is_blank_body(cycle.library, &wanted.doc_id)?
                || !cycle
                    .library
                    .quarantined_of(SyncChannel::Docs, &wanted.doc_id)?
                    .is_empty()
                || !dr_store::vv::covers(&head.vv, &decode_vv(&wanted.vv)?)
            {
                continue;
            }
            self.commit_complete(cycle, &info)?;
            self.answered.insert(wanted.doc_id, wanted.vv);
        }
        Ok(())
    }

    /// Replaces the long tails of a few documents by one complete history
    /// each. One being typed in waits.
    fn fold(&mut self, cycle: &mut Cycle<'_>) -> Result<(), SyncError> {
        let mut folded = 0;
        for doc_id in self.memory.folds() {
            if folded == FOLDS_PER_CYCLE {
                break;
            }
            self.client.cancel_token().check()?;
            let info = cycle.library.doc_info(&doc_id)?;
            let head = cycle.library.head(&doc_id)?;
            let (Some(info), Some(head)) = (info, head) else {
                self.memory.set_fold(cycle.library, &doc_id, false)?;
                continue;
            };
            let changed = u64::try_from(head.ts).unwrap_or(0);
            if cycle.now_ms.saturating_sub(changed) < self.fold_quiet_ms {
                continue;
            }
            self.commit_complete(cycle, &info)?;
            self.memory.set_fold(cycle.library, &doc_id, false)?;
            folded += 1;
        }
        Ok(())
    }

    fn commit_complete(
        &mut self,
        cycle: &mut Cycle<'_>,
        info: &dr_store::DocInfo,
    ) -> Result<(), SyncError> {
        let upload = match cycle.library.export_history(&info.doc_id) {
            Ok(Some(history)) => DocUpload::new(info, history),
            Ok(None) => return Ok(()),
            Err(e) => Err(e.into()),
        };
        let upload = match upload {
            Ok(upload) => upload,
            // The tail stays as it is, which costs space and nothing else.
            Err(
                e @ (SyncError::Store(StoreError::IncompleteExport(_))
                | SyncError::ObjectTooLarge { .. }),
            ) => {
                log::warn!("sync: {} cannot be sent in full: {e}", info.doc_id);
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        let items: [Outgoing; 1] = [upload.outgoing.clone()];
        let reply = self.commit(cycle, &items)?;
        if let Some(result) = reply.results.first() {
            match result.status {
                CommitStatus::Stored | CommitStatus::Present => {
                    self.uploaded(cycle.library, &upload)?;
                    cycle.report.uploaded_complete += 1;
                }
                _ => log::warn!("sync: {} not taken in full: {result:?}", info.doc_id),
            }
        }
        Ok(())
    }

    /// Fold documents quiet for this long instead of the default (tests).
    pub fn set_fold_quiet(&mut self, quiet: std::time::Duration) {
        self.fold_quiet_ms = u64::try_from(quiet.as_millis()).unwrap_or(FOLD_QUIET_MS);
    }
}

/// Whether anything here is believed to be on the service.
pub(crate) fn believes_uploaded(library: &Library) -> Result<bool, SyncError> {
    Ok(library.local_read(|conn| {
        Ok(conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM sync_doc)
                 OR EXISTS (SELECT 1 FROM asset WHERE uploaded_ms IS NOT NULL)",
            [],
            |row| row.get(0),
        )?)
    })?)
}

/// What the records set aside are about: these need no second reading.
fn aside(library: &Library) -> Result<BTreeSet<String>, SyncError> {
    let aside = library.quarantined()?.into_iter();
    Ok(aside.filter_map(|a| a.subject).collect())
}

/// Whether the service has operations or tombstones this device never saw.
fn unseen_docs(library: &Library, held: &ServiceInventory) -> Result<bool, SyncError> {
    let aside = aside(library)?;
    for book in &held.purged_books {
        if !library.book_purged(book)? && !aside.contains(book) {
            return Ok(true);
        }
    }
    for doc in held.purged_docs.iter().filter(|d| !aside.contains(*d)) {
        // Of a book that is gone only what was here is remembered.
        if library.doc_info(doc)?.is_some() {
            return Ok(true);
        }
    }
    for (doc, vv) in held.docs.iter().filter(|(d, _)| !aside.contains(*d)) {
        let here = match library.head(doc)? {
            Some(head) => dr_store::vv::covers(&head.vv, vv),
            None if library.purged(doc)?.is_some() => true,
            None => vv.is_empty() && library.doc_info(doc)?.is_some(),
        };
        if !here {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The same of attachments, those whose file has gone from this disk too.
fn unseen_assets(library: &Library, held: &ServiceInventory) -> Result<bool, SyncError> {
    let aside = aside(library)?;
    let purged = library.purged_assets()?;
    let purged: BTreeSet<&str> = purged.iter().map(|a| a.asset_id.as_str()).collect();
    for asset in &held.purged_assets {
        if !purged.contains(asset.as_str()) && !aside.contains(asset) {
            return Ok(true);
        }
    }
    for (asset, variant) in &held.assets {
        if !purged.contains(asset.as_str())
            && !aside.contains(asset)
            && !library
                .asset(asset, *variant)?
                .is_some_and(|stored| stored.has_file())
        {
            return Ok(true);
        }
    }
    Ok(false)
}
