//! Background scheduler and lifecycle coordinator for [`SyncEngine`].
//!
//! Drives automatic Hosted Sync in production and integration tests:
//! - Other devices' changes are heard as they are committed while the App is
//!   in front ([`crate::listen`]); periodic cycles are the fallback, and rare
//!   in the background;
//! - Trailing-debounced sync on local document, asset and purge commits
//!   (coalescing rapid consecutive edits into a single sync cycle, plus one
//!   follow-up cycle if local edits arrive while a cycle is in flight), at
//!   once when the App goes to the background or a document closes;
//! - Backoff with chance in it on transient failures, never shorter than the
//!   service asks for. Attachments wait alone when only they failed. An
//!   expired session (`401`), an App too old for the service (`426`) and an
//!   account reset by an operator end automatic cycles until credentials
//!   change or the author clicks Retry;
//! - Ordered drain of pending local uploads before switching accounts,
//!   switching libraries or exiting the app, always bound to the outgoing
//!   generation's own `(Library, base_url, access_token)` so cross-account
//!   contamination is impossible. A cycle under way gives way to it at once,
//!   and it gives up at its time limit;
//! - Strict silence (zero network requests) in local-only mode or when signed out.

use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dr_store::{Library, LibrarySubscription, Origin, StoreEvent};
use dr_workspace::{
    Settled, SyncController, SyncNowOutput, SyncStatusSnapshot, Workspace, WsError,
};
use serde::{Deserialize, Serialize};

use crate::backoff::Backoff;
use crate::client::{CancelToken, SyncHttpClient};
use crate::engine::{PullProgress, PullProgressHook, SyncCycleReport, SyncEngine};
use crate::health::{SyncHealthSnapshot, SyncHealthTracker};
use crate::listen::{Line, Listener};
use crate::protocol::{HostedUsage, SyncError};
use crate::quota_gate::{AssetRefusedCallback, QuotaGate};

static NEXT_TARGET_ID: AtomicU64 = AtomicU64::new(1);

/// Timing parameters for [`SyncRuntime`].
#[derive(Clone, Debug)]
pub struct SyncScheduleConfig {
    /// Interval between idle sync checks while the App is in front.
    pub periodic_interval: Duration,
    /// The same in the background.
    pub background_interval: Duration,
    /// Trailing quiet window after a local edit before uploading.
    pub edit_debounce: Duration,
    /// Maximum delay from the first coalesced edit before forcing an upload
    /// during continuous writing.
    pub max_debounce_wait: Duration,
    /// Initial retry delay after a transient failure (half of it by chance).
    pub initial_backoff: Duration,
    /// Maximum retry delay for exponential backoff.
    pub max_backoff: Duration,
    /// Maximum wait time for synchronous drain calls.
    pub drain_timeout: Duration,
}

impl Default for SyncScheduleConfig {
    fn default() -> Self {
        Self {
            periodic_interval: Duration::from_secs(30),
            background_interval: Duration::from_secs(5 * 60),
            edit_debounce: Duration::from_secs(5),
            max_debounce_wait: Duration::from_secs(30),
            initial_backoff: Duration::from_secs(2),
            max_backoff: Duration::from_secs(60),
            drain_timeout: Duration::from_secs(5),
        }
    }
}

/// Session and library eligibility mode supplied to [`SyncRuntime::configure`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SyncSessionMode {
    /// Hosted Sync is not configured, or the open library is a local-only library.
    #[default]
    LocalOnly,
    /// Hosted Sync is configured, but no account is signed in.
    SignedOut,
    /// An account library is active offline without a usable bearer token.
    OfflineAccount { library_root: PathBuf },
    /// The session requires re-authentication (`401`) before syncing can resume.
    NeedsReauth { library_root: PathBuf },
    /// Eligible account library with a bearer token for `user_id` at `base_url`.
    Connected {
        base_url: String,
        user_id: String,
        access_token: String,
        library_root: PathBuf,
    },
}

impl SyncSessionMode {
    #[must_use]
    pub fn mode_name(&self) -> &'static str {
        match self {
            Self::LocalOnly => "local_only",
            Self::SignedOut => "signed_out",
            Self::OfflineAccount { .. } => "offline_account",
            Self::NeedsReauth { .. } => "needs_reauth",
            Self::Connected { .. } => "connected",
        }
    }

    #[must_use]
    pub fn hosted_enabled(&self) -> bool {
        matches!(
            self,
            Self::OfflineAccount { .. } | Self::NeedsReauth { .. } | Self::Connected { .. }
        )
    }
}

/// The open [`Library`] to sync, and the workspace over it where there is
/// one ([`attach_workspace_target`]).
pub struct SyncTarget {
    id: u64,
    pub library: Library,
    workspace: Option<dr_workspace::WeakWorkspace>,
    paused: bool,
    housekeeping: Option<Housekeeping>,
}

/// What the App settles in the library on the sync's own thread
/// ([`SyncTarget::housekeeping`]).
pub type Housekeeping = Box<dyn Fn(&Library) + Send>;

impl SyncTarget {
    #[must_use]
    pub fn new(library: Library) -> Self {
        Self {
            id: NEXT_TARGET_ID.fetch_add(1, Ordering::Relaxed),
            library,
            workspace: None,
            paused: false,
            housekeeping: None,
        }
    }

    /// `settle` runs before sync looks for what to upload, in every cycle and
    /// before the last upload, and after what a cycle brought is in.
    #[must_use]
    pub fn housekeeping(mut self, settle: impl Fn(&Library) + Send + 'static) -> Self {
        self.housekeeping = Some(Box::new(settle));
        self
    }

    /// As the author left it: paused, nothing goes up or comes down until
    /// they go on ([`SyncRuntime::set_user_paused`], [`SyncRuntime::sync_now`]).
    #[must_use]
    pub fn paused(mut self, paused: bool) -> Self {
        self.paused = paused;
        self
    }

    /// Construct the same coordinated engine for the scheduler and
    /// foreground callers. Never attach repairs without the write lease.
    pub fn engine(&self, base_url: impl Into<String>) -> Result<SyncEngine, SyncError> {
        let mut engine = SyncEngine::new(base_url, &self.library)?;
        engine.workspace = self.workspace.clone();
        Ok(engine)
    }
}

