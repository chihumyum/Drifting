//! What comes down. A channel is listed to its end first, then applied:
//! tombstones, book catalogs, everything else, each document in one piece.
//! What cannot be used is set aside by itself, and only then does the cursor
//! move on.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::PathBuf;

use bytes::Bytes;
use dr_store::asset::{
    MAX_COPY_BYTES, SourceImport, Variant, VariantBytes, sanitized_extension, sanitized_segment,
};
use dr_store::purge::{Purge, PurgedAsset, PurgedBook, PurgedDoc};
use dr_store::{
    DocInfo, Library, QuarantineEntry, QuarantineReason, Quarantined, StoreError, SyncChannel,
    UpdateOutcome,
};
use dr_workspace::sync::{Awaited, is_blank_body, unsent_words};
use loro::VersionVector;

use crate::client::{Arrival, Download, ObjectRef};
use crate::engine::{Cycle, PullProgress, SyncEngine};
use crate::protocol::{
    COMP_ZSTD, Channel, DamageReason, FeedRecord, MAX_CHANGES_PAGE, MAX_OBJECT_BYTES, SyncError,
    SyncItem, WantedDoc, decode_vv, decompress, write_verified_file_atomic,
};

/// A channel from the remembered cursor to its end.
pub(crate) struct Listing {
    pub records: Vec<FeedRecord>,
    pub cursor: String,
    pub wanted: Vec<WantedDoc>,
}

/// What to do with a record, judged by its metadata and this library alone.
enum Judged {
    /// Nothing: this device has it, or deleted what it is about.
    Skip,
    Aside(QuarantineReason),
    Purge(SyncItem),
    Update(Incoming),
    Asset(IncomingAsset),
}

/// An update worth downloading.
struct Incoming {
    record: FeedRecord,
    info: DocInfo,
    end: VersionVector,
    raw_size: Option<u64>,
    object: ObjectRef,
}

struct IncomingAsset {
    record: FeedRecord,
    asset_id: String,
    book_id: String,
    variant: Variant,
    mime: String,
    ext: String,
    size: (Option<u32>, Option<u32>),
    object: ObjectRef,
}

/// The updates of one document while they arrive.
#[derive(Default)]
struct Gathering {
    missing: usize,
    updates: Vec<(Incoming, Vec<u8>)>,
}

impl SyncEngine {
    pub(crate) fn list(
        &mut self,
        cycle: &Cycle<'_>,
        channel: Channel,
    ) -> Result<Listing, SyncError> {
        let mut records = Vec::new();
        let mut cursor = self.memory.cursor(channel).map(str::to_owned);
        loop {
            let page = self.client.changes(
                cycle.token,
                channel,
                cursor.as_deref(),
                MAX_CHANGES_PAGE,
                0,
            )?;
            self.met(cycle.library, &page.stream)?;
            records.extend(page.records);
            if !page.has_more {
                return Ok(Listing {
                    records,
                    cursor: page.cursor,
                    wanted: page.wanted,
                });
            }
            cursor = Some(page.cursor);
        }
    }

    /// Reads and applies the rest of the docs channel.
    pub(crate) fn pull_docs(&mut self, cycle: &mut Cycle<'_>) -> Result<(), SyncError> {
        let from_start = self.memory.cursor(Channel::Docs).is_none();
        let listing = self.list(cycle, Channel::Docs)?;
        if from_start && self.pull_progress.is_some() {
            self.expect(cycle, &listing.records)?;
        }
        self.wanted = listing.wanted;
        self.await_bodies(cycle.library, &listing.records)?;
        let last = listing.records.last().map_or(0, |r| r.seq);
        self.apply_docs(cycle, listing.records)?;
        self.settle_awaited(cycle.library)?;
        self.memory
            .set_cursor(cycle.library, Channel::Docs, &listing.cursor, last)
    }

    /// Remembers which of the bodies about to come have no words here yet:
    /// until they come, such a chapter is no blank page.
    fn await_bodies(&mut self, library: &Library, records: &[FeedRecord]) -> Result<(), SyncError> {
        let mut coming = Vec::new();
        for record in records {
            if let Ok(SyncItem::Update {
                doc_id,
                book_id,
                end_vv,
                ..
            }) = record.parse()
                && decode_vv(&end_vv).is_ok_and(|end| !end.is_empty())
                && is_blank_body(library, &doc_id)?
                && library.purged(&doc_id)?.is_none()
            {
                coming.push((doc_id, book_id, Some(Awaited::Coming)));
            }
        }
        self.memory.set_awaited(library, coming)
    }

