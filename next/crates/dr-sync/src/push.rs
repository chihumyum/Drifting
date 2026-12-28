//! What goes up: tombstones first (they free the quota and need none), then
//! operations, then attachment files.

use std::collections::BTreeSet;

use bytes::Bytes;
use dr_store::asset::{AssetRecord, Variant};
use dr_store::purge::Purge;
use dr_store::{DocInfo, Library, QuarantineReason, StoreError, UploadBatch};
use loro::VersionVector;

use crate::client::Outgoing;
use crate::engine::{Cycle, SyncEngine};
use crate::protocol::{
    COMP_ZSTD, CommitReply, CommitStatus, HostedUsage, MAX_BATCH_BYTES, MAX_BATCH_ITEMS,
    MAX_OBJECT_BYTES, MAX_RAW_BYTES, SyncError, SyncItem, compress, decode_vv, encode_vv,
    sha256_digest,
};

/// Bodies are sent in batches of about this much, so that a broken line costs
/// little; the service takes twice as much.
const BATCH_BYTES: u64 = MAX_BATCH_BYTES / 2;
/// Room for the items' own description, of 4 MiB the header may have.
const BATCH_HEADER_BYTES: usize = 2 * 1024 * 1024;
/// How often a document is exported again because the service has less of it
/// than was believed.
const MAX_BASE_ROUNDS: usize = 3;

/// A document's operations with the item that describes them.
pub(crate) struct DocUpload {
    pub info: DocInfo,
    pub end: VersionVector,
    pub outgoing: Outgoing,
}

impl DocUpload {
    pub fn new(info: &DocInfo, export: UploadBatch) -> Result<Self, SyncError> {
        let raw_size = export.bytes.len() as u64;
        if raw_size > MAX_RAW_BYTES {
            return Err(SyncError::ObjectTooLarge {
                size: raw_size,
                limit: MAX_RAW_BYTES,
            });
        }
        let (body, compressed) = compress(export.bytes);
        if body.len() as u64 > MAX_OBJECT_BYTES {
            return Err(SyncError::ObjectTooLarge {
                size: body.len() as u64,
                limit: MAX_OBJECT_BYTES,
            });
        }
        Ok(Self {
            outgoing: Outgoing {
                item: SyncItem::Update {
                    doc_id: info.doc_id.clone(),
                    kind: info.kind.clone(),
                    book_id: info.book_id.clone(),
                    format: dr_workspace::sync::content_format(&info.doc_id).unwrap_or(1),
                    start_vv: encode_vv(&export.start),
                    end_vv: encode_vv(&export.vv),
                    size: body.len() as u64,
                    sha256: sha256_digest(&body),
                    comp: compressed.then(|| COMP_ZSTD.to_owned()),
                    raw_size: compressed.then_some(raw_size),
                    enc: None,
                },
                body: Some(Bytes::from(body)),
            },
            info: info.clone(),
            end: export.vv,
        })
    }

    fn end_text(&self) -> &str {
        match &self.outgoing.item {
            SyncItem::Update { end_vv, .. } => end_vv,
            _ => "",
        }
    }

    /// About what the item takes in the batch's header.
    fn header_bytes(&self) -> usize {
        match &self.outgoing.item {
            SyncItem::Update {
                start_vv, end_vv, ..
            } => start_vv.len() + end_vv.len() + 2048,
            _ => 2048,
        }
    }
}

/// Uploads that go into one commit.
#[derive(Default)]
struct Batch {
    docs: Vec<DocUpload>,
    bytes: u64,
    header: usize,
}

impl Batch {
    fn takes(&self, doc: &DocUpload) -> bool {
        self.docs.is_empty()
            || (self.docs.len() < MAX_BATCH_ITEMS
                && self.bytes + doc.outgoing.item.size().unwrap_or(0) <= BATCH_BYTES
                && self.header + doc.header_bytes() <= BATCH_HEADER_BYTES)
    }

    fn push(&mut self, doc: DocUpload) {
        self.bytes += doc.outgoing.item.size().unwrap_or(0);
        self.header += doc.header_bytes();
        self.docs.push(doc);
    }
}