/// Thread-safe snapshot of [`SyncRuntime`] state for UI and CLI inspection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRuntimeSnapshot {
    pub mode: String,
    /// Whether an engine is attached to a library and signed in (a
    /// `Connected` generation, paused or not); `false` in every other mode,
    /// when the engine could not start, and once a library is detached.
    #[serde(default)]
    pub attached: bool,
    pub health: SyncHealthSnapshot,
    pub cursor: u64,
    pub completed_cycles: u64,
    pub consecutive_backoff_failures: u32,
    pub last_sync_ok_ms: Option<u64>,
    pub last_report: Option<SyncCycleReport>,
    pub pending_docs: usize,
    pub pending_assets: usize,
    pub pending_purges: usize,
    pub blocked_on_open_doc: bool,
    /// Records this device cannot use yet, and uploads and attachments the
    /// service does not take. They hold up nothing else and are shown in
    /// the diagnostic summary only.
    #[serde(default)]
    pub set_aside: usize,
    #[serde(default)]
    pub not_taken: usize,
    #[serde(default)]
    pub user_paused: bool,
    /// How far the cycle under way has got bringing the account's books
    /// down from the feed's start ([`PullProgress`]); `None` between cycles
    /// and in a cycle that has nothing such to bring.
    #[serde(default)]
    pub pull: Option<PullProgress>,
    /// The account was never read to its end on this device (its first sync
    /// here was cut short, or has not run): its books may not all be here.
    #[serde(default)]
    pub first_read_open: bool,
}

/// How often a pull from the feed's start tells the snapshot's watchers
/// about its progress, at most (its first and last step always do).
const PULL_PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// How long a stopped last upload may take to let go of the library.
const LETTING_GO: Duration = Duration::from_secs(1);

pub type StateChangeCallback = Arc<dyn Fn(&SyncRuntimeSnapshot) + Send + Sync>;

enum WorkerCommand {
    Configure {
        target: Option<SyncTarget>,
        mode: SyncSessionMode,
        reply: Option<mpsc::Sender<()>>,
    },
    SetUserPaused {
        paused: bool,
        reply: Option<mpsc::Sender<()>>,
    },
    PauseForRelease {
        reply: mpsc::Sender<()>,
    },
    SyncNow {
        reply: mpsc::Sender<Result<SyncCycleReport, SyncError>>,
    },
    Settle {
        reply: mpsc::Sender<Option<Settled>>,
    },
    DrainBeforeSignOut {
        wanted: CancelToken,
        reply: mpsc::Sender<usize>,
    },
    DrainAndDetach {
        reply: mpsc::Sender<Result<SyncCycleReport, SyncError>>,
    },
}

struct SharedQueue {
    commands: VecDeque<WorkerCommand>,
    local_dirty_first_at: Option<Instant>,
    local_dirty_due_at: Option<Instant>,
    /// The upload was asked for at once: no later edit, and no cycle that ends
    /// meanwhile, puts it off.
    flushed: bool,
    manual_retry_requested: bool,
    holder_released: bool,
    /// Attachments about to be shown, to be looked at.
    shown: BTreeSet<String>,
    /// Another device committed something.
    news: bool,
    /// Whether the App is in front, and whether that changed.
    foreground: bool,
    foreground_changed: bool,
    /// The system says there is a network now.
    network: bool,
    /// The cycle under way, which gives way to commands.
    running: Option<CancelToken>,
    shutdown: bool,
}

impl Default for SharedQueue {
    fn default() -> Self {
        Self {
            commands: VecDeque::new(),
            local_dirty_first_at: None,
            local_dirty_due_at: None,
            flushed: false,
            manual_retry_requested: false,
            holder_released: false,
            shown: BTreeSet::new(),
            news: false,
            foreground: true,
            foreground_changed: false,
            network: false,
            running: None,
            shutdown: false,
        }
    }
}

impl SharedQueue {
    /// What local edits wait for is taken care of by the cycle about to run.
    fn take_edits(&mut self) {
        self.local_dirty_first_at = None;
        self.local_dirty_due_at = None;
        self.flushed = false;
    }

    /// Upload what waits for the typing to pause now.
    fn flush(&mut self) {
        if self.local_dirty_due_at.is_some() {
            self.local_dirty_due_at = Some(Instant::now());
            self.flushed = true;
        }
    }
}

struct SharedState {
    snapshot: Mutex<SyncRuntimeSnapshot>,
    on_change: Mutex<Option<StateChangeCallback>>,
    on_asset_refused: Mutex<Option<AssetRefusedCallback>>,
    /// The connection and token to ask for usage with, without waiting for
    /// a cycle.
    account: Mutex<Option<(SyncHttpClient, String)>>,
    /// Stops a drain that ran out of time.
    draining: Mutex<Option<CancelToken>>,
    /// How long the last release has waited for the pause so far.
    paused_for: Mutex<Duration>,
}

impl SharedState {
    fn set_account(&self, generation: Option<&ActiveGeneration>) {
        *self.account.lock().unwrap_or_else(|e| e.into_inner()) = generation.map(|g| {
            // Asking for usage is no part of a cycle and outlives none.
            let client = g.engine.client().with_cancel(CancelToken::default());
            (client, g.access_token.clone())
        });
    }

    /// The progress of the pull under way, into the published snapshot. What
    /// comes down comes from a service that can be reached, whatever the last
    /// cycle found.
    fn publish_pull(&self, pull: PullProgress) {
        let (next, cb) = {
            let mut snap = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
            snap.pull = Some(pull);
            snap.health.reached();
            (
                snap.clone(),
                self.on_change
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone(),
            )
        };
        if let Some(cb) = cb {
            cb(&next);
        }
    }

    fn publish(&self, next: SyncRuntimeSnapshot) {
        let cb = {
            let mut snap = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((level, said)) = failure_changed(
                snap.health.last_error_code.as_deref(),
                next.health.last_error_code.as_deref(),
            ) {
                log::log!(level, "{said}");
            }
            *snap = next.clone();
            self.on_change
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        };
        if let Some(cb) = cb {
            cb(&next);
        }
    }
}

/// What the log says when sync starts failing, fails another way or works
/// again: the failure's code, once, never its text.
fn failure_changed(before: Option<&str>, now: Option<&str>) -> Option<(log::Level, String)> {
    match (before, now) {
        (before, Some(code)) if before != Some(code) => {
            Some((log::Level::Warn, format!("sync: failing: {code}")))
        }
        (Some(_), None) => Some((log::Level::Info, "sync: working again".into())),
        _ => None,
    }
}

