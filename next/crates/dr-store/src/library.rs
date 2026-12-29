//! The library: database connections, the single-owner lock, the epoch and
//! per-document peer ids (rotated automatically when the library has moved
//! or an older copy was put back), loading and copying documents, the
//! registry of open document holders, the event bus, sync state, activity
//! and Agent settlements.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use loro::{ExportMode, Frontiers, LoroDoc, VersionVector};
use rusqlite::{Connection, OptionalExtension, params};

use crate::catch_up::CatchUp;
use crate::error::{Result, StoreError};
use crate::events::{
    self, LibrarySubscription, LocalChange, LocalChangeKind, SharedBus, StoreEvent,
};
use crate::file_io::{durable_replace_file, sync_file, temporary_sibling};
use crate::history::{self, ChangeSummary};
use crate::holder::{self, Closing, DocHandle, Holder, ImportedBatch, Shared};
use crate::identity::Device;
use crate::index::{DeriveInput, DerivedUpdate, Deriver, DocIndex};
use crate::migrate::{self, Durability, MIGRATIONS, Migration, MigrationFault, OpenReport};
use crate::origin::Origin;
use crate::{now_ms, random_peer_id, random_u64};

/// Where [`Library::set_aside`] keeps a library a restore replaced, under
/// `safety-snapshots/`.
pub const SET_ASIDE_DIR: &str = "set-aside";

/// Between a library folder's name and the time in the name
/// [`Library::move_aside`] gives it.
pub const MOVED_ASIDE: &str = "-set-aside-";

/// When a document holder writes a fresh snapshot. A holder compacts once it
/// has been idle for `idle` with at least `max_updates` updates or
/// `max_bytes` of updates since the last snapshot, and when it closes with
/// at least `on_close_min_updates`.
#[derive(Clone, Debug)]
pub struct CompactionPolicy {
    pub max_updates: usize,
    pub max_bytes: usize,
    pub idle: Duration,
    pub on_close_min_updates: usize,
}

impl Default for CompactionPolicy {
    /// Measured with F2's first benchmark (now `dr-testkit`'s store bench,
    /// docs/rust-rewrite/acceptance/f8-m1-store-bench.json):
    /// each keystroke-sized update left on top of a 20 000-character
    /// chapter's snapshot adds about 6.5 µs to opening it, and compacting a
    /// few hundred costs about a millisecond. 200 keeps an open under ~1.5 ms.
    fn default() -> Self {
        Self {
            max_updates: 200,
            max_bytes: 1 << 20,
            idle: Duration::from_millis(750),
            on_close_min_updates: 50,
        }
    }
}

pub type ConfigureDoc = Arc<dyn Fn(&LoroDoc) + Send + Sync>;
/// An application schema guard for incoming Loro updates, run against the
/// settled document before an import changes it, with everything about to be
/// imported at once (a check of the merged document then costs one copy of
/// it, however many updates arrived). When it refuses several, the store asks
/// again with fewer to find the one to leave out.
///
/// [`StoreError::MissingDependencies`] holds updates back rather than
/// refusing them.
pub type ValidateImport = Arc<dyn Fn(&str, &LoroDoc, &[&[u8]]) -> Result<()> + Send + Sync>;

#[derive(Clone)]
pub struct LibraryOptions {
    /// The build opening the library. Names the safety snapshot directory;
    /// a change of version takes a safety snapshot even with no migration.
    pub app_version: String,
    pub durability: Durability,
    pub compaction: CompactionPolicy,
    /// Runs on every `LoroDoc` the store creates (to load, copy or create a
    /// document) before anything is imported: dr-doc's style configuration
    /// (loro-schema.md). The store itself turns on timestamps.
    pub configure_doc: Option<ConfigureDoc>,
    /// Application-owned document invariants for incoming updates. The
    /// store remains schema-neutral; validation must not mutate the live
    /// document or call back into the library. Rejection imports nothing.
    pub validate_import: Option<ValidateImport>,
    /// This device (identity and library watermarks, outside the library).
    /// With it the library notices when it was moved to another device or
    /// replaced by an older copy, and starts a new epoch. Tests may omit it.
    pub device: Option<Device>,
    /// Computes derived indexes from Loro changes (dr-doc + dr-text).
    pub deriver: Option<Arc<dyn Deriver>>,
    /// How long a holder waits after its last job before deriving the index
    /// (default 150 ms: a derivation after a keystroke takes about 0.2 ms, so
    /// search and outline can follow closely). Compaction waits
    /// `compaction.idle`.
    pub derive_idle: Duration,
    /// Rebuild, in the background, the derived index of every document whose
    /// head is beyond its `indexed_seq` when the library opens (needs a
    /// deriver).
    pub rebuild_indexes_on_open: bool,
    /// The background rebuild writes a document's index only after nobody
    /// else has written for this long (default 500 ms), and never while
    /// anyone waits to: the author's keystrokes do not queue behind it.
    pub background_quiet: Duration,
    /// Test hook: fail or pause a migration at a stage.
    #[doc(hidden)]
    pub migration_fault: Option<MigrationFault>,
    /// Test hook: hold every compaction transaction open this long between
    /// writing the snapshot and deleting the covered updates.
    #[doc(hidden)]
    pub compaction_pause: Option<Duration>,
    /// Test hook: fail this many update appends (as a full disk would).
    #[doc(hidden)]
    pub append_faults: Option<Arc<std::sync::atomic::AtomicUsize>>,
    /// Test hook: pause inside each update transaction after its Loro row
    /// and before its settlement. Crash tests kill the process here.
    #[doc(hidden)]
    pub append_pause: Option<Duration>,
    /// Test hook: mark the same midpoint before `append_pause`. Must not
    /// read or write this library (the writer transaction is held).
    #[doc(hidden)]
    pub append_checkpoint: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl LibraryOptions {
    pub fn new(app_version: impl Into<String>) -> Self {
        Self {
            app_version: app_version.into(),
            durability: Durability::Normal,
            compaction: CompactionPolicy::default(),
            configure_doc: None,
            validate_import: None,
            device: None,
            deriver: None,
            derive_idle: Duration::from_millis(150),
            rebuild_indexes_on_open: true,
            background_quiet: Duration::from_millis(500),
            migration_fault: None,
            compaction_pause: None,
            append_faults: None,
            append_pause: None,
            append_checkpoint: None,
        }
    }
}

impl std::fmt::Debug for LibraryOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryOptions")
            .field("app_version", &self.app_version)
            .field("durability", &self.durability)
            .field("compaction", &self.compaction)
            .field("configure_doc", &self.configure_doc.is_some())
            .field("validate_import", &self.validate_import.is_some())
            .field("device", &self.device)
            .field("deriver", &self.deriver.is_some())
            .finish_non_exhaustive()
    }
}

/// The files of a library directory.
#[derive(Clone, Debug)]
pub struct LibraryPaths {
    pub root: PathBuf,
    pub db: PathBuf,
    pub lock: PathBuf,
    pub assets: PathBuf,
    pub safety_snapshots: PathBuf,
}

impl LibraryPaths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            db: root.join("library.sqlite"),
            lock: root.join("library.lock"),
            assets: root.join("assets"),
            safety_snapshots: root.join("safety-snapshots"),
            root,
        }
    }
}

/// How to open a document.
pub enum OpenDoc<'a> {
    /// It must already be stored.
    Existing,
    /// Open it, or create it when nothing is stored: `genesis` writes the
    /// document's deterministic first change on a fresh, configured doc
    /// (dr-doc sets its genesis peer and timestamp 0). It is appended with
    /// origin `genesis`, then the device peer takes over.
    CreateIfMissing {
        kind: &'a str,
        book_id: Option<&'a str>,
        genesis: &'a dyn Fn(&LoroDoc),
    },
}

/// A stored document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocInfo {
    pub doc_id: String,
    pub kind: String,
    pub book_id: Option<String>,
}

/// What loading a document read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoadStats {
    /// `upto_seq` of the snapshot (0 when there is none).
    pub snapshot_seq: i64,
    pub snapshot_bytes: usize,
    /// Updates imported on top of the snapshot.
    pub updates: usize,
    pub update_bytes: usize,
    /// The highest sequence number stored for the document.
    pub last_seq: i64,
}

/// One row of a document's update log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredUpdate {
    pub seq: i64,
    pub origin: String,
    pub ts: i64,
    pub bytes: Vec<u8>,
}

/// [`Library::try_close`] refused: why, and the library back.
pub struct CloseRefused {
    pub error: StoreError,
    pub library: Library,
}

impl std::fmt::Debug for CloseRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloseRefused")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Display for CloseRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "closing the library was refused: {}", self.error)
    }
}

impl std::error::Error for CloseRefused {}

/// A write transaction on a module's local-only tables
/// ([`Library::local_write`]). Derefs to the SQLite transaction.
pub struct LocalTx<'a> {
    tx: rusqlite::Transaction<'a>,
    changes: Vec<LocalChange>,
}

impl LocalTx<'_> {
    /// Announce `change` once the transaction commits.
    pub fn changed(&mut self, change: LocalChange) {
        self.changes.push(change);
    }
}

impl<'a> std::ops::Deref for LocalTx<'a> {
    type Target = rusqlite::Transaction<'a>;
    fn deref(&self) -> &Self::Target {
        &self.tx
    }
}

/// The latest stored state of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocHead {
    pub seq: i64,
    pub vv: VersionVector,
    pub frontiers: Frontiers,
    pub ts: i64,
}

/// Recent changes to one document, read from its Loro changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocActivity {
    pub doc_id: String,
    pub changes: Vec<ChangeSummary>,
}

/// One Agent write's settlement record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settlement {
    pub id: i64,
    pub session: String,
    pub turn: String,
    pub call: String,
    pub doc_id: String,
    pub seq: i64,
    pub before: Frontiers,
    pub after: Frontiers,
    pub summary: String,
    pub ts: i64,
}

/// Why an epoch was started at open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EpochChange {
    /// Another device opened the library last (copied or moved).
    OtherDevice,
    /// The library is behind what this device has seen of it (an older copy
    /// was put back).
    OlderCopy,
    /// The library's file is not the one that was last open here: a copy
    /// stands in its place, or in another folder. When everything the app
    /// keeps was copied together (a backup of the whole data folder put
    /// back, two copies in use), the device's own record of the library is
    /// as old as the library, and only the file tells.
    OtherFile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompactStats {
    pub upto_seq: i64,
    pub snapshot_bytes: usize,
    pub deleted_updates: usize,
}