impl SyncEngine {
    pub(crate) fn commit(
        &mut self,
        cycle: &Cycle<'_>,
        items: &[Outgoing],
    ) -> Result<CommitReply, SyncError> {
        let reply = self
            .client
            .commit(cycle.token, false, items, &mut || Ok(()))?;
        self.met(cycle.library, &reply.stream)?;
        self.usage = Some(reply.usage);
        Ok(reply)
    }

    /// Sends the first batch of a first import. Every device writes the same
    /// 0.1 library under the same peers, so an account that has the whole
    /// batch already is this library's only if it sent it before.
    fn commit_claim(
        &mut self,
        cycle: &Cycle<'_>,
        items: &[Outgoing],
    ) -> Result<CommitReply, SyncError> {
        let sent_before = self.memory.claiming();
        self.memory.set_claiming(cycle.library, true)?;
        let reply = self
            .client
            .commit(cycle.token, true, items, &mut || Ok(()))
            .and_then(|reply| {
                let any = |status| reply.results.iter().any(|r| r.status == status);
                if !sent_before && !any(CommitStatus::Stored) && any(CommitStatus::Present) {
                    return Err(SyncError::StreamNotEmpty);
                }
                Ok(reply)
            });
        if matches!(reply, Err(SyncError::StreamNotEmpty)) {
            self.memory.set_claiming(cycle.library, false)?;
        }
        let reply = reply?;
        self.met(cycle.library, &reply.stream)?;
        self.memory.set_claiming(cycle.library, false)?;
        self.usage = Some(reply.usage);
        Ok(reply)
    }

    pub(crate) fn push_purges(&mut self, cycle: &mut Cycle<'_>) -> Result<(), SyncError> {
        let purges = cycle.library.purges_to_upload()?;
        for batch in purges.chunks(MAX_BATCH_ITEMS) {
            let items: Vec<Outgoing> = batch
                .iter()
                .map(|purge| Outgoing {
                    item: tombstone(purge),
                    body: None,
                })
                .collect();
            let reply = self.commit(cycle, &items)?;
            for (purge, result) in batch.iter().zip(&reply.results) {
                match result.status {
                    CommitStatus::Stored | CommitStatus::Present | CommitStatus::Purged => {
                        cycle.report.uploaded_purges += 1;
                    }
                    // The service holds something else under this id. The
                    // daily comparison brings it up again.
                    _ => log::warn!("sync: tombstone {purge:?} refused: {result:?}"),
                }
                cycle.library.mark_purge_uploaded(purge)?;
            }
        }
        Ok(())
    }

    /// Documents with something to upload, catalogs first: a device that
    /// reads the feed half-written never sees a body without its book.
    pub(crate) fn outgoing_docs(&self, library: &Library) -> Result<Vec<DocInfo>, SyncError> {
        let mut out = library.docs_to_register()?;
        let changed: BTreeSet<String> = library.docs_with_local_changes()?.into_iter().collect();
        if !changed.is_empty() {
            let mut docs = library.syncable_docs()?;
            docs.retain(|info| changed.contains(&info.doc_id));
            out.append(&mut docs);
        }
        for i in (0..out.len()).rev() {
            if self.is_refused_as_is(library, &out[i])? {
                out.remove(i);
            }
        }
        out.sort_by_key(|info| !info.doc_id.starts_with("book:"));
        Ok(out)
    }

    /// How many documents have something the service refused. One deleted on
    /// another device while it is open here is not among them: its tombstone
    /// waits.
    pub(crate) fn refused_docs(&self, library: &Library) -> Result<usize, SyncError> {
        if !self.memory.has_refused_docs() {
            return Ok(0);
        }
        let mut pending: BTreeSet<String> =
            library.docs_with_local_changes()?.into_iter().collect();
        pending.extend(library.docs_to_register()?.into_iter().map(|d| d.doc_id));
        let mut leaving = library.quarantined()?;
        leaving.retain(|aside| aside.reason == QuarantineReason::Busy);
        let leaves = |id: &str| leaving.iter().any(|a| a.subject.as_deref() == Some(id));
        let mut refused = 0;
        for info in library.syncable_docs()? {
            if pending.contains(&info.doc_id)
                && self.is_refused_as_is(library, &info)?
                && !leaves(&info.doc_id)
                && !info.book_id.as_deref().is_some_and(leaves)
            {
                refused += 1;
            }
        }
        Ok(refused)
    }