/// Hands a refusal to whatever [`SyncRuntime::set_on_asset_refused`] holds
/// when it happens.
fn asset_refused_relay(shared: &Arc<SharedState>) -> AssetRefusedCallback {
    let shared = Arc::downgrade(shared);
    Arc::new(move |used, quota| {
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let cb = shared
            .on_asset_refused
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(cb) = cb {
            cb(used, quota);
        }
    })
}

impl Drop for ActiveGeneration {
    fn drop(&mut self) {
        if self.quota_gate.is_some() {
            self.library.set_asset_gate(None);
        }
        self.library.set_asset_watch(None);
    }
}

struct ActiveGeneration {
    target_id: u64,
    library: Library,
    library_root: PathBuf,
    base_url: String,
    user_id: String,
    access_token: String,
    engine: SyncEngine,
    /// The library's asset gate while this generation syncs
    /// ([`crate::quota_gate`]); taken off when it goes.
    quota_gate: Option<Arc<QuotaGate>>,
    _subscription: LibrarySubscription,
    housekeeping: Option<Housekeeping>,
    paused_for_action: bool,
    paused_for_release: bool,
    user_paused: bool,
    drained_for_signout: bool,
    blocked_on_open_doc: bool,
    completed_cycles: u64,
    backoff: Backoff,
    last_sync_ok_ms: Option<u64>,
    last_report: Option<SyncCycleReport>,
    immediate_due: bool,
    next_periodic_at: Instant,
    next_retry_at: Option<Instant>,
}

impl ActiveGeneration {
    /// Whether cycles may run by themselves.
    fn automatic(&self) -> bool {
        !self.paused_for_action && !self.paused_for_release && !self.user_paused
    }

    fn keep_house(&self) {
        if let Some(settle) = &self.housekeeping {
            settle(&self.library);
        }
    }

    /// Where news would be heard, once the docs channel has been read.
    fn line(&self) -> Option<Line> {
        Some(Line {
            client: self.engine.client().clone(),
            token: self.access_token.clone(),
            from: self.engine.listen_from()?,
        })
    }
}

/// Background Hosted Sync runtime.
pub struct SyncRuntime {
    config: SyncScheduleConfig,
    queue: Arc<(Mutex<SharedQueue>, Condvar)>,
    shared: Arc<SharedState>,
    worker: Option<JoinHandle<()>>,
}

impl SyncRuntime {
    /// Start a new background sync runtime in [`SyncSessionMode::LocalOnly`].
    #[must_use]
    pub fn start(config: SyncScheduleConfig) -> Self {
        let initial_snap = SyncRuntimeSnapshot {
            mode: SyncSessionMode::LocalOnly.mode_name().to_owned(),
            health: SyncHealthTracker::new(false).snapshot().clone(),
            ..SyncRuntimeSnapshot::default()
        };
        let queue = Arc::new((Mutex::new(SharedQueue::default()), Condvar::new()));
        let shared = Arc::new(SharedState {
            snapshot: Mutex::new(initial_snap),
            on_change: Mutex::new(None),
            on_asset_refused: Mutex::new(None),
            account: Mutex::new(None),
            draining: Mutex::new(None),
            paused_for: Mutex::new(Duration::ZERO),
        });

        let queue_bg = Arc::clone(&queue);
        let shared_bg = Arc::clone(&shared);
        let config_bg = config.clone();
        let worker = thread::Builder::new()
            .name("dr-sync:runtime".into())
            .spawn(move || worker_loop(config_bg, queue_bg, shared_bg))
            .expect("spawn dr-sync runtime thread");

        Self {
            config,
            queue,
            shared,
            worker: Some(worker),
        }
    }

    #[must_use]
    pub fn config(&self) -> &SyncScheduleConfig {
        &self.config
    }

    /// Register a callback invoked whenever [`SyncRuntimeSnapshot`] changes.
    pub fn set_on_state_change(&self, callback: Option<StateChangeCallback>) {
        *self
            .shared
            .on_change
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = callback;
    }

    /// Told the bytes used and the quota whenever Hosted's quota turns away
    /// an asset the author adds ([`crate::quota_gate`]); called on the
    /// importing thread.
    pub fn set_on_asset_refused(&self, callback: Option<AssetRefusedCallback>) {
        *self
            .shared
            .on_asset_refused
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = callback;
    }

