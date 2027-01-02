//! File watching and writeback scheduling for the open library.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dr_export::Labels;
use dr_model::id::BookId;
use dr_store::Origin;
use dr_workspace::{Subscription, Workspace, WsEvent};
use notify::Watcher;

use crate::{
    disk,
    layout::Names,
    ledger::{Ledger, SCOPE},
    sync::{self, Issue, Pass, Report, Seen},
};

const DISK_CHECK_INTERVAL: Duration = Duration::from_secs(4);

#[derive(Clone)]
pub struct Options {
    /// The folder every project's folder goes in.
    pub root: PathBuf,
    /// Projects with a folder of their own (0.1's 「为本项目单独选择」,
    /// 2026-12-17): the project's folder goes in this one instead of
    /// `root`. Each folder keeps its own ledger, as `root` does.
    pub book_roots: BTreeMap<BookId, PathBuf>,
    pub installation: String,
    pub app: String,
    pub names: Names,
    pub labels: Labels,
    pub author: String,
    pub conflict: String,
    pub quiet: Duration,
    pub max_wait: Duration,
    pub settle: Duration,
    pub composing: Arc<dyn Fn() -> bool + Send + Sync>,
    pub marker: fn(&str) -> Option<String>,
}

impl Options {
    pub fn new(
        root: impl Into<PathBuf>,
        installation: impl Into<String>,
        app: impl Into<String>,
    ) -> Self {
        Self {
            root: root.into(),
            book_roots: BTreeMap::new(),
            installation: installation.into(),
            app: app.into(),
            names: Names {
                contents: "目录".into(),
                assets: "素材库".into(),
                untitled: "未命名".into(),
            },
            labels: Labels::default(),
            author: "Markdown 文件夹".into(),
            conflict: "这一段同时在 Drifting 和外部文件里改过。".into(),
            quiet: Duration::from_secs(5),
            max_wait: Duration::from_secs(30),
            settle: Duration::from_millis(400),
            composing: Arc::new(|| false),
            marker: |_| None,
        }
    }

    /// The folder `book`'s project folder goes in.
    pub fn root_of(&self, book: &BookId) -> &Path {
        self.book_roots.get(book).unwrap_or(&self.root)
    }

    /// Every folder a project's folder goes in: `root` and the projects'
    /// own, once each.
    fn roots(&self) -> BTreeSet<PathBuf> {
        std::iter::once(self.root.clone())
            .chain(self.book_roots.values().cloned())
            .collect()
    }
}

enum Msg {
    Change(BookId),
    /// Paths the watcher reported; empty when it lost track (rescan all).
    Disk(Vec<PathBuf>),
    Sync(mpsc::Sender<Result<Report, String>>),
    Acknowledge(Issue),
    Stop,
}

type IssueListener = Arc<dyn Fn(&[Issue]) + Send + Sync>;
type SyncedListener = Arc<dyn Fn() + Send + Sync>;
type PreservedListener = Arc<dyn Fn(&[PathBuf]) + Send + Sync>;

#[derive(Default)]
struct State {
    issues: BTreeMap<String, Vec<Issue>>,
    listeners: Vec<IssueListener>,
    preserved: Vec<PreservedListener>,
    synced: Vec<SyncedListener>,
}

/// Only this worker advances the ledger or edits files under the chosen
/// roots; synchronous drains join before the library can be replaced.
pub struct Mirror {
    options: Options,
    tx: mpsc::Sender<Msg>,
    shared: Arc<Mutex<State>>,
    /// See [`Self::finish`].
    enough: Arc<AtomicBool>,
    _subscription: Subscription,
    worker: Option<JoinHandle<()>>,
    library: dr_store::Library,
}