    /// Whether the service refused the document at this very version.
    fn is_refused_as_is(&self, library: &Library, info: &DocInfo) -> Result<bool, SyncError> {
        let subject = format!("doc/{}", info.doc_id);
        if !self.memory.has_refused(&subject) {
            return Ok(false);
        }
        let head = library.head(&info.doc_id)?;
        let vv = head.map_or_else(VersionVector::default, |head| head.vv);
        Ok(self.memory.is_refused(&subject, &encode_vv(&vv)))
    }

    /// Attachment files with something to upload.
    pub(crate) fn outgoing_assets(&self, library: &Library) -> Result<Vec<AssetRecord>, SyncError> {
        let mut assets = library.assets_pending_upload()?;
        assets.retain(|a| !self.memory.is_refused(&asset_subject(a), &a.sha256));
        Ok(assets)
    }

    /// Uploads every document's news. With `claim`, only one batch, which the
    /// service takes only when the account holds nothing.
    pub(crate) fn push_docs(
        &mut self,
        cycle: &mut Cycle<'_>,
        claim: bool,
    ) -> Result<(), SyncError> {
        let mut queue = self.outgoing_docs(cycle.library)?;
        if queue.is_empty() {
            return Ok(());
        }
        if self.over_hard_limit(cycle)? {
            return Err(self.quota_exceeded());
        }
        let mut failed = None;
        let mut full = false;
        for _ in 0..MAX_BASE_ROUNDS {
            let mut again = Vec::new();
            let mut batch = Batch::default();
            for info in queue {
                self.client.cancel_token().check()?;
                let upload = match self.next_upload(cycle, &info) {
                    Ok(Some(upload)) => upload,
                    Ok(None) => continue,
                    // One unreadable document is no reason to keep the rest.
                    Err(e) => {
                        log::warn!("sync: {} cannot be uploaded: {e}", info.doc_id);
                        failed.get_or_insert(e);
                        continue;
                    }
                };
                if !batch.takes(&upload) {
                    let ready = std::mem::take(&mut batch);
                    full |= self.commit_docs(cycle, ready, claim, &mut again)?;
                    if claim {
                        return Ok(());
                    }
                }
                batch.push(upload);
            }
            if !batch.docs.is_empty() {
                full |= self.commit_docs(cycle, batch, claim, &mut again)?;
            }
            if again.is_empty() {
                break;
            }
            queue = again;
        }
        if full {
            return Err(self.quota_exceeded());
        }
        failed.map_or(Ok(()), Err)
    }

    fn next_upload(
        &mut self,
        cycle: &Cycle<'_>,
        info: &DocInfo,
    ) -> Result<Option<DocUpload>, SyncError> {
        let nothing = || UploadBatch {
            doc_id: info.doc_id.clone(),
            bytes: Vec::new(),
            start: VersionVector::default(),
            vv: VersionVector::default(),
        };
        let export = match cycle.library.export_for_upload(&info.doc_id) {
            Ok(Some(export)) => export,
            Ok(None) if cycle.library.head(&info.doc_id)?.is_some() => return Ok(None),
            Ok(None) => nothing(),
            // Prose nobody has opened yet is registered as it is; whoever
            // opens it starts from its genesis.
            Err(StoreError::NotFound(_))
                if dr_workspace::sync::is_unopened_prose(cycle.library, info)? =>
            {
                nothing()
            }
            Err(e) => return Err(e.into()),
        };
        Ok(Some(DocUpload::new(info, export)?))
    }