    /// Latest non-blocking health and progress snapshot.
    #[must_use]
    pub fn snapshot(&self) -> SyncRuntimeSnapshot {
        self.shared
            .snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Changes the queue and wakes the worker.
    fn wake(&self, change: impl FnOnce(&mut SharedQueue)) {
        let (lock, cvar) = &*self.queue;
        change(&mut lock.lock().unwrap_or_else(|e| e.into_inner()));
        cvar.notify_one();
    }

    /// Queues a command. A cycle under way gives way to it: what it leaves
    /// undone is done by the drain that follows, or by the next cycle.
    fn command(&self, command: WorkerCommand) {
        self.wake(|q| {
            if let Some(running) = &q.running {
                running.cancel();
            }
            q.commands.push_back(command);
        });
    }

    /// Waits for a drain for `limit`, then stops it: the worker lets go of
    /// the library either way.
    fn drained(
        &self,
        reply: &mpsc::Receiver<Result<SyncCycleReport, SyncError>>,
        limit: Duration,
    ) -> Result<SyncCycleReport, SyncError> {
        reply.recv_timeout(limit).unwrap_or_else(|_| {
            if let Some(draining) = &*self
                .shared
                .draining
                .lock()
                .unwrap_or_else(|e| e.into_inner())
            {
                draining.cancel();
            }
            let _ = reply.recv_timeout(LETTING_GO);
            Err(SyncError::Offline("the last upload ran out of time".into()))
        })
    }

    /// Reconfigure the attached library and session mode asynchronously.
    pub fn configure_async(&self, target: Option<SyncTarget>, mode: SyncSessionMode) {
        self.command(WorkerCommand::Configure {
            target,
            mode,
            reply: None,
        });
    }

    /// Reconfigure the attached library and session mode and wait until the
    /// worker has applied it (including draining any outgoing library/account).
    pub fn configure(&self, target: Option<SyncTarget>, mode: SyncSessionMode) {
        let (tx, rx) = mpsc::channel();
        self.command(WorkerCommand::Configure {
            target,
            mode,
            reply: Some(tx),
        });
        let _ = rx.recv_timeout(self.config.drain_timeout.saturating_mul(2));
    }

    /// Pause or resume automatic background sync cycles on behalf of the author.
    pub fn set_user_paused(&self, paused: bool) {
        self.command(WorkerCommand::SetUserPaused {
            paused,
            reply: None,
        });
    }

    /// Whether the App is in front. In the background it uploads what is
    /// waiting at once, stops listening for news and checks rarely; coming
    /// back it checks at once.
    pub fn set_foreground(&self, foreground: bool) {
        self.wake(|q| {
            if q.foreground != foreground {
                q.foreground = foreground;
                q.foreground_changed = true;
            }
            if !foreground {
                q.flush();
            }
        });
    }

    /// The device has a network again, or another one than before: what
    /// failed for want of one is tried now.
    pub fn network_is_back(&self) {
        self.wake(|q| q.network = true);
    }

    /// Upload local changes now instead of when the typing pauses (a book
    /// closes, say).
    pub fn flush_edits(&self) {
        self.wake(SharedQueue::flush);
    }

    /// Fetch the connected account's Hosted Sync storage usage and quota limits.
    pub fn fetch_usage(&self) -> Result<HostedUsage, SyncError> {
        let account = self
            .shared
            .account
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        match account {
            Some((client, token)) => client.fetch_usage(&token),
            None => Err(SyncError::Offline(format!(
                "Hosted Sync is not active ({})",
                self.snapshot().mode
            ))),
        }
    }

    /// Request an immediate retry (e.g. from the paper-corner hover card or
    /// notification bell Retry button) without blocking the UI thread.
    pub fn trigger_retry(&self) {
        self.wake(|q| q.manual_retry_requested = true);
    }

    /// Notify the runtime that an open document holder may have closed so a
    /// previously blocked remote `DocPurge` (`AlreadyOpen`) can retry promptly.
    pub fn notify_holder_released(&self) {
        self.wake(|q| q.holder_released = true);
    }

    /// Run one full sync cycle now and return its report or error.
    pub fn sync_now(&self) -> Result<SyncCycleReport, SyncError> {
        let (tx, rx) = mpsc::channel();
        self.wake(|q| q.commands.push_back(WorkerCommand::SyncNow { reply: tx }));
        rx.recv_timeout(self.config.drain_timeout.saturating_mul(3))
            .map_err(|_| SyncError::Interrupted("sync goes on in the background".into()))?
    }

    /// Runs one full cycle now, as the schedule would (a paused sync stays
    /// paused). `None` unless it brought this device and the account in step.
    pub fn settle(&self) -> Option<Settled> {
        let (tx, rx) = mpsc::channel();
        self.wake(|q| q.commands.push_back(WorkerCommand::Settle { reply: tx }));
        rx.recv_timeout(self.config.drain_timeout.saturating_mul(3))
            .ok()
            .flatten()
    }

    /// Drain pending local uploads while keeping the library attached (used
    /// right before `POST /api/auth/sign-out` revokes the current bearer
    /// token): waits as long as that takes, or until `wanted` is given up
    /// ([`Self::give_up_drain`]). Returns how many changes are left. With
    /// none, automatic sync pauses until the session reconfigures.
    pub fn drain_before_sign_out(&self, wanted: &CancelToken) -> usize {
        let (tx, rx) = mpsc::channel();
        self.command(WorkerCommand::DrainBeforeSignOut {
            wanted: wanted.clone(),
            reply: tx,
        });
        rx.recv().unwrap_or_default()
    }

    /// Nobody waits for the drain of `wanted` any more: it stops, and sync
    /// goes on as before.
    pub fn give_up_drain(&self, wanted: &CancelToken) {
        wanted.cancel();
        if let Some(draining) = &*self
            .shared
            .draining
            .lock()
            .unwrap_or_else(|e| e.into_inner())
        {
            draining.cancel();
        }
    }

    /// Freeze automatic background cycles and wait for any in-flight cycle to
    /// settle so final page/snapshot checkpoints can run without concurrent
    /// remote imports before [`Self::drain_and_detach`].
    pub fn pause_for_release(&self) {
        let (tx, rx) = mpsc::channel();
        self.command(WorkerCommand::PauseForRelease { reply: tx });
        let start = Instant::now();
        let _ = rx.recv_timeout(self.release_limit());
        *self
            .shared
            .paused_for
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = start.elapsed();
    }

    /// The longest a release waits for the pause and the last upload
    /// together, with what is left for a stopped upload to let go: the
    /// author has asked to leave.
    fn release_limit(&self) -> Duration {
        let limit = self.config.drain_timeout;
        limit - LETTING_GO.min(limit / 5)
    }

    /// Drain pending local uploads and detach the runtime's [`Library`] handle
    /// so `Workspace::try_shutdown()` / `Library::try_close()` can close cleanly.
    /// Paused, it uploads nothing.
    pub fn drain_and_detach(&self) -> Result<SyncCycleReport, SyncError> {
        let (tx, rx) = mpsc::channel();
        self.command(WorkerCommand::DrainAndDetach { reply: tx });
        let paused = std::mem::take(
            &mut *self
                .shared
                .paused_for
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        );
        self.drained(&rx, self.release_limit().saturating_sub(paused))
    }
}

impl Drop for SyncRuntime {
    fn drop(&mut self) {
        self.wake(|q| {
            q.shutdown = true;
            if let Some(running) = &q.running {
                running.cancel();
            }
        });
        if let Some(draining) = &*self
            .shared
            .draining
            .lock()
            .unwrap_or_else(|e| e.into_inner())
        {
            draining.cancel();
        }
        if let Some(worker) = self.worker.take()
            && worker.thread().id() != thread::current().id()
        {
            let _ = worker.join();
        }
    }
}

fn mark_local_dirty(
    queue: &Arc<(Mutex<SharedQueue>, Condvar)>,
    edit_debounce: Duration,
    max_debounce_wait: Duration,
) {
    let now = Instant::now();
    let (lock, cvar) = &**queue;
    let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
    if !q.flushed {
        let first = *q.local_dirty_first_at.get_or_insert(now);
        let max_deadline = first + max_debounce_wait;
        let candidate = now + edit_debounce;
        q.local_dirty_due_at = Some(candidate.min(max_deadline));
    }
    cvar.notify_one();
}

fn build_active_snapshot(active: &ActiveGeneration) -> SyncRuntimeSnapshot {
    let (pending_docs, pending_assets, pending_purges) = active
        .engine
        .pending_upload_counts(&active.library)
        .unwrap_or((0, 0, 0));
    let (set_aside, not_taken) = active
        .engine
        .set_aside_counts(&active.library)
        .unwrap_or_default();
    SyncRuntimeSnapshot {
        mode: "connected".into(),
        attached: true,
        health: active.engine.health_snapshot().clone(),
        cursor: active.engine.cursor(),
        completed_cycles: active.completed_cycles,
        consecutive_backoff_failures: active.backoff.failures(),
        last_sync_ok_ms: active.last_sync_ok_ms,
        last_report: active.last_report.clone(),
        pending_docs,
        pending_assets,
        pending_purges,
        blocked_on_open_doc: active.blocked_on_open_doc,
        set_aside,
        not_taken,
        user_paused: active.user_paused,
        pull: None,
        first_read_open: active.engine.first_read_open(),
    }
}

fn build_inactive_snapshot(
    mode: &SyncSessionMode,
    init_err: Option<&SyncError>,
) -> SyncRuntimeSnapshot {
    let mut tracker = SyncHealthTracker::new(mode.hosted_enabled());
    match mode {
        SyncSessionMode::LocalOnly | SyncSessionMode::SignedOut => {}
        SyncSessionMode::OfflineAccount { .. } => {
            tracker.set_offline(true);
        }
        SyncSessionMode::NeedsReauth { .. } => {
            tracker.set_reauth_required(true);
        }
        SyncSessionMode::Connected { .. } => {
            if let Some(err) = init_err {
                tracker.record_init_failure(err);
            }
        }
    }
    SyncRuntimeSnapshot {
        mode: mode.mode_name().to_owned(),
        health: tracker.snapshot().clone(),
        ..SyncRuntimeSnapshot::default()
    }
}

fn drain_outgoing_generation(
    active: &mut ActiveGeneration,
    shared: &SharedState,
    wanted: Option<&CancelToken>,
) -> Result<SyncCycleReport, SyncError> {
    let nothing = SyncCycleReport {
        cursor: active.engine.cursor(),
        ..SyncCycleReport::default()
    };
    // Paused, only an upload the author asks for (传完再退出) goes: what is
    // not up yet stays here.
    if active.drained_for_signout || (active.user_paused && wanted.is_none()) {
        return Ok(nothing);
    }
    active.keep_house();
    let has_pending = active
        .engine
        .has_pending_uploads(&active.library)
        .unwrap_or(false);
    if !has_pending {
        return Ok(nothing);
    }
    let start_ms = current_time_ms();
    active.engine.health_mut().begin_cycle(None, start_ms);
    active.engine.health_mut().carries(start_ms);
    shared.publish(build_active_snapshot(active));

    *shared.draining.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(active.engine.cancel_handle());
    // Given up before the handle was there to stop it.
    let given_up = wanted.map_or(Ok(()), CancelToken::check);
    let res = given_up.and_then(|()| {
        active
            .engine
            .drain_local_changes(&active.library, &active.access_token)
    });
    *shared.draining.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if let Ok(rep) = &res {
        active.last_sync_ok_ms = Some(current_time_ms());
        active.last_report = Some(rep.clone());
    }
    shared.publish(build_active_snapshot(active));
    res
}

enum NextStep {
    Quit,
    Command(WorkerCommand),
    RunCycle {
        manual: bool,
    },
    /// Say how much waits: paused, no cycle does.
    Count,
    /// Look at the files of an attachment about to be shown.
    Look {
        asset: String,
    },
}

/// Waits for the next thing to do. A cycle it decides on is `running` before
/// the queue is free again, so that a command never misses it.
fn next_step(
    queue: &(Mutex<SharedQueue>, Condvar),
    active: &mut Option<ActiveGeneration>,
    listener: &Listener,
    config: &SyncScheduleConfig,
) -> NextStep {
    let (lock, cvar) = queue;
    let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
    q.running = None;
    loop {
        if q.shutdown {
            return NextStep::Quit;
        }
        if let Some(cmd) = q.commands.pop_front() {
            if let Some(generation) = active {
                generation.engine.cancel_handle().reset();
            }
            if matches!(
                cmd,
                WorkerCommand::SyncNow { .. } | WorkerCommand::Settle { .. }
            ) {
                q.take_edits();
                q.running = active.as_ref().map(|g| g.engine.cancel_handle());
            }
            return NextStep::Command(cmd);
        }
        // One at a time: a command goes between two of them.
        if active.as_ref().is_some_and(ActiveGeneration::automatic)
            && let Some(asset) = q.shown.pop_first()
        {
            return NextStep::Look { asset };
        }
        let manual = std::mem::take(&mut q.manual_retry_requested);
        let released = std::mem::take(&mut q.holder_released);
        let news = std::mem::take(&mut q.news);
        let foreground = q.foreground;
        // In front again there may well be a network too: what is left of
        // the wait for one is not sat out.
        if (std::mem::take(&mut q.network) || (q.foreground_changed && foreground))
            && let Some(generation) = active
            && generation.engine.health_snapshot().offline
        {
            generation.backoff.reset();
            generation.next_retry_at = None;
            generation.immediate_due = true;
        }
        if std::mem::take(&mut q.foreground_changed)
            && let Some(generation) = active
        {
            generation.next_periodic_at = Instant::now()
                + if foreground {
                    Duration::ZERO
                } else {
                    config.background_interval
                };
        }
        listener.set_line(
            active
                .as_ref()
                .filter(|g| foreground && g.automatic())
                .and_then(ActiveGeneration::line),
        );

        let now = Instant::now();
        let mut wake_at: Option<Instant> = None;
        let mut run = None;
        if let Some(generation) = active {
            if manual && !generation.paused_for_release {
                run = Some(true);
            }
            if generation.automatic() && run.is_none() {
                if released && generation.blocked_on_open_doc {
                    generation.next_retry_at = None;
                    generation.immediate_due = true;
                }
                // After a failure nothing but time brings the next try:
                // neither edits nor news make a service well.
                let due = generation.next_retry_at.unwrap_or_else(|| {
                    let edits = q.local_dirty_due_at.unwrap_or(generation.next_periodic_at);
                    if news {
                        now
                    } else {
                        edits.min(generation.next_periodic_at)
                    }
                });
                if generation.immediate_due || now >= due {
                    run = Some(false);
                } else {
                    wake_at = Some(due);
                }
            }
            if generation.user_paused
                && run.is_none()
                && let Some(at) = q.local_dirty_due_at
            {
                if now >= at {
                    q.take_edits();
                    return NextStep::Count;
                }
                wake_at = Some(at);
            }
            if let Some(manual) = run {
                generation.engine.cancel_handle().reset();
                q.take_edits();
                q.running = Some(generation.engine.cancel_handle());
                return NextStep::RunCycle { manual };
            }
        }
        q = match wake_at {
            Some(at) => {
                cvar.wait_timeout(q, at.saturating_duration_since(now))
                    .unwrap_or_else(|e| e.into_inner())
                    .0
            }
            None => cvar.wait(q).unwrap_or_else(|e| e.into_inner()),
        };
    }
}

fn worker_loop(
    config: SyncScheduleConfig,
    queue: Arc<(Mutex<SharedQueue>, Condvar)>,
    shared: Arc<SharedState>,
) {
    let worker_tid: ThreadId = thread::current().id();
    let mut current_mode = SyncSessionMode::LocalOnly;
    let mut active: Option<ActiveGeneration> = None;
    let listener = {
        let queue = Arc::downgrade(&queue);
        let news = move || {
            if let Some(queue) = queue.upgrade() {
                queue.0.lock().unwrap_or_else(|e| e.into_inner()).news = true;
                queue.1.notify_one();
            }
        };
        let backoff = Backoff::new(config.initial_backoff, config.max_backoff);
        Listener::start(news, backoff)
    };

    loop {
        match next_step(&queue, &mut active, &listener, &config) {
            NextStep::Quit => {
                shared.set_account(None);
                drop(active.take());
                break;
            }
            NextStep::Command(WorkerCommand::Configure {
                target,
                mode,
                reply,
            }) => {
                // Check if this is an in-place update to the exact same open
                // `(target_id, library_root, base_url, user_id)`.
                let same_generation = match (&active, &target, &mode) {
                    (
                        Some(generation),
                        Some(t),
                        SyncSessionMode::Connected {
                            base_url,
                            user_id,
                            library_root,
                            ..
                        },
                    ) => {
                        generation.target_id == t.id
                            && generation.library_root == *library_root
                            && generation.base_url == *base_url
                            && generation.user_id == *user_id
                    }
                    _ => false,
                };

                if same_generation {
                    if let (Some(generation), SyncSessionMode::Connected { access_token, .. }) =
                        (active.as_mut(), &mode)
                    {
                        generation.paused_for_release = false;
                        if generation.access_token != *access_token {
                            generation.access_token = access_token.clone();
                            if let Some(gate) = &generation.quota_gate {
                                gate.set_access_token(access_token);
                            }
                            generation.paused_for_action = false;
                            generation.drained_for_signout = false;
                            generation.engine.health_mut().set_reauth_required(false);
                            generation.backoff.reset();
                            generation.next_retry_at = None;
                            generation.immediate_due = true;
                            shared.set_account(Some(generation));
                            shared.publish(build_active_snapshot(generation));
                        }
                    }
                    // Drop duplicate `target` after replying if any.
                    drop(target);
                    if let Some(tx) = reply {
                        let _ = tx.send(());
                    }
                    continue;
                }

                // Different library, different user, or leaving `Connected`:
                // drain the outgoing generation with its OWN credentials first,
                // then drop its Library handle before attaching the next one.
                if let Some(mut outgoing) = active.take() {
                    listener.set_line(None);
                    let _ = drain_outgoing_generation(&mut outgoing, &shared, None);
                    shared.set_account(None);
                    drop(outgoing);
                }
                {
                    let mut q = lock_queue(&queue);
                    q.take_edits();
                    q.shown.clear();
                }

                current_mode = mode.clone();
                match (target, mode) {
                    (
                        Some(target),
                        SyncSessionMode::Connected {
                            base_url,
                            user_id,
                            access_token,
                            library_root,
                        },
                    ) => match target.engine(&base_url) {
                        Ok(mut engine) => {
                            engine.set_pull_progress(Some(pull_progress_hook(&shared)));
                            engine.health_mut().set_paused(target.paused);

                            let queue_for_sub = Arc::clone(&queue);
                            let debounce = config.edit_debounce;
                            let max_wait = config.max_debounce_wait;
                            let sub = target.library.subscribe(move |event| {
                                if thread::current().id() == worker_tid {
                                    return;
                                }
                                match event {
                                    StoreEvent::Doc(doc_ev) => {
                                        if doc_ev.origin != Origin::Sync {
                                            mark_local_dirty(&queue_for_sub, debounce, max_wait);
                                        }
                                    }
                                    StoreEvent::Local(change) => {
                                        if matches!(
                                            change.table.as_str(),
                                            "doc"
                                                | "asset"
                                                | "purged_doc"
                                                | "purged_book"
                                                | "purged_asset"
                                                | dr_store::local_book::TABLE
                                        ) {
                                            mark_local_dirty(&queue_for_sub, debounce, max_wait);
                                        }
                                    }
                                }
                            });

                            let quota_gate = match QuotaGate::new(&base_url, &access_token) {
                                Ok(gate) => Some(Arc::new(gate)),
                                Err(e) => {
                                    log::warn!("sync: no quota gate: {e}");
                                    None
                                }
                            };
                            if let Some(gate) = &quota_gate {
                                target.library.set_asset_gate(Some(
                                    gate.gate(Some(asset_refused_relay(&shared))),
                                ));
                            }
                            let queue_for_watch = Arc::clone(&queue);
                            target.library.set_asset_watch(Some(Arc::new(move |asset| {
                                let mut q = lock_queue(&queue_for_watch);
                                if q.shown.insert(asset.to_owned()) {
                                    queue_for_watch.1.notify_one();
                                }
                            })));
                            let generation = ActiveGeneration {
                                target_id: target.id,
                                library: target.library,
                                library_root,
                                base_url,
                                user_id,
                                access_token,
                                engine,
                                quota_gate,
                                _subscription: sub,
                                housekeeping: target.housekeeping,
                                paused_for_action: false,
                                paused_for_release: false,
                                user_paused: target.paused,
                                drained_for_signout: false,
                                blocked_on_open_doc: false,
                                completed_cycles: 0,
                                backoff: Backoff::new(config.initial_backoff, config.max_backoff),
                                last_sync_ok_ms: None,
                                last_report: None,
                                immediate_due: true,
                                next_periodic_at: Instant::now() + config.periodic_interval,
                                next_retry_at: None,
                            };
                            shared.set_account(Some(&generation));
                            shared.publish(build_active_snapshot(&generation));
                            active = Some(generation);
                        }
                        Err(err) => {
                            drop(target);
                            shared.publish(build_inactive_snapshot(&current_mode, Some(&err)));
                        }
                    },
                    (unused_target, non_connected) => {
                        let mut snapshot = build_inactive_snapshot(&non_connected, None);
                        // An account's library is open and cannot sync now.
                        if let Some(target) = &unused_target
                            && non_connected.hosted_enabled()
                        {
                            snapshot.first_read_open =
                                crate::first_read_open(&target.library).unwrap_or(false);
                        }
                        drop(unused_target);
                        shared.publish(snapshot);
                    }
                }

                if let Some(tx) = reply {
                    let _ = tx.send(());
                }
            }
            NextStep::Command(WorkerCommand::SetUserPaused { paused, reply }) => {
                if let Some(generation) = active.as_mut() {
                    generation.user_paused = paused;
                    generation.engine.health_mut().set_paused(paused);
                    if !paused {
                        generation.immediate_due = true;
                        // Signing out was given up meanwhile.
                        if std::mem::take(&mut generation.drained_for_signout) {
                            generation.paused_for_action = false;
                        }
                    }
                    shared.publish(build_active_snapshot(generation));
                }
                if let Some(tx) = reply {
                    let _ = tx.send(());
                }
            }
            NextStep::Command(WorkerCommand::PauseForRelease { reply }) => {
                if let Some(generation) = active.as_mut() {
                    generation.paused_for_release = true;
                }
                let _ = reply.send(());
            }
            NextStep::Command(WorkerCommand::DrainBeforeSignOut { wanted, reply }) => {
                let mut left = 0;
                if let Some(generation) = active.as_mut() {
                    listener.set_line(None);
                    if let Err(e) = drain_outgoing_generation(generation, &shared, Some(&wanted)) {
                        log::warn!("the upload before signing out did not finish: {e}");
                    }
                    let (docs, assets, purges) = generation
                        .engine
                        .pending_upload_counts(&generation.library)
                        .unwrap_or_default();
                    left = docs + assets + purges;
                    if left == 0 {
                        generation.paused_for_action = true;
                        generation.drained_for_signout = true;
                    }
                }
                let _ = reply.send(left);
            }
            NextStep::Command(WorkerCommand::DrainAndDetach { reply }) => {
                let res = if let Some(mut outgoing) = active.take() {
                    listener.set_line(None);
                    let r = drain_outgoing_generation(&mut outgoing, &shared, None);
                    shared.set_account(None);
                    drop(outgoing);
                    r
                } else {
                    Ok(SyncCycleReport::default())
                };
                lock_queue(&queue).take_edits();
                shared.publish(build_inactive_snapshot(&current_mode, None));
                let _ = reply.send(res);
            }
            NextStep::Command(WorkerCommand::SyncNow { reply }) => {
                let res = if let Some(generation) = active.as_mut() {
                    listener.set_busy(true);
                    let r = run_generation_cycle(generation, true, &config, &queue, &shared);
                    listener.set_line(generation.line());
                    listener.set_busy(false);
                    r
                } else {
                    Err(SyncError::Offline(format!(
                        "Hosted Sync is not active ({})",
                        current_mode.mode_name()
                    )))
                };
                let _ = reply.send(res);
            }
            NextStep::Command(WorkerCommand::Settle { reply }) => {
                let settled = active.as_mut().filter(|g| g.automatic()).and_then(|g| {
                    listener.set_busy(true);
                    let done = run_generation_cycle(g, false, &config, &queue, &shared).ok();
                    listener.set_line(g.line());
                    listener.set_busy(false);
                    done.map(|_| Settled {
                        service_ms: g.engine.client().service_ms(),
                    })
                });
                let _ = reply.send(settled);
            }
            NextStep::Count => {
                if let Some(generation) = active.as_ref() {
                    shared.publish(build_active_snapshot(generation));
                }
            }
            NextStep::Look { asset } => {
                let Some(generation) = active.as_mut() else {
                    continue;
                };
                match generation.engine.check_shown(&generation.library, &asset) {
                    // After a failure the next try brings it.
                    Ok(true) => generation.immediate_due |= generation.next_retry_at.is_none(),
                    Ok(false) => {}
                    Err(e) => log::warn!("sync: {asset} was not looked at: {e}"),
                }
            }
            NextStep::RunCycle { manual } => {
                if let Some(generation) = active.as_mut() {
                    listener.set_busy(true);
                    let _ = run_generation_cycle(generation, manual, &config, &queue, &shared);
                    listener.set_line(generation.line());
                    listener.set_busy(false);
                }
            }
        }
    }
}

fn lock_queue(queue: &(Mutex<SharedQueue>, Condvar)) -> std::sync::MutexGuard<'_, SharedQueue> {
    queue.0.lock().unwrap_or_else(|e| e.into_inner())
}

