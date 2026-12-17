//! Hosted Sync v2 engine operating on `dr_store::Library`.
//!
//! Treats every book and workspace scope as a set of opaque Loro documents
//! (`doc_id`, `kind`, `book_id`) plus immutable asset files (`AssetRecord`).
//! Document kinds are never hardcoded: book catalog documents, chapters,
//! v3 item trees and Agent conversation documents (`conv:*`) all flow through
//! the same `export_for_upload` / `Origin::Sync` pipeline.
//!
//! - A remote update is acknowledged (marked as on the server, its record
//!   passed by the cursor) only once Loro has applied all of it. An update
//!   that waits for operations this device does not have stops the pull with
//!   [`SyncError::MissingDependencies`]; the first time that happens to a
//!   document in an engine's life, the cursor goes back to 0 so the next
//!   cycle replays the feed in order.
//! - The engine's progress lives in the library database (dr-store
//!   `local_state`, scope [`SYNC_STATE_SCOPE`]), one row per fact, so a
//!   restored backup brings back the cursor that matches its data and a
//!   record costs one row write however many documents the library has.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use dr_store::asset::{
    MAX_COPY_BYTES, SourceImport, Variant, VariantBytes, sanitized_extension, sanitized_segment,
};
use dr_store::{DocInfo, Library};
use loro::{ExportMode, LoroDoc, VersionVector};
use serde::{Deserialize, Serialize};

use crate::health::{
    PaperSyncMarkPresentation, SyncCornerState, SyncHealthSnapshot, SyncHealthTracker, SyncProblem,
    sync_corner_for, sync_library_corner_for, sync_problems_of,
};
use crate::protocol::{
    HostedUsage, RemoteObjectPayload, RemoteObjectRecord, SyncError, SyncHttpClient,
    check_asset_quota, sha256_digest, write_verified_file_atomic,
};

/// The dr-store `local_state` scope holding the engine's progress, never
/// synced: key `cursor` (the last change-feed `seq` applied, in decimal), one
/// key `doc/<doc_id>` per document known to be on the server, and one key
/// `purge/<doc_id>:<purged_ms>` per purge tombstone uploaded.
pub const SYNC_STATE_SCOPE: &str = "sync-v2";
const CURSOR_KEY: &str = "cursor";
const REGISTERED_PREFIX: &str = "doc/";
const PURGE_PREFIX: &str = "purge/";
/// Where the state was kept before it moved into the database. Removed when
/// found, never read: only unreleased development libraries have it.
const OLD_STATE_FILE: &str = "sync-cursor-v2.json";
const DEFAULT_PAGE_LIMIT: usize = 100;

/// The engine's progress as loaded from, and written through to,
/// [`SYNC_STATE_SCOPE`].
#[derive(Clone, Debug, Default)]
struct SyncState {
    cursor: u64,
    registered_docs: BTreeSet<String>,
    uploaded_purges: BTreeSet<String>,
}

impl SyncState {
    fn load(library: &Library) -> Result<Self, SyncError> {
        let mut state = Self::default();
        for entry in library.local_entries(SYNC_STATE_SCOPE, None)? {
            if entry.key == CURSOR_KEY {
                // Unreadable means unknown: replaying from the start is safe.
                state.cursor = entry.value.parse().unwrap_or(0);
            } else if let Some(doc_id) = entry.key.strip_prefix(REGISTERED_PREFIX) {
                state.registered_docs.insert(doc_id.to_owned());
            } else if let Some(purge) = entry.key.strip_prefix(PURGE_PREFIX) {
                state.uploaded_purges.insert(purge.to_owned());
            }
        }
        Ok(state)
    }
}

fn registered_key(doc_id: &str) -> String {
    format!("{REGISTERED_PREFIX}{doc_id}")
}

/// Summary of work performed during a single sync cycle.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncCycleReport {
    pub uploaded_docs: usize,
    pub uploaded_assets: usize,
    pub uploaded_purges: usize,
    pub downloaded_docs: usize,
    pub downloaded_assets: usize,
    pub applied_purges: usize,
    pub cursor: u64,
}

pub type BeforeRemotePurgeHook = Arc<dyn Fn(&str) + Send + Sync>;
pub type AfterRemotePurgeHook = Arc<dyn Fn(&str, Option<&str>) + Send + Sync>;