    /// Sends one batch and takes in what became of each document. Whether
    /// the account was too full for any of them.
    fn commit_docs(
        &mut self,
        cycle: &mut Cycle<'_>,
        batch: Batch,
        claim: bool,
        again: &mut Vec<DocInfo>,
    ) -> Result<bool, SyncError> {
        let items: Vec<Outgoing> = batch.docs.iter().map(|d| d.outgoing.clone()).collect();
        let reply = if claim {
            self.commit_claim(cycle, &items)?
        } else {
            self.commit(cycle, &items)?
        };
        let mut full = false;
        for (doc, result) in batch.docs.iter().zip(&reply.results) {
            let doc_id = &doc.info.doc_id;
            if let Some(tally) = result.doc {
                self.memory
                    .set_fold(cycle.library, doc_id, tally.wants_folding())?;
            }
            match result.status {
                CommitStatus::Stored | CommitStatus::Present => {
                    self.uploaded(cycle.library, doc)?;
                    cycle.report.uploaded_docs += 1;
                }
                CommitStatus::MissingBase => {
                    let have = result.have.as_deref().map(decode_vv).transpose()?;
                    cycle
                        .library
                        .set_remote_vv(doc_id, &have.unwrap_or_default())?;
                    again.push(doc.info.clone());
                }
                CommitStatus::Quota => full = true,
                CommitStatus::Purged => {
                    // Its tombstone is in the feed.
                    let subject = format!("doc/{doc_id}");
                    self.memory
                        .refuse(cycle.library, &subject, doc.end_text())?;
                }
                CommitStatus::Invalid => {
                    log::warn!(
                        "sync: {doc_id} refused: {} {}",
                        result.code.as_deref().unwrap_or(""),
                        result.message.as_deref().unwrap_or("")
                    );
                    if result.code.as_deref() == Some("HASH_MISMATCH") {
                        // Spoiled on the way; the same bytes may well arrive.
                        return Err(SyncError::Interrupted("a body arrived damaged".into()));
                    }
                    let subject = format!("doc/{doc_id}");
                    self.memory
                        .refuse(cycle.library, &subject, doc.end_text())?;
                }
            }
        }
        Ok(full)
    }

    /// The service has everything `doc` carried.
    pub(crate) fn uploaded(
        &mut self,
        library: &dr_store::Library,
        doc: &DocUpload,
    ) -> Result<(), SyncError> {
        library.mark_uploaded(&doc.info.doc_id, &doc.end)?;
        self.memory
            .accept(library, &format!("doc/{}", doc.info.doc_id))
    }

    /// Whether the account is known to be too full for operations. Asked
    /// anew each cycle, because another device may have made room.
    fn over_hard_limit(&mut self, cycle: &Cycle<'_>) -> Result<bool, SyncError> {
        let over = |u: HostedUsage| u.used_bytes >= u.hard_limit_bytes;
        if !self.usage.is_some_and(over) {
            return Ok(false);
        }
        self.usage = Some(self.client.fetch_usage(cycle.token)?);
        Ok(self.usage.is_some_and(over))
    }

    pub(crate) fn quota_exceeded(&self) -> SyncError {
        let usage = self.usage.unwrap_or_default();
        SyncError::QuotaExceeded {
            used_bytes: usage.used_bytes,
            quota_bytes: usage.quota_bytes,
            hard_limit_bytes: usage.hard_limit_bytes,
        }
    }

    /// Uploads attachment files, sources first. Between and during them the
    /// documents keep going up and coming down.
    pub(crate) fn push_assets(&mut self, cycle: &mut Cycle<'_>) -> Result<(), SyncError> {
        let mut pending = self.outgoing_assets(cycle.library)?;
        if pending.is_empty() {
            return Ok(());
        }
        pending.sort_by_key(|a| match a.variant {
            Variant::Source => 0u8,
            Variant::Display => 1,
            Variant::Thumbnail => 2,
        });
        self.usage = Some(self.client.fetch_usage(cycle.token)?);
        let mut full = false;
        let mut unreadable = None;
        let mut batch: Vec<(AssetRecord, Outgoing)> = Vec::new();
        for asset in pending {
            self.client.cancel_token().check()?;
            let waiting: u64 = batch.iter().map(|(a, _)| a.size).sum();
            let usage = self.usage.unwrap_or_default();
            if usage.used_bytes + waiting + asset.size > usage.quota_bytes {
                full = true;
                continue;
            }
            let outgoing = match self.asset_upload(cycle, &asset) {
                Ok(Some(outgoing)) => outgoing,
                Ok(None) => continue,
                // It has just gone, or another program has it open.
                Err(SyncError::Io(e)) => {
                    log::warn!("sync: {} cannot be read: {e}", asset_subject(&asset));
                    unreadable = Some(SyncError::Io(e));
                    continue;
                }
                Err(e) => return Err(e),
            };
            if !batch.is_empty()
                && (batch.len() == MAX_BATCH_ITEMS || waiting + asset.size > BATCH_BYTES)
            {
                full |= self.commit_assets(cycle, std::mem::take(&mut batch))?;
            }
            batch.push((asset, outgoing));
        }
        if !batch.is_empty() {
            full |= self.commit_assets(cycle, batch)?;
        }
        if full {
            return Err(self.quota_exceeded());
        }
        unreadable.map_or(Ok(()), Err)
    }