impl Mirror {
    /// Never makes a chosen folder: one that is away (moved, renamed, on a
    /// disk not plugged in) comes back with the files it had. A new one
    /// written in its place would later be taken for an older version of
    /// them, or the other way around. The worker waits for it.
    pub fn start(ws: Workspace, mut options: Options) -> std::io::Result<Self> {
        options.root = canonical(&options.root);
        for root in options.book_roots.values_mut() {
            *root = canonical(root);
        }
        let (tx, rx) = mpsc::channel();
        let events = tx.clone();
        let subscription = ws.subscribe(move |event| {
            let book = match event {
                WsEvent::Book(e) if e.origin != Origin::Mirror => Some(&e.book),
                WsEvent::Prose(e) if e.origin != Origin::Mirror => e.book.as_ref(),
                WsEvent::Checkpoints(e) if e.origin != Origin::Mirror => Some(&e.book),
                _ => None,
            };
            if let Some(book) = book {
                let _ = events.send(Msg::Change(book.clone()));
            }
            // Deleted for good, here or on another device: its files go.
            if let WsEvent::Local(change) = event
                && change.table == dr_store::purge::BOOK_TABLE
                && let Ok(book) = BookId::parse(&change.key)
            {
                let _ = events.send(Msg::Change(book));
            }
        });
        let file_events = tx.clone();
        let roots = options.roots();
        let watched = roots.clone();
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            let Ok(event) = event else { return };
            if event.kind.is_access() {
                return;
            }
            if event.need_rescan() {
                let _ = file_events.send(Msg::Disk(Vec::new()));
                return;
            }
            let paths: Vec<_> = event
                .paths
                .into_iter()
                .filter(|p| {
                    let inside = watched
                        .iter()
                        .filter_map(|root| p.strip_prefix(root).ok())
                        .min_by_key(|rest| rest.components().count());
                    !ignored(inside.unwrap_or(p))
                })
                .collect();
            if !paths.is_empty() {
                let _ = file_events.send(Msg::Disk(paths));
            }
        })
        .map_err(std::io::Error::other)?;
        let watch = Watch {
            watcher: Some(watcher),
            roots,
            watched: BTreeSet::new(),
        };
        // What was written for a project tells which files go with it.
        let library = ws.library().clone();
        library.keep_after_purge(SCOPE, true);
        let shared = Arc::new(Mutex::new(State::default()));
        let state = shared.clone();
        let kept = options.clone();
        let enough = Arc::<AtomicBool>::default();
        let told = enough.clone();
        let worker = std::thread::Builder::new()
            .name("dr-mirror".into())
            .spawn(move || run(ws, options, rx, state, told, watch))?;
        Ok(Self {
            options: kept,
            tx,
            shared,
            enough,
            worker: Some(worker),
            library,
            _subscription: subscription,
        })
    }

    pub fn sync_now(&self) -> Result<Report, String> {
        self.ask()?.recv().map_err(|_| gone())?
    }

    /// The last passes before [`Self::stop`], with someone waiting for them.
    /// What changed outside is read, however long that takes. Writing a big
    /// project for the first time can take minutes: `within` from now it
    /// stops between two files ([`Report::cut_short`]), and the next start
    /// writes the rest.
    pub fn finish(&self, within: Duration) -> Result<Report, String> {
        let answer = self.ask()?;
        match answer.recv_timeout(within) {
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.enough.store(true, Ordering::Relaxed);
                answer.recv().map_err(|_| gone())?
            }
            answered => answered.map_err(|_| gone())?,
        }
    }

    fn ask(&self) -> Result<mpsc::Receiver<Result<Report, String>>, String> {
        let (tx, rx) = mpsc::channel();
        self.tx.send(Msg::Sync(tx)).map_err(|_| gone())?;
        Ok(rx)
    }

    pub fn issues(&self) -> Vec<Issue> {
        lock(&self.shared)
            .issues
            .values()
            .flatten()
            .cloned()
            .collect()
    }

    pub fn on_issues(&self, f: impl Fn(&[Issue]) + Send + Sync + 'static) {
        let f = Arc::new(f);
        let current: Vec<Issue> = {
            let mut shared = lock(&self.shared);
            shared.listeners.push(f.clone());
            shared.issues.values().flatten().cloned().collect()
        };
        f(&current);
    }

    pub fn can_acknowledge(&self, issue: &Issue) -> bool {
        preserved_relative(&issue_root(&self.options, issue), issue).is_some()
    }

    /// Queue a durable acknowledgement. Issue listeners see the removal
    /// only after the worker has written it to the same ledger as the pass.
    pub fn acknowledge(&self, issue: Issue) {
        let _ = self.tx.send(Msg::Acknowledge(issue));
    }

    pub fn on_preserved(&self, f: impl Fn(&[PathBuf]) + Send + Sync + 'static) {
        lock(&self.shared).preserved.push(Arc::new(f));
    }

    /// `f` hears each pass that read and wrote everything it covers.
    pub fn on_synced(&self, f: impl Fn() + Send + Sync + 'static) {
        lock(&self.shared).synced.push(Arc::new(f));
    }

    pub fn stop(mut self) {
        self.halt();
    }

    fn halt(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = self.tx.send(Msg::Stop);
            let _ = worker.join();
            self.library.keep_after_purge(SCOPE, false);
        }
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        self.halt();
    }
}

fn gone() -> String {
    "Markdown folder worker stopped".to_owned()
}

/// `root` as the system names it, when it is there.
fn canonical(root: &Path) -> PathBuf {
    root.canonicalize().unwrap_or_else(|_| root.to_path_buf())
}

/// The native watcher and which chosen folders it follows. One that is away
/// is followed once it is back.
struct Watch {
    watcher: Option<notify::RecommendedWatcher>,
    roots: BTreeSet<PathBuf>,
    watched: BTreeSet<PathBuf>,
}

impl Watch {
    fn follow(&mut self) {
        let Some(watcher) = &mut self.watcher else {
            return;
        };
        for root in &self.roots {
            if !root.is_dir() {
                // The system may drop the watch of a folder that left.
                if self.watched.remove(root) {
                    let _ = watcher.unwatch(root);
                }
            } else if !self.watched.contains(root) {
                // The metadata check still finds its changes (`Index::check`).
                match watcher.watch(root, notify::RecursiveMode::Recursive) {
                    Ok(()) => {
                        self.watched.insert(root.clone());
                    }
                    Err(error) => log::warn!("Markdown folder is not watched: {error}"),
                }
            }
        }
    }
}