/// How far a download of the whole change feed has got: a library's first
/// sync on this device (its books coming down from the account) or a
/// restore, which both read the feed from its start (cursor 0). The feed is
/// listed to its end first, so the totals are known before anything is
/// applied (2026-12-17 作者定：「正在从云端恢复 · 已下载 x / y」). Only what
/// this device does not have counts: a document not known to be on the
/// server, an asset file not in the library. A feed with none of those (the
/// device's own uploads coming back) reports nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullProgress {
    /// The records to bring down, and how many of them are applied.
    pub total_records: u64,
    pub done_records: u64,
    /// Their objects' bytes ([`RemoteObjectRecord::byte_length`]), and how
    /// many of them are in.
    pub total_bytes: u64,
    pub done_bytes: u64,
}

/// Told each step of a pull from the feed's start, on the sync thread.
pub type PullProgressHook = Arc<dyn Fn(PullProgress) + Send + Sync>;

/// Hosted Sync v2 engine coordinating incremental upload, download, restore,
/// quota enforcement and sync health tracking for a [`Library`].
pub struct SyncEngine {
    client: SyncHttpClient,
    health: SyncHealthTracker,
    state: SyncState,
    /// Documents whose missing dependencies already sent the cursor back to
    /// 0 once in this engine's life (the replay is not repeated).
    replayed_for: BTreeSet<String>,
    cancel: Arc<AtomicBool>,
    before_remote_purge: Option<BeforeRemotePurgeHook>,
    after_remote_purge: Option<AfterRemotePurgeHook>,
    pull_progress: Option<PullProgressHook>,
    pub(crate) workspace: Option<dr_workspace::WeakWorkspace>,
}

impl SyncEngine {
    /// Create a sync engine talking to `base_url` for `library`, resuming
    /// from the progress stored in the library database (cursor 0 when none
    /// is stored).
    pub fn new(base_url: impl Into<String>, library: &Library) -> Result<Self, SyncError> {
        let client = SyncHttpClient::new(base_url)?;
        let state = SyncState::load(library)?;
        // A state file from before the move would only contradict the
        // database (after a restore it is ahead of the data).
        let _ = fs::remove_file(library.paths().root.join(OLD_STATE_FILE));
        Ok(Self {
            client,
            health: SyncHealthTracker::new(true),
            state,
            replayed_for: BTreeSet::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            before_remote_purge: None,
            after_remote_purge: None,
            pull_progress: None,
            workspace: None,
        })
    }

    /// Who is told how far a pull from the feed's start has got
    /// ([`PullProgress`]); without one such a pull lists and applies page
    /// by page like any other.
    pub fn set_pull_progress(&mut self, hook: Option<PullProgressHook>) {
        self.pull_progress = hook;
    }

    pub fn set_before_remote_purge(&mut self, hook: Option<BeforeRemotePurgeHook>) {
        self.before_remote_purge = hook;
    }

    pub fn set_after_remote_purge(&mut self, hook: Option<AfterRemotePurgeHook>) {
        self.after_remote_purge = hook;
    }

    /// Return `(pending_docs, pending_assets, pending_purges)` waiting to be uploaded.
    pub fn pending_upload_counts(
        &self,
        library: &Library,
    ) -> Result<(usize, usize, usize), SyncError> {
        let mut changed_docs: BTreeSet<String> =
            library.docs_with_local_changes()?.into_iter().collect();
        for info in library.syncable_docs()? {
            if !self.state.registered_docs.contains(&info.doc_id)
                && library.remote_vv(&info.doc_id)?.is_empty()
            {
                changed_docs.insert(info.doc_id);
            }
        }
        let pending_assets = library.assets_pending_upload()?.len();
        let pending_purges = library
            .purged_docs(None)?
            .into_iter()
            .filter(|p| {
                !self
                    .state
                    .uploaded_purges
                    .contains(&format!("{}:{}", p.doc_id, p.purged_ms))
            })
            .count();
        Ok((changed_docs.len(), pending_assets, pending_purges))
    }

    /// Whether `library` currently has any unsynced local document updates,
    /// unregistered empty genesis documents, pending asset variants or purge
    /// tombstones to upload.
    pub fn has_pending_uploads(&self, library: &Library) -> Result<bool, SyncError> {
        let (docs, assets, purges) = self.pending_upload_counts(library)?;
        Ok(docs > 0 || assets > 0 || purges > 0)
    }

    pub fn client(&self) -> &SyncHttpClient {
        &self.client
    }

