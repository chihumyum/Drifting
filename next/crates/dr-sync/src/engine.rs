//! Hosted Sync engine for one [`Library`] and one account's stream
//! (`docs/rust-rewrite/modules/m36-sync-v2.md`).
//!
//! Every book, body and Agent conversation is an opaque Loro document
//! (`doc_id`, `kind`, `book_id`), attachments are immutable files; document
//! kinds are never hardcoded. A cycle is a row of steps that fail alone:
//!
//! 1. [`crate::push`]: tombstones, operations, attachment files;
//! 2. [`crate::pull`]: the docs channel, then the assets channel, each to its
//!    end, a record that cannot be used set aside by itself;
//! 3. [`crate::repair`]: with nothing left to do, folding, what the service
//!    asks for, and once a day a comparison with its inventory.
//!
//! Only what makes the rest pointless ends a cycle early
//! ([`SyncError::ends_cycle`]). What it remembers is in [`crate::memory`].

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dr_store::Library;
use dr_store::asset::Variant;
use serde::{Deserialize, Serialize};

use crate::backoff::Backoff;
use crate::client::{CancelToken, SyncHttpClient};
use crate::health::{
    PaperSyncMarkPresentation, SyncCornerState, SyncHealthSnapshot, SyncHealthTracker, SyncProblem,
    sync_corner_for, sync_library_corner_for, sync_problems_of,
};
use crate::memory::Memory;
use crate::protocol::{Channel, HostedUsage, SyncError, WantedDoc};
use crate::pull::Listing;
use crate::repair::{FOLD_QUIET_MS, FileStamp};

/// While an attachment is on its way, how often other devices' changes are
/// fetched all the same.
const PULL_MEANWHILE: Duration = Duration::from_secs(20);

/// The first and the longest wait after attachments failed by themselves.
const ASSETS_BACKOFF: (Duration, Duration) =
    (Duration::from_secs(30), Duration::from_secs(10 * 60));

/// Summary of work performed during a single sync cycle.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncCycleReport {
    pub uploaded_docs: usize,
    pub uploaded_assets: usize,
    pub uploaded_purges: usize,
    /// Complete histories uploaded to fold a tail or repair a document.
    pub uploaded_complete: usize,
    pub downloaded_docs: usize,
    pub downloaded_assets: usize,
    pub applied_purges: usize,
    /// A tombstone waits for a document that is open here.
    pub blocked_on_open_doc: bool,
    pub cursor: u64,
}

impl SyncCycleReport {
    /// Whether anything went up or came down.
    pub fn carried(&self) -> bool {
        self.uploaded_docs
            + self.uploaded_assets
            + self.uploaded_purges
            + self.uploaded_complete
            + self.downloaded_docs
            + self.downloaded_assets
            + self.applied_purges
            > 0
    }
}

/// How far a download of the whole stream has got: a library's first sync on
/// this device (its books coming down from the account) or a restore, which
/// both read the channels from their start. Both are listed to their end
/// first, so the totals are known before anything is applied (2026-12-17
/// 作者定：「正在从云端恢复 · 已下载 x / y」). Only what this device does not
/// have counts; a stream with nothing of that (the device's own uploads
/// coming back) reports nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullProgress {
    /// The records to bring down, and how many of them are applied.
    pub total_records: u64,
    pub done_records: u64,
    /// Their objects' bytes as transferred, and how many of them are in.
    pub total_bytes: u64,
    pub done_bytes: u64,
}

/// Told each step of a pull from the stream's start, on the sync thread.
pub type PullProgressHook = Arc<dyn Fn(PullProgress) + Send + Sync>;

/// Where to listen for news: the docs channel after what is applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenFrom {
    pub stream: String,
    pub cursor: String,
}

/// One cycle's circumstances and results.
pub(crate) struct Cycle<'a> {
    pub library: &'a Library,
    pub token: &'a str,
    pub now_ms: u64,
    /// Whether to pull, too.
    pub full: bool,
    pub report: SyncCycleReport,
    /// The failure to report when the cycle is done.
    pub failed: Option<SyncError>,
    /// Whether the documents failed.
    pub docs_failed: bool,
    /// Whether attachments wait their time after a failure of their own.
    pub without_assets: bool,
    /// The assets channel, listed ahead for its totals.
    pub assets: Option<Listing>,
    pub progress: Option<PullProgress>,
    pulled: Instant,
}

/// What a cycle is to do.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// Only what this device has to give.
    Upload,
    Everything,
    /// Everything, but attachments only when it is their time.
    Scheduled,
}