/// What a background reindex did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reindexed {
    Written,
    Unchanged,
    /// Not a quiet moment when it came to writing: try again.
    Deferred,
}

pub(crate) enum Slot {
    Opening,
    Open(Weak<Shared>),
}

impl Slot {
    /// True while a caller holds a handle or a holder is still starting;
    /// false once the last handle was dropped and the holder is only
    /// finishing its close work on its own thread.
    fn is_live(&self) -> bool {
        match self {
            Self::Opening => true,
            Self::Open(weak) => weak.strong_count() > 0,
        }
    }
}

/// Who else writes: every writer but the background rebuild counts, from
/// the moment it asks for the connection until it lets go.
pub(crate) struct Foreground {
    /// Asking for the connection or holding it.
    pending: AtomicUsize,
    /// When the last one let go, in nanoseconds since `clock`.
    last_ns: AtomicU64,
    clock: Instant,
}

impl Foreground {
    fn new() -> Self {
        Self {
            pending: AtomicUsize::new(0),
            last_ns: AtomicU64::new(0),
            clock: Instant::now(),
        }
    }

    /// How long nobody has written; `None` while someone is.
    fn quiet_for(&self) -> Option<Duration> {
        if self.pending.load(Ordering::SeqCst) > 0 {
            return None;
        }
        let last = Duration::from_nanos(self.last_ns.load(Ordering::SeqCst));
        Some(self.clock.elapsed().saturating_sub(last))
    }
}

/// Another program that has the library's write lock (a tool that looks into
/// the database, a backup): how long the writer waits for it.
pub(crate) struct Outside {
    clock: Instant,
    /// When a write was last turned away, in nanoseconds since `clock`.
    last_ns: AtomicU64,
    /// How long the write under way waits.
    patience_ns: AtomicU64,
}

impl Outside {
    /// How long a write waits before it fails.
    const PATIENCE: Duration = Duration::from_secs(5);
    /// Between two tries.
    const PAUSE: Duration = Duration::from_millis(10);

    fn new() -> Arc<Self> {
        Arc::new(Self {
            clock: Instant::now(),
            last_ns: AtomicU64::new(0),
            patience_ns: AtomicU64::new(Self::PATIENCE.as_nanos() as u64),
        })
    }

    /// Has `writer` wait as long as [`Writer`] says.
    fn watch(self: &Arc<Self>, writer: &mut Connection) -> Result<()> {
        let outside = self.clone();
        let mut since = Instant::now();
        writer.busy_handler(Some(move |tries: i32| {
            if tries == 0 {
                since = Instant::now();
            }
            let now = outside.clock.elapsed().as_nanos() as u64;
            outside.last_ns.store(now.max(1), Ordering::SeqCst);
            let patience = Duration::from_nanos(outside.patience_ns.load(Ordering::SeqCst));
            if since.elapsed() >= patience {
                return false;
            }
            std::thread::sleep(Self::PAUSE);
            true
        }))?;
        Ok(())
    }

    /// Whether a write of this process is waiting for another program now.
    fn holds(&self) -> bool {
        let last = self.last_ns.load(Ordering::SeqCst);
        last > 0
            && self
                .clock
                .elapsed()
                .saturating_sub(Duration::from_nanos(last))
                < Self::PAUSE * 10
    }
}

/// The writer connection, held. Dropping it lets go; a foreground writer's
/// drop also records when.
pub(crate) struct Writer<'a> {
    guard: MutexGuard<'a, Connection>,
    foreground: Option<&'a Foreground>,
    /// Set when this one waits for another program less long than others.
    impatient: Option<&'a Outside>,
}

impl std::ops::Deref for Writer<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.guard
    }
}

impl std::ops::DerefMut for Writer<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        &mut self.guard
    }
}

impl Drop for Writer<'_> {
    fn drop(&mut self) {
        if let Some(outside) = self.impatient {
            let patience = Outside::PATIENCE.as_nanos() as u64;
            outside.patience_ns.store(patience, Ordering::SeqCst);
        }
        if let Some(f) = self.foreground {
            let now = f.clock.elapsed().as_nanos() as u64;
            f.last_ns.fetch_max(now, Ordering::SeqCst);
            f.pending.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

pub(crate) struct Inner {
    pub paths: LibraryPaths,
    pub options: LibraryOptions,
    pub report: OpenReport,
    writer: Mutex<Connection>,
    foreground: Foreground,
    outside: Arc<Outside>,
    reader: Mutex<Connection>,
    epoch: Mutex<String>,
    pub docs: Mutex<HashMap<String, Slot>>,
    pub docs_changed: Condvar,
    /// Holder threads whose last handle is gone (and the background index
    /// catch-up), joined by `Library::close`.
    pub closing: Closing,
    /// What the background index catch-up has still to do
    /// ([`crate::catch_up`]).
    catch_up: Mutex<CatchUp>,
    pub bus: SharedBus,
    pub library_id: String,
    pub epoch_change: Option<EpochChange>,
    /// Asks background work (the index catch-up) to stop.
    pub stopping: AtomicBool,
    /// Identifies this process's asset imports for garbage collection.
    pub session: String,
    /// Asked before a new asset's bytes are kept ([`crate::asset::AssetGate`]).
    pub asset_gate: Mutex<Option<crate::asset::AssetGate>>,
    /// Told what is about to be shown ([`crate::asset::AssetWatch`]).
    pub asset_watch: Mutex<Option<crate::asset::AssetWatch>>,
    /// Held while an import makes its directory and its marker, and while
    /// what other imports left is collected: a directory without a marker is
    /// then never one that is just being made.
    pub asset_begin: Mutex<()>,
    /// Opened by [`Library::open_read_only`]: no lock, no writes.
    pub read_only: bool,
    /// Last, so the connections are closed before the lock goes.
    _lock: Option<LibraryLock>,
}

impl Inner {
    /// The writer connection, for anyone but the background rebuild.
    pub fn writer(&self) -> Writer<'_> {
        self.foreground.pending.fetch_add(1, Ordering::SeqCst);
        Writer {
            guard: self.writer.lock().unwrap_or_else(|e| e.into_inner()),
            foreground: Some(&self.foreground),
            impatient: None,
        }
    }

    /// [`Self::writer`] for a write nobody may wait long for: another
    /// program that has the library is waited for no longer than `patience`,
    /// here (behind a write that waits for it) or in SQLite.
    pub fn writer_within(&self, patience: Duration) -> Result<Writer<'_>> {
        self.foreground.pending.fetch_add(1, Ordering::SeqCst);
        let since = Instant::now();
        let guard = loop {
            match self.writer.try_lock() {
                Ok(guard) => break guard,
                Err(std::sync::TryLockError::Poisoned(e)) => break e.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => {
                    if self.outside.holds() && since.elapsed() >= patience {
                        self.foreground.pending.fetch_sub(1, Ordering::SeqCst);
                        return Err(StoreError::in_use_elsewhere());
                    }
                    std::thread::sleep(Duration::from_micros(200));
                }
            }
        };
        let left = patience.saturating_sub(since.elapsed());
        self.outside
            .patience_ns
            .store(left.as_nanos() as u64, Ordering::SeqCst);
        Ok(Writer {
            guard,
            foreground: Some(&self.foreground),
            impatient: Some(&self.outside),
        })
    }

    /// How long background work should still wait before it writes: zero
    /// once nobody else has written for [`LibraryOptions::background_quiet`]
    /// and nobody is waiting to.
    pub fn quiet_remaining(&self) -> Duration {
        let quiet = self.options.background_quiet;
        match self.foreground.quiet_for() {
            Some(q) => quiet.saturating_sub(q),
            None => quiet,
        }
    }

    /// The writer connection for background work if it is a quiet moment
    /// ([`Self::quiet_remaining`] is zero, and still nobody asked once the
    /// lock is taken); `None` otherwise.
    pub fn try_background_writer(&self) -> Option<Writer<'_>> {
        if !self.quiet_remaining().is_zero() {
            return None;
        }
        let guard = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        // Someone asked while this waited for the lock: they go first.
        self.foreground.quiet_for().is_some().then_some(Writer {
            guard,
            foreground: None,
            impatient: None,
        })
    }

    pub fn reader(&self) -> MutexGuard<'_, Connection> {
        self.reader.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn catch_up_state(&self) -> MutexGuard<'_, CatchUp> {
        self.catch_up.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn new_doc(&self) -> LoroDoc {
        let doc = LoroDoc::new();
        if let Some(configure) = &self.options.configure_doc {
            configure(&doc);
        }
        doc.set_record_timestamp(true);
        doc
    }

    pub fn epoch(&self) -> String {
        self.epoch.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn publish(&self, event: &StoreEvent) {
        events::publish(&self.bus, event);
    }

    /// The doc slot was released by its holder thread.
    pub fn release(&self, doc_id: &str) {
        let mut docs = self.docs.lock().unwrap_or_else(|e| e.into_inner());
        docs.remove(doc_id);
        self.docs_changed.notify_all();
    }
}

struct OpeningSlot<'a> {
    inner: &'a Inner,
    doc_id: &'a str,
    armed: bool,
}

impl OpeningSlot<'_> {
    /// The document is open: whoever waited gets this holder too.
    fn fill(mut self, handle: DocHandle) -> DocHandle {
        let mut docs = self.inner.docs.lock().unwrap_or_else(|e| e.into_inner());
        docs.insert(self.doc_id.to_string(), Slot::Open(handle.weak()));
        self.inner.docs_changed.notify_all();
        self.armed = false;
        handle
    }
}

/// Frees the slot if loading fails or the genesis closure panics.
impl Drop for OpeningSlot<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.inner.release(self.doc_id);
        }
    }
}

/// An open library. Cheap to clone; the database closes when the last clone
/// and every document handle are gone.
#[derive(Clone)]
pub struct Library {
    pub(crate) inner: Arc<Inner>,
}

/// The exclusive lock on `library.lock`, released explicitly when dropped.
///
/// On Unix the lock is `flock`, which belongs to the open file rather than to
/// the process: a child process that another thread is starting at that
/// moment holds a copy of every descriptor until it starts its program, and
/// closing ours alone would leave the library locked until then (an
/// immediate reopen failed 438 times in 1000 while four threads started
/// processes: `a_closed_library_reopens_at_once_while_processes_start`).
/// Unlocking releases the lock for every copy at once.
pub(crate) struct LibraryLock(File);