    /// Everything listed was applied or set aside: what still has no words
    /// here could not be used, or the service has lost it and asks for it.
    fn settle_awaited(&mut self, library: &Library) -> Result<(), SyncError> {
        let mut waited = self.memory.awaited();
        for wanted in &self.wanted {
            if waited.iter().all(|(doc, _)| *doc != wanted.doc_id) {
                let book = library
                    .doc_info(&wanted.doc_id)?
                    .and_then(|info| info.book_id);
                waited.push((wanted.doc_id.clone(), book));
            }
        }
        let mut settled = Vec::new();
        for (doc, book) in waited {
            let lost = is_blank_body(library, &doc)?
                && library.purged(&doc)?.is_none()
                && (self.wanted.iter().any(|w| w.doc_id == doc)
                    || !library.quarantined_of(SyncChannel::Docs, &doc)?.is_empty());
            settled.push((doc, book, lost.then_some(Awaited::Failed)));
        }
        self.memory.set_awaited(library, settled)
    }

    /// Reads and applies the rest of the assets channel.
    pub(crate) fn pull_assets(&mut self, cycle: &mut Cycle<'_>) -> Result<(), SyncError> {
        let listing = match cycle.assets.take() {
            Some(listing) => listing,
            None => self.list(cycle, Channel::Assets)?,
        };
        let last = listing.records.last().map_or(0, |r| r.seq);
        self.apply_assets(cycle, listing.records)?;
        self.memory
            .set_cursor(cycle.library, Channel::Assets, &listing.cursor, last)
    }

    /// The attachments of a first pull that broke off after the documents:
    /// what is left of it is told like the rest.
    pub(crate) fn expect_assets(&mut self, cycle: &mut Cycle<'_>) -> Result<(), SyncError> {
        if cycle.full
            && cycle.progress.is_none()
            && self.pull_progress.is_some()
            && self.memory.cursor(Channel::Assets).is_none()
        {
            self.expect(cycle, &[])?;
        }
        Ok(())
    }

    /// Tells the hook what a pull from the feed's start is going to bring:
    /// both channels, before either is applied.
    fn expect(&mut self, cycle: &mut Cycle<'_>, docs: &[FeedRecord]) -> Result<(), SyncError> {
        if cycle.assets.is_none() && self.memory.cursor(Channel::Assets).is_none() {
            // Attachments fail on their own later.
            cycle.assets = match self.list(cycle, Channel::Assets) {
                Ok(listing) => Some(listing),
                Err(e) if e.ends_cycle() => return Err(e),
                Err(_) => None,
            };
        }
        let mut progress = PullProgress::default();
        let assets = cycle.assets.as_ref().map(|l| l.records.as_slice());
        for record in docs.iter().chain(assets.unwrap_or_default()) {
            if let Judged::Update(Incoming { object, .. })
            | Judged::Asset(IncomingAsset { object, .. }) = self.judge(cycle.library, record)?
            {
                progress.total_records += 1;
                progress.total_bytes += object.size;
            }
        }
        if progress.total_records > 0 {
            cycle.progress = Some(progress);
            self.health_mut().reached();
            self.tell_progress(cycle, 0, 0);
        }
        Ok(())
    }

    fn tell_progress(&self, cycle: &mut Cycle<'_>, records: u64, bytes: u64) {
        if let (Some(progress), Some(hook)) = (&mut cycle.progress, &self.pull_progress) {
            progress.done_records += records;
            progress.done_bytes += bytes;
            hook(*progress);
        }
    }

    /// The records set aside that are worth another try, with the ones that
    /// need none dropped. `news` names what the listing brought something
    /// for.
    fn due(
        &mut self,
        cycle: &Cycle<'_>,
        channel: Channel,
        listed: &[FeedRecord],
    ) -> Result<Vec<FeedRecord>, SyncError> {
        let news: BTreeSet<&str> = listed.iter().filter_map(subject).collect();
        let ids: BTreeSet<&str> = listed.iter().map(|r| r.id.as_str()).collect();
        let mut due = Vec::new();
        let mut obsolete = Vec::new();
        for aside in cycle.library.quarantined()? {
            if aside.channel != store_channel(channel) || ids.contains(aside.object_id.as_str()) {
                continue;
            }
            let record: FeedRecord = match serde_json::from_str(&aside.record_json) {
                Ok(record) => record,
                Err(_) => {
                    obsolete.push(aside.object_id);
                    continue;
                }
            };
            if let Judged::Skip = self.judge(cycle.library, &record)? {
                obsolete.push(aside.object_id);
                continue;
            }
            let again = match aside.reason {
                QuarantineReason::Unsupported => {
                    aside.app_version != cycle.library.options().app_version
                }
                reason => {
                    is_due(&aside, cycle.now_ms)
                        || (reason == QuarantineReason::MissingBase
                            && aside.subject.as_deref().is_some_and(|s| news.contains(s)))
                }
            };
            if again {
                due.push(record);
            }
        }
        for id in obsolete {
            cycle.library.release_quarantined(&id)?;
        }
        Ok(due)
    }