impl Cycle<'_> {
    /// [`Self::step`] of the documents.
    fn docs_step(&mut self, result: Result<(), SyncError>) -> Result<(), SyncError> {
        self.docs_failed |= result.is_err();
        self.step(result)
    }

    /// Takes in a step's result. An error that leaves the other steps a
    /// chance is kept for the end; the most telling one wins.
    fn step(&mut self, result: Result<(), SyncError>) -> Result<(), SyncError> {
        let Err(e) = result else { return Ok(()) };
        log::warn!("sync: a step failed: {e}");
        if e.ends_cycle() {
            return Err(e);
        }
        // A full quota is what the author can do something about, but it
        // must not hide that nothing else works either.
        let weight = |e: &SyncError| u8::from(!e.is_quota_exceeded());
        if self.failed.as_ref().is_none_or(|f| weight(f) < weight(&e)) {
            self.failed = Some(e);
        }
        Ok(())
    }
}

/// Hosted Sync engine coordinating incremental upload, download, restore,
/// quota enforcement and sync health tracking for a [`Library`].
pub struct SyncEngine {
    pub(crate) client: SyncHttpClient,
    health: SyncHealthTracker,
    pub(crate) memory: Memory,
    /// The service's last word on usage.
    pub(crate) usage: Option<HostedUsage>,
    /// Documents the service needs in full, by the last page read.
    pub(crate) wanted: Vec<WantedDoc>,
    /// Those already sent, with the version asked for.
    pub(crate) answered: BTreeMap<String, String>,
    pub(crate) fold_quiet_ms: u64,
    /// The files looked at as they were about to be shown, as they were then
    /// ([`Self::check_shown`]).
    pub(crate) looked_at: HashMap<(String, Variant), FileStamp>,
    /// When attachments may be tried again after they failed by themselves.
    assets_retry: Option<Instant>,
    assets_backoff: Backoff,
    docs_failed: bool,
    last_report: SyncCycleReport,
    pub(crate) pull_progress: Option<PullProgressHook>,
    /// The workspace over the library, whose cached documents a purge has
    /// to let go of and whose derived content an import has to repair.
    pub(crate) workspace: Option<dr_workspace::WeakWorkspace>,
}

impl SyncEngine {
    /// Create a sync engine talking to `base_url` for `library`, resuming
    /// from the memory stored in the library database.
    pub fn new(base_url: impl Into<String>, library: &Library) -> Result<Self, SyncError> {
        let client = SyncHttpClient::new(base_url)?;
        let memory = Memory::load(library)?;
        client.set_stream(memory.stream().map(str::to_owned));
        Ok(Self {
            client,
            health: SyncHealthTracker::new(true),
            memory,
            usage: None,
            wanted: Vec::new(),
            answered: BTreeMap::new(),
            fold_quiet_ms: FOLD_QUIET_MS,
            looked_at: HashMap::new(),
            assets_retry: None,
            assets_backoff: Backoff::new(ASSETS_BACKOFF.0, ASSETS_BACKOFF.1),
            docs_failed: false,
            last_report: SyncCycleReport::default(),
            pull_progress: None,
            workspace: None,
        })
    }

    /// Who is told how far a pull from the stream's start has got
    /// ([`PullProgress`]).
    pub fn set_pull_progress(&mut self, hook: Option<PullProgressHook>) {
        self.pull_progress = hook;
    }

    /// Return `(pending_docs, pending_assets, pending_purges)` waiting to be uploaded.
    pub fn pending_upload_counts(
        &self,
        library: &Library,
    ) -> Result<(usize, usize, usize), SyncError> {
        Ok((
            self.outgoing_docs(library)?.len(),
            self.outgoing_assets(library)?.len(),
            library.purges_to_upload()?.len(),
        ))
    }

    /// Whether `library` currently has any unsynced local document updates,
    /// unregistered empty documents, pending asset variants or purge
    /// tombstones to upload.
    pub fn has_pending_uploads(&self, library: &Library) -> Result<bool, SyncError> {
        let (docs, assets, purges) = self.pending_upload_counts(library)?;
        Ok(docs > 0 || assets > 0 || purges > 0)
    }

    /// Records set aside because this device cannot use them yet; and what
    /// stays on this device only: uploads the service refused, attachments
    /// too large for it or gone from this disk.
    pub fn set_aside_counts(&self, library: &Library) -> Result<(usize, usize), SyncError> {
        let held = library.assets_held_back()?.len();
        Ok((
            library.quarantined()?.len(),
            self.memory.refused_count() + held,
        ))
    }

    pub fn client(&self) -> &SyncHttpClient {
        &self.client
    }