    /// The item and bytes of one file; `None` when they are not the ones
    /// that were stored.
    fn asset_upload(
        &mut self,
        cycle: &mut Cycle<'_>,
        asset: &AssetRecord,
    ) -> Result<Option<Outgoing>, SyncError> {
        let bytes = std::fs::read(&asset.path)?;
        let sha256 = sha256_digest(&bytes);
        if sha256 != format!("sha256:{}", asset.sha256) {
            log::warn!("sync: {} is damaged on this disk", asset_subject(asset));
            self.memory
                .refuse(cycle.library, &asset_subject(asset), &asset.sha256)?;
            return Ok(None);
        }
        Ok(Some(Outgoing {
            item: SyncItem::Asset {
                asset_id: asset.asset_id.clone(),
                variant: asset.variant.as_str().to_owned(),
                book_id: asset.book_id.clone(),
                mime: asset.mime.clone(),
                ext: asset.ext.clone(),
                width: asset.width,
                height: asset.height,
                size: bytes.len() as u64,
                sha256,
            },
            body: Some(Bytes::from(bytes)),
        }))
    }

    fn commit_assets(
        &mut self,
        cycle: &mut Cycle<'_>,
        batch: Vec<(AssetRecord, Outgoing)>,
    ) -> Result<bool, SyncError> {
        let (assets, items): (Vec<AssetRecord>, Vec<Outgoing>) = batch.into_iter().unzip();
        let client = self.client.clone();
        let reply = client.commit(cycle.token, false, &items, &mut || self.meanwhile(cycle))?;
        self.met(cycle.library, &reply.stream)?;
        self.usage = Some(reply.usage);
        let mut full = false;
        for (asset, result) in assets.iter().zip(&reply.results) {
            match result.status {
                // Previews made on two devices may differ; either will do.
                CommitStatus::Stored | CommitStatus::Present => {
                    if !cycle
                        .library
                        .mark_asset_uploaded(&asset.asset_id, asset.variant)?
                    {
                        cycle
                            .library
                            .purge_discarded_asset(&asset.book_id, &asset.asset_id)?;
                    }
                    cycle.report.uploaded_assets += 1;
                }
                CommitStatus::Quota => full = true,
                // Its tombstone is in the feed, or it is not what the
                // service has under this id.
                CommitStatus::Purged | CommitStatus::MissingBase | CommitStatus::Invalid => {
                    if result.code.as_deref() == Some("HASH_MISMATCH") {
                        return Err(SyncError::Interrupted("a body arrived damaged".into()));
                    }
                    log::warn!("sync: {} refused: {result:?}", asset_subject(asset));
                    self.memory
                        .refuse(cycle.library, &asset_subject(asset), &asset.sha256)?;
                }
            }
        }
        Ok(full)
    }
}

fn asset_subject(asset: &AssetRecord) -> String {
    format!("asset/{}/{}", asset.asset_id, asset.variant.as_str())
}

fn tombstone(purge: &Purge) -> SyncItem {
    match purge.clone() {
        Purge::Book(book) => SyncItem::BookPurge {
            book_id: book.book_id,
            purged_ms: book.purged_ms,
        },
        Purge::Doc(doc) => SyncItem::DocPurge {
            doc_id: doc.doc_id,
            kind: doc.kind,
            book_id: doc.book_id,
            purged_ms: doc.purged_ms,
        },
        Purge::Asset(asset) => SyncItem::AssetPurge {
            asset_id: asset.asset_id,
            book_id: asset.book_id,
            purged_ms: asset.purged_ms,
        },
    }
}