impl LibraryLock {
    /// Leaves a mark in the lock's file that a library opened in this
    /// folder ([`refuse_missing`]).
    fn mark_opened(&self) -> std::io::Result<()> {
        use std::io::Write as _;
        if !self.was_opened() {
            (&self.0).write_all(b"opened\n")?;
        }
        Ok(())
    }

    fn was_opened(&self) -> bool {
        self.0.metadata().is_ok_and(|m| m.len() > 0)
    }
}

impl Drop for LibraryLock {
    fn drop(&mut self) {
        if let Err(e) = self.0.unlock() {
            log::warn!("releasing the library lock failed: {e}");
        }
    }
}

pub(crate) fn take_lock(paths: &LibraryPaths) -> Result<LibraryLock> {
    fs::create_dir_all(&paths.root)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&paths.lock)?;
    match file.try_lock() {
        Ok(()) => Ok(LibraryLock(file)),
        Err(fs::TryLockError::WouldBlock) => Err(StoreError::LibraryInUse),
        Err(fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

fn wal_of(db: &Path) -> PathBuf {
    let mut name = db.file_name().unwrap_or_default().to_os_string();
    name.push("-wal");
    db.with_file_name(name)
}

fn has_bytes(file: &Path) -> bool {
    fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() > 0)
}

/// [`StoreError::LibraryMissing`] when the folder has no database (or an
/// empty file for one) and yet held a library: opened here before, a log
/// with the last words in it, attachments, a safety copy. A new library
/// there would look like everything the author wrote were gone, and write
/// over the log. A folder with none of these is a new author's.
fn refuse_missing(paths: &LibraryPaths, lock: &LibraryLock) -> Result<()> {
    if has_bytes(&paths.db) {
        return Ok(());
    }
    let holds_something =
        |dir: &Path| fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some());
    let trace = if lock.was_opened() {
        "it was opened here"
    } else if has_bytes(&wal_of(&paths.db)) {
        "its log is here"
    } else if holds_something(&paths.assets) {
        "its attachments are here"
    } else if holds_something(&paths.safety_snapshots) {
        "its safety copies are here"
    } else {
        return Ok(());
    };
    log::error!("the library's database is missing: {trace}");
    Err(StoreError::LibraryMissing)
}

/// A database shorter than its own first page says lost its end (a copy cut
/// short). SQLite opens it all the same when the log beside it holds the
/// first page, and every read past the end fails later. An interrupted
/// checkpoint looks the same from outside and is whole with its log, so the
/// file is checked before it is called damaged; one of the right length is
/// not read.
fn refuse_cut_short(db: &Path) -> Result<()> {
    use std::io::Read as _;
    let mut header = [0u8; 100];
    let Ok(mut file) = File::open(db) else {
        return Ok(());
    };
    if file.read_exact(&mut header).is_err() || !header.starts_with(b"SQLite format 3\0") {
        return Ok(());
    }
    let page = match u16::from_be_bytes([header[16], header[17]]) {
        1 => 65536,
        size => u64::from(size),
    };
    let pages = u32::from_be_bytes([header[28], header[29], header[30], header[31]]);
    if file.metadata()?.len() >= page * u64::from(pages) {
        return Ok(());
    }
    drop(file);
    let conn = Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let check: rusqlite::Result<String> = conn.query_row("PRAGMA quick_check", [], |r| r.get(0));
    match check {
        Ok(found) if found == "ok" => Ok(()),
        Ok(found) => Err(StoreError::invalid("integrity check", found)),
        Err(e) if e.sqlite_error_code() == Some(rusqlite::ErrorCode::SystemIoFailure) => {
            Err(StoreError::invalid("integrity check", e.to_string()))
        }
        Err(e) => Err(e.into()),
    }
}

/// Which file on the disk the database is: a copy is another one, whatever
/// its bytes are; the same file stays itself when it is renamed or its
/// folder moves. The number the file system gave it (where the platform
/// tells) and when it was created.
fn file_stamp(db: &Path) -> Option<String> {
    let meta = fs::metadata(db).ok()?;
    #[cfg(unix)]
    let number = {
        use std::os::unix::fs::MetadataExt as _;
        meta.ino()
    };
    #[cfg(not(unix))]
    let number = 0u64;
    let created = meta
        .created()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    Some(format!("{number:x}-{created:x}"))
}

impl Library {
    /// Open (create or migrate) the library in `root`.
    pub fn open(root: impl Into<PathBuf>, options: LibraryOptions) -> Result<Self> {
        Self::open_with_migrations(root, options, MIGRATIONS)
    }

    /// [`Self::open`] with another migration list: tests use it to play a
    /// later build that appends migrations.
    pub fn open_with_migrations(
        root: impl Into<PathBuf>,
        options: LibraryOptions,
        migrations: &[Migration],
    ) -> Result<Self> {
        let paths = LibraryPaths::new(root);
        let lock = take_lock(&paths)?;
        refuse_missing(&paths, &lock)?;
        refuse_cut_short(&paths.db)?;
        Self::open_locked(paths, options, migrations, lock)
    }