/// Publishes a pull's progress into the snapshot: its first and last step,
/// and in between at most every [`PULL_PROGRESS_EVERY`].
fn pull_progress_hook(shared: &Arc<SharedState>) -> PullProgressHook {
    let shared = Arc::downgrade(shared);
    let last = Mutex::new(None::<Instant>);
    Arc::new(move |pull: PullProgress| {
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let now = Instant::now();
        {
            let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
            let edge = pull.done_records == 0 || pull.done_records >= pull.total_records;
            if !edge && last.is_some_and(|at| now.duration_since(at) < PULL_PROGRESS_EVERY) {
                return;
            }
            *last = Some(now);
        }
        shared.publish_pull(pull);
    })
}

fn run_generation_cycle(
    generation: &mut ActiveGeneration,
    manual: bool,
    config: &SyncScheduleConfig,
    queue: &Arc<(Mutex<SharedQueue>, Condvar)>,
    shared: &SharedState,
) -> Result<SyncCycleReport, SyncError> {
    generation.immediate_due = false;
    if manual {
        generation.paused_for_action = false;
        // A sign-out that was given up (its upload had paused the
        // generation): live again, so a later sign-out uploads anew.
        generation.drained_for_signout = false;
        generation.user_paused = false;
        let health = generation.engine.health_mut();
        health.set_paused(false);
        health.set_reauth_required(false);
        health.set_quota_exceeded(false);
        health.set_stopped(false);
    }

    generation.keep_house();
    let start_ms = current_time_ms();
    generation.engine.health_mut().begin_cycle(None, start_ms);
    if generation
        .engine
        .wants_another_cycle(&generation.library)
        .unwrap_or(false)
    {
        generation.engine.health_mut().carries(start_ms);
    }
    shared.publish(build_active_snapshot(generation));

    let result = if manual {
        generation
            .engine
            .sync_once(&generation.library, &generation.access_token)
    } else {
        generation
            .engine
            .sync_scheduled(&generation.library, &generation.access_token)
    };
    let foreground = lock_queue(queue).foreground;
    generation.next_periodic_at = Instant::now()
        + if foreground {
            config.periodic_interval
        } else {
            config.background_interval
        };
    let report = generation.engine.last_report().clone();
    if report.downloaded_docs > 0 || report.applied_purges > 0 {
        generation.keep_house();
    }
    generation.blocked_on_open_doc = report.blocked_on_open_doc;

    match &result {
        // A command came first; what is left is done after it.
        Err(SyncError::Cancelled) => generation.immediate_due = true,
        Err(err) if err.is_unauthorized() || err.stops_sync() => {
            generation.paused_for_action = true;
            generation.next_retry_at = None;
        }
        // The documents are in order; the attachments have their own time.
        Err(_) if generation.engine.docs_in_order() => {
            generation.backoff.next(None);
            generation.next_retry_at = None;
        }
        Err(err) => {
            let wait = generation.backoff.next(err.retry_after());
            generation.next_retry_at = Some(Instant::now() + wait);
        }
        Ok(_) => {
            generation.completed_cycles = generation.completed_cycles.saturating_add(1);
            generation.backoff.reset();
            generation.next_retry_at = None;
            generation.paused_for_action = false;
            generation.last_sync_ok_ms = Some(current_time_ms());
            generation.last_report = Some(report);
        }
    }
    // If new local uploads remain (e.g. a new genesis doc registered
    // externally or an edit landed mid-cycle), coalesce into one debounced
    // follow-up cycle.
    if generation.next_retry_at.is_none()
        && generation
            .engine
            .wants_another_cycle(&generation.library)
            .unwrap_or(false)
    {
        mark_local_dirty(queue, config.edit_debounce, config.max_debounce_wait);
    }

    shared.publish(build_active_snapshot(generation));
    result
}