    fn set_aside(
        &mut self,
        cycle: &Cycle<'_>,
        channel: Channel,
        record: &FeedRecord,
        reason: QuarantineReason,
        detail: &str,
    ) -> Result<(), SyncError> {
        log::warn!(
            "sync: record {} ({} {}) set aside: {} {detail}",
            record.seq,
            record.text("type").unwrap_or("?"),
            subject(record).unwrap_or("?"),
            reason.as_str(),
        );
        cycle.library.quarantine(&QuarantineEntry {
            channel: store_channel(channel),
            object_id: &record.id,
            seq: record.seq,
            subject: subject(record),
            book_id: record.text("bookId"),
            reason,
            detail,
            record_json: &serde_json::to_string(record)?,
        })?;
        Ok(())
    }

    /// Tells the service that an object's bytes are no good. Best effort:
    /// the record is tried, and reported, again.
    fn report_damaged(&mut self, cycle: &Cycle<'_>, id: &str, reason: DamageReason) {
        if let Err(e) = self.client.report_damaged(cycle.token, id, reason) {
            log::warn!("sync: damage of {id} not reported: {e}");
        }
    }

    fn judge(&self, library: &Library, record: &FeedRecord) -> Result<Judged, SyncError> {
        use QuarantineReason::{Damaged, Identity, Unsupported};
        let Ok(item) = record.parse() else {
            return Ok(Judged::Aside(Unsupported));
        };
        let object = |size: u64, sha256: &str| ObjectRef {
            id: record.id.clone(),
            size,
            sha256: sha256.to_owned(),
        };
        match item {
            SyncItem::Update {
                doc_id,
                kind,
                book_id,
                format,
                end_vv,
                size,
                sha256,
                comp,
                raw_size,
                enc,
                ..
            } => {
                let info = DocInfo {
                    doc_id,
                    kind,
                    book_id,
                };
                if !valid_doc(&info) {
                    return Ok(Judged::Aside(Damaged));
                }
                if !same_identity(library, &info)? {
                    return Ok(Judged::Aside(Identity));
                }
                if library.purged(&info.doc_id)?.is_some() || in_purged_book(library, &info)? {
                    return Ok(Judged::Skip);
                }
                let known = dr_workspace::sync::content_format(&info.doc_id);
                let raw_size = match (comp.as_deref(), raw_size) {
                    (None, None) => None,
                    (Some(COMP_ZSTD), Some(raw)) => Some(raw),
                    _ => return Ok(Judged::Aside(Unsupported)),
                };
                if enc.is_some() || known.is_some_and(|known| format > known) {
                    return Ok(Judged::Aside(Unsupported));
                }
                let Ok(end) = decode_vv(&end_vv) else {
                    return Ok(Judged::Aside(Damaged));
                };
                let here = match library.head(&info.doc_id)? {
                    Some(head) => dr_store::vv::covers(&head.vv, &end),
                    None => end.is_empty() && library.doc_info(&info.doc_id)?.is_some(),
                };
                if here {
                    return Ok(Judged::Skip);
                }
                if size > MAX_OBJECT_BYTES {
                    return Ok(Judged::Aside(Damaged));
                }
                Ok(Judged::Update(Incoming {
                    record: record.clone(),
                    info,
                    end,
                    raw_size,
                    object: object(size, &sha256),
                }))
            }
            SyncItem::Asset {
                asset_id,
                variant,
                book_id,
                mime,
                ext,
                width,
                height,
                size,
                sha256,
            } => {
                // Every path-bearing field before anything else: no branch
                // may bypass the sync boundary.
                if !valid_path_id(&asset_id)
                    || !valid_path_id(&book_id)
                    || !sanitized_extension(&ext).is_ok_and(|canonical| canonical == ext)
                    || size > MAX_OBJECT_BYTES
                {
                    return Ok(Judged::Aside(Damaged));
                }
                let Some(variant) = Variant::parse(&variant) else {
                    return Ok(Judged::Aside(Unsupported));
                };
                // A file that has gone from this disk is fetched again.
                let here = library.asset(&asset_id, variant)?.is_some_and(|stored| {
                    stored.has_file() || sha256 != format!("sha256:{}", stored.sha256)
                });
                if here
                    || library.book_purged(&book_id)?
                    || library
                        .purged_assets()?
                        .iter()
                        .any(|purged| purged.asset_id == asset_id)
                {
                    return Ok(Judged::Skip);
                }
                Ok(Judged::Asset(IncomingAsset {
                    record: record.clone(),
                    asset_id,
                    book_id,
                    variant,
                    mime,
                    ext,
                    size: (width, height),
                    object: object(size, &sha256),
                }))
            }
            SyncItem::DocPurge {
                ref doc_id,
                ref kind,
                ref book_id,
                ..
            } => {
                let info = DocInfo {
                    doc_id: doc_id.clone(),
                    kind: kind.clone(),
                    book_id: book_id.clone(),
                };
                if !valid_doc(&info) {
                    return Ok(Judged::Aside(Damaged));
                }
                if !same_identity(library, &info)? {
                    return Ok(Judged::Aside(Identity));
                }
                Ok(Judged::Purge(item))
            }
            SyncItem::BookPurge { ref book_id, .. } => Ok(if valid_path_id(book_id) {
                Judged::Purge(item)
            } else {
                Judged::Aside(Damaged)
            }),
            SyncItem::AssetPurge {
                ref asset_id,
                ref book_id,
                ..
            } => Ok(if valid_path_id(asset_id) && valid_path_id(book_id) {
                Judged::Purge(item)
            } else {
                Judged::Aside(Damaged)
            }),
        }
    }