    /// Open a library only to read it (inspection tools): no lock, no
    /// migration, no safety snapshot, no epoch check, no background work.
    /// The app may have it open at the same time. The library's schema must
    /// be exactly this build's; documents cannot be opened for editing
    /// (copies can be loaded), and every write fails.
    pub fn open_read_only(root: impl Into<PathBuf>, options: LibraryOptions) -> Result<Self> {
        let paths = LibraryPaths::new(root);
        if !paths.db.is_file() {
            return Err(StoreError::NotFound(paths.db.display().to_string()));
        }
        let open = || -> Result<Connection> {
            let conn = Connection::open_with_flags(
                &paths.db,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                    | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            conn.busy_timeout(Duration::from_secs(5))?;
            conn.pragma_update(None, "query_only", true)?;
            Ok(conn)
        };
        let writer = open()?;
        let applied = migrate::applied_count(&writer, MIGRATIONS)?;
        if applied != MIGRATIONS.len() {
            return Err(StoreError::NeedsMigration {
                applied,
                known: MIGRATIONS.len(),
            });
        }
        let epoch = meta(&writer, "epoch")?.unwrap_or_default();
        let library_id = meta(&writer, "library_id")?.unwrap_or_default();
        let reader = open()?;
        let mut options = options;
        options.rebuild_indexes_on_open = false;
        Ok(Self {
            inner: Arc::new(Inner {
                paths,
                options,
                report: OpenReport::default(),
                writer: Mutex::new(writer),
                foreground: Foreground::new(),
                outside: Outside::new(),
                reader: Mutex::new(reader),
                epoch: Mutex::new(epoch),
                docs: Mutex::new(HashMap::new()),
                docs_changed: Condvar::new(),
                closing: Closing::default(),
                catch_up: Mutex::default(),
                bus: SharedBus::default(),
                library_id,
                epoch_change: None,
                stopping: AtomicBool::new(false),
                session: format!("{:016x}", random_u64()),
                asset_gate: Mutex::new(None),
                asset_watch: Mutex::new(None),
                asset_begin: Mutex::default(),
                read_only: true,
                _lock: None,
            }),
        })
    }

    /// Whether this library was opened with [`Self::open_read_only`].
    pub fn is_read_only(&self) -> bool {
        self.inner.read_only
    }

    pub(crate) fn open_locked(
        paths: LibraryPaths,
        options: LibraryOptions,
        migrations: &[Migration],
        lock: LibraryLock,
    ) -> Result<Self> {
        // Before an upgrade puts its own file in the library's place.
        let found = file_stamp(&paths.db);
        let (mut writer, report) = migrate::open_database(
            &paths.db,
            &paths.safety_snapshots,
            &options.app_version,
            options.durability,
            migrations,
            options.migration_fault,
        )?;
        let now = now_ms().to_string();
        writer.execute(
            "INSERT OR IGNORE INTO library_meta (key, value) VALUES ('created_ms', ?1)",
            [&now],
        )?;
        writer.execute(
            "INSERT INTO library_meta (key, value) VALUES ('app_version', ?1)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [&options.app_version],
        )?;
        let epoch: Option<String> = writer
            .query_row(
                "SELECT value FROM library_meta WHERE key = 'epoch'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let mut epoch = match epoch {
            Some(e) => e,
            None => {
                let e = format!("{:016x}", random_u64());
                writer.execute(
                    "INSERT INTO library_meta (key, value) VALUES ('epoch', ?1)",
                    [&e],
                )?;
                e
            }
        };
        writer.execute(
            "INSERT OR IGNORE INTO library_meta (key, value) VALUES ('library_id', ?1)",
            [format!("{:016x}{:016x}", random_u64(), random_u64())],
        )?;
        writer.execute(
            "INSERT OR IGNORE INTO library_meta (key, value) VALUES ('write_seq', '0')",
            [],
        )?;
        let library_id = meta(&writer, "library_id")?.unwrap_or_default();
        let epoch_change = match &options.device {
            Some(device) => {
                let found = (!report.created).then_some(found).flatten();
                let change = check_device(&writer, device, &library_id, found.as_deref())?;
                if let Some(now) = file_stamp(&paths.db)
                    && meta(&writer, "file")?.as_deref() != Some(now.as_str())
                {
                    set_meta(&writer, "file", &now)?;
                }
                change
            }
            None => None,
        };
        if epoch_change.is_some() {
            epoch = format!("{:016x}", random_u64());
            set_meta(&writer, "epoch", &epoch)?;
            log::warn!("library {library_id}: new epoch ({epoch_change:?})");
        }
        let reader = migrate::open_connection(&paths.db, options.durability)?;
        let outside = Outside::new();
        outside.watch(&mut writer)?;
        reader.pragma_update(None, "query_only", true)?;
        if let Err(e) = lock.mark_opened() {
            log::warn!("the library's folder could not be marked: {e}");
        }
        let library = Self {
            inner: Arc::new(Inner {
                paths,
                options,
                report,
                writer: Mutex::new(writer),
                foreground: Foreground::new(),
                outside,
                reader: Mutex::new(reader),
                epoch: Mutex::new(epoch),
                docs: Mutex::new(HashMap::new()),
                docs_changed: Condvar::new(),
                closing: Closing::default(),
                catch_up: Mutex::default(),
                bus: SharedBus::default(),
                library_id,
                epoch_change,
                stopping: AtomicBool::new(false),
                session: format!("{:016x}", random_u64()),
                asset_gate: Mutex::new(None),
                asset_watch: Mutex::new(None),
                asset_begin: Mutex::default(),
                read_only: false,
                _lock: Some(lock),
            }),
        };
        crate::backup::clear_interrupted(&library.inner.paths);
        if let Err(e) = library.settle_unfinished_books() {
            log::warn!("a book that was never finished could not be removed yet: {e}");
        }
        if library.inner.options.rebuild_indexes_on_open {
            library.inner.catch_up_stale();
        }
        Ok(library)
    }

    /// Replace the library in `root` with `backup` (a safety snapshot or
    /// another copy of a library), then open it with a new epoch. The library
    /// must not be open. The backup is checked first; on any error the
    /// current library stays as it was.
    pub fn restore_backup(
        root: impl Into<PathBuf>,
        backup: &Path,
        options: LibraryOptions,
    ) -> Result<Self> {
        let paths = LibraryPaths::new(root);
        let lock = take_lock(&paths)?;
        let shadow = temporary_sibling(&paths.db)?;
        let result = (|| -> Result<()> {
            // Copy through SQLite: a consistent copy even if the backup has
            // a WAL of its own.
            {
                let conn = Connection::open_with_flags(
                    backup,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                )?;
                let integrity: String =
                    conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
                if integrity != "ok" {
                    return Err(StoreError::invalid("backup", integrity));
                }
                if migrate::applied_count(&conn, MIGRATIONS)? == 0 {
                    return Err(StoreError::invalid("backup", "not a Drifting library"));
                }
                let target = shadow.to_str().ok_or_else(|| {
                    StoreError::invalid("library path", shadow.display().to_string())
                })?;
                conn.execute("VACUUM INTO ?1", [target])?;
            }
            // The new epoch goes in before the copy takes the library's
            // place, so no later failure can leave the backup's peers in use.
            {
                let conn = Connection::open(&shadow)?;
                conn.execute(
                    "INSERT INTO library_meta (key, value) VALUES ('epoch', ?1)
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                    [format!("{:016x}", random_u64())],
                )?;
            }
            sync_file(&shadow)?;
            // The current library's WAL must be empty before it is dropped:
            // if the replacement then fails, nothing committed is lost.
            if paths.db.exists() {
                let conn = migrate::open_connection(&paths.db, options.durability)?;
                migrate::checkpoint_truncate(&conn)?;
            }
            migrate::remove_sidecars(&paths.db)?;
            durable_replace_file(&shadow, &paths.db)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&shadow);
        }
        result?;
        Self::open_locked(paths, options, MIGRATIONS, lock)
    }

    /// The recovery receipts of failed or interrupted migrations in `root`,
    /// readable without opening the library (for the recovery screen).
    pub fn recovery_receipts(root: impl Into<PathBuf>) -> Result<Vec<migrate::RecoveryReceipt>> {
        migrate::recovery_receipts(&LibraryPaths::new(root).safety_snapshots)
    }

    /// Restore the safety snapshot a receipt names, after checking its hash
    /// and size, then open it (with a new epoch). The receipt is removed.
    pub fn restore_from_receipt(
        root: impl Into<PathBuf>,
        recovery_id: &str,
        options: LibraryOptions,
    ) -> Result<Self> {
        let paths = LibraryPaths::new(root);
        let receipt = migrate::recovery_receipts(&paths.safety_snapshots)?
            .into_iter()
            .find(|r| r.recovery_id == recovery_id)
            .ok_or_else(|| StoreError::NotFound(format!("recovery receipt {recovery_id}")))?;
        let snapshot = migrate::verified_snapshot(&paths.safety_snapshots, &receipt)?;
        // Keep the snapshot out of the way of the receipt cleanup on open.
        let staged = temporary_sibling(&snapshot)?;
        fs::copy(&snapshot, &staged)?;
        let _ = fs::remove_file(
            paths
                .safety_snapshots
                .join("recovery")
                .join(format!("{recovery_id}.json")),
        );
        let library = Self::restore_backup(paths.root.clone(), &staged, options);
        let _ = fs::remove_file(&staged);
        library
    }

    /// The safety snapshot the recovery receipt `recovery_id` names, after
    /// checking its hash and size (the recovery page's 「导出安全副本」).
    pub fn recovery_snapshot(root: impl Into<PathBuf>, recovery_id: &str) -> Result<PathBuf> {
        let paths = LibraryPaths::new(root);
        let receipt = migrate::recovery_receipts(&paths.safety_snapshots)?
            .into_iter()
            .find(|r| r.recovery_id == recovery_id)
            .ok_or_else(|| StoreError::NotFound(format!("recovery receipt {recovery_id}")))?;
        migrate::verified_snapshot(&paths.safety_snapshots, &receipt)
    }

    /// Keeps the library in `root` as it is now, byte for byte (its file
    /// and the `-wal` beside it, when there is one), in a new folder under
    /// `safety-snapshots/set-aside/`, before a restore puts something else
    /// in its place (2026-12-17). The library must not be open. Returns the
    /// folder.
    pub fn set_aside(root: impl Into<PathBuf>) -> Result<PathBuf> {
        let paths = LibraryPaths::new(root);
        let _lock = take_lock(&paths)?;
        let dir = paths.safety_snapshots.join(SET_ASIDE_DIR).join(format!(
            "{}-{:016x}",
            now_ms(),
            random_u64()
        ));
        fs::create_dir_all(&dir)?;
        let name = paths.db.file_name().unwrap_or_default().to_os_string();
        for suffix in ["", "-wal"] {
            let mut file = name.clone();
            file.push(suffix);
            let from = paths.db.with_file_name(&file);
            if from.is_file() {
                let to = dir.join(&file);
                fs::copy(&from, &to)?;
                sync_file(&to)?;
            }
        }
        crate::file_io::sync_directory(&dir)?;
        Ok(dir)
    }

    /// Moves what is in the library's folder `root` out of the way, whole,
    /// to a folder beside it ([`MOVED_ASIDE`]), so the next open makes a new
    /// library there: the author's answer to a library that is damaged or
    /// missing. Nothing is deleted. The library must not be open. Returns
    /// the folder.
    pub fn move_aside(root: impl Into<PathBuf>) -> Result<PathBuf> {
        let root = root.into();
        drop(take_lock(&LibraryPaths::new(&root))?);
        let name = root
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| StoreError::invalid("library path", root.display().to_string()))?;
        let aside = root.with_file_name(format!("{name}{MOVED_ASIDE}{}", now_ms()));
        fs::rename(&root, &aside)?;
        if let Some(parent) = root.parent() {
            crate::file_io::sync_directory(parent)?;
        }
        Ok(aside)
    }

    pub fn paths(&self) -> &LibraryPaths {
        &self.inner.paths
    }

    pub fn options(&self) -> &LibraryOptions {
        &self.inner.options
    }

    /// What opening the library did (created, migrated, safety snapshot).
    pub fn open_report(&self) -> &OpenReport {
        &self.inner.report
    }

    pub fn epoch(&self) -> String {
        self.inner.epoch()
    }