    pub fn cancel_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }

    pub fn health(&self) -> &SyncHealthTracker {
        &self.health
    }

    pub fn health_mut(&mut self) -> &mut SyncHealthTracker {
        &mut self.health
    }

    pub fn health_snapshot(&self) -> &SyncHealthSnapshot {
        self.health.snapshot()
    }

    pub fn corner_state(&self, book_id: Option<&str>, now_ms: u64) -> Option<SyncCornerState> {
        sync_corner_for(self.health.snapshot(), book_id, now_ms)
    }

    pub fn library_corner_state(&self, now_ms: u64) -> Option<SyncCornerState> {
        sync_library_corner_for(self.health.snapshot(), now_ms)
    }

    pub fn active_problems(&self, now_ms: u64) -> Vec<SyncProblem> {
        sync_problems_of(self.health.snapshot(), now_ms)
    }

    pub fn paper_presentation(
        &self,
        book_id: Option<&str>,
        is_trailing_pane: bool,
        now_ms: u64,
    ) -> PaperSyncMarkPresentation {
        self.health
            .presentation_for(book_id, is_trailing_pane, now_ms)
    }

    pub fn cursor(&self) -> u64 {
        self.state.cursor
    }

    /// Store the cursor (one row; the rest of the state is untouched).
    fn set_cursor(&mut self, library: &Library, cursor: u64) -> Result<(), SyncError> {
        if self.state.cursor == cursor {
            return Ok(());
        }
        library.local_set(SYNC_STATE_SCOPE, CURSOR_KEY, &cursor.to_string(), None)?;
        self.state.cursor = cursor;
        Ok(())
    }

    /// Record documents now known to be on the server: one new row each, in
    /// one transaction; documents already recorded cost nothing.
    fn register_docs<I>(&mut self, library: &Library, doc_ids: I) -> Result<(), SyncError>
    where
        I: IntoIterator<Item = String>,
    {
        let new: BTreeSet<String> = doc_ids
            .into_iter()
            .filter(|id| !self.state.registered_docs.contains(id))
            .collect();
        if new.is_empty() {
            return Ok(());
        }
        library.local_write(|tx| {
            for doc_id in &new {
                tx.set_state(SYNC_STATE_SCOPE, &registered_key(doc_id), "1", None)?;
            }
            Ok(())
        })?;
        self.state.registered_docs.extend(new);
        Ok(())
    }

    fn register_doc(&mut self, library: &Library, doc_id: &str) -> Result<(), SyncError> {
        self.register_docs(library, [doc_id.to_owned()])
    }

    fn record_uploaded_purge(
        &mut self,
        library: &Library,
        purge_key: String,
    ) -> Result<(), SyncError> {
        if self.state.uploaded_purges.contains(&purge_key) {
            return Ok(());
        }
        library.local_set(
            SYNC_STATE_SCOPE,
            &format!("{PURGE_PREFIX}{purge_key}"),
            "1",
            None,
        )?;
        self.state.uploaded_purges.insert(purge_key);
        Ok(())
    }

    /// Fetch the account's current Hosted Sync storage usage and quota limits.
    pub fn fetch_usage(&self, access_token: &str) -> Result<HostedUsage, SyncError> {
        self.client.fetch_usage(access_token)
    }

    /// Drain pending local changes (documents, assets and purges) to the server
    /// without pulling remote objects. Used before account switch, library
    /// switch and application exit so unsynced author work leaves the device
    /// promptly without opening or mutating documents that are about to close.
    pub fn drain_local_changes(
        &mut self,
        library: &Library,
        access_token: &str,
    ) -> Result<SyncCycleReport, SyncError> {
        let now_ms = current_time_ms();
        self.health.begin_cycle(None, now_ms);
        let result = (|| -> Result<SyncCycleReport, SyncError> {
            let mut report = SyncCycleReport::default();
            self.push_local_changes(library, access_token, &mut report)?;
            report.cursor = self.state.cursor;
            Ok(report)
        })();

        let done_ms = current_time_ms().max(now_ms);
        match &result {
            Ok(_) => self.health.finish_cycle_ok(None, done_ms),
            Err(err) => self.health.finish_cycle_err(None, err, done_ms),
        }
        result
    }

    /// Run one full incremental sync cycle (upload local Loro updates, assets
    /// and purges, then pull and merge remote object-log changes).
    pub fn sync_once(
        &mut self,
        library: &Library,
        access_token: &str,
    ) -> Result<SyncCycleReport, SyncError> {
        let start_ms = current_time_ms();
        self.health.begin_cycle(None, start_ms);
        let result = (|| -> Result<SyncCycleReport, SyncError> {
            let mut report = SyncCycleReport::default();
            self.push_local_changes(library, access_token, &mut report)?;
            self.pull_remote_changes(library, access_token, &mut report)?;
            report.cursor = self.state.cursor;
            Ok(report)
        })();

        let done_ms = current_time_ms().max(start_ms);
        match &result {
            Ok(_) => self.health.finish_cycle_ok(None, done_ms),
            Err(err) => self.health.finish_cycle_err(None, err, done_ms),
        }
        result
    }

    /// Run one incremental sync cycle with an explicit millisecond timestamp
    /// (for deterministic health-tracker tests).
    pub fn sync_once_at(
        &mut self,
        library: &Library,
        access_token: &str,
        now_ms: u64,
    ) -> Result<SyncCycleReport, SyncError> {
        self.health.begin_cycle(None, now_ms);
        let result = (|| -> Result<SyncCycleReport, SyncError> {
            let mut report = SyncCycleReport::default();
            self.push_local_changes(library, access_token, &mut report)?;
            self.pull_remote_changes(library, access_token, &mut report)?;
            report.cursor = self.state.cursor;
            Ok(report)
        })();

        match &result {
            Ok(_) => self.health.finish_cycle_ok(None, now_ms),
            Err(err) => self.health.finish_cycle_err(None, err, now_ms),
        }
        result
    }

    /// Restore all remote books, documents (including Agent conversations) and
    /// assets from the server into an empty or newly recreated local [`Library`].
    pub fn restore_library(
        &mut self,
        library: &Library,
        access_token: &str,
    ) -> Result<SyncCycleReport, SyncError> {
        let registered = &self.state.registered_docs;
        library.local_write(|tx| {
            tx.set_state(SYNC_STATE_SCOPE, CURSOR_KEY, "0", None)?;
            for doc_id in registered {
                tx.remove_state(SYNC_STATE_SCOPE, &registered_key(doc_id))?;
            }
            Ok(())
        })?;
        self.state.cursor = 0;
        self.state.registered_docs.clear();
        self.sync_once(library, access_token)
    }

    fn push_local_changes(
        &mut self,
        library: &Library,
        access_token: &str,
        report: &mut SyncCycleReport,
    ) -> Result<(), SyncError> {
        let all_docs = library.syncable_docs()?;
        let doc_map: BTreeMap<String, DocInfo> = all_docs
            .iter()
            .cloned()
            .map(|d| (d.doc_id.clone(), d))
            .collect();

        // 1. Upload incremental Loro updates for all documents with local changes,
        // always uploading `book:<id>` documents before child documents so an
        // interrupted pull on another replica never sees orphan `body:`/`material:`
        // docs ahead of their parent book document.
        let mut changed_ids = library.docs_with_local_changes()?;
        changed_ids.sort_by_key(|id| !id.starts_with("book:"));
        for doc_id in changed_ids {
            let Some(info) = doc_map.get(&doc_id) else {
                continue;
            };
            if let Some(batch) = library.export_for_upload(&doc_id)? {
                let vv_base64 = URL_SAFE_NO_PAD.encode(batch.vv.encode());
                let sha = sha256_digest(&batch.bytes);
                let doc_key = URL_SAFE_NO_PAD.encode(doc_id.as_bytes());
                let object_key = format!("loro/{doc_key}/{}", &sha[7..39]);
                let payload = RemoteObjectPayload::LoroUpdate {
                    doc_id: info.doc_id.clone(),
                    kind: info.kind.clone(),
                    book_id: info.book_id.clone(),
                    vv_base64,
                    is_snapshot: false,
                };
                self.client.put_object(
                    access_token,
                    &object_key,
                    &payload,
                    &batch.bytes,
                    Some(&self.cancel),
                )?;
                library.mark_uploaded(&batch.doc_id, &batch.vv)?;
                self.register_doc(library, &doc_id)?;
                report.uploaded_docs += 1;
            }
        }

        // 2. Also ensure documents with an empty genesis (no operations yet)
        // are registered on the server at least once (`book:` documents first).
        let ordered_docs = all_docs
            .iter()
            .filter(|d| d.doc_id.starts_with("book:"))
            .chain(all_docs.iter().filter(|d| !d.doc_id.starts_with("book:")));
        let mut unregistered = Vec::new();
        let mut known_remotely = Vec::new();
        for info in ordered_docs {
            if self.state.registered_docs.contains(&info.doc_id) {
                continue;
            }
            if library.remote_vv(&info.doc_id)?.is_empty() {
                unregistered.push(info);
            } else {
                known_remotely.push(info.doc_id.clone());
            }
        }
        self.register_docs(library, known_remotely)?;
        for info in unregistered {
            let doc = dr_workspace::sync::upload_copy(library, info)?;
            let vv = doc.oplog_vv();
            let bytes = doc.export(ExportMode::all_updates())?;
            let vv_base64 = URL_SAFE_NO_PAD.encode(vv.encode());
            let sha = sha256_digest(&bytes);
            let doc_key = URL_SAFE_NO_PAD.encode(info.doc_id.as_bytes());
            let object_key = format!("loro/{doc_key}/genesis-{}", &sha[7..23]);
            let payload = RemoteObjectPayload::LoroUpdate {
                doc_id: info.doc_id.clone(),
                kind: info.kind.clone(),
                book_id: info.book_id.clone(),
                vv_base64,
                is_snapshot: false,
            };
            self.client.put_object(
                access_token,
                &object_key,
                &payload,
                &bytes,
                Some(&self.cancel),
            )?;
            library.mark_uploaded(&info.doc_id, &vv)?;
            self.register_doc(library, &info.doc_id)?;
            report.uploaded_docs += 1;
        }

        // 3. Upload pending asset variants (Source before Display/Thumbnail).
        let mut pending_assets = library.assets_pending_upload()?;
        if !pending_assets.is_empty() {
            pending_assets.sort_by_key(|a| match a.variant {
                Variant::Source => 0u8,
                Variant::Display => 1u8,
                Variant::Thumbnail => 2u8,
            });
            let usage = self.client.fetch_usage(access_token)?;
            let mut uploaded_bytes_this_cycle = 0u64;
            for asset in pending_assets {
                check_asset_quota(&usage, uploaded_bytes_this_cycle, asset.size)?;
                let bytes = fs::read(&asset.path)?;
                let object_key = format!(
                    "asset/{}/{}/{}",
                    asset.book_id,
                    asset.asset_id,
                    asset.variant.as_str()
                );
                let payload = RemoteObjectPayload::AssetBlob {
                    asset_id: asset.asset_id.clone(),
                    book_id: asset.book_id.clone(),
                    variant: asset.variant.as_str().to_string(),
                    mime: asset.mime.clone(),
                    ext: asset.ext.clone(),
                    width: asset.width,
                    height: asset.height,
                };
                self.client.put_object(
                    access_token,
                    &object_key,
                    &payload,
                    &bytes,
                    Some(&self.cancel),
                )?;
                library.mark_asset_uploaded(&asset.asset_id, asset.variant)?;
                uploaded_bytes_this_cycle = uploaded_bytes_this_cycle.saturating_add(asset.size);
                report.uploaded_assets += 1;
            }
        }

        // 4. Upload local document purge tombstones.
        for purged in library.purged_docs(None)? {
            let purge_key = format!("{}:{}", purged.doc_id, purged.purged_ms);
            if self.state.uploaded_purges.contains(&purge_key) {
                continue;
            }
            let doc_key = URL_SAFE_NO_PAD.encode(purged.doc_id.as_bytes());
            let object_key = format!("purge/{doc_key}/{}", purged.purged_ms);
            let payload = RemoteObjectPayload::DocPurge {
                doc_id: purged.doc_id.clone(),
                kind: purged.kind.clone(),
                book_id: purged.book_id.clone(),
                purged_ms: purged.purged_ms,
            };
            let body = serde_json::to_vec(&payload)?;
            self.client.put_object(
                access_token,
                &object_key,
                &payload,
                &body,
                Some(&self.cancel),
            )?;
            self.record_uploaded_purge(library, purge_key)?;
            report.uploaded_purges += 1;
        }

        Ok(())
    }

    fn pull_remote_changes(
        &mut self,
        library: &Library,
        access_token: &str,
        report: &mut SyncCycleReport,
    ) -> Result<(), SyncError> {
        if self.state.cursor == 0
            && let Some(hook) = self.pull_progress.clone()
        {
            self.pull_from_start(library, access_token, report, &hook)?;
        }
        loop {
            let page =
                self.client
                    .list_changes(access_token, self.state.cursor, DEFAULT_PAGE_LIMIT)?;
            if page.changes.is_empty() {
                self.set_cursor(library, page.next_cursor.max(self.state.cursor))?;
                break;
            }

            for record in &page.changes {
                self.apply_in_order(library, access_token, record, report)?;
            }

            if !page.has_more {
                self.set_cursor(library, page.next_cursor.max(self.state.cursor))?;
                break;
            }
        }
        Ok(())
    }

    /// Lists the whole feed, then applies it in order, telling `hook` the
    /// totals and each record applied. The loop after it in
    /// [`Self::pull_remote_changes`] picks up what arrived meanwhile.
    fn pull_from_start(
        &mut self,
        library: &Library,
        access_token: &str,
        report: &mut SyncCycleReport,
        hook: &PullProgressHook,
    ) -> Result<(), SyncError> {
        let mut records = Vec::new();
        let mut after = 0;
        loop {
            let page = self
                .client
                .list_changes(access_token, after, DEFAULT_PAGE_LIMIT)?;
            let Some(last) = page.changes.last().map(|r| r.seq) else {
                break;
            };
            records.extend(page.changes);
            if !page.has_more {
                break;
            }
            after = last;
        }
        let incoming: Vec<bool> = records
            .iter()
            .map(|record| self.is_incoming(library, record))
            .collect();
        let mut progress = PullProgress::default();
        for (record, _) in records.iter().zip(&incoming).filter(|(_, new)| **new) {
            progress.total_records += 1;
            progress.total_bytes += record.byte_length;
        }
        if progress.total_records > 0 {
            hook(progress);
        }
        for (record, new) in records.iter().zip(incoming) {
            self.apply_in_order(library, access_token, record, report)?;
            if new {
                progress.done_records += 1;
                progress.done_bytes += record.byte_length;
                hook(progress);
            }
        }
        Ok(())
    }

    /// Whether `record` brings this device something it does not have
    /// ([`PullProgress`]): a document not known to be on the server, an
    /// asset file not in the library. What cannot be looked up counts
    /// (applying it says what is wrong).
    fn is_incoming(&self, library: &Library, record: &RemoteObjectRecord) -> bool {
        match &record.payload {
            RemoteObjectPayload::LoroUpdate { doc_id, .. } => {
                !self.state.registered_docs.contains(doc_id)
            }
            RemoteObjectPayload::AssetBlob {
                asset_id, variant, ..
            } => parse_variant(variant)
                .ok()
                .and_then(|variant| library.asset(asset_id, variant).ok())
                .is_none_or(|found| found.is_none()),
            RemoteObjectPayload::DocPurge { .. } => false,
        }
    }

    /// Applies the feed's next record and moves the cursor past it.
    fn apply_in_order(
        &mut self,
        library: &Library,
        access_token: &str,
        record: &RemoteObjectRecord,
        report: &mut SyncCycleReport,
    ) -> Result<(), SyncError> {
        if let Err(err) = self.apply_remote_record(library, access_token, record, report) {
            // An update that waits for operations this device lacks
            // (a cursor ahead of the data, say after a backup was
            // restored): the feed holds them in order, so read it
            // again from the start, once per document. Applied
            // records are recognised and skipped on the way.
            if let SyncError::MissingDependencies { doc_id, .. } = &err
                && !self.replayed_for.contains(doc_id)
            {
                self.set_cursor(library, 0)?;
                self.replayed_for.insert(doc_id.clone());
            }
            return Err(err);
        }
        self.set_cursor(library, record.seq)
    }

    fn apply_remote_record(
        &mut self,
        library: &Library,
        access_token: &str,
        record: &RemoteObjectRecord,
        report: &mut SyncCycleReport,
    ) -> Result<(), SyncError> {
        match &record.payload {
            RemoteObjectPayload::LoroUpdate {
                doc_id,
                kind,
                book_id,
                vv_base64,
                ..
            } => {
                validate_document_metadata(library, doc_id, kind, book_id.as_deref())?;
                if library.purged(doc_id)?.is_some()
                    || book_id
                        .as_deref()
                        .map(|b| library.book_purged(b))
                        .transpose()?
                        == Some(true)
                {
                    return Ok(());
                }

                let vv_bytes = URL_SAFE_NO_PAD.decode(vv_base64).map_err(|e| {
                    SyncError::IntegrityMismatch {
                        expected: "valid base64url VersionVector".into(),
                        actual: e.to_string(),
                    }
                })?;
                let remote_vv = VersionVector::decode(&vv_bytes)?;

                if let Some(head) = library.head(doc_id)? {
                    let already_covered = !remote_vv.is_empty()
                        && remote_vv
                            .iter()
                            .all(|(peer, end)| head.vv.get(peer).copied().unwrap_or(0) >= *end);
                    if already_covered {
                        library.mark_uploaded(doc_id, &remote_vv)?;
                        self.register_doc(library, doc_id)?;
                        return Ok(());
                    }
                }

                let bytes = self.client.get_object_bytes(
                    access_token,
                    &record.object_key,
                    &record.sha256,
                    record.byte_length,
                    Some(&self.cancel),
                )?;
                let missing = || SyncError::MissingDependencies {
                    doc_id: doc_id.clone(),
                    seq: record.seq,
                };

                // A document new to this device has nothing the update could
                // build on: when it names operations outside itself, it would
                // only wait, so do not create an empty document for it.
                // (Unreadable bytes go on to the import, which reports them.)
                if !bytes.is_empty()
                    && library.doc_info(doc_id)?.is_none()
                    && LoroDoc::decode_import_blob_meta(&bytes, false)
                        .is_ok_and(|meta| !meta.start_frontiers.is_empty())
                {
                    return Err(missing());
                }

                let workspace = self
                    .workspace
                    .as_ref()
                    .map(|weak| weak.upgrade().ok_or(SyncError::Cancelled))
                    .transpose()?;
                let waiting = dr_workspace::sync::apply_remote_update(
                    workspace.as_ref(),
                    library,
                    doc_id,
                    kind,
                    book_id.as_deref(),
                    bytes,
                )?;
                if waiting {
                    // Only the applied prefix is durable. Replay the whole
                    // record until all its dependencies have arrived.
                    return Err(missing());
                }
                library.mark_uploaded(doc_id, &remote_vv)?;
                self.register_doc(library, doc_id)?;
                report.downloaded_docs += 1;
            }
            RemoteObjectPayload::AssetBlob {
                asset_id,
                book_id,
                variant,
                mime,
                ext,
                width,
                height,
            } => {
                // Validate every path-bearing field before even looking for a
                // duplicate: that branch must not bypass the sync boundary.
                validate_path_id("asset id", asset_id)?;
                validate_path_id("book id", book_id)?;
                let parsed_variant = parse_variant(variant)?;
                if !sanitized_extension(ext).is_ok_and(|canonical| canonical == ext.as_str()) {
                    return Err(SyncError::InvalidPath(
                        "asset extension must be 1..=16 lowercase ASCII letters or digits".into(),
                    ));
                }
                // Never download or re-materialize assets belonging to a book
                // that has already been permanently purged on this device.
                if is_whole_book_purged(library, book_id)? {
                    return Ok(());
                }
                if let Some(existing) = library.asset(asset_id, parsed_variant)? {
                    // Replaying an already confirmed blob is a no-op, including
                    // its local confirmation timestamp in another book.
                    if existing.uploaded_ms.is_none() {
                        library.mark_asset_uploaded(asset_id, parsed_variant)?;
                    }
                    return Ok(());
                }

                let bytes = self.client.get_object_bytes(
                    access_token,
                    &record.object_key,
                    &record.sha256,
                    record.byte_length,
                    Some(&self.cancel),
                )?;

                let staging_dir = library.paths().assets.join(".sync-staging");
                let staging_path =
                    staging_dir.join(format!("{asset_id}-{}.{ext}", parsed_variant.as_str()));
                write_verified_file_atomic(
                    &staging_path,
                    &bytes,
                    &record.sha256,
                    Some(record.byte_length),
                    Some(&self.cancel),
                )?;

                let import_res = match parsed_variant {
                    // On the server already: not the quota's to refuse.
                    Variant::Source => library
                        .import_asset_unchecked(&SourceImport {
                            book_id,
                            asset_id,
                            source: &staging_path,
                            mime,
                            ext,
                            dimensions: (*width).zip(*height),
                            limit: MAX_COPY_BYTES,
                        })
                        .map(|_| ()),
                    Variant::Display | Variant::Thumbnail => library
                        .put_variant(
                            asset_id,
                            parsed_variant,
                            &VariantBytes {
                                bytes,
                                mime: mime.to_string(),
                                ext: ext.to_string(),
                                width: width.unwrap_or(0),
                                height: height.unwrap_or(0),
                            },
                        )
                        .map(|_| ()),
                };
                let _ = fs::remove_file(&staging_path);
                import_res?;
                library.mark_asset_uploaded(asset_id, parsed_variant)?;
                report.downloaded_assets += 1;
            }
            RemoteObjectPayload::DocPurge {
                doc_id,
                kind,
                book_id,
                purged_ms,
            } => {
                validate_document_metadata(library, doc_id, kind, book_id.as_deref())?;
                if library.purged(doc_id)?.is_none() {
                    if let Some(cb) = &self.before_remote_purge {
                        cb(doc_id);
                    }
                    let catalog = book_id
                        .as_ref()
                        .is_some_and(|b| doc_id == &format!("book:{b}"));
                    // Never register a missing document just to delete it.
                    // Live handles and failed transactions still block the cursor.
                    library.apply_remote_purge(
                        &dr_store::purge::PurgedDoc {
                            doc_id: doc_id.clone(),
                            book_id: book_id.clone(),
                            kind: kind.clone(),
                            purged_ms: *purged_ms,
                        },
                        catalog,
                    )?;
                    report.applied_purges += 1;
                }
                let effective_book = match book_id.as_deref() {
                    Some(b) => Some(b.to_owned()),
                    None => library.purged(doc_id)?.and_then(|p| p.book_id),
                };
                let mut whole_book_purged: Option<String> = None;
                if let Some(b) = effective_book
                    && is_whole_book_purged(library, &b)?
                {
                    reclaim_purged_book_assets(library, &b)?;
                    whole_book_purged = Some(b);
                }
                if let Some(cb) = &self.after_remote_purge {
                    cb(doc_id, whole_book_purged.as_deref());
                }
                self.record_uploaded_purge(library, format!("{doc_id}:{purged_ms}"))?;
            }
        }
        Ok(())
    }
}