fn current_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

struct WorkspaceSyncController {
    runtime: Weak<SyncRuntime>,
}

impl SyncController for WorkspaceSyncController {
    fn status(&self) -> SyncStatusSnapshot {
        let Some(rt) = self.runtime.upgrade() else {
            return SyncStatusSnapshot::default();
        };
        let snap = rt.snapshot();
        SyncStatusSnapshot {
            mode: snap.mode,
            hosted_enabled: snap.health.hosted_enabled,
            paused: snap.health.paused,
            offline: snap.health.offline,
            reauth_required: snap.health.reauth_required,
            quota_exceeded: snap.health.quota_exceeded,
            busy: snap.health.library_busy,
            cursor: snap.cursor,
            completed_cycles: snap.completed_cycles,
            consecutive_failures: snap.health.library_failed_cycles,
            last_sync_ok_ms: snap.last_sync_ok_ms,
            last_error: snap.health.last_error,
            pending_docs: snap.pending_docs,
            pending_assets: snap.pending_assets,
            pending_purges: snap.pending_purges,
            blocked_on_open_doc: snap.blocked_on_open_doc,
        }
    }

    fn sync_now(&self) -> dr_workspace::Result<SyncNowOutput> {
        let Some(rt) = self.runtime.upgrade() else {
            return Err(WsError::Conflict("sync runtime is not running".into()));
        };
        let report = rt
            .sync_now()
            .map_err(|e| WsError::Conflict(e.to_string()))?;
        Ok(SyncNowOutput {
            uploaded_docs: report.uploaded_docs,
            uploaded_assets: report.uploaded_assets,
            uploaded_purges: report.uploaded_purges,
            downloaded_docs: report.downloaded_docs,
            downloaded_assets: report.downloaded_assets,
            applied_purges: report.applied_purges,
            cursor: report.cursor,
        })
    }