    pub fn client_mut(&mut self) -> &mut SyncHttpClient {
        &mut self.client
    }

    pub fn cancel_handle(&self) -> CancelToken {
        self.client.cancel_token().clone()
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

    /// The last sequence number read, for display.
    pub fn cursor(&self) -> u64 {
        self.memory.seq()
    }

    /// Where news would come after; `None` before the first full cycle.
    pub fn listen_from(&self) -> Option<ListenFrom> {
        Some(ListenFrom {
            stream: self.memory.stream()?.to_owned(),
            cursor: self.memory.cursor(Channel::Docs)?.to_owned(),
        })
    }

    /// What the last cycle did, also when it ended with an error.
    pub fn last_report(&self) -> &SyncCycleReport {
        &self.last_report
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
        self.cycle(library, access_token, Scope::Upload, None)
    }

    /// Run one full incremental sync cycle: tombstones, documents and
    /// attachments up, then everything new down. An error is the most
    /// telling failure of its steps; [`Self::last_report`] says what was
    /// done all the same.
    pub fn sync_once(
        &mut self,
        library: &Library,
        access_token: &str,
    ) -> Result<SyncCycleReport, SyncError> {
        self.cycle(library, access_token, Scope::Everything, None)
    }

    /// [`Self::sync_once`] as the scheduler runs it: attachments that failed
    /// by themselves are left alone for a while, so their trouble does not
    /// cost every edit another try.
    pub fn sync_scheduled(
        &mut self,
        library: &Library,
        access_token: &str,
    ) -> Result<SyncCycleReport, SyncError> {
        self.cycle(library, access_token, Scope::Scheduled, None)
    }

    /// Whether every document could be sent and received in the last cycle,
    /// whatever became of attachments.
    pub fn docs_in_order(&self) -> bool {
        !self.docs_failed
    }

    /// Whether something is left that a cycle right after the last one
    /// could upload.
    pub fn wants_another_cycle(&self, library: &Library) -> Result<bool, SyncError> {
        let (docs, assets, purges) = self.pending_upload_counts(library)?;
        Ok(docs > 0 || purges > 0 || (assets > 0 && self.assets_retry.is_none()))
    }

    /// Run one incremental sync cycle with an explicit millisecond timestamp
    /// (for deterministic health-tracker tests).
    pub fn sync_once_at(
        &mut self,
        library: &Library,
        access_token: &str,
        now_ms: u64,
    ) -> Result<SyncCycleReport, SyncError> {
        self.cycle(library, access_token, Scope::Everything, Some(now_ms))
    }

    /// Read both channels from their start again, whatever was applied
    /// before: a sync into an empty or newly recreated local [`Library`].
    pub fn restore_library(
        &mut self,
        library: &Library,
        access_token: &str,
    ) -> Result<SyncCycleReport, SyncError> {
        self.memory.reread(library, Channel::Docs)?;
        self.memory.reread(library, Channel::Assets)?;
        self.sync_once(library, access_token)
    }

    /// Uploads the first batch of a first import, which the service takes
    /// only when the account holds nothing ([`SyncError::StreamNotEmpty`]
    /// otherwise): of two devices importing at once, one wins. Repeating it
    /// after a lost answer, or after it went through, is harmless.
    pub fn claim_account(
        &mut self,
        library: &Library,
        access_token: &str,
    ) -> Result<(), SyncError> {
        if self.memory.stream().is_some() {
            return Ok(());
        }
        let mut cycle = self.begin(library, access_token, Scope::Upload, current_time_ms());
        self.push_docs(&mut cycle, true)
    }

    fn begin<'a>(
        &self,
        library: &'a Library,
        token: &'a str,
        scope: Scope,
        now_ms: u64,
    ) -> Cycle<'a> {
        Cycle {
            library,
            token,
            now_ms,
            full: scope != Scope::Upload,
            report: SyncCycleReport::default(),
            failed: None,
            docs_failed: false,
            without_assets: scope == Scope::Scheduled
                && self.assets_retry.is_some_and(|at| Instant::now() < at),
            assets: None,
            progress: None,
            pulled: Instant::now(),
        }
    }

    fn cycle(
        &mut self,
        library: &Library,
        token: &str,
        scope: Scope,
        at_ms: Option<u64>,
    ) -> Result<SyncCycleReport, SyncError> {
        let start_ms = at_ms.unwrap_or_else(current_time_ms);
        self.health.begin_cycle(None, start_ms);
        let mut cycle = self.begin(library, token, scope, start_ms);
        let mut ended = self.steps(&mut cycle);
        // The service was restored from a backup: put right what it lost,
        // then go on. Twice at most, should it happen again meanwhile.
        for _ in 0..2 {
            let Err(SyncError::StreamRestored { stream }) = ended else {
                break;
            };
            cycle.assets = None;
            ended = self
                .adopt_stream(&cycle, Some(stream))
                .and_then(|()| self.steps(&mut cycle));
        }
        if ended.is_ok() && cycle.full && cycle.failed.is_none() {
            // Everything else is in order, and stays on its schedule.
            let result = match self.refused_docs(library) {
                Ok(0) => Ok(()),
                Ok(documents) => Err(SyncError::Refused { documents }),
                Err(e) => Err(e),
            };
            ended = cycle.step(result);
        }
        cycle.report.cursor = self.memory.seq();
        self.last_report = cycle.report.clone();
        self.docs_failed = ended.is_err() || cycle.docs_failed;
        let result = match (ended, cycle.failed.take()) {
            (Err(e), _) | (Ok(()), Some(e)) => Err(e),
            (Ok(()), None) => Ok(cycle.report),
        };
        let done_ms = at_ms.unwrap_or_else(|| current_time_ms().max(start_ms));
        if self.last_report.carried() {
            self.health.carries(done_ms);
        }
        match &result {
            Ok(_) if cycle.without_assets => self.health.finish_cycle_in_part(done_ms),
            Ok(_) => self.health.finish_cycle_ok(None, done_ms),
            Err(SyncError::Cancelled) => self.health.finish_cycle_in_part(done_ms),
            Err(err) => self.health.finish_cycle_err(None, err, done_ms),
        }
        result
    }

    fn steps(&mut self, cycle: &mut Cycle<'_>) -> Result<(), SyncError> {
        if self.memory.stream().is_none() && crate::repair::believes_uploaded(cycle.library)? {
            self.adopt_stream(cycle, None)?;
        }
        for _ in 0..2 {
            let result = self.docs_up(cycle);
            cycle.docs_step(result)?;
            if cycle.full {
                let result = self.pull_docs(cycle);
                cycle.docs_step(result)?;
                cycle.pulled = Instant::now();
            }
            if !cycle.without_assets {
                let result = self.sync_assets(cycle);
                cycle.step(result)?;
            }
            // Attachments in trouble keep no document from being folded or
            // put right.
            if !cycle.full || cycle.docs_failed {
                return Ok(());
            }
            let result = self.tidy(cycle);
            let again = matches!(result, Ok(true));
            cycle.step(result.map(|_| ()))?;
            if !again {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Tombstones first: they free what the rest may need.
    fn docs_up(&mut self, cycle: &mut Cycle<'_>) -> Result<(), SyncError> {
        let result = self.push_purges(cycle);
        cycle.docs_step(result)?;
        self.push_docs(cycle, false)
    }

    /// Attachments both ways. When only they fail they wait by themselves.
    fn sync_assets(&mut self, cycle: &mut Cycle<'_>) -> Result<(), SyncError> {
        let up = self.push_assets(cycle);
        let down = match &up {
            Err(e) if e.ends_cycle() => Ok(()),
            _ if cycle.full => self.pull_assets(cycle),
            _ => Ok(()),
        };
        let failed = match (up, down) {
            (Ok(()), Ok(())) => {
                self.assets_backoff.reset();
                self.assets_retry = None;
                return Ok(());
            }
            // What stops the cycle, or else what is not just a full quota.
            (Err(up), Err(down)) if down.ends_cycle() || up.is_quota_exceeded() => down,
            (Err(e), _) | (Ok(()), Err(e)) => e,
        };
        if !failed.ends_cycle() {
            self.assets_retry =
                Some(Instant::now() + self.assets_backoff.next(failed.retry_after()));
        }
        Err(failed)
    }

    /// Called now and then while an attachment is on its way: the documents
    /// do not wait for it.
    pub(crate) fn meanwhile(&mut self, cycle: &mut Cycle<'_>) -> Result<(), SyncError> {
        let result = self.docs_up(cycle);
        cycle.docs_step(result)?;
        if cycle.full && cycle.pulled.elapsed() >= PULL_MEANWHILE {
            let result = self.pull_docs(cycle);
            cycle.docs_step(result)?;
            cycle.pulled = Instant::now();
        }
        Ok(())
    }

    /// Remember the stream an answer named, the first time there is one.
    pub(crate) fn met(&mut self, library: &Library, stream: &str) -> Result<(), SyncError> {
        if self.memory.stream().is_none() {
            self.memory.set_stream(library, stream)?;
            self.client.set_stream(Some(stream.to_owned()));
        }
        Ok(())
    }
}

pub(crate) fn current_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