    /// Start a new epoch: every document gets a new peer id before its next
    /// local edit. Required after restoring a backup or copying a library:
    /// a copy that kept the old peer ids would write different changes under
    /// ids another replica already has, and the replicas would silently
    /// diverge. Refused while documents are open.
    pub fn rotate_epoch(&self) -> Result<()> {
        let mut docs = self.inner.docs.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let live = docs.values().filter(|slot| slot.is_live()).count();
            if live > 0 {
                return Err(StoreError::DocumentsOpen(live));
            }
            if docs.is_empty() {
                break;
            }
            docs = self
                .inner
                .docs_changed
                .wait(docs)
                .unwrap_or_else(|e| e.into_inner());
        }
        let mut epoch = self.inner.epoch.lock().unwrap_or_else(|e| e.into_inner());
        let new = loop {
            let e = format!("{:016x}", random_u64());
            if e != *epoch {
                break e;
            }
        };
        self.inner.writer().execute(
            "UPDATE library_meta SET value = ?1 WHERE key = 'epoch'",
            [&new],
        )?;
        *epoch = new;
        Ok(())
    }

    /// The peer id this device edits `doc_id` with, allocated and persisted
    /// on first use and again after an epoch change.
    pub fn peer_for(&self, doc_id: &str) -> Result<u64> {
        peer_for(&self.inner, doc_id)
    }

    /// Record a document (idempotent). Opening with
    /// [`OpenDoc::CreateIfMissing`] does this itself.
    /// Refused with [`StoreError::Purged`] when the document, or its book,
    /// was purged on this device ([`crate::purge`]).
    pub fn register(&self, doc_id: &str, kind: &str, book_id: Option<&str>) -> Result<()> {
        validate_doc_id(doc_id)?;
        let conn = self.inner.writer();
        let tx = conn.unchecked_transaction()?;
        let stored: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM loro_doc WHERE doc_id = ?1)",
            [doc_id],
            |r| r.get(0),
        )?;
        if !stored {
            crate::purge::check_creatable(&tx, doc_id, book_id)?;
            tx.execute(
                "INSERT INTO loro_doc (doc_id, kind, book_id, created_ms) VALUES (?1, ?2, ?3, ?4)",
                params![doc_id, kind, book_id, now_ms()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn doc_info(&self, doc_id: &str) -> Result<Option<DocInfo>> {
        Ok(self
            .inner
            .reader()
            .query_row(
                "SELECT doc_id, kind, book_id FROM loro_doc WHERE doc_id = ?1",
                [doc_id],
                |r| {
                    Ok(DocInfo {
                        doc_id: r.get(0)?,
                        kind: r.get(1)?,
                        book_id: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// Stored documents, optionally of one book and one kind, by id.
    pub fn docs(&self, book_id: Option<&str>, kind: Option<&str>) -> Result<Vec<DocInfo>> {
        let conn = self.inner.reader();
        let mut stmt = conn.prepare_cached(
            "SELECT doc_id, kind, book_id FROM loro_doc
             WHERE (?1 IS NULL OR book_id = ?1) AND (?2 IS NULL OR kind = ?2)
             ORDER BY doc_id",
        )?;
        let rows = stmt
            .query_map(params![book_id, kind], |r| {
                Ok(DocInfo {
                    doc_id: r.get(0)?,
                    kind: r.get(1)?,
                    book_id: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Updates (count, bytes) waiting for the next compaction.
    pub fn pending_updates(&self, doc_id: &str) -> Result<(usize, usize)> {
        pending_updates(&self.inner.reader(), doc_id)
    }

    /// The update rows after `after_seq` not yet folded into a snapshot, in
    /// order (what sync uploads, and what tests inspect).
    pub fn updates_since(&self, doc_id: &str, after_seq: i64) -> Result<Vec<StoredUpdate>> {
        let conn = self.inner.reader();
        let rows = conn
            .prepare_cached(
                "SELECT seq, origin, ts, bytes FROM loro_update WHERE doc_id = ?1 AND seq > ?2 ORDER BY seq",
            )?
            .query_map(params![doc_id, after_seq], |r| {
                Ok(StoredUpdate {
                    seq: r.get(0)?,
                    origin: r.get(1)?,
                    ts: r.get(2)?,
                    bytes: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// `upto_seq` and size of a document's snapshot, if it has one.
    pub fn snapshot_info(&self, doc_id: &str) -> Result<Option<(i64, usize)>> {
        Ok(self
            .inner
            .reader()
            .query_row(
                "SELECT upto_seq, length(bytes) FROM loro_snapshot WHERE doc_id = ?1",
                [doc_id],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? as usize)),
            )
            .optional()?)
    }

    /// A fresh, independent copy of the stored document (what is in SQLite,
    /// not what an open holder may still be persisting). For reading: it
    /// edits with a throwaway peer and nothing written to it is stored.
    pub fn load_copy(&self, doc_id: &str) -> Result<LoroDoc> {
        let doc = self.inner.new_doc();
        load_into(&self.inner.reader(), doc_id, &doc)?
            .ok_or_else(|| StoreError::NotFound(doc_id.into()))?;
        Ok(doc)
    }

    /// A copy checked out at `frontiers` (detached, read-only), for looking
    /// back in history. Loaded separately from SQLite so the open document
    /// never expands its history (`fork_at` would, and keep it: P0-C). Drop
    /// it when done.
    pub fn load_copy_at(&self, doc_id: &str, frontiers: &Frontiers) -> Result<LoroDoc> {
        let doc = self.load_copy(doc_id)?;
        doc.checkout(frontiers)?;
        Ok(doc)
    }

    /// Open a document: one holder thread per document. A document that is
    /// already open returns a handle to the same holder.
    pub fn open_doc(&self, doc_id: &str, how: OpenDoc<'_>) -> Result<DocHandle> {
        validate_doc_id(doc_id)?;
        if self.inner.read_only {
            return Err(StoreError::ReadOnly);
        }
        let opening = match self.claim(doc_id) {
            Ok(handle) => return Ok(handle),
            Err(opening) => opening,
        };
        let (doc, stats) = self.load_for_holder(doc_id, how)?;
        let handle = holder::spawn(self.inner.clone(), doc_id, doc, stats)?;
        Ok(opening.fill(handle))
    }

    /// The open document's handle, or the right to open it: everyone else
    /// who wants it waits until the slot is filled or dropped.
    fn claim<'a>(&'a self, doc_id: &'a str) -> std::result::Result<DocHandle, OpeningSlot<'a>> {
        let mut docs = self.inner.docs.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match docs.get(doc_id) {
                None => break,
                Some(Slot::Open(weak)) => {
                    if let Some(shared) = weak.upgrade() {
                        return Ok(DocHandle::from_shared(shared));
                    }
                }
                Some(Slot::Opening) => {}
            }
            docs = self
                .inner
                .docs_changed
                .wait(docs)
                .unwrap_or_else(|e| e.into_inner());
        }
        docs.insert(doc_id.to_string(), Slot::Opening);
        Err(OpeningSlot {
            inner: &self.inner,
            doc_id,
            armed: true,
        })
    }

    /// [`DocHandle::import_batch`] for a document that may not be here yet.
    /// One that is new is registered as `doc` in the same transaction that
    /// stores its first operations, and only when there are any: updates
    /// that cannot be used, or not yet, leave no empty document behind (no
    /// handle then).
    ///
    /// Refused with [`StoreError::OtherDocument`] when the document is
    /// stored here with another kind or book, and with
    /// [`StoreError::Purged`] when it, or its book, was purged.
    pub fn receive(
        &self,
        doc: &DocInfo,
        updates: Vec<Vec<u8>>,
        origin: Origin,
    ) -> Result<(ImportedBatch, Option<DocHandle>)> {
        let doc_id = doc.doc_id.as_str();
        validate_doc_id(doc_id)?;
        if self.inner.read_only {
            return Err(StoreError::ReadOnly);
        }
        let opening = match self.claim(doc_id) {
            Ok(handle) => {
                self.check_identity(doc)?;
                return Ok((handle.import_batch(updates, origin)?, Some(handle)));
            }
            Err(opening) => opening,
        };
        let registered = self.check_identity(doc)?;
        crate::purge::check_creatable(&self.inner.reader(), doc_id, doc.book_id.as_deref())?;
        let loro = self.inner.new_doc();
        let loaded = load_into(&self.inner.reader(), doc_id, &loro)?;
        if loaded.is_some() {
            loro.set_peer_id(peer_for(&self.inner, doc_id)?)?;
        }
        let new = loaded.is_none();
        let mut holder = Holder::new(
            self.inner.clone(),
            doc.clone(),
            registered,
            loro.clone(),
            loaded.unwrap_or_default(),
        )?;
        let imported = holder.import_batch(&origin, &updates)?;
        if new {
            if imported.committed.seq.is_none() {
                return Ok((imported, None));
            }
            loro.set_peer_id(peer_for(&self.inner, doc_id)?)?;
        }
        let handle = opening.fill(holder.start()?);
        Ok((imported, Some(handle)))
    }

    /// Whether `doc` is in the registry; an error when it is there with
    /// another kind or book.
    fn check_identity(&self, doc: &DocInfo) -> Result<bool> {
        match self.doc_info(&doc.doc_id)? {
            None => Ok(false),
            Some(stored) if stored == *doc => Ok(true),
            Some(stored) => Err(StoreError::OtherDocument(format!(
                "{} is a {} of {} here, not a {} of {}",
                doc.doc_id,
                stored.kind,
                stored.book_id.as_deref().unwrap_or("no book"),
                doc.kind,
                doc.book_id.as_deref().unwrap_or("no book"),
            ))),
        }
    }

    fn load_for_holder(&self, doc_id: &str, how: OpenDoc<'_>) -> Result<(LoroDoc, LoadStats)> {
        let doc = self.inner.new_doc();
        let loaded = load_into(&self.inner.reader(), doc_id, &doc)?;
        let stats = match (loaded, how) {
            (Some(stats), _) => stats,
            (None, OpenDoc::Existing) => return Err(StoreError::NotFound(doc_id.into())),
            (
                None,
                OpenDoc::CreateIfMissing {
                    kind,
                    book_id,
                    genesis,
                },
            ) => {
                genesis(&doc);
                doc.commit();
                let bytes = doc.export(ExportMode::all_updates())?;
                let conn = self.inner.writer();
                let tx = conn.unchecked_transaction()?;
                crate::purge::check_creatable(&tx, doc_id, book_id)?;
                tx.execute(
                    "INSERT OR IGNORE INTO loro_doc (doc_id, kind, book_id, created_ms) VALUES (?1, ?2, ?3, ?4)",
                    params![doc_id, kind, book_id, now_ms()],
                )?;
                record_append(
                    &tx,
                    doc_id,
                    1,
                    &bytes,
                    &Origin::Genesis,
                    now_ms(),
                    &doc.oplog_vv(),
                    &doc.oplog_frontiers(),
                )?;
                tx.commit()?;
                LoadStats {
                    updates: 1,
                    update_bytes: bytes.len(),
                    last_seq: 1,
                    ..LoadStats::default()
                }
            }
        };
        doc.set_peer_id(peer_for(&self.inner, doc_id)?)?;
        Ok((doc, stats))
    }

    /// Database size in bytes (pages in use, WAL excluded).
    pub fn size_bytes(&self) -> Result<u64> {
        let conn = self.inner.reader();
        let pages: i64 = conn.query_row("PRAGMA page_count", [], |r| r.get(0))?;
        let size: i64 = conn.query_row("PRAGMA page_size", [], |r| r.get(0))?;
        Ok((pages * size) as u64)
    }

    /// Close the library: wait for every closing document holder to finish
    /// (labels, compaction), then close the database and release the lock.
    /// Refused while documents are open, or while other clones of this
    /// `Library` are alive (they keep the database open). The library is
    /// dropped either way; [`Self::try_close`] hands it back on refusal.
    pub fn close(self) -> Result<()> {
        self.try_close().map_err(|refused| refused.error)
    }

    /// [`Self::close`], but a refusal returns the library so the caller can
    /// close its documents and try again.
    pub fn try_close(self) -> std::result::Result<(), CloseRefused> {
        {
            let mut docs = self.inner.docs.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                let live = docs.values().filter(|slot| slot.is_live()).count();
                if live > 0 {
                    drop(docs);
                    return Err(CloseRefused {
                        error: StoreError::DocumentsOpen(live),
                        library: self,
                    });
                }
                if docs.is_empty() {
                    break;
                }
                docs = self
                    .inner
                    .docs_changed
                    .wait(docs)
                    .unwrap_or_else(|e| e.into_inner());
            }
        }
        // Stop background work (the index catch-up) and wait for it: at
        // most the document it has in hand.
        self.inner.stop_background();
        let threads =
            std::mem::take(&mut *self.inner.closing.lock().unwrap_or_else(|e| e.into_inner()));
        for thread in threads {
            if thread.thread().id() != std::thread::current().id() {
                let _ = thread.join();
            }
        }
        if Arc::strong_count(&self.inner) > 1 {
            // Still in use: so is background work.
            self.inner.resume_background();
            return Err(CloseRefused {
                error: StoreError::invalid(
                    "library",
                    "other clones of this library are still alive",
                ),
                library: self,
            });
        }
        if !self.inner.read_only
            && let Err(error) = self.raise_watermark()
        {
            self.inner.resume_background();
            return Err(CloseRefused {
                error,
                library: self,
            });
        }
        Ok(())
    }

    /// Everything committed so far in the database file itself, not only in
    /// its log: a log somebody deleted under the open library still has the
    /// words as long as the App runs, and no longer.
    pub fn checkpoint(&self) -> Result<()> {
        Ok(self
            .inner
            .writer()
            .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))?)
    }

    /// Make everything committed so far survive a power failure. With
    /// [`Durability::Normal`] a commit survives a crash of the process but not
    /// of the machine. Call this before anything leaves the device (sync
    /// uploads): otherwise a power cut could take back operations another
    /// replica already has, and this device would reuse their ids.
    pub fn sync_to_disk(&self) -> Result<()> {
        // A checkpoint syncs the WAL before it copies anything back.
        self.checkpoint()?;
        // What leaves the device now must never be reused by an older copy.
        self.raise_watermark()
    }

    /// Run `f` in one write transaction on the library database, for the
    /// local-only tables other modules own (the import receipt, and later
    /// the Agent archive, MCP servers, working memory, the Markdown ledger,
    /// local settings: see f2-store.md). Commits when `f` returns `Ok`.
    /// Never touch Loro, history or derived tables this way; announce what
    /// changed with [`Self::notify_local`].
    pub fn local_transaction<R>(
        &self,
        f: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<R>,
    ) -> Result<R> {
        let mut conn = self.inner.writer();
        let tx = conn.transaction()?;
        let r = f(&tx)?;
        tx.commit()?;
        Ok(r)
    }

    /// The device this library was opened with takes over the 0.1
    /// installation id of a library it is importing (M10,
    /// [`Device::take_over`]), so its writing days continue under the 0.1
    /// device key, at once. The library records the id as the one that
    /// opened it last, so its next open sees the same device (no new epoch).
    /// `Ok(false)`: opened without a device, or already that id. Another
    /// library this device opened before sees another installation the next
    /// time it opens, and starts a new epoch.
    pub fn adopt_installation_id(&self, installation_id: &str) -> Result<bool> {
        let Some(device) = &self.inner.options.device else {
            return Ok(false);
        };
        let conn = self.inner.writer();
        if !device.take_over(installation_id)? {
            return Ok(false);
        }
        set_meta(&conn, "installation_id", installation_id)?;
        Ok(true)
    }

    /// [`Self::local_transaction`] that also announces what changed: `f`
    /// records each change with [`LocalTx::changed`], and once the
    /// transaction has committed every change goes out on the bus (nothing
    /// is announced when `f` fails).
    pub fn local_write<R>(&self, f: impl FnOnce(&mut LocalTx<'_>) -> Result<R>) -> Result<R> {
        let (r, changes) = {
            let mut conn = self.inner.writer();
            let mut tx = LocalTx {
                tx: conn.transaction()?,
                changes: Vec::new(),
            };
            let r = f(&mut tx)?;
            let LocalTx { tx, changes } = tx;
            tx.commit()?;
            (r, changes)
        };
        for change in changes {
            self.notify_local(change);
        }
        Ok(r)
    }

    /// Run `f` on the read-only connection (a consistent read of the local
    /// tables).
    pub fn local_read<R>(&self, f: impl FnOnce(&Connection) -> Result<R>) -> Result<R> {
        let conn = self.inner.reader();
        f(&conn)
    }

    /// Documents with a live holder in this process.
    pub fn open_doc_count(&self) -> usize {
        self.inner
            .docs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    pub(crate) fn writer(&self) -> Writer<'_> {
        self.inner.writer()
    }

    pub(crate) fn reader(&self) -> MutexGuard<'_, Connection> {
        self.inner.reader()
    }
}

fn validate_doc_id(doc_id: &str) -> Result<()> {
    if doc_id.is_empty() || doc_id.len() > 256 || doc_id.chars().any(char::is_control) {
        return Err(StoreError::invalid("document id", doc_id));
    }
    Ok(())
}

fn peer_for(inner: &Inner, doc_id: &str) -> Result<u64> {
    let epoch = inner.epoch();
    let conn = inner.writer();
    let row: Option<(i64, String)> = conn
        .query_row(
            "SELECT peer_id, epoch FROM loro_peer WHERE doc_id = ?1",
            [doc_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((peer, e)) = row
        && e == epoch
    {
        return Ok(peer as u64);
    }
    let peer = random_peer_id();
    conn.execute(
        "INSERT INTO loro_peer (doc_id, peer_id, epoch) VALUES (?1, ?2, ?3)
         ON CONFLICT (doc_id) DO UPDATE SET peer_id = excluded.peer_id, epoch = excluded.epoch",
        params![doc_id, peer as i64, epoch],
    )?;
    Ok(peer)
}

/// Import the stored snapshot into `doc`, then the newer updates one by one
/// in the order they were stored (Loro dedupes any overlap, and holds an
/// update back until the updates it depends on arrive). `None` when nothing
/// is stored.
///
/// Not `import_batch`: it imports detached and then checks the document out
/// to the latest version with the document's own diff calculator, which
/// always works in checkout mode and so first builds Loro's history cache,
/// decoding every change the document has ever had. On a book written over
/// three years that is about 160 ms for one small update on top of the
/// snapshot; imported attached, the same update is a linear diff and no
/// cache is built (docs/rust-rewrite/foundations/f2-store.md).
pub(crate) fn load_into(
    conn: &Connection,
    doc_id: &str,
    doc: &LoroDoc,
) -> Result<Option<LoadStats>> {
    match read_stored(conn, doc_id)? {
        Some(stored) => apply_stored(doc_id, doc, stored).map(Some),
        None => Ok(None),
    }
}

/// A document's stored snapshot and updates, as [`load_into`] reads them.
pub(crate) struct Stored {
    stats: LoadStats,
    batch: Vec<Vec<u8>>,
}

/// The first half of [`load_into`]: read the rows (`None` when there are
/// none). The connection is free again before anything is imported, which
/// is what background work wants: a large document's import does not keep
/// the reader from the window.
pub(crate) fn read_stored(conn: &Connection, doc_id: &str) -> Result<Option<Stored>> {
    past_bad_neighbours(|of_doc| read_stored_where(conn, doc_id, of_doc))
}

/// Read a document's update rows with `doc_id = ?1`. Finding them by the key
/// reads the rows it is compared with whole, so another document's bad page
/// stops it; going through them all does not.
fn past_bad_neighbours<T>(read: impl Fn(&str) -> Result<T>) -> Result<T> {
    match read("doc_id = ?1") {
        Err(e) if e.is_unreadable() => read("+doc_id = ?1"),
        done => done,
    }
}

/// Updates (count, bytes) of `doc_id` waiting for the next compaction.
pub(crate) fn pending_updates(conn: &Connection, doc_id: &str) -> Result<(usize, usize)> {
    past_bad_neighbours(|of_doc| {
        let (count, bytes): (i64, i64) = conn.query_row(
            &format!(
                "SELECT count(*), coalesce(sum(length(bytes)), 0) FROM loro_update WHERE {of_doc}"
            ),
            [doc_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok((count as usize, bytes as usize))
    })
}

fn read_stored_where(conn: &Connection, doc_id: &str, of_doc: &str) -> Result<Option<Stored>> {
    // One read transaction: a holder compacting between the two reads would
    // otherwise delete updates the snapshot read had not covered yet.
    let tx = conn.unchecked_transaction()?;
    let snapshot: Option<(i64, Vec<u8>)> = tx
        .prepare_cached("SELECT upto_seq, bytes FROM loro_snapshot WHERE doc_id = ?1")?
        .query_row([doc_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let mut stats = LoadStats::default();
    if let Some((seq, bytes)) = &snapshot {
        stats.snapshot_seq = *seq;
        stats.snapshot_bytes = bytes.len();
        stats.last_seq = *seq;
    }
    let mut batch: Vec<Vec<u8>> = Vec::new();
    if let Some((_, bytes)) = snapshot {
        batch.push(bytes);
    }
    {
        let mut stmt = tx.prepare_cached(&format!(
            "SELECT seq, bytes FROM loro_update WHERE {of_doc} AND seq > ?2 ORDER BY seq"
        ))?;
        let mut rows = stmt.query(params![doc_id, stats.snapshot_seq])?;
        while let Some(row) = rows.next()? {
            let seq: i64 = row.get(0)?;
            let bytes: Vec<u8> = row.get(1)?;
            stats.updates += 1;
            stats.update_bytes += bytes.len();
            stats.last_seq = stats.last_seq.max(seq);
            batch.push(bytes);
        }
    }
    tx.commit()?;
    if batch.is_empty() {
        return Ok(None);
    }
    Ok(Some(Stored { stats, batch }))
}

/// The second half of [`load_into`]: import what [`read_stored`] read.
pub(crate) fn apply_stored(doc_id: &str, doc: &LoroDoc, stored: Stored) -> Result<LoadStats> {
    let Stored { stats, batch } = stored;
    // An import reports what of its own bytes still waits; what an earlier
    // import left waiting may be applied by a later one.
    let mut waited = false;
    for bytes in &batch {
        waited |= doc.import(bytes)?.pending.is_some();
    }
    if waited && doc.export_pending_updates()?.is_some() {
        return Err(StoreError::invalid(
            "stored document",
            format!("{doc_id}: stored updates depend on operations that are not stored"),
        ));
    }
    Ok(stats)
}

/// A full snapshot of a document, encoded (outside any SQLite lock).
pub(crate) struct SnapshotParts {
    bytes: Vec<u8>,
    vv: Vec<u8>,
    frontiers: Vec<u8>,
}

pub(crate) fn export_snapshot(doc: &LoroDoc) -> Result<SnapshotParts> {
    Ok(SnapshotParts {
        bytes: doc.export(ExportMode::Snapshot)?,
        vv: doc.oplog_vv().encode(),
        frontiers: doc.oplog_frontiers().encode(),
    })
}

/// Store `parts` as the snapshot covering every update up to `upto_seq` and
/// delete those updates, in one transaction. `pause` holds the transaction
/// open between the two steps (crash tests).
pub(crate) fn store_snapshot(
    conn: &Connection,
    doc_id: &str,
    parts: &SnapshotParts,
    upto_seq: i64,
    pause: Option<Duration>,
) -> Result<CompactStats> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO loro_snapshot (doc_id, upto_seq, vv, frontiers, bytes, ts)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (doc_id) DO UPDATE SET upto_seq = excluded.upto_seq, vv = excluded.vv,
           frontiers = excluded.frontiers, bytes = excluded.bytes, ts = excluded.ts",
        params![
            doc_id,
            upto_seq,
            parts.vv,
            parts.frontiers,
            parts.bytes,
            now_ms()
        ],
    )?;
    if let Some(pause) = pause {
        std::thread::sleep(pause);
    }
    let deleted = tx.execute(
        "DELETE FROM loro_update WHERE doc_id = ?1 AND seq <= ?2",
        params![doc_id, upto_seq],
    )?;
    tx.commit()?;
    Ok(CompactStats {
        upto_seq,
        snapshot_bytes: parts.bytes.len(),
        deleted_updates: deleted,
    })
}

pub(crate) fn meta(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .prepare_cached("SELECT value FROM library_meta WHERE key = ?1")?
        .query_row([key], |r| r.get(0))
        .optional()?)
}

pub(crate) fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO library_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
    )?
    .execute(params![key, value])?;
    Ok(())
}

/// Compare the library with this device: another installation opened it
/// last (it was copied or moved), or it is behind this device's watermark
/// for it (an older copy was put back), or `found`, the file it was in when
/// this open began ([`file_stamp`]), is not the one it was in when it was
/// last open (`None` when that is not known; a library from before the
/// record only gets one). Either way a new epoch is due.
/// Records this installation and lifts `write_seq` to the watermark, so the
/// same copy does not rotate again on every open.
fn check_device(
    conn: &Connection,
    device: &Device,
    library_id: &str,
    found: Option<&str>,
) -> Result<Option<EpochChange>> {
    let installation_id = device.installation_id();
    let recorded = meta(conn, "installation_id")?;
    // Two machines can share an installation id when both took over the
    // same 0.1 identity (M10, `adopt_installation_id`): the machine is
    // compared too, where both sides know it.
    let recorded_machine = meta(conn, "machine")?;
    let other_machine = matches!(
        (recorded_machine.as_deref(), device.machine()),
        (Some(was), Some(now)) if was != now
    );
    let other_file = matches!(
        (meta(conn, "file")?.as_deref(), found),
        (Some(was), Some(now)) if was != now
    );
    let write_seq: i64 = meta(conn, "write_seq")?
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let watermark = device.watermark(library_id)?;
    let change = match (&recorded, watermark) {
        (Some(id), _) if *id != installation_id => Some(EpochChange::OtherDevice),
        _ if other_machine => Some(EpochChange::OtherDevice),
        (_, Some(mark)) if write_seq < mark => Some(EpochChange::OlderCopy),
        _ if other_file => Some(EpochChange::OtherFile),
        _ => None,
    };
    if recorded.as_deref() != Some(installation_id.as_str()) {
        set_meta(conn, "installation_id", &installation_id)?;
    }
    if let Some(machine) = device.machine()
        && recorded_machine.as_deref() != Some(machine)
    {
        set_meta(conn, "machine", machine)?;
    }
    if let Some(mark) = watermark
        && write_seq < mark
    {
        set_meta(conn, "write_seq", &mark.to_string())?;
    }
    Ok(change)
}

/// Append one update row, inside the caller's transaction, with the
/// document's new head and the library's write counter.
#[allow(clippy::too_many_arguments)]
pub(crate) fn record_append(
    tx: &Connection,
    doc_id: &str,
    seq: i64,
    bytes: &[u8],
    origin: &Origin,
    ts: i64,
    vv: &VersionVector,
    frontiers: &Frontiers,
) -> Result<()> {
    tx.prepare_cached(
        "INSERT INTO loro_update (doc_id, seq, bytes, origin, ts) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![doc_id, seq, bytes, origin.to_string(), ts])?;
    tx.prepare_cached(
        "INSERT INTO loro_head (doc_id, seq, vv, frontiers, ts) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (doc_id) DO UPDATE SET seq = excluded.seq, vv = excluded.vv,
           frontiers = excluded.frontiers, ts = excluded.ts",
    )?
    .execute(params![doc_id, seq, vv.encode(), frontiers.encode(), ts])?;
    tx.prepare_cached(
        "UPDATE library_meta SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT) WHERE key = 'write_seq'",
    )?
    .execute([])?;
    Ok(())
}

/// Merge `vv` into what the sync service is known to have of a document,
/// inside the caller's transaction.
pub(crate) fn merge_remote_vv(tx: &Connection, doc_id: &str, vv: &VersionVector) -> Result<()> {
    let stored: Option<Vec<u8>> = tx
        .prepare_cached("SELECT remote_vv FROM sync_doc WHERE doc_id = ?1")?
        .query_row([doc_id], |r| r.get(0))
        .optional()?;
    let mut merged = match stored {
        Some(bytes) => VersionVector::decode(&bytes)?,
        None => VersionVector::default(),
    };
    merged.merge(vv);
    tx.prepare_cached(
        "INSERT INTO sync_doc (doc_id, remote_vv, updated_ms) VALUES (?1, ?2, ?3)
         ON CONFLICT (doc_id) DO UPDATE SET remote_vv = excluded.remote_vv, updated_ms = excluded.updated_ms",
    )?
    .execute(params![doc_id, merged.encode(), now_ms()])?;
    Ok(())
}

impl Library {
    /// Why this open started a new epoch, if it did.
    pub fn epoch_change(&self) -> Option<EpochChange> {
        self.inner.epoch_change
    }

    /// The library's stable id (copies share it).
    pub fn library_id(&self) -> &str {
        &self.inner.library_id
    }

    /// Updates appended to this library so far (all documents).
    pub fn write_seq(&self) -> Result<i64> {
        Ok(meta(&self.inner.reader(), "write_seq")?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0))
    }

    /// Listen to every persisted document change and every local-only table
    /// change of this library.
    pub fn subscribe(
        &self,
        f: impl Fn(&StoreEvent) + Send + Sync + 'static,
    ) -> LibrarySubscription {
        events::subscribe(&self.inner.bus, Arc::new(f))
    }

    /// Announce a committed change to a local-only table (dr-workspace's
    /// tables use this to reach the same bus as Loro events).
    pub fn notify_local(&self, change: LocalChange) {
        self.inner.publish(&StoreEvent::Local(change));
    }

    /// Whether a holder has (or is getting) this document, without taking a
    /// handle on it.
    fn is_open(&self, doc_id: &str) -> bool {
        let docs = self.inner.docs.lock().unwrap_or_else(|e| e.into_inner());
        docs.get(doc_id).is_some_and(Slot::is_live)
    }

    pub(crate) fn open_handle(&self, doc_id: &str) -> Option<DocHandle> {
        let docs = self.inner.docs.lock().unwrap_or_else(|e| e.into_inner());
        match docs.get(doc_id) {
            Some(Slot::Open(weak)) => weak.upgrade().map(DocHandle::from_shared),
            _ => None,
        }
    }

    /// Raise this device's watermark for the library to its current write
    /// count (when a device is configured).
    fn raise_watermark(&self) -> Result<()> {
        if let Some(device) = &self.inner.options.device {
            device.raise_watermark(&self.inner.library_id, self.write_seq()?)?;
        }
        Ok(())
    }

    /// The latest stored state of a document.
    pub fn head(&self, doc_id: &str) -> Result<Option<DocHead>> {
        let row: Option<(i64, Vec<u8>, Vec<u8>, i64)> = self
            .inner
            .reader()
            .prepare_cached("SELECT seq, vv, frontiers, ts FROM loro_head WHERE doc_id = ?1")?
            .query_row([doc_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()?;
        row.map(|(seq, vv, f, ts)| {
            Ok(DocHead {
                seq,
                vv: VersionVector::decode(&vv)?,
                frontiers: Frontiers::decode(&f)?,
                ts,
            })
        })
        .transpose()
    }

    /// What the sync service is known to have of a document.
    pub fn remote_vv(&self, doc_id: &str) -> Result<VersionVector> {
        let stored: Option<Vec<u8>> = self
            .inner
            .reader()
            .prepare_cached("SELECT remote_vv FROM sync_doc WHERE doc_id = ?1")?
            .query_row([doc_id], |r| r.get(0))
            .optional()?;
        Ok(match stored {
            Some(bytes) => VersionVector::decode(&bytes)?,
            None => VersionVector::default(),
        })
    }

    /// Record that the sync service now has a document up to `vv` (merged
    /// with what it had).
    pub fn mark_uploaded(&self, doc_id: &str, vv: &VersionVector) -> Result<()> {
        {
            let conn = self.inner.writer();
            let tx = conn.unchecked_transaction()?;
            merge_remote_vv(&tx, doc_id, vv)?;
            tx.commit()?;
        }
        self.notify_local(LocalChange::new(
            "sync_doc",
            doc_id,
            LocalChangeKind::Update,
        ));
        Ok(())
    }

    /// Documents with changes that exist only on this device: their stored
    /// version is not covered by what the sync service has. A book kept on
    /// this device ([`Library::keep_local`]) is left out.
    pub fn docs_with_local_changes(&self) -> Result<Vec<String>> {
        let rows: Vec<(String, Vec<u8>, Option<Vec<u8>>)> = self
            .inner
            .reader()
            .prepare_cached(
                "SELECT h.doc_id, h.vv, s.remote_vv FROM loro_head h
                 LEFT JOIN sync_doc s ON s.doc_id = h.doc_id
                 WHERE h.doc_id NOT IN (SELECT doc_id FROM loro_doc
                   WHERE book_id IN (SELECT book_id FROM local_book))
                 ORDER BY h.doc_id",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut out = Vec::new();
        for (doc_id, vv, remote) in rows {
            let vv = VersionVector::decode(&vv)?;
            let remote = match remote {
                Some(b) => VersionVector::decode(&b)?,
                None => VersionVector::default(),
            };
            if vv
                .iter()
                .any(|(peer, end)| remote.get(peer).copied().unwrap_or(0) < *end)
            {
                out.push(doc_id);
            }
        }
        Ok(out)
    }

    /// Documents with a stored change at or after `since_ms`, newest first.
    pub fn docs_changed_since(&self, since_ms: i64) -> Result<Vec<String>> {
        Ok(self
            .inner
            .reader()
            .prepare_cached("SELECT doc_id FROM loro_head WHERE ts >= ?1 ORDER BY ts DESC, doc_id")?
            .query_map([since_ms], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?)
    }

    /// Who changed which documents since `since_ms`: each changed document's
    /// Loro changes from then on (peer, time, commit message). For the
    /// Project Home check-in. Reads the documents' own history, so it covers
    /// compacted updates and remote changes alike.
    pub fn activity_since(&self, since_ms: i64) -> Result<Vec<DocActivity>> {
        let since_s = since_ms.div_euclid(1000);
        let mut out = Vec::new();
        for doc_id in self.docs_changed_since(since_ms)? {
            let changes = match self.open_handle(&doc_id) {
                Some(h) => h.read(move |doc| history::changes_since(doc, since_s))?,
                None => history::changes_since(&self.load_copy(&doc_id)?, since_s),
            };
            if !changes.is_empty() {
                out.push(DocActivity { doc_id, changes });
            }
        }
        Ok(out)
    }

    /// Agent settlement records, oldest first, optionally of one session or
    /// one document.
    pub fn settlements(
        &self,
        session: Option<&str>,
        doc_id: Option<&str>,
    ) -> Result<Vec<Settlement>> {
        type Row = (
            i64,
            String,
            String,
            String,
            String,
            i64,
            Vec<u8>,
            Vec<u8>,
            String,
            i64,
        );
        let rows: Vec<Row> = self
            .inner
            .reader()
            .prepare_cached(
                "SELECT id, session, turn, call, doc_id, seq, before_frontiers, after_frontiers, summary, ts
                 FROM agent_settlement WHERE (?1 IS NULL OR session = ?1) AND (?2 IS NULL OR doc_id = ?2)
                 ORDER BY id",
            )?
            .query_map(params![session, doc_id], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        rows.into_iter()
            .map(
                |(id, session, turn, call, doc_id, seq, before, after, summary, ts)| {
                    Ok(Settlement {
                        id,
                        session,
                        turn,
                        call,
                        doc_id,
                        seq,
                        before: Frontiers::decode(&before)?,
                        after: Frontiers::decode(&after)?,
                        summary,
                        ts,
                    })
                },
            )
            .collect()
    }

    /// Delete a document and everything stored for it (updates, snapshot,
    /// head, peer, sync state, history labels, derived rows) in one
    /// transaction, and record it as purged so sync cannot bring it back
    /// ([`crate::purge`]); the Agent journals of a conversation it was go
    /// too. Purging a book's last document also drops the book's
    /// device-local state, Agent journals and the Agent settlements of its
    /// documents; while the book lives, settlements stay (the durable record
    /// of what an Agent did). Refused while the document is open; a
    /// document that is not stored is left alone.
    pub fn purge_doc(&self, doc_id: &str) -> Result<()> {
        self.purge_inner(doc_id, None)
    }

    /// Apply a peer's tombstone even if its document was never uploaded.
    /// Only the catalog can declare a remote book gone. Keep the peer's
    /// timestamp so sync can acknowledge the exact deletion it received.
    pub fn apply_remote_purge(
        &self,
        record: &crate::purge::PurgedDoc,
        catalog: bool,
    ) -> Result<()> {
        validate_doc_id(&record.doc_id)?;
        self.purge_inner(&record.doc_id, Some((record, catalog)))
    }

    fn purge_inner(
        &self,
        doc_id: &str,
        remote: Option<(&crate::purge::PurgedDoc, bool)>,
    ) -> Result<()> {
        use crate::purge::{self, PurgedDoc};
        let changes = {
            let _closed = self.wait_until_closed(|_| Ok(vec![doc_id.to_owned()]))?;
            let conn = self.inner.writer();
            let tx = conn.unchecked_transaction()?;
            let info: Option<(String, Option<String>)> = tx
                .query_row(
                    "SELECT kind, book_id FROM loro_doc WHERE doc_id = ?1",
                    [doc_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let (record, closes_book, uploaded_ms) = if let Some((record, catalog)) = remote {
                let identity = (record.kind.clone(), record.book_id.clone());
                let previous: Option<(String, Option<String>)> = tx
                    .query_row(
                        "SELECT kind, book_id FROM purged_doc WHERE doc_id = ?1",
                        [doc_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                if info
                    .as_ref()
                    .or(previous.as_ref())
                    .is_some_and(|stored| *stored != identity)
                {
                    return Err(StoreError::OtherDocument(doc_id.into()));
                }
                if previous.is_some() {
                    tx.execute(
                        "UPDATE purged_doc SET uploaded_ms = COALESCE(uploaded_ms, ?2)
                         WHERE doc_id = ?1",
                        params![doc_id, now_ms()],
                    )?;
                    tx.commit()?;
                    return Ok(());
                }
                (record.clone(), catalog, Some(now_ms()))
            } else if let Some((kind, book_id)) = info {
                let record = PurgedDoc {
                    doc_id: doc_id.into(),
                    kind,
                    book_id,
                    purged_ms: now_ms(),
                };
                (record, true, None)
            } else {
                return Ok(());
            };
            let mut changes = purge::purge_doc_rows(&tx, &record, closes_book, uploaded_ms)?;
            if let Some(book) = record.book_id.as_deref()
                && purge::book_purged(&tx, book)?
            {
                changes.extend(purge::forget_book_rows(&tx, book)?);
            }
            tx.commit()?;
            changes
        };
        self.notify_local(LocalChange::new("doc", doc_id, LocalChangeKind::Delete));
        for change in changes {
            self.notify_local(change);
        }
        Ok(())
    }

    /// Wait for the holders of `docs` to finish closing. While the guard is
    /// held, no document can be opened. [`StoreError::AlreadyOpen`] when one
    /// of them is in use.
    pub(crate) fn wait_until_closed(
        &self,
        docs: impl Fn(&Connection) -> Result<Vec<String>>,
    ) -> Result<impl Sized + '_> {
        let mut slots = self.inner.docs.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let wanted = docs(&self.inner.reader())?;
            let mut closing = false;
            for doc_id in wanted {
                match slots.get(&doc_id) {
                    None => {}
                    Some(slot) if slot.is_live() => {
                        return Err(StoreError::AlreadyOpen(doc_id));
                    }
                    Some(_) => closing = true,
                }
            }
            if !closing {
                return Ok(slots);
            }
            slots = self
                .inner
                .docs_changed
                .wait(slots)
                .unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Derive and store the index of a document that is not open, from a
    /// copy loaded from SQLite. Returns false when nothing was written (no
    /// deriver, nothing derived for this kind, or the index is current).
    pub fn reindex_doc(&self, doc_id: &str) -> Result<bool> {
        self.reindex(doc_id, false)
    }

    /// [`Self::reindex_doc`]; `background` (the catch-up, [`crate::catch_up`])
    /// leaves an open document to its holder, which derives it when idle
    /// anyway, instead of taking a handle on it: a handle held there would
    /// make a `close` at that moment refuse.
    fn reindex(&self, doc_id: &str, background: bool) -> Result<bool> {
        Ok(self.reindex_as(doc_id, background)? == Reindexed::Written)
    }

    pub(crate) fn reindex_as(&self, doc_id: &str, background: bool) -> Result<Reindexed> {
        let unchanged = |written: bool| {
            if written {
                Reindexed::Written
            } else {
                Reindexed::Unchanged
            }
        };
        let Some(deriver) = self.inner.options.deriver.clone() else {
            return Ok(Reindexed::Unchanged);
        };
        if background {
            if self.is_open(doc_id) {
                return Ok(Reindexed::Unchanged);
            }
        } else if let Some(h) = self.open_handle(doc_id) {
            return h.reindex_now().map(unchanged);
        }
        let Some(info) = self.doc_info(doc_id)? else {
            return Err(StoreError::NotFound(doc_id.into()));
        };
        // Indexed meanwhile (sync and the 0.1 import index what they wrote
        // themselves; a holder may have come and gone): nothing to load.
        if self.index_is_current(doc_id)? {
            return Ok(Reindexed::Unchanged);
        }
        // The rows are read with the reader held, the copy is built without
        // it: a large document's import keeps nobody from reading.
        let Some(stored) = read_stored(&self.inner.reader(), doc_id)? else {
            return Ok(Reindexed::Unchanged);
        };
        let doc = self.inner.new_doc();
        let stats = apply_stored(doc_id, &doc, stored)?;
        let input = DeriveInput {
            doc_id,
            kind: &info.kind,
            book_id: info.book_id.as_deref(),
            doc: &doc,
            changes: None,
            held: false,
        };
        let frontiers = doc.oplog_frontiers();
        let derived = deriver.derive(&input);
        // Derived without the lock; written with it, in one transaction. In
        // the background only in a quiet moment; otherwise it is tried again.
        let writer = if background {
            match self.inner.try_background_writer() {
                Some(w) => w,
                None => return Ok(Reindexed::Deferred),
            }
        } else {
            self.inner.writer()
        };
        let book_id = info.book_id.as_deref();
        let written = match derived {
            Some(DerivedUpdate::Full(derived)) => crate::index::write_index(
                &writer,
                &DocIndex {
                    doc_id,
                    book_id,
                    seq: stats.last_seq,
                    frontiers: &frontiers,
                    derived: &derived,
                },
            )?,
            Some(DerivedUpdate::Patch(patch)) => crate::index::write_patch(
                &writer,
                &crate::index::DocPatch {
                    doc_id,
                    book_id,
                    seq: stats.last_seq,
                    frontiers: &frontiers,
                    patch: &patch,
                },
            )?,
            _ => false,
        };
        drop(writer);
        if written {
            self.notify_local(LocalChange::new("index", doc_id, LocalChangeKind::Update));
        }
        Ok(unchanged(written))
    }

    /// Whether the stored index already reflects the document's stored head.
    fn index_is_current(&self, doc_id: &str) -> Result<bool> {
        let conn = self.inner.reader();
        let row: Option<(i64, Option<i64>)> = conn
            .prepare_cached(
                "SELECT h.seq, i.indexed_seq FROM loro_head h
                 LEFT JOIN index_state i ON i.doc_id = h.doc_id WHERE h.doc_id = ?1",
            )?
            .query_row([doc_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        Ok(matches!(row, Some((head, Some(indexed))) if indexed >= head))
    }

    /// Rebuild every stale index now (see [`Self::stale_index_docs`]).
    /// Returns how many were written.
    pub fn rebuild_stale_indexes(&self) -> Result<usize> {
        let mut n = 0;
        for doc_id in self.stale_index_docs()? {
            if self.inner.stopping.load(Ordering::Relaxed) {
                break;
            }
            if self.reindex(&doc_id, false)? {
                n += 1;
            }
        }
        Ok(n)
    }
}