fn lock(state: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

fn ignored(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str().to_string_lossy().starts_with('.'))
}

/// Which projects the next disk pass covers.
#[derive(Default)]
struct Dirty {
    all: bool,
    books: BTreeSet<BookId>,
}

#[derive(Default)]
struct Schedule {
    app: BTreeMap<BookId, (Instant, Instant)>,
    disk: Option<Instant>,
    dirty: Dirty,
    /// Projects with a file waiting for the author's composition: no pass
    /// runs for them until it ended.
    composing: BTreeSet<BookId>,
    composing_check: Option<Instant>,
}

impl Schedule {
    fn app_due(first: Instant, last: Instant, options: &Options) -> Instant {
        (last + options.quiet).min(first + options.max_wait)
    }

    fn next(&self, options: &Options) -> Option<Instant> {
        self.app
            .values()
            .map(|&(first, last)| Self::app_due(first, last, options))
            .chain(self.disk)
            .chain(self.composing_check)
            .min()
    }

    fn soon(&mut self, at: Instant) {
        self.disk = Some(self.disk.map_or(at, |previous| previous.min(at)));
    }

    fn disk_changed(&mut self, now: Instant, options: &Options, target: Target) {
        match target {
            Target::None => return,
            Target::All => self.dirty.all = true,
            Target::Book(book) => {
                self.dirty.books.insert(book);
            }
        }
        self.soon(now + options.settle);
    }

    /// A pass left files waiting: only their projects are looked at again,
    /// and a composition is waited out without any pass.
    fn retry(&mut self, report: &Report, options: &Options) {
        let later = Instant::now() + options.settle.max(Duration::from_millis(100));
        if !report.retry.is_empty() {
            self.dirty.books.extend(report.retry.iter().cloned());
            self.soon(later);
        }
        if !report.composing.is_empty() {
            self.composing.extend(report.composing.iter().cloned());
            self.composing_check = Some(self.composing_check.map_or(later, |at| at.min(later)));
        }
    }
}

enum Target {
    None,
    All,
    Book(BookId),
}

/// Projects a pass could not finish: the chosen folder is away, a file or
/// folder cannot be read or written, the disk is full, a program may still
/// be writing a file. Nothing tells when that ends, so the metadata check
/// has a pass try again.
#[derive(Default)]
struct Stuck {
    all: bool,
    books: BTreeSet<BookId>,
}

impl Stuck {
    /// `covered`: the projects the pass was for (all when `None`).
    fn note(&mut self, report: &Report, covered: Option<&BTreeSet<BookId>>) {
        match covered {
            Some(books) => self.books.retain(|book| !books.contains(book)),
            None => *self = Self::default(),
        }
        self.books.extend(report.writing.iter().cloned());
        for issue in report.issues.iter().filter(|issue| issue.stops()) {
            match BookId::parse(&issue.book) {
                Ok(book) => {
                    self.books.insert(book);
                }
                Err(_) => self.all = true,
            }
        }
    }
}

/// The project folders as the last passes left them.
#[derive(Default)]
struct Index {
    books: BTreeMap<BookId, Seen>,
    /// What the last metadata check found.
    checked: BTreeMap<PathBuf, disk::Stat>,
}

impl Index {
    fn absorb(&mut self, report: &Report) {
        self.books.retain(|book, _| !report.gone.contains(book));
        for (book, seen) in &report.seen {
            // The completed projection is already a polling baseline. A
            // missed deletion before the first poll must not become invisible.
            self.checked.extend(seen.files.clone());
            self.books.insert(book.clone(), seen.clone());
        }
    }

    /// The project a reported path belongs to. The App's own writes (the
    /// size and time the ledger recorded) and folders are not changes.
    fn classify(&self, path: &Path) -> Target {
        for (book, seen) in &self.books {
            if !path.starts_with(&seen.dir) {
                continue;
            }
            if let Some(stat) = seen.files.get(path)
                && disk::stat(path).ok().flatten() == Some(*stat)
            {
                return Target::None;
            }
            if std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
                return Target::None;
            }
            return Target::Book(book.clone());
        }
        Target::All
    }

    /// Native watchers can delay or drop an event. A Markdown file whose
    /// size or time is neither what the ledger recorded nor what the last
    /// check found changed outside.
    fn check(&mut self) -> BTreeSet<BookId> {
        let mut now = BTreeMap::new();
        let mut changed = BTreeSet::new();
        for (book, seen) in &self.books {
            let Ok(files) = sync::disk_markdown(&seen.dir, "", "") else {
                // A missing, replaced or inaccessible project directory also
                // needs a pass when the native watcher misses its event.
                changed.insert(book.clone());
                continue;
            };
            for file in files {
                if let Ok(path) = disk::checked(&seen.dir, &file, false)
                    && let Ok(Some(stat)) = disk::stat(&path)
                {
                    if seen.files.get(&path) != Some(&stat)
                        && self.checked.get(&path) != Some(&stat)
                    {
                        changed.insert(book.clone());
                    }
                    now.insert(path, stat);
                }
            }
            let gone = seen.files.keys().any(|path| {
                path.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("md"))
                    && !now.contains_key(path)
                    && self.checked.contains_key(path)
            });
            if gone
                || seen.kept.iter().any(|path| {
                    std::fs::symlink_metadata(path)
                        .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
                })
            {
                changed.insert(book.clone());
            }
        }
        self.checked = now;
        changed
    }
}