    fn apply_docs(
        &mut self,
        cycle: &mut Cycle<'_>,
        mut records: Vec<FeedRecord>,
    ) -> Result<(), SyncError> {
        let due = self.due(cycle, Channel::Docs, &records)?;
        records.extend(due);
        let mut updates: Vec<FeedRecord> = Vec::new();
        for record in records {
            match self.judge(cycle.library, &record)? {
                Judged::Purge(item) => self.apply_purge(cycle, &record, &item)?,
                Judged::Aside(reason) => {
                    self.set_aside(cycle, Channel::Docs, &record, reason, "")?;
                }
                Judged::Skip => {
                    self.note_covered(cycle, &record)?;
                    cycle.library.release_quarantined(&record.id)?;
                }
                _ => updates.push(record),
            }
        }
        // Judged again: a tombstone may have settled some of them.
        let mut catalogs = Vec::new();
        let mut others = Vec::new();
        for record in updates {
            if let Judged::Update(update) = self.judge(cycle.library, &record)? {
                let catalog = update.info.book_id.as_ref();
                if catalog.is_some_and(|b| update.info.doc_id == format!("book:{b}")) {
                    catalogs.push(update);
                } else {
                    others.push(update);
                }
            }
        }
        self.apply_updates(cycle, catalogs)?;
        self.apply_updates(cycle, others)
    }