/// Returns `true` when the book's catalog document (`book:<book_id>`) has been
/// purged and no `loro_doc` belonging to `book_id` remains in `library`.
fn is_whole_book_purged(library: &Library, book_id: &str) -> Result<bool, SyncError> {
    if !library.book_purged(book_id)? {
        return Ok(false);
    }
    Ok(library.purged(&format!("book:{book_id}"))?.is_some())
}

/// Remove all local asset variants and SQLite asset rows belonging to a
/// permanently purged book, without touching any other book's assets.
fn reclaim_purged_book_assets(library: &Library, book_id: &str) -> Result<usize, SyncError> {
    let mut asset_ids: Vec<String> = library
        .assets_of_book(book_id)?
        .into_iter()
        .map(|a| a.asset_id)
        .collect();
    asset_ids.sort();
    asset_ids.dedup();
    for asset_id in &asset_ids {
        library.remove_asset(asset_id)?;
    }
    Ok(asset_ids.len())
}

/// Require the store's canonical spelling, rather than silently mapping remote
/// identifiers onto another asset's directory. Apply Windows filename rules on
/// every platform so the same remote library is safe on each device.
fn validate_path_id(field: &str, value: &str) -> Result<(), SyncError> {
    let stem = value.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(
            stem.as_bytes(),
            [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']
        );
    if !sanitized_segment(value).is_ok_and(|canonical| canonical == value)
        || value.ends_with('.')
        || reserved
    {
        return Err(SyncError::InvalidPath(format!(
            "{field} must be a canonical portable asset-store identifier"
        )));
    }
    Ok(())
}

fn validate_document_metadata(
    library: &Library,
    doc_id: &str,
    kind: &str,
    book_id: Option<&str>,
) -> Result<(), SyncError> {
    // Document ids never form filesystem paths: SQLite stores them verbatim,
    // and HTTP object keys encode them with base64url. In particular v3 ids
    // containing ':' and '/' must remain opaque, under F2's storage limits.
    if doc_id.is_empty() || doc_id.len() > 256 || doc_id.chars().any(char::is_control) {
        return Err(SyncError::InvalidPath("invalid document id".into()));
    }
    if let Some(book_id) = book_id {
        validate_path_id("book id", book_id)?;
    }
    // A known id keeps its stored identity, even after purge. Check before
    // importing, purging, acknowledging a covered head or skipping a tombstone:
    // none of those paths may accept contradictory remote kind/ownership.
    // Unknown kinds and ids remain opaque; this compares identities, not a
    // schema whitelist or a kind inferred from the id's spelling.
    let stored_identity = if let Some(info) = library.doc_info(doc_id)? {
        Some((info.kind, info.book_id))
    } else {
        library.purged(doc_id)?.map(|p| (p.kind, p.book_id))
    };
    if let Some((stored_kind, stored_book)) = stored_identity
        && (kind != stored_kind || book_id != stored_book.as_deref())
    {
        return Err(SyncError::IntegrityMismatch {
            expected: format!("{doc_id}: kind={stored_kind:?}, book_id={stored_book:?}"),
            actual: format!("{doc_id}: kind={kind:?}, book_id={book_id:?}"),
        });
    }
    Ok(())
}

fn parse_variant(raw: &str) -> Result<Variant, SyncError> {
    match raw {
        "source" => Ok(Variant::Source),
        "display" => Ok(Variant::Display),
        "thumbnail" => Ok(Variant::Thumbnail),
        other => Err(SyncError::InvalidPath(format!(
            "unknown asset variant: {other}"
        ))),
    }
}

fn current_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