/// Metadata checks run so far (the no-notification test waits for one).
#[cfg(test)]
static CHECKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn run(
    ws: Workspace,
    options: Options,
    rx: mpsc::Receiver<Msg>,
    state: Arc<Mutex<State>>,
    enough: Arc<AtomicBool>,
    mut watch: Watch,
) {
    let mut pass = Pass::new(&ws, &options);
    pass.write_no_more_once(enough.clone());
    pass.read_everything_once();
    watch.follow();
    let mut stuck = Stuck::default();
    let mut schedule = Schedule {
        disk: Some(Instant::now()),
        dirty: Dirty {
            all: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut index = Index::default();
    let mut check_disk_at = Instant::now() + DISK_CHECK_INTERVAL;
    let mut running = true;
    while running {
        let due = schedule
            .next(&options)
            .map_or(check_disk_at, |due| due.min(check_disk_at));
        let message = rx.recv_timeout(due.saturating_duration_since(Instant::now()));
        let now = Instant::now();
        match message {
            Ok(Msg::Change(book)) => {
                schedule
                    .app
                    .entry(book)
                    .and_modify(|(_, last)| *last = now)
                    .or_insert((now, now));
            }
            Ok(Msg::Disk(paths)) if paths.is_empty() => {
                schedule.disk_changed(now, &options, Target::All);
            }
            Ok(Msg::Disk(paths)) => {
                for path in paths {
                    let target = index.classify(&path);
                    schedule.disk_changed(now, &options, target);
                }
            }
            Ok(Msg::Sync(reply)) => {
                schedule = Schedule::default();
                let result = pass.run();
                if let Ok(report) = &result {
                    publish(&state, report, None);
                    stuck.note(report, None);
                    index.absorb(report);
                    schedule.retry(report, &options);
                }
                let _ = reply.send(result.map_err(|e| e.to_string()));
            }
            Ok(Msg::Acknowledge(issue)) => {
                let root = issue_root(&options, &issue);
                if let Err(err) = acknowledge(ws.library(), &root, &state, &issue) {
                    log::warn!("Markdown folder acknowledgement: {err}");
                }
            }
            Ok(Msg::Stop) => {
                // Nothing may be written any more: the pass before read all.
                if !enough.load(Ordering::Relaxed) {
                    match pass.run() {
                        Ok(report) => publish(&state, &report, None),
                        Err(err) => log::warn!("Markdown folder final pass: {err}"),
                    }
                }
                running = false;
                continue;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if check_disk_at <= now {
            watch.follow();
            if stuck.all {
                schedule.disk_changed(now, &options, Target::All);
            }
            for book in &stuck.books {
                schedule.disk_changed(now, &options, Target::Book(book.clone()));
            }
            for book in index.check() {
                schedule.disk_changed(now, &options, Target::Book(book));
            }
            #[cfg(test)]
            CHECKS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            check_disk_at = Instant::now() + DISK_CHECK_INTERVAL;
        }
        if schedule.composing_check.is_some_and(|at| at <= now) {
            schedule.composing_check = None;
            if (options.composing)() {
                schedule.composing_check =
                    Some(Instant::now() + options.settle.max(Duration::from_millis(100)));
            } else {
                let waiting = std::mem::take(&mut schedule.composing);
                schedule.dirty.books.extend(waiting);
                schedule.soon(now);
            }
        }
        if schedule.disk.is_some_and(|due| due <= now) {
            schedule.disk = None;
            let dirty = std::mem::take(&mut schedule.dirty);
            let books = (!dirty.all).then_some(&dirty.books);
            // Ingest disk edits now. A file watcher must not bypass a
            // pending App writeback deadline (including our own file events).
            match pass.reconcile(books, |book| !schedule.app.contains_key(book)) {
                Ok(report) => {
                    publish(&state, &report, books);
                    stuck.note(&report, books);
                    index.absorb(&report);
                    schedule.retry(&report, &options);
                }
                Err(err) => log::warn!("Markdown folder: {err}"),
            }
        }
        let due: Vec<_> = schedule
            .app
            .iter()
            .filter(|&(_, &(first, last))| Schedule::app_due(first, last, &options) <= now)
            .map(|(book, _)| book.clone())
            .collect();
        for book in due {
            schedule.app.remove(&book);
            let books = BTreeSet::from([book]);
            match pass.reconcile(Some(&books), |_| true) {
                Ok(report) => {
                    publish(&state, &report, Some(&books));
                    stuck.note(&report, Some(&books));
                    index.absorb(&report);
                    schedule.retry(&report, &options);
                }
                Err(err) => log::warn!("Markdown folder: {err}"),
            }
        }
    }
}

/// The folder the project of `issue` goes in.
fn issue_root(options: &Options, issue: &Issue) -> PathBuf {
    canonical(match BookId::parse(&issue.book) {
        Ok(book) => options.root_of(&book),
        Err(_) => &options.root,
    })
}

/// A project's folder name can change between reporting and clicking.
fn preserved_relative<'a>(root: &Path, issue: &'a Issue) -> Option<&'a Path> {
    let mut parts = issue.kept.as_deref()?.strip_prefix(root).ok()?.components();
    parts.next()?;
    let relative = parts.as_path();
    relative
        .starts_with(Path::new(disk::META_DIR).join("preserved"))
        .then_some(relative)
}

fn acknowledge(
    lib: &dr_store::Library,
    root: &Path,
    shared: &Mutex<State>,
    issue: &Issue,
) -> dr_store::Result<()> {
    let (Ok(book), Some(kept)) = (BookId::parse(&issue.book), preserved_relative(root, issue))
    else {
        return Ok(());
    };
    Ledger::new(lib, &book, root).acknowledge(kept, issue.problem)?;
    let (listeners, current) = {
        let mut state = lock(shared);
        let Some(issues) = state.issues.get_mut(&issue.book) else {
            return Ok(());
        };
        let count = issues.len();
        issues.retain(|active| {
            active.problem != issue.problem || preserved_relative(root, active) != Some(kept)
        });
        if count == issues.len() {
            return Ok(());
        }
        if issues.is_empty() {
            state.issues.remove(&issue.book);
        }
        (
            state.listeners.clone(),
            state.issues.values().flatten().cloned().collect::<Vec<_>>(),
        )
    };
    for listener in listeners {
        listener(&current);
    }
    Ok(())
}

/// `books`: the projects the pass covered (all when `None`). An issue about
/// the chosen folder itself is replaced by every pass.
fn publish(state: &Mutex<State>, report: &Report, books: Option<&BTreeSet<BookId>>) {
    let (listeners, current, preserved, synced) = {
        let mut state = lock(state);
        let before = state.issues.clone();
        let unreachable = report.issues.iter().any(|issue| issue.book.is_empty());
        let failed: BTreeSet<_> = report
            .issues
            .iter()
            .filter(|issue| {
                !issue.book.is_empty()
                    && !report.seen.keys().any(|book| book.as_str() == issue.book)
            })
            .map(|issue| issue.book.as_str())
            .collect();
        state.issues.retain(|book, issues| {
            if book.is_empty() {
                return false;
            }
            if unreachable || books.is_some_and(|books| !books.iter().any(|b| b.as_str() == book)) {
                return true;
            }
            // A failed project never reached settle, so it cannot confirm
            // that its previously preserved files have been dealt with.
            if failed.contains(book.as_str()) {
                issues.retain(|issue| issue.kept.is_some());
                return !issues.is_empty();
            }
            false
        });
        for issue in &report.issues {
            let issues = state.issues.entry(issue.book.clone()).or_default();
            if !issues.contains(issue) {
                issues.push(issue.clone());
            }
        }
        let listeners = if state.issues == before {
            Vec::new()
        } else {
            state.listeners.clone()
        };
        let current: Vec<_> = state.issues.values().flatten().cloned().collect();
        let synced = if report.waiting || state.issues.values().flatten().any(Issue::stops) {
            Vec::new()
        } else {
            state.synced.clone()
        };
        (listeners, current, state.preserved.clone(), synced)
    };
    for listener in listeners {
        listener(&current);
    }
    if !report.preserved.is_empty() {
        for listener in preserved {
            listener(&report.preserved);
        }
    }
    for listener in synced {
        listener();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dr_testkit::seed::{DEFAULT_SEED, Preset, acceptance::novel_entry, generate_v3};
    use dr_workspace::Actor;
    use serde_json::json;
    use std::fs;

    #[test]
    fn partial_pass_callbacks_keep_unrelated_and_unreachable_notices() {
        let first = BookId::parse("first").unwrap();
        let second = BookId::parse("second").unwrap();
        let issue = |book: &BookId| Issue {
            book: book.to_string(),
            doc: None,
            title: book.to_string(),
            path: PathBuf::from("folder"),
            problem: sync::Problem::Frontmatter,
            kept: None,
        };
        let shared = Mutex::new(State::default());
        let (tx, rx) = mpsc::channel();
        lock(&shared).listeners.push(Arc::new(move |issues| {
            tx.send(issues.to_vec()).unwrap();
        }));
        publish(
            &shared,
            &Report {
                issues: vec![issue(&first), issue(&second)],
                ..Default::default()
            },
            None,
        );
        assert_eq!(rx.recv().unwrap().len(), 2);
        publish(&shared, &Report::default(), Some(&BTreeSet::from([first])));
        assert_eq!(rx.recv().unwrap(), vec![issue(&second)]);
        let mut inaccessible = issue(&second);
        inaccessible.book.clear();
        inaccessible.problem = sync::Problem::Disk;
        publish(
            &shared,
            &Report {
                issues: vec![inaccessible],
                ..Default::default()
            },
            None,
        );
        let current = rx.recv().unwrap();
        assert_eq!(current.len(), 2);
        assert!(current.contains(&issue(&second)));
    }

    #[test]
    fn own_writes_and_composition_waits_do_not_schedule_full_passes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("body.md");
        fs::write(&path, b"owned bytes").unwrap();
        let book = BookId::parse("book").unwrap();
        let seen = Seen {
            dir: folder.path().to_path_buf(),
            files: BTreeMap::from([(path.clone(), disk::stat(&path).unwrap().unwrap())]),
            ..Default::default()
        };
        let mut index = Index::default();
        index.books.insert(book.clone(), seen);
        assert!(matches!(index.classify(&path), Target::None));
        assert!(index.check().is_empty());
        fs::write(&path, b"outside bytes").unwrap();
        assert!(matches!(index.classify(&path), Target::Book(id) if id == book));
        assert_eq!(index.check(), BTreeSet::from([book.clone()]));
        assert!(index.check().is_empty());
        let mut schedule = Schedule::default();
        schedule.retry(
            &Report {
                composing: BTreeSet::from([book.clone()]),
                waiting: true,
                ..Default::default()
            },
            &Options::new(folder.path(), "test", "test"),
        );
        assert!(schedule.disk.is_none());
        assert!(!schedule.dirty.all && schedule.dirty.books.is_empty());
        assert_eq!(schedule.composing, BTreeSet::from([book]));
        assert!(schedule.composing_check.is_some());
    }

    #[test]
    fn a_failed_project_pass_keeps_its_preserved_issues_until_a_successful_pass() {
        let book = BookId::parse("book").unwrap();
        let kept = Issue {
            book: book.to_string(),
            doc: Some("body:entry/mod-prose".into()),
            title: "preserved change".into(),
            path: PathBuf::from("project/body.md"),
            problem: sync::Problem::FieldConflict,
            kept: Some(PathBuf::from("project/.drifting/preserved/body.md")),
        };
        for problem in [
            sync::Problem::Disk,
            sync::Problem::UnsafePath,
            sync::Problem::OwnedElsewhere,
        ] {
            for partial in [false, true] {
                let shared = Mutex::new(State::default());
                let books = BTreeSet::from([book.clone()]);
                let selected = partial.then_some(&books);
                publish(
                    &shared,
                    &Report {
                        issues: vec![kept.clone()],
                        ..Default::default()
                    },
                    None,
                );
                let failure = Issue {
                    book: book.to_string(),
                    doc: None,
                    title: "unavailable project".into(),
                    path: PathBuf::from("project"),
                    problem,
                    kept: None,
                };
                let failed = Report {
                    issues: vec![failure.clone()],
                    ..Default::default()
                };
                publish(&shared, &failed, selected);
                publish(&shared, &failed, selected);
                assert_eq!(
                    lock(&shared).issues[book.as_str()],
                    vec![kept.clone(), failure]
                );
                let successful = Report {
                    seen: BTreeMap::from([(
                        book.clone(),
                        Seen {
                            dir: PathBuf::from("project"),
                            files: BTreeMap::new(),
                            ..Default::default()
                        },
                    )]),
                    ..Default::default()
                };
                publish(&shared, &successful, selected);
                assert!(lock(&shared).issues.is_empty());
            }
        }
    }

    #[test]
    fn a_missing_project_folder_schedules_a_pass_without_a_native_event() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("project");
        fs::create_dir(&dir).unwrap();
        let path = dir.join("body.md");
        fs::write(&path, b"projected body").unwrap();
        let book = BookId::parse("book").unwrap();
        let mut index = Index::default();
        index.books.insert(
            book.clone(),
            Seen {
                dir: dir.clone(),
                files: BTreeMap::from([(path.clone(), disk::stat(&path).unwrap().unwrap())]),
                ..Default::default()
            },
        );
        assert!(index.check().is_empty());
        fs::rename(&dir, root.path().join("moved-project")).unwrap();
        assert_eq!(index.check(), BTreeSet::from([book.clone()]));
        // A regular file at the old directory name is also an error to report.
        fs::write(&dir, b"unavailable mount").unwrap();
        assert_eq!(index.check(), BTreeSet::from([book]));
        assert_eq!(
            fs::read(root.path().join("moved-project/body.md")).unwrap(),
            b"projected body"
        );
        assert_eq!(fs::read(&dir).unwrap(), b"unavailable mount");
    }

    #[test]
    fn a_file_removed_before_the_first_poll_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("body.md");
        fs::write(&path, b"projected body").unwrap();
        let book = BookId::parse("book").unwrap();
        let mut index = Index::default();
        index.absorb(&Report {
            seen: BTreeMap::from([(
                book.clone(),
                Seen {
                    dir: dir.path().to_path_buf(),
                    files: BTreeMap::from([(path.clone(), disk::stat(&path).unwrap().unwrap())]),
                    ..Default::default()
                },
            )]),
            ..Default::default()
        });
        fs::remove_file(path).unwrap();
        assert_eq!(index.check(), BTreeSet::from([book]));
    }

    #[test]
    fn a_missed_disk_event_is_recovered_while_the_app_is_idle() {
        let db = tempfile::tempdir().unwrap();
        let output = tempfile::tempdir().unwrap();
        let ws = Workspace::open_dir(db.path(), "mirror-acceptance").unwrap();
        let seeded = generate_v3(Preset::Tiny, DEFAULT_SEED).unwrap();
        let book = seeded.books[0].book_id().clone();
        seeded.write_to(ws.library()).unwrap();
        seeded.write_files_to(ws.library()).unwrap();
        let title = "监听补扫";
        let entry = novel_entry(&ws, book.as_str(), "tpl-chapter", title, Some("灯还亮着。"));
        let doc = format!("body:{}/mod-prose", entry["id"].as_str().unwrap());
        let options = Options {
            settle: Duration::ZERO,
            ..Options::new(output.path(), "test-installation", "test-app")
        };

        // Drive the real scheduler without a native watcher or App changes.
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::spawn({
            let ws = ws.clone();
            let options = options.clone();
            move || {
                let unwatched = Watch {
                    watcher: None,
                    roots: BTreeSet::new(),
                    watched: BTreeSet::new(),
                };
                run(ws, options, rx, Arc::default(), Arc::default(), unwatched)
            }
        });
        let (reply, ack) = mpsc::channel();
        tx.send(Msg::Sync(reply)).unwrap();
        let report = ack.recv_timeout(Duration::from_secs(60)).unwrap().unwrap();
        assert!(!report.waiting, "{report:?}");
        let path = Pass::new(&ws, &options)
            .folder(&book)
            .unwrap()
            .unwrap()
            .join("书稿")
            .join(format!("{title}.md"));
        // The old implementation initialized its polling baseline here,
        // after the first pass. Editing before this check hid that bug.
        let checked = CHECKS.load(std::sync::atomic::Ordering::SeqCst);
        let start = Instant::now();
        while CHECKS.load(std::sync::atomic::Ordering::SeqCst) == checked {
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(25));
        }
        let changed = fs::read_to_string(&path)
            .unwrap()
            .replace("灯还亮着。", "灯已熄了。");
        fs::write(path, changed).unwrap();

        let start = Instant::now();
        loop {
            let read = ws
                .call(&Actor::User, "prose.read", json!({"doc":doc}))
                .unwrap();
            if read["output"]["paragraphs"][0]["text"] == "灯已熄了。" {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "{read:?}");
            std::thread::sleep(Duration::from_millis(25));
        }
        tx.send(Msg::Stop).unwrap();
        worker.join().unwrap();
    }

    /// A library with a chapter, for a real worker over a chosen folder.
    struct Live {
        _db: tempfile::TempDir,
        out: tempfile::TempDir,
        ws: Workspace,
        book: BookId,
        doc: String,
        options: Options,
    }

    impl Live {
        fn new() -> Self {
            let db = tempfile::tempdir().unwrap();
            let out = tempfile::tempdir().unwrap();
            let ws = Workspace::open_dir(db.path(), "mirror-acceptance").unwrap();
            let seeded = generate_v3(Preset::Tiny, DEFAULT_SEED).unwrap();
            let book = seeded.books[0].book_id().clone();
            seeded.write_to(ws.library()).unwrap();
            let entry = novel_entry(
                &ws,
                book.as_str(),
                "tpl-chapter",
                "拔盘",
                Some("灯还亮着。"),
            );
            let root = out.path().join("稿");
            fs::create_dir(&root).unwrap();
            Self {
                doc: format!("body:{}/mod-prose", entry["id"].as_str().unwrap()),
                options: Options {
                    settle: Duration::from_millis(20),
                    quiet: Duration::from_millis(50),
                    ..Options::new(root, "test-installation", "test-app")
                },
                _db: db,
                out,
                ws,
                book,
            }
        }

        fn start(&self) -> Mirror {
            Mirror::start(self.ws.clone(), self.options.clone()).unwrap()
        }

        fn root(&self) -> PathBuf {
            self.out.path().join("稿")
        }

        fn file(&self) -> PathBuf {
            Pass::new(&self.ws, &self.options)
                .folder(&self.book)
                .unwrap()
                .unwrap()
                .join("书稿/拔盘.md")
        }

        fn replace(&self, find: &str, replace: &str) {
            self.ws
                .call(
                    &Actor::User,
                    "prose.replace",
                    json!({"doc": self.doc, "find": find, "replace": replace}),
                )
                .unwrap();
        }

        fn text(&self) -> String {
            self.ws
                .call(&Actor::User, "prose.read", json!({"doc": self.doc}))
                .unwrap()["output"]["paragraphs"][0]["text"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    }

    fn eventually(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(20), "never: {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Every file a program would show under `root`, and what it says.
    fn shown(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut folders = vec![root.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let shown = path.strip_prefix(root).unwrap().to_path_buf();
                if ignored(&shown) {
                    continue;
                }
                if path.is_dir() {
                    folders.push(path);
                } else {
                    files.insert(shown, fs::read(&path).unwrap());
                }
            }
        }
        files
    }

    /// The author quits while a big project is written for the first time:
    /// the App does not stay until all of it is there. The starts after it
    /// write the rest, and the folder is what one undisturbed pass writes.
    #[test]
    fn a_writing_cut_short_by_quitting_goes_on_at_the_next_start() {
        let live = Live::new();
        for n in 0..60 {
            let (title, text) = (format!("第{n}夜"), format!("第{n}夜，灯还亮着。"));
            novel_entry(
                &live.ws,
                live.book.as_str(),
                "tpl-chapter",
                &title,
                Some(&text),
            );
        }
        let whole = live.out.path().join("一次写完");
        fs::create_dir(&whole).unwrap();
        let undisturbed = Options::new(&whole, "test-installation", "test-app");
        Pass::new(&live.ws, &undisturbed).run().unwrap();
        let whole = shown(&whole);

        for within in [0, 10, 30] {
            let mirror = live.start();
            let report = mirror.finish(Duration::from_millis(within)).unwrap();
            mirror.stop();
            assert!(report.issues.is_empty(), "{report:?}");
            // How far the later ones get is the machine's to say.
            if within == 0 {
                assert!(report.cut_short);
                assert!(shown(&live.root()).len() < whole.len());
            }
        }
        let mirror = live.start();
        let report = mirror.sync_now().unwrap();
        mirror.stop();
        assert!(!report.cut_short && report.issues.is_empty(), "{report:?}");
        assert_eq!(shown(&live.root()), whole);

        // What changed outside is read all the same.
        let file = live.file();
        let changed = fs::read_to_string(&file).unwrap().replace("亮着", "没灭");
        fs::write(&file, changed).unwrap();
        std::thread::sleep(live.options.settle * 2);
        let mirror = live.start();
        mirror.finish(Duration::ZERO).unwrap();
        mirror.stop();
        assert_eq!(live.text(), "灯还没灭。");
    }

    /// The folder was renamed, moved or on a disk not plugged in when the App
    /// started: it is not made again, what is written meanwhile stays, and
    /// both sides go on once it is back.
    #[test]
    fn a_folder_that_is_away_at_the_start_is_waited_for() {
        let live = Live::new();
        let mirror = live.start();
        mirror.sync_now().unwrap();
        mirror.stop();
        let away = live.out.path().join("稿2");
        fs::rename(live.root(), &away).unwrap();

        let mirror = live.start();
        let synced = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        mirror.on_synced({
            let synced = synced.clone();
            move || {
                synced.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        });
        eventually("the folder is said to be away", || {
            mirror
                .issues()
                .iter()
                .any(|i| i.problem == sync::Problem::Disk && i.path == live.root())
        });
        live.replace("灯还亮着。", "灯还亮着。门关上了。");
        std::thread::sleep(Duration::from_millis(300));
        assert!(!live.root().exists(), "made again in its place");
        assert_eq!(synced.load(std::sync::atomic::Ordering::SeqCst), 0);

        fs::rename(&away, live.root()).unwrap();
        eventually("what was written reaches the file", || {
            fs::read_to_string(live.file()).is_ok_and(|t| t.contains("灯还亮着。门关上了。"))
        });
        assert_eq!(live.text(), "灯还亮着。门关上了。");
        eventually("nothing is wrong any more", || mirror.issues().is_empty());
        assert!(synced.load(std::sync::atomic::Ordering::SeqCst) > 0);
        let file = live.file();
        let changed = fs::read_to_string(&file).unwrap().replace("门关", "窗关");
        fs::write(&file, changed).unwrap();
        eventually("an edit outside reaches the App", || {
            live.text() == "灯还亮着。窗关上了。"
        });
        mirror.stop();
    }

    /// Nothing in the App changes and no file does when a disk has room again
    /// or a folder may be written again.
    #[cfg(unix)]
    #[test]
    fn a_file_that_could_not_be_written_is_written_once_it_can_be() {
        use std::os::unix::fs::PermissionsExt as _;
        let live = Live::new();
        let mirror = live.start();
        mirror.sync_now().unwrap();
        let file = live.file();
        let folder = file.parent().unwrap().to_owned();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
        live.replace("灯还亮着。", "灯灭了。");
        eventually("the folder is said not to take writes", || {
            mirror
                .issues()
                .iter()
                .any(|i| i.problem == sync::Problem::Unwritable && i.path.ends_with("拔盘.md"))
        });
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        eventually("the file is written", || {
            fs::read_to_string(&file).unwrap().contains("灯灭了。")
        });
        eventually("nothing is wrong any more", || mirror.issues().is_empty());
        mirror.stop();
    }
}