    fn settle(&self) -> Option<Settled> {
        self.runtime.upgrade()?.settle()
    }
}

/// Build a [`SyncTarget`] that works through `ws` (what it only keeps cached
/// is let go before a remote purge, merged content is repaired, a purged
/// book's journal and gates go) and attach `runtime` as `ws`'s
/// [`SyncController`] (`sync.status` / `sync.now`).
#[must_use]
pub fn attach_workspace_target(ws: &Workspace, runtime: &Arc<SyncRuntime>) -> SyncTarget {
    ws.set_sync_controller(Some(Arc::new(WorkspaceSyncController {
        runtime: Arc::downgrade(runtime),
    })));
    let mut target = SyncTarget::new(ws.library().clone());
    target.workspace = Some(ws.downgrade());
    target
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_logged_by_its_code_when_it_starts_changes_and_ends() {
        let offline = Some("sync.offline");
        let unavailable = Some("sync.http-503");
        let said = |before, now| failure_changed(before, now).map(|(_, said)| said);
        assert_eq!(said(None, None), None);
        assert_eq!(said(None, offline).unwrap(), "sync: failing: sync.offline");
        assert_eq!(said(offline, offline), None);
        assert_eq!(
            said(offline, unavailable).unwrap(),
            "sync: failing: sync.http-503"
        );
        assert_eq!(said(unavailable, None).unwrap(), "sync: working again");
    }

    /// Back on the net, a long first download is not said to be offline
    /// until its cycle ends, nor to fail for what failed without a net.
    #[test]
    fn what_comes_down_says_the_service_can_be_reached() {
        let runtime = SyncRuntime::start(SyncScheduleConfig::default());
        let comes_down = |offline| {
            {
                let health = &mut runtime.shared.snapshot.lock().unwrap().health;
                health.hosted_enabled = true;
                health.offline = offline;
                health.library_failed_cycles = 5;
                health.library_failing_since_ms = Some(1);
            }
            pull_progress_hook(&runtime.shared)(PullProgress {
                total_records: 3,
                total_bytes: 300,
                ..PullProgress::default()
            });
            let now = runtime.snapshot();
            assert!(!now.health.offline);
            assert_eq!(now.pull.map(|p| p.total_bytes), Some(300));
            crate::health::sync_library_corner_for(&now.health, 2)
        };
        assert_eq!(comes_down(true), None);
        // What the service itself failed at is not forgotten.
        assert_eq!(
            comes_down(false),
            Some(crate::SyncCornerState::Problem(crate::SyncProblem::Failing))
        );
    }
}