    /// The service has a record this device covers: it is one of this
    /// device's own, or of a fold.
    fn note_covered(
        &mut self,
        cycle: &mut Cycle<'_>,
        record: &FeedRecord,
    ) -> Result<(), SyncError> {
        match record.parse() {
            Ok(SyncItem::Update { doc_id, end_vv, .. }) => {
                if cycle.library.doc_info(&doc_id)?.is_none() {
                    return Ok(());
                }
                let end = decode_vv(&end_vv)?;
                if end.is_empty() || !dr_store::vv::covers(&cycle.library.remote_vv(&doc_id)?, &end)
                {
                    cycle.library.mark_uploaded(&doc_id, &end)?;
                }
                Ok(())
            }
            Ok(SyncItem::Asset {
                asset_id, variant, ..
            }) => {
                if let Some(variant) = Variant::parse(&variant)
                    && let Some(asset) = cycle.library.asset(&asset_id, variant)?
                    && asset.uploaded_ms.is_none()
                {
                    cycle.library.mark_asset_uploaded(&asset_id, variant)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Downloads updates and imports each document once all of its own have
    /// arrived.
    fn apply_updates(
        &mut self,
        cycle: &mut Cycle<'_>,
        mut updates: Vec<Incoming>,
    ) -> Result<(), SyncError> {
        if updates.is_empty() {
            return Ok(());
        }
        updates.sort_by(|a, b| (&a.info.doc_id, a.record.seq).cmp(&(&b.info.doc_id, b.record.seq)));
        let objects: Vec<ObjectRef> = updates.iter().map(|u| u.object.clone()).collect();
        let mut gathering: BTreeMap<String, Gathering> = BTreeMap::new();
        for update in &updates {
            gathering
                .entry(update.info.doc_id.clone())
                .or_default()
                .missing += 1;
        }
        let mut waiting: HashMap<String, Incoming> = updates
            .into_iter()
            .map(|u| (u.object.id.clone(), u))
            .collect();
        let client = self.client.clone();
        client.download(cycle.token, objects, &mut |arrival| {
            let Arrival::Object(object, download) = arrival else {
                return Ok(());
            };
            let Some(update) = waiting.remove(&object.id) else {
                return Ok(());
            };
            let doc_id = update.info.doc_id.clone();
            let Some(doc) = gathering.get_mut(&doc_id) else {
                return Ok(());
            };
            doc.missing -= 1;
            match self.unpack(cycle, &update, download) {
                Ok(bytes) => doc.updates.push((update, bytes)),
                Err((reason, detail)) => {
                    self.set_aside(cycle, Channel::Docs, &update.record, reason, &detail)?;
                    self.tell_progress(cycle, 1, update.object.size);
                }
            }
            if doc.missing == 0
                && let Some(doc) = gathering.remove(&doc_id)
            {
                self.import(cycle, doc.updates)?;
            }
            Ok(())
        })
    }

    /// The operations of a downloaded update, or why there are none.
    fn unpack(
        &mut self,
        cycle: &Cycle<'_>,
        update: &Incoming,
        download: Download,
    ) -> Result<Vec<u8>, (QuarantineReason, String)> {
        let body = match download {
            Download::Object(body) => body,
            Download::Gone => return Err((QuarantineReason::MissingBase, "gone".into())),
            Download::Damaged(what) => {
                self.report_damaged(cycle, &update.object.id, DamageReason::Hash);
                return Err((QuarantineReason::Damaged, what));
            }
        };
        match update.raw_size {
            None => Ok(body.to_vec()),
            Some(raw_size) => decompress(&body, raw_size).map_err(|e| {
                self.report_damaged(cycle, &update.object.id, DamageReason::Decompress);
                (QuarantineReason::Damaged, e.to_string())
            }),
        }
    }

    /// Imports one document's updates, which all have the same identity.
    fn import(
        &mut self,
        cycle: &mut Cycle<'_>,
        mut updates: Vec<(Incoming, Vec<u8>)>,
    ) -> Result<(), SyncError> {
        updates.sort_by_key(|(u, _)| u.record.seq);
        let Some(info) = updates.first().map(|(u, _)| u.info.clone()) else {
            return Ok(());
        };
        let (updates, bytes): (Vec<Incoming>, Vec<Vec<u8>>) = updates.into_iter().unzip();
        let library = cycle.library;
        let applied = dr_workspace::sync::apply_remote_updates(
            self.workspace()?.as_ref(),
            library,
            &info,
            bytes,
        );
        let applied = match applied {
            Ok(applied) => applied,
            Err(StoreError::Purged(_)) => return Ok(()),
            Err(
                e @ (StoreError::Sqlite(_)
                | StoreError::Io(_)
                | StoreError::ReadOnly
                | StoreError::Closed(_)),
            ) => return Err(e.into()),
            // Anything else is about this document, which must not hold up
            // the others.
            Err(e) => {
                let (reason, detail) = (QuarantineReason::of(&e), e.to_string());
                for update in updates {
                    self.set_aside(cycle, Channel::Docs, &update.record, reason, &detail)?;
                    self.tell_progress(cycle, 1, update.object.size);
                }
                return Ok(());
            }
        };
        let vv = applied.vv.unwrap_or_default();
        let mut known = VersionVector::default();
        for (update, outcome) in updates.iter().zip(&applied.outcomes) {
            let covered = dr_store::vv::covers(&vv, &update.end);
            let unusable = match outcome {
                UpdateOutcome::Applied if covered => None,
                // It lacks operations its record names: nobody will ever
                // cover the service's version from it.
                UpdateOutcome::Applied => {
                    Some((QuarantineReason::Damaged, "less than recorded".to_owned()))
                }
                UpdateOutcome::Waiting => Some((QuarantineReason::MissingBase, String::new())),
                UpdateOutcome::Refused { reason, error } => Some((*reason, error.to_string())),
            };
            match unusable {
                None => {
                    known = dr_store::vv::union(&known, &update.end);
                    library.release_quarantined(&update.record.id)?;
                    cycle.report.downloaded_docs += 1;
                }
                Some((reason, detail)) => {
                    if reason == QuarantineReason::Damaged {
                        self.report_damaged(cycle, &update.object.id, DamageReason::Import);
                    }
                    self.set_aside(cycle, Channel::Docs, &update.record, reason, &detail)?;
                }
            }
            self.tell_progress(cycle, 1, update.object.size);
        }
        if !known.is_empty() {
            library.mark_uploaded(&info.doc_id, &known)?;
        }
        Ok(())
    }

    fn apply_purge(
        &mut self,
        cycle: &mut Cycle<'_>,
        record: &FeedRecord,
        item: &SyncItem,
    ) -> Result<(), SyncError> {
        let library = cycle.library;
        let done = match item {
            SyncItem::DocPurge {
                doc_id,
                kind,
                book_id,
                purged_ms,
            } => self.purge_doc(
                cycle,
                PurgedDoc {
                    doc_id: doc_id.clone(),
                    kind: kind.clone(),
                    book_id: book_id.clone(),
                    purged_ms: *purged_ms,
                },
            ),
            SyncItem::BookPurge { book_id, purged_ms } => self.purge_book(
                cycle,
                PurgedBook {
                    book_id: book_id.clone(),
                    purged_ms: *purged_ms,
                },
            ),
            SyncItem::AssetPurge {
                asset_id,
                book_id,
                purged_ms,
            } => {
                let asset = PurgedAsset {
                    asset_id: asset_id.clone(),
                    book_id: book_id.clone(),
                    purged_ms: *purged_ms,
                };
                library.apply_remote_asset_purge(&asset).map(|stored| {
                    cycle.report.applied_purges += usize::from(stored);
                })
            }
            _ => Ok(()),
        };
        match done {
            Ok(()) => {
                library.release_quarantined(&record.id)?;
                Ok(())
            }
            // It applies once the document is closed.
            Err(e @ StoreError::AlreadyOpen(_)) => {
                cycle.report.blocked_on_open_doc = true;
                let reason = QuarantineReason::Busy;
                self.set_aside(cycle, item.channel(), record, reason, &e.to_string())
            }
            Err(e @ StoreError::OtherDocument(_)) => {
                let reason = QuarantineReason::Identity;
                self.set_aside(cycle, item.channel(), record, reason, &e.to_string())
            }
            Err(e) => Err(e.into()),
        }
    }

    fn purge_doc(&self, cycle: &mut Cycle<'_>, doc: PurgedDoc) -> dr_store::Result<()> {
        let library = cycle.library;
        if library.purged(&doc.doc_id)?.is_some() {
            library.mark_purge_uploaded(&Purge::Doc(doc))?;
            return Ok(());
        }
        let workspace = self.workspace.as_ref().and_then(|w| w.upgrade());
        if let Some(ws) = &workspace {
            ws.release_idle_doc_for_remote_purge(&doc.doc_id);
        }
        let book = doc.book_id.as_deref();
        let catalog = book.is_some_and(|b| doc.doc_id == format!("book:{b}"));
        let unsent = workspace.is_some()
            && unsent_words(library, &doc.doc_id).unwrap_or_else(|e| {
                log::warn!("sync: what {} had is not known: {e}", doc.doc_id);
                false
            });
        library.apply_remote_purge(&doc, catalog)?;
        cycle.report.applied_purges += 1;
        if unsent && let (Some(ws), Some(book)) = (&workspace, book) {
            ws.words_lost(book, &doc.doc_id);
        }
        // Its last document takes a book with it.
        if let Some(book) = book
            && library.book_purged(book)?
        {
            reclaim_assets(library, book)?;
            if let Some(ws) = &workspace {
                ws.cleanup_purged_book(book);
            }
        }
        Ok(())
    }

    fn purge_book(&self, cycle: &mut Cycle<'_>, book: PurgedBook) -> dr_store::Result<()> {
        let library = cycle.library;
        if library.book_purged(&book.book_id)? {
            library.mark_purge_uploaded(&Purge::Book(book))?;
            return Ok(());
        }
        let workspace = self.workspace.as_ref().and_then(|w| w.upgrade());
        let purged =
            dr_workspace::sync::apply_remote_book_purge(workspace.as_ref(), library, &book)?;
        cycle.report.applied_purges += purged.documents.max(1);
        Ok(())
    }

    /// The open workspace over the library, where there is one.
    fn workspace(&self) -> Result<Option<dr_workspace::Workspace>, SyncError> {
        self.workspace
            .as_ref()
            .map(|weak| weak.upgrade().ok_or(SyncError::Cancelled))
            .transpose()
    }

    fn apply_assets(
        &mut self,
        cycle: &mut Cycle<'_>,
        mut records: Vec<FeedRecord>,
    ) -> Result<(), SyncError> {
        let due = self.due(cycle, Channel::Assets, &records)?;
        records.extend(due);
        let mut files = Vec::new();
        for record in records {
            match self.judge(cycle.library, &record)? {
                Judged::Purge(item) => self.apply_purge(cycle, &record, &item)?,
                Judged::Aside(reason) => {
                    self.set_aside(cycle, Channel::Assets, &record, reason, "")?;
                }
                Judged::Asset(file) => files.push(file),
                _ => {
                    self.note_covered(cycle, &record)?;
                    cycle.library.release_quarantined(&record.id)?;
                }
            }
        }
        // A preview is stored beside its source.
        let (sources, previews) = files
            .into_iter()
            .partition(|f: &IncomingAsset| f.variant == Variant::Source);
        self.download_assets(cycle, sources)?;
        self.download_assets(cycle, previews)
    }

    fn download_assets(
        &mut self,
        cycle: &mut Cycle<'_>,
        files: Vec<IncomingAsset>,
    ) -> Result<(), SyncError> {
        if files.is_empty() {
            return Ok(());
        }
        let objects = files.iter().map(|f| f.object.clone()).collect();
        let mut waiting: HashMap<String, IncomingAsset> = files
            .into_iter()
            .map(|f| (f.object.id.clone(), f))
            .collect();
        let client = self.client.clone();
        client.download(cycle.token, objects, &mut |arrival| {
            let Arrival::Object(object, download) = arrival else {
                return self.meanwhile(cycle);
            };
            let Some(file) = waiting.remove(&object.id) else {
                return Ok(());
            };
            match download {
                Download::Object(bytes) => self.store_asset(cycle, &file, &bytes)?,
                Download::Gone => {
                    let reason = QuarantineReason::MissingBase;
                    self.set_aside(cycle, Channel::Assets, &file.record, reason, "gone")?;
                }
                Download::Damaged(what) => {
                    self.report_damaged(cycle, &object.id, DamageReason::Hash);
                    let reason = QuarantineReason::Damaged;
                    self.set_aside(cycle, Channel::Assets, &file.record, reason, &what)?;
                }
            }
            self.tell_progress(cycle, 1, object.size);
            Ok(())
        })
    }

    fn store_asset(
        &mut self,
        cycle: &mut Cycle<'_>,
        file: &IncomingAsset,
        bytes: &Bytes,
    ) -> Result<(), SyncError> {
        let library = cycle.library;
        let (width, height) = file.size;
        let known = library.asset(&file.asset_id, file.variant)?.is_some();
        let stored = match file.variant {
            _ if known => {
                let staged = self.stage(library, file, bytes)?;
                let stored = library.restore_asset_file(&file.asset_id, file.variant, &staged);
                let _ = fs::remove_file(&staged);
                stored
            }
            Variant::Source => {
                let staged = self.stage(library, file, bytes)?;
                // On the service already: not the quota's to refuse.
                let stored = library.import_asset_unchecked(&SourceImport {
                    book_id: &file.book_id,
                    asset_id: &file.asset_id,
                    source: &staged,
                    mime: &file.mime,
                    ext: &file.ext,
                    dimensions: width.zip(height),
                    limit: MAX_COPY_BYTES,
                });
                let _ = fs::remove_file(&staged);
                stored
            }
            Variant::Display | Variant::Thumbnail => library.put_variant(
                &file.asset_id,
                file.variant,
                &VariantBytes {
                    bytes: bytes.to_vec(),
                    mime: file.mime.clone(),
                    ext: file.ext.clone(),
                    width: width.unwrap_or(0),
                    height: height.unwrap_or(0),
                },
            ),
        };
        match stored {
            Ok(_) => {
                library.mark_asset_uploaded(&file.asset_id, file.variant)?;
                library.release_quarantined(&file.record.id)?;
                cycle.report.downloaded_assets += 1;
                Ok(())
            }
            Err(StoreError::Purged(_)) => Ok(()),
            // The source it belongs to is not here yet.
            Err(StoreError::NotFound(_)) => {
                let reason = QuarantineReason::MissingBase;
                self.set_aside(cycle, Channel::Assets, &file.record, reason, "no source")
            }
            Err(e @ (StoreError::Sqlite(_) | StoreError::Io(_) | StoreError::ReadOnly)) => {
                Err(e.into())
            }
            Err(e) => {
                let reason = QuarantineReason::Unsupported;
                self.set_aside(cycle, Channel::Assets, &file.record, reason, &e.to_string())
            }
        }
    }

    fn stage(
        &self,
        library: &Library,
        file: &IncomingAsset,
        bytes: &Bytes,
    ) -> Result<PathBuf, SyncError> {
        let staged = library.paths().assets.join(".sync-staging").join(format!(
            "{}-{}.{}",
            file.asset_id,
            file.variant.as_str(),
            file.ext
        ));
        write_verified_file_atomic(
            &staged,
            bytes,
            &file.object.sha256,
            file.object.size,
            self.client.cancel_token(),
        )?;
        Ok(staged)
    }
}

/// What a record is about: a document, a book or an attachment.
pub(crate) fn subject(record: &FeedRecord) -> Option<&str> {
    ["docId", "assetId", "bookId"]
        .into_iter()
        .find_map(|field| record.text(field))
}

fn store_channel(channel: Channel) -> SyncChannel {
    match channel {
        Channel::Docs => SyncChannel::Docs,
        Channel::Assets => SyncChannel::Assets,
    }
}

/// Whether enough time has passed since the last try: a minute, then four
/// times as long after each, twelve hours at most.
fn is_due(aside: &Quarantined, now_ms: u64) -> bool {
    const MINUTE: u64 = 60_000;
    if aside.reason == QuarantineReason::Busy {
        return true;
    }
    let tries = aside.attempts.saturating_sub(1).min(10);
    let wait = (MINUTE << (2 * tries)).min(12 * 60 * MINUTE);
    now_ms.saturating_sub(u64::try_from(aside.last_ms).unwrap_or(0)) >= wait
}

/// Remove the files and rows of a permanently purged book's attachments,
/// without touching any other book's.
fn reclaim_assets(library: &Library, book_id: &str) -> dr_store::Result<()> {
    let assets: BTreeSet<String> = library
        .assets_of_book(book_id)?
        .into_iter()
        .map(|a| a.asset_id)
        .collect();
    for asset_id in assets {
        library.remove_asset(&asset_id)?;
    }
    Ok(())
}

fn in_purged_book(library: &Library, info: &DocInfo) -> Result<bool, SyncError> {
    Ok(match &info.book_id {
        Some(book) => library.book_purged(book)?,
        None => false,
    })
}

/// Document ids never form paths: SQLite stores them as they are, so any
/// spelling within F2's limits goes.
fn valid_doc(info: &DocInfo) -> bool {
    !info.doc_id.is_empty()
        && info.doc_id.len() <= 256
        && !info.doc_id.chars().any(char::is_control)
        && !info.kind.is_empty()
        && info.book_id.as_deref().is_none_or(valid_path_id)
}

/// A known document keeps its kind and book, even after it was purged.
fn same_identity(library: &Library, info: &DocInfo) -> Result<bool, SyncError> {
    let stored = match library.doc_info(&info.doc_id)? {
        Some(stored) => Some((stored.kind, stored.book_id)),
        None => library
            .purged(&info.doc_id)?
            .map(|purged| (purged.kind, purged.book_id)),
    };
    Ok(stored.is_none_or(|(kind, book)| kind == info.kind && book == info.book_id))
}

/// Require the store's canonical spelling, rather than silently mapping
/// remote identifiers onto another asset's directory. Windows filename rules
/// hold on every platform, so the same library is safe on each device.
fn valid_path_id(value: &str) -> bool {
    let stem = value.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(
            stem.as_bytes(),
            [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']
        );
    sanitized_segment(value).is_ok_and(|canonical| canonical == value)
        && !value.ends_with('.')
        && !reserved
}
