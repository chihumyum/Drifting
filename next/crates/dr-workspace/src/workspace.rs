//! The workspace: the open library, the open books and prose documents, the
//! event bus, the journal, and the entry points every caller uses.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};

use dr_doc::prose::{BorrowedProse, ProseReader};
use dr_doc::v3::CollectionV3 as Collection;
use dr_model::DocId;
use dr_model::id::{BookId, EntryId};
use dr_store::{
    DocHandle, Library, LibraryOptions, LibrarySubscription, OpenDoc, StoreError, StoreEvent,
};
use serde_json::Value;

use crate::actor::Actor;
use crate::cx::{Cx, Faults, Gate, Invocation, Outcome};
use crate::error::{Result, WsError};
use crate::events::{
    self, BookChanged, Bus, CheckpointsChanged, EntityChange, LayoutChanged, ProseChanged, Removed,
    RemovedEntity, StatsChanged, Subscription, WsEvent, book_changes, layout_scopes, prose_ranges,
    side_keys, touched_blocks_near,
};
use crate::guard::{Guards, Observation, RecordKey, RecordObservation, WritePreconditions};
use crate::holder::{self, lock};
use crate::journal::{Journal, JournalEntry};
use crate::nav::NavTarget;
use crate::registry::{Access, Op, Spec, registry};
use crate::sync::{SyncController, SyncNowOutput, SyncStatusSnapshot};

/// Every `<scope>/<mode>` position map stored in `layout:<book>`.
pub type LayoutPositions = BTreeMap<String, BTreeMap<String, (f64, f64)>>;

/// What running a journal step's inverses gives: their effects, the
/// inverses that take them back (`None`: not reversible), and whether
/// something was left as it is ([`Outcome::kept`]).
struct StepDone {
    effects: Vec<crate::cx::Effect>,
    back: Option<Vec<Invocation>>,
    kept: bool,
}

/// Options of a workspace.
#[derive(Clone)]
pub struct WorkspaceOptions {
    /// Prose documents kept open at once (least recently used close first).
    pub max_open_prose: usize,
    /// Test hook: fail named points of the write path.
    #[doc(hidden)]
    pub faults: Option<Arc<Faults>>,
}

impl Default for WorkspaceOptions {
    fn default() -> Self {
        Self {
            max_open_prose: 16,
            faults: None,
        }
    }
}

/// `LibraryOptions` with the workspace's hooks: dr-doc's style configuration
/// on every Loro document and dr-index's deriver for the derived index
/// (paragraphs, outline, references and dr-text's word counts, from Loro
/// diffs).
pub fn library_options(app_version: &str) -> LibraryOptions {
    let mut o = LibraryOptions::new(app_version);
    dr_index::attach(&mut o);
    o.validate_import = Some(Arc::new(|id, doc, updates| {
        let content =
            |what: &'static str| move |refusal: dr_doc::UpdateRefusal| refused(what, id, refusal);
        match DocId::parse(id) {
            Ok(DocId::Book(book)) => {
                for bytes in updates {
                    validate_book_header(&book, bytes)?;
                }
                let merged =
                    dr_doc::incoming::merged_copy(doc, updates).map_err(content("book import"))?;
                // Nothing yet: every update waits for something.
                if !merged.oplog_vv().is_empty() && !dr_doc::v3::is_book_doc(&merged) {
                    return Err(StoreError::Invalid {
                        what: "book import",
                        value: "a current-format book is required".into(),
                    });
                }
                Ok(())
            }
            Ok(DocId::Conversation(conversation)) => {
                dr_doc::conversation::validate_updates(&conversation, doc, updates)
                    .map_err(content("conversation import"))
            }
            Ok(DocId::ProjectTemplate(template)) => {
                dr_doc::project_template::validate_updates(&template, doc, updates)
                    .map_err(content("project-template import"))
            }
            Ok(DocId::Module(module)) => {
                dr_doc::custom_module::validate_updates(&module, doc, updates)
                    .map_err(content("module import"))
            }
            Ok(DocId::Skill(skill)) => dr_doc::skill::validate_updates(&skill, doc, updates)
                .map_err(content("skill import")),
            _ => Ok(()),
        }
    }));
    o
}

/// dr-doc's refusal of incoming updates to `doc_id` as the store tells it.
fn refused(what: &'static str, doc_id: &str, refusal: dr_doc::UpdateRefusal) -> StoreError {
    use dr_doc::UpdateRefusal;
    match refusal {
        UpdateRefusal::Unreadable(e) => StoreError::Loro(e),
        UpdateRefusal::OtherDocument(found) => {
            StoreError::OtherDocument(format!("{found}, not {doc_id}"))
        }
        UpdateRefusal::MissingDependencies => StoreError::MissingDependencies(doc_id.into()),
        UpdateRefusal::Content(value) => StoreError::Invalid { what, value },
    }
}

/// A complete old-format payload must be rejected before registration, even
/// when its marker would lose a merge against a newly created v3 genesis.
/// Partial v3 updates may omit meta entirely; the holder validates the merge.
fn validate_book_header(book: &BookId, bytes: &[u8]) -> dr_store::Result<()> {
    let incoming = loro::LoroDoc::new();
    dr_doc::schema::configure(&incoming);
    incoming.import(bytes)?;
    let meta = incoming.get_map("meta");
    if meta.get("v").is_some() && !dr_doc::v3::is_book_doc(&incoming) {
        return Err(StoreError::Invalid {
            what: "book import",
            value: "a current-format book is required; reimport into a new library".into(),
        });
    }
    if let Some(identity) = meta.get("book")
        && !matches!(identity, loro::ValueOrContainer::Value(loro::LoroValue::String(ref id)) if id.as_str()==book.as_str())
    {
        return Err(StoreError::OtherDocument(format!(
            "another book, not {book}"
        )));
    }
    Ok(())
}

/// An open book: its holder, a reader sharing the holder's document, and
/// the query caches.
pub(crate) struct BookSlot {
    pub book: BookId,
    pub handle: DocHandle,
    pub reader_v3: dr_doc::v3::BookReaderV3,
    pub link_names: std::sync::Mutex<(u64, Option<crate::autolink::SlotLinkCache>)>,
    /// Each entry's own 「自动链接」, liveness, title, and aliases after the
    /// last commit that could change one (`BookViewV3::auto_link_tracks`):
    /// tracks switches turned on and newly created/restored/renamed/aliased
    /// auto-linked entries ([`crate::autolink::backfill`]).
    #[allow(clippy::type_complexity)]
    pub switches:
        std::sync::Mutex<BTreeMap<dr_model::id::EntryId, (bool, bool, String, Vec<String>)>>,
}

impl BookSlot {
    pub(crate) fn is_v3(&self) -> bool {
        self.handle.doc().with_doc(dr_doc::v3::is_book_doc)
    }
}

/// An open `stats:<book>` or `checkpoints:<book>` document (`kernel-v4.md`
/// §8). Kept open like the book document, closed with it.
pub(crate) struct SideSlot {
    pub book: BookId,
    pub handle: DocHandle,
}

/// An open prose document: its holder and a reader sharing its document.
pub(crate) struct ProseSlot {
    pub doc: DocId,
    pub book: Option<BookId>,
    pub handle: DocHandle,
    pub reader: ProseReader,
    /// The undo history of every editor open on the document
    /// ([`crate::ProseSession`]).
    pub editors: Mutex<Vec<std::sync::Weak<Mutex<dr_doc::undo::ProseUndo>>>>,
}

/// dr-doc's deterministic background repair of a book document, as one
/// write with origin `repair` when there is anything to repair (cheap to
/// ask: dr-doc's `needs_repair`). Run when a book opens and after remote
/// updates arrive. The author is told what it saved ([`Rescued`]) and what
/// it could not ([`Lost`]).
fn repair_book(inner: &Inner, slot: &BookSlot) -> Result<()> {
    let bodiless = bodiless(inner, slot)?;
    if bodiless.is_empty() && !slot.reader_v3.view().needs_repair() {
        return Ok(());
    }
    let book = slot.book.clone();
    let (rescued, lost) =
        holder::write(&slot.handle, dr_store::Origin::Repair, None, move |doc| {
            let b = dr_doc::v3::BorrowedBookV3::new(doc, &book)?;
            let lost = |entry, title| Lost {
                book: book.clone(),
                entry,
                title,
            };
            let plan = b.view().repair_plan();
            if !plan.is_empty() {
                b.txn().apply_repair(&plan)?;
            }
            let v = b.view();
            let rescued: Vec<_> = plan
                .rescued
                .into_iter()
                .map(|r| Rescued {
                    book: book.clone(),
                    title: r.title,
                    from: r.from,
                    home: r.home.and_then(|h| v.entry_raw(&h)).map(|h| h.title),
                    entry: r.id,
                })
                .collect();
            let mut gone: Vec<_> = plan.gone.into_iter().map(|g| lost(g.id, g.title)).collect();
            for id in bodiless {
                let entries: BTreeMap<_, _> = v
                    .entries_raw()
                    .into_iter()
                    .map(|e| (e.id.clone(), e))
                    .collect();
                let Some(e) = entries.get(&id) else { continue };
                let with = if e.is_trashed() {
                    dr_model::v3::trashed_with(&entries, &id)
                } else {
                    gone.push(lost(id.clone(), e.title.clone()));
                    [id].into()
                };
                b.txn().entries().purge_entries(&with, e.parent.as_ref())?;
            }
            Ok((rescued, gone))
        })?;
    for r in &rescued {
        log::warn!("book {}: entry {} had lost its place", r.book, r.entry);
    }
    if !rescued.is_empty() {
        lock(&inner.rescued).extend(rescued);
        events::publish(&inner.bus, &WsEvent::Rescued(slot.book.clone()));
    }
    inner.tell_lost(lost);
    Ok(())
}

/// The entries of the book whose bodies were deleted for good on another
/// device (only [`entry.purge`](crate::commands) deletes one while its book
/// stays) while they were being moved, or taken out of Recently Deleted,
/// here: what was deleted for good stays so (`kernel-v5.md` §16), and nobody
/// could write in them.
fn bodiless(inner: &Inner, slot: &BookSlot) -> Result<BTreeSet<EntryId>> {
    let library = &inner.lib;
    let book = slot.book.as_str();
    let purged = library.purged_docs(Some(book))?;
    // Those open in an editor are deleted once closed.
    let waiting = library.quarantined()?.into_iter().filter(|aside| {
        aside.reason == dr_store::QuarantineReason::Busy && aside.book_id.as_deref() == Some(book)
    });
    let bodies = purged
        .into_iter()
        .map(|doc| doc.doc_id)
        .chain(waiting.filter_map(|aside| aside.subject))
        .filter_map(|doc| match DocId::parse(&doc) {
            Ok(DocId::Body(body)) => Some(body.entry().clone()),
            _ => None,
        })
        .collect();
    Ok(slot.reader_v3.view().stored_among(bodies))
}

/// An entry deleted for good whose changes from before the deletion was
/// known went with it: words written in it here, or where it was put.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lost {
    pub book: BookId,
    pub entry: EntryId,
    pub title: String,
}

/// An entry that was being put into another one while a second device deleted
/// that for good: it lives on, one level up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rescued {
    pub book: BookId,
    pub entry: dr_model::id::EntryId,
    pub title: String,
    /// The title of the entry deleted for good.
    pub from: String,
    /// The title of the one it lives in now; `None`: the outermost level.
    pub home: Option<String>,
}

/// dr-doc's block-id repair of a prose document (duplicate ids a merge can
/// make), as one write with origin `repair`; nothing is stored when there is
/// nothing to repair.
pub(crate) fn repair_prose(slot: &ProseSlot) -> Result<()> {
    let doc_id = slot.doc.clone();
    holder::write(&slot.handle, dr_store::Origin::Repair, None, move |doc| {
        BorrowedProse::new(doc, &doc_id)?.txn().repair_block_ids()?;
        Ok(())
    })
}

#[derive(Default)]
struct ProseSlots {
    tick: u64,
    map: HashMap<DocId, (u64, Arc<ProseSlot>)>,
}

static NEXT_WS_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub(crate) struct Inner {
    pub id: u64,
    pub lib: Library,
    pub options: WorkspaceOptions,
    books: Mutex<HashMap<BookId, Arc<BookSlot>>>,
    /// Books being deleted for good now: nothing opens them again meanwhile
    /// ([`Workspace::purge_book`]).
    purging: Mutex<BTreeSet<BookId>>,
    pub shelf: Mutex<crate::commands::book::ShelfCache>,
    /// Books whose own document the last `book.shelf` could not read.
    pub unreadable: Mutex<BTreeSet<BookId>>,
    gates: Mutex<HashMap<BookId, Arc<Gate>>>,
    prose: Mutex<ProseSlots>,
    /// The open documents beside each book (`stats:`, `checkpoints:`).
    side: Mutex<HashMap<DocId, Arc<SideSlot>>>,
    pub bus: Bus,
    pub journal: Journal,
    pub library_gate: Arc<Gate>,
    subscription: Mutex<Option<LibrarySubscription>>,
    /// Whether each template document held a template when last seen (by
    /// `storyline.list` / `category.list`, or after its last commit): a
    /// commit that flips it is reported as a change to its owner
    /// ([`Inner::template_flip`]).
    /// The author's `editor.auto_entity_links` (`crate::autolink`).
    auto_links: std::sync::atomic::AtomicBool,
    /// Linking what is written when a switch goes on
    /// ([`crate::autolink::backfill`]).
    pub(crate) backfill: Arc<crate::autolink::backfill::Backfill>,
    active_book: Mutex<Option<BookId>>,
    /// [`Workspace::take_rescued`].
    rescued: Mutex<Vec<Rescued>>,
    /// [`Workspace::take_lost`], and which were told of before.
    lost: Mutex<(Vec<Lost>, BTreeSet<EntryId>)>,
    sync_controller: Mutex<Option<Arc<dyn SyncController>>>,
    /// Saves template working copies over their templates after each write
    /// (`WORKING-COPY-LOCAL`).
    pub(crate) saver: Arc<crate::working_copy::Saver>,
}

/// Listen to the library's events (the caches and the bus follow them),
/// holding the workspace weakly.
fn subscribe(inner: &Arc<Inner>) {
    inner.saver.resume();
    let weak: Weak<Inner> = Arc::downgrade(inner);
    let sub = inner.lib.subscribe(move |e| {
        if let Some(inner) = weak.upgrade() {
            inner.on_store_event(e);
            inner.saver.on_event(&weak, &inner.lib, e);
        }
    });
    *lock(&inner.subscription) = Some(sub);
}

/// Why [`Workspace::try_shutdown`] did not close the library, with the
/// workspace handed back.
pub struct ShutdownRefused {
    pub error: WsError,
    /// The workspace, open as before. `None` only when the library refused
    /// to close and a workspace could not be opened over it again (its
    /// journal could not be read); the library is then dropped.
    pub workspace: Option<Workspace>,
}

impl std::fmt::Debug for ShutdownRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShutdownRefused")
            .field("error", &self.error)
            .field("workspace", &self.workspace.is_some())
            .finish()
    }
}

/// Weak handle to a [`Workspace`] that does not block [`Workspace::try_shutdown`].
#[derive(Clone)]
pub struct WeakWorkspace {
    inner: Weak<Inner>,
}

impl WeakWorkspace {
    #[must_use]
    pub fn upgrade(&self) -> Option<Workspace> {
        self.inner.upgrade().map(|inner| Workspace { inner })
    }
}

/// The command and query layer over one library. Cheap to clone.
#[derive(Clone)]
pub struct Workspace {
    pub(crate) inner: Arc<Inner>,
}

impl Workspace {
    /// A workspace over `lib`. Open the library with [`library_options`] so
    /// documents get dr-doc's configuration and the derived index its
    /// deriver.
    pub fn open(lib: Library, options: WorkspaceOptions) -> Result<Self> {
        let inner = Arc::new(Inner {
            id: NEXT_WS_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            journal: Journal::open(lib.clone())?,
            lib,
            options,
            books: Mutex::default(),
            purging: Mutex::default(),
            shelf: Mutex::default(),
            unreadable: Mutex::default(),
            gates: Mutex::default(),
            prose: Mutex::default(),
            side: Mutex::default(),
            bus: Bus::default(),
            library_gate: Arc::default(),
            subscription: Mutex::new(None),
            auto_links: std::sync::atomic::AtomicBool::new(true),
            backfill: Arc::default(),
            rescued: Mutex::default(),
            lost: Mutex::default(),
            active_book: Mutex::new(None),
            sync_controller: Mutex::new(None),
            saver: Arc::default(),
        });
        inner.backfill.attach(Arc::downgrade(&inner));
        subscribe(&inner);
        // What a file on its way in left when the app was cut short.
        match inner.lib.collect_asset_garbage() {
            Ok(found) if found.removed_orphans > 0 => {
                log::info!(
                    "workspace: {} unfinished files removed",
                    found.removed_orphans
                );
            }
            Ok(_) => {}
            Err(e) => log::warn!("workspace: unfinished files: {e}"),
        }
        Ok(Self { inner })
    }

    /// Process-unique identifier of this workspace instance (safe for in-memory
    /// and disk libraries alike).
    pub fn instance_id(&self) -> u64 {
        self.inner.id
    }

    /// Open (or create) the library in `root` with the workspace's hooks.
    pub fn open_dir(root: impl AsRef<Path>, app_version: &str) -> Result<Self> {
        let lib = Library::open(root.as_ref(), library_options(app_version))?;
        Self::open(lib, WorkspaceOptions::default())
    }

    /// Whether commands link names in the text they write (the author's
    /// `editor.auto_entity_links`, on by default; see [`crate::autolink`]).
    pub fn auto_links(&self) -> bool {
        self.inner
            .auto_links
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The shell passes the author's setting on whenever it changes.
    /// Turned on, what was written while it was off gets its links: every
    /// book open now and every other one when it next opens
    /// ([`crate::autolink::backfill`]).
    pub fn set_auto_links(&self, on: bool) {
        let was = self
            .inner
            .auto_links
            .swap(on, std::sync::atomic::Ordering::Relaxed);
        if on && !was {
            self.inner.backfill.request_every_book();
        }
    }

    /// Wait until the links a switch turned on asked for are written
    /// ([`crate::autolink::backfill`]), at most `timeout`; whether they are.
    /// For tests and measurements: the app never waits for them.
    pub fn wait_for_link_backfill(&self, timeout: std::time::Duration) -> bool {
        self.inner.backfill.wait_idle(timeout)
    }

    pub fn library(&self) -> &Library {
        &self.inner.lib
    }

    /// This device's writing-day key (`writing_day.record`), when the
    /// library was opened with F2's `Device` (`LibraryOptions::device`).
    pub fn writing_device(&self) -> Option<String> {
        self.inner
            .lib
            .options()
            .device
            .as_ref()
            .map(|d| d.writing_device_key())
    }

    #[must_use]
    pub fn downgrade(&self) -> WeakWorkspace {
        WeakWorkspace {
            inner: Arc::downgrade(&self.inner),
        }
    }

    /// Close every open document and wait for their holders (the library
    /// stays open; close it with `Library::close`).
    pub fn close(&self) {
        // Linking what is written stops at its next document; what is left
        // waits for each book's next opening.
        self.inner
            .backfill
            .pause(std::time::Duration::from_secs(5), true);
        // A working copy's last writes go over its template first.
        if let Err(e) = self.flush_working_copies() {
            log::warn!("saving working copies before closing: {e}");
        }
        self.inner.saver.stop();
        self.close_slots();
        lock(&self.inner.subscription).take();
        lock(&self.inner.sync_controller).take();
    }

    /// Close the open documents nobody else holds; (closed, still in use).
    fn close_slots(&self) -> (usize, usize) {
        let mut kept = 0;
        let mut can_close = |h: &DocHandle, refs: usize| {
            if refs > 1 || h.has_unpersisted() {
                kept += 1;
                false
            } else {
                true
            }
        };
        let books: Vec<_> = lock(&self.inner.books)
            .extract_if(|_, s| can_close(&s.handle, Arc::strong_count(s)))
            .map(|(_, s)| s)
            .collect();
        let prose: Vec<_> = lock(&self.inner.prose)
            .map
            .extract_if(|_, (_, s)| can_close(&s.handle, Arc::strong_count(s)))
            .map(|(_, (_, s))| s)
            .collect();
        let side: Vec<_> = lock(&self.inner.side)
            .extract_if(|_, s| can_close(&s.handle, Arc::strong_count(s)))
            .map(|(_, s)| s)
            .collect();
        let mut closed = 0;
        let handles = books
            .into_iter()
            .map(|s| Arc::try_unwrap(s).map(|s| s.handle).map_err(drop))
            .chain(
                prose
                    .into_iter()
                    .map(|s| Arc::try_unwrap(s).map(|s| s.handle).map_err(drop)),
            )
            .chain(
                side.into_iter()
                    .map(|s| Arc::try_unwrap(s).map(|s| s.handle).map_err(drop)),
            );
        for h in handles {
            match h {
                Ok(h) => {
                    h.close();
                    closed += 1;
                }
                Err(_) => kept += 1,
            }
        }
        (closed, kept)
    }

    fn open_handles(&self) -> Vec<DocHandle> {
        let books = lock(&self.inner.books);
        let prose = lock(&self.inner.prose);
        let side = lock(&self.inner.side);
        books
            .values()
            .map(|s| s.handle.clone())
            .chain(prose.map.values().map(|(_, s)| s.handle.clone()))
            .chain(side.values().map(|s| s.handle.clone()))
            .collect()
    }

    /// Final checkpoint while the outgoing workspace is still recoverable:
    /// fails while a document holds words that are not on the disk. One
    /// that has none does not, whatever its file is like.
    /// Never wait for the holder with a slot map locked.
    pub fn flush_unsaved(&self) -> Result<()> {
        for handle in self.open_handles() {
            if let Err(e) = handle.flush() {
                if handle.has_unpersisted() {
                    return Err(e.into());
                }
                log::warn!("{}: nothing to save, and {e}", handle.doc_id());
            }
        }
        Ok(())
    }

    /// Brings the derived index up to date of each open document edited since
    /// its last quiet moment, and what is counted from it with it. The
    /// documents stay open.
    pub fn index_open_documents(&self) {
        for handle in self.open_handles() {
            if let Err(e) = handle.catch_up_index() {
                log::warn!("{}: indexing failed: {e}", handle.doc_id());
            }
        }
    }

    /// After the fallible release checkpoint, bring the derived index of each open
    /// document up to date and let each holder finish its queue, write its
    /// closing history label and compact, so the next start has nothing to
    /// rebuild. A document still in use (an editing session) is indexed but
    /// stays open. The workspace stays usable: a later command opens what it
    /// needs again.
    pub fn before_quit(&self) -> QuitReport {
        let started = std::time::Instant::now();
        let mut report = QuitReport::default();
        // Linking what is written stops at its next document and carries on
        // when the book next opens.
        self.inner
            .backfill
            .pause(std::time::Duration::from_secs(2), false);
        if let Err(e) = self.flush_working_copies() {
            log::warn!("saving working copies before quitting: {e}");
        }
        let handles = self.open_handles();
        for h in &handles {
            if let Err(e) = h.reindex_now() {
                log::warn!("{}: indexing before quit failed: {e}", h.doc_id());
            }
        }
        drop(handles);
        let (closed, kept) = self.close_slots();
        report.closed = closed;
        report.in_use = kept;
        if let Err(e) = self.library().checkpoint() {
            log::warn!("the last words stay in the library's log: {e}");
        }
        report.ms = started.elapsed().as_secs_f64() * 1e3;
        report
    }

    /// Close every document, then the library itself (this must be the last
    /// clone of the workspace). The workspace is gone either way;
    /// [`Self::try_shutdown`] hands it back on refusal.
    pub fn shutdown(self) -> Result<()> {
        self.try_shutdown().map_err(|r| r.error)
    }

    /// [`Self::shutdown`], but a refusal hands the workspace back, as
    /// dr-store's `Library::try_close` hands the library back: still open
    /// over the same library (its documents closed and reopened when next
    /// asked for, its listener subscribed again, the author's setting
    /// kept), so a library swap that cannot close the old library can carry
    /// on with it.
    pub fn try_shutdown(self) -> std::result::Result<(), ShutdownRefused> {
        if let Err(error) = self.flush_unsaved() {
            return Err(ShutdownRefused {
                error,
                workspace: Some(self),
            });
        }
        self.close();
        // An event being delivered on a holder or index thread holds the
        // workspace for a moment (the listener upgrades its weak reference);
        // the subscription is gone, so wait for those to finish.
        let mut arc = self.inner;
        let mut tries = 0;
        let inner = loop {
            match Arc::try_unwrap(arc) {
                Ok(inner) => break inner,
                Err(back) if tries < 2000 => {
                    arc = back;
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                Err(back) => {
                    subscribe(&back);
                    return Err(ShutdownRefused {
                        error: WsError::Internal("other clones of the workspace are alive".into()),
                        workspace: Some(Workspace { inner: back }),
                    });
                }
            }
        };
        let (options, auto_links) = (
            inner.options.clone(),
            inner.auto_links.load(std::sync::atomic::Ordering::Relaxed),
        );
        let mut lib = inner.lib.clone();
        drop(inner);
        // The library refused: a workspace over it again.
        let hand_back = |lib: Library, error: WsError| {
            let workspace = match Workspace::open(lib, options.clone()) {
                Ok(ws) => {
                    ws.set_auto_links(auto_links);
                    Some(ws)
                }
                Err(e) => {
                    log::error!(
                        "the workspace could not be opened again after a refused close: {e}"
                    );
                    None
                }
            };
            ShutdownRefused { error, workspace }
        };
        // dr-store's background index rebuild (started when the library
        // opened) briefly holds a handle on a document it finds open; a close
        // that lands then is refused with the library handed back. Try again
        // for up to a second.
        for _ in 0..200 {
            match lib.try_close() {
                Ok(()) => return Ok(()),
                Err(refused) if matches!(refused.error, StoreError::DocumentsOpen(_)) => {
                    lib = refused.library;
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(refused) => return Err(hand_back(refused.library, refused.error.into())),
            }
        }
        match lib.try_close() {
            Ok(()) => Ok(()),
            Err(refused) => Err(hand_back(refused.library, refused.error.into())),
        }
    }

    /// Run a command or query by type.
    pub fn run<O: Op>(&self, actor: &Actor, input: O::Input) -> Result<Outcome<O::Output>> {
        let spec = registry()
            .get(O::NAME)
            .ok_or_else(|| WsError::UnknownCommand(O::NAME.into()))?;
        let cx = Cx::new(self, actor, spec);
        let out = O::run(&cx, input);
        self.finish(cx, out, true)
    }

    /// Run a command or query by name with JSON input (Agent tools, MCP, the
    /// dev CLI). The result is the [`Outcome`] as JSON.
    pub fn call(&self, actor: &Actor, name: &str, input: Value) -> Result<Value> {
        let o = self.call_outcome(actor, name, input, true)?;
        serde_json::to_value(o).map_err(|e| WsError::Internal(e.to_string()))
    }

    /// Read a book or prose document and its committed version together.
    /// Deep JSON is a canonical observation, not a replacement prose format.
    pub fn observe(&self, id: &str) -> Result<Observation> {
        let doc = DocId::parse(id).map_err(|e| WsError::Invalid(e.to_string()))?;
        let handle = match &doc {
            DocId::Book(book) => self.book_slot(book)?.handle.clone(),
            DocId::Stats(book) | DocId::Checkpoints(book) | DocId::Layout(book) => {
                self.side_handle(&doc, book)?
            }
            _ if doc.profile().is_some() => self.prose_slot(&doc)?.handle.clone(),
            _ => {
                return Err(WsError::Invalid(
                    "observe requires a book, prose or side document".into(),
                ));
            }
        };
        let id = doc.to_string();
        handle.read(move |doc| -> Result<Observation> {
            Ok(Observation {
                doc: id,
                version: crate::naming::frontiers_hex(&doc.oplog_frontiers()),
                value: serde_json::to_value({
                    // Getters can expose a never-authored empty root in the live
                    // Loro arena. Observe committed operations, so a reopen and
                    // a read-only query at the same frontier have identical JSON.
                    let committed = loro::LoroDoc::new();
                    committed
                        .import(
                            &doc.export(loro::ExportMode::all_updates())
                                .map_err(|e| WsError::Internal(e.to_string()))?,
                        )
                        .map_err(|e| WsError::Internal(e.to_string()))?;
                    committed.get_deep_value()
                })
                .map_err(|e| WsError::Internal(e.to_string()))?,
            })
        })?
    }

    /// The committed version of a book or prose document, from a holder read
    /// job. Unlike [`Self::observe`] it reads no content and costs the same
    /// however long the document's history is.
    pub fn version(&self, id: &str) -> Result<String> {
        let doc = DocId::parse(id).map_err(|e| WsError::Invalid(e.to_string()))?;
        let handle = match &doc {
            DocId::Book(book) => self.book_slot(book)?.handle.clone(),
            DocId::Stats(book) | DocId::Checkpoints(book) | DocId::Layout(book) => {
                self.side_handle(&doc, book)?
            }
            _ if doc.profile().is_some() => self.prose_slot(&doc)?.handle.clone(),
            _ => {
                return Err(WsError::Invalid(
                    "a version belongs to a book, prose or side document".into(),
                ));
            }
        };
        Ok(handle.read(|doc| crate::naming::frontiers_hex(&doc.oplog_frontiers()))?)
    }

    /// Read every `<scope>/<mode>` position map stored in `layout:<book>`
    /// (empty when `layout:<book>` has not been written yet).
    pub fn layout_positions(&self, book: &str) -> Result<LayoutPositions> {
        let b = BookId::parse(book).map_err(|e| WsError::Invalid(e.to_string()))?;
        let Some(side) = self.side_slot(&DocId::Layout(b.clone()), &b, false)? else {
            return Ok(BTreeMap::new());
        };
        let all = side.handle.read(move |doc| -> Result<_> {
            Ok(dr_doc::side::BorrowedLayout::new(doc, &b)?
                .view()
                .all_positions())
        })??;
        Ok(all
            .into_iter()
            .map(|(k, map)| {
                (
                    k,
                    map.into_iter()
                        .map(|(id, pt)| (id.to_string(), pt))
                        .collect(),
                )
            })
            .collect())
    }

    /// The left-sidebar tab `layout:<book>` remembers the project is on, as
    /// stored (`None` when none was chosen or `layout:<book>` has not been
    /// written yet). It may name a tab that is gone; `project.get` reads that
    /// as none ([`crate::commands::v3::types::Project::with_selected_tab`]).
    pub fn stored_tab(&self, book: &str) -> Result<Option<String>> {
        let b = BookId::parse(book).map_err(|e| WsError::Invalid(e.to_string()))?;
        let Some(side) = self.side_slot(&DocId::Layout(b.clone()), &b, false)? else {
            return Ok(None);
        };
        let tab = side.handle.read(move |doc| -> Result<_> {
            Ok(dr_doc::side::BorrowedLayout::new(doc, &b)?.view().tab())
        })??;
        Ok(tab.map(|t| t.to_string()))
    }

    /// Whether `book` is a canonical v3 book. A book this workspace has open
    /// is one; otherwise its stored document is looked at without opening
    /// it, so a book in an older format is left untouched.
    pub fn is_v3_book(&self, book: &BookId) -> Result<bool> {
        if lock(&self.inner.books).contains_key(book) {
            return Ok(true);
        }
        let copy = self
            .inner
            .lib
            .load_copy(&DocId::Book(book.clone()).to_string())?;
        Ok(dr_doc::v3::is_book_doc(&copy))
    }

    /// Read the stored state of some records of v3 book document `doc`
    /// (`book:<id>`) in one holder read job: hidden and retained data
    /// included, nothing exported or imported, the rest of the book not
    /// decoded. A caller keeps the digests of what a later write replaces or
    /// was derived from and hands them to [`Self::call_guarded`]; a write to
    /// any other record of the same book does not invalidate them.
    pub fn observe_records(&self, doc: &str, keys: &[RecordKey]) -> Result<Vec<RecordObservation>> {
        let DocId::Book(book) = DocId::parse(doc).map_err(|e| WsError::Invalid(e.to_string()))?
        else {
            return Err(WsError::Invalid("records belong to a book document".into()));
        };
        let slot = self.book_slot(&book)?;
        if !slot.is_v3() {
            return Err(WsError::invalid("records belong to a book document"));
        }
        let keys = keys
            .iter()
            .map(|key| Ok((key.clone(), key.parse()?)))
            .collect::<Result<Vec<_>>>()?;
        let id = DocId::Book(book.clone()).to_string();
        slot.handle
            .read(move |doc| crate::guard::observe_records(&id, doc, &book, &keys))?
    }

    /// Run a registered call with its preconditions checked inside each write
    /// job: a version for every prose document, and for a book document the
    /// records the call replaces or was derived from (or the book's version,
    /// for a call that must hold the whole book still).
    /// V3 comment ranges, blocks and reanchors also require the source prose
    /// observation: its check and anchor/quote derivation share one read job.
    /// Later prose edits move stable anchors; quotes remain historical. This
    /// is not a transaction spanning source prose and the book write.
    /// A later failure can follow earlier settled document writes. Never retry
    /// this whole call automatically. Library creation/purge and device-local
    /// recent-page bookkeeping have no document CAS and are refused here.
    /// `history.restore_point` also labels history before its document write;
    /// it needs an owner-provided atomic label-and-write hook before use here.
    pub fn call_guarded(
        &self,
        actor: &Actor,
        name: &str,
        input: Value,
        preconditions: WritePreconditions,
    ) -> Result<Value> {
        let spec = registry()
            .get(name)
            .ok_or_else(|| WsError::UnknownCommand(name.into()))?;
        let guards = Guards::parse(preconditions)?;
        if spec.name == "history.restore_point" {
            return Err(WsError::Invalid(
                "guarded history restore requires atomic label-and-write support".into(),
            ));
        }
        if spec.access == Access::Write
            && (spec.concurrency == crate::registry::Concurrency::Library
                || spec.name == "recent.touch")
        {
            return Err(WsError::Invalid(
                "guarded calls do not support library-level or device-local writes".into(),
            ));
        }
        let cx = Cx::guarded(self, actor, spec, guards);
        let out = (spec.call)(&cx, input);
        let outcome = self.finish(cx, out, true)?;
        serde_json::to_value(outcome).map_err(|e| WsError::Internal(e.to_string()))
    }

    pub(crate) fn call_outcome(
        &self,
        actor: &Actor,
        name: &str,
        input: Value,
        journal: bool,
    ) -> Result<Outcome<Value>> {
        match name {
            "sync.status" => {
                if !input.is_null() && input.as_object().is_none_or(|m| !m.is_empty()) {
                    return Err(WsError::Invalid("sync.status takes an empty object".into()));
                }
                let output = serde_json::to_value(self.sync_status())
                    .map_err(|e| WsError::Internal(e.to_string()))?;
                return Ok(Outcome {
                    output,
                    effects: Vec::new(),
                    undo: None,
                    journal: None,
                    kept: false,
                });
            }
            "sync.now" => {
                if !input.is_null() && input.as_object().is_none_or(|m| !m.is_empty()) {
                    return Err(WsError::Invalid("sync.now takes an empty object".into()));
                }
                let output = serde_json::to_value(self.sync_now()?)
                    .map_err(|e| WsError::Internal(e.to_string()))?;
                return Ok(Outcome {
                    output,
                    effects: Vec::new(),
                    undo: None,
                    journal: None,
                    kept: false,
                });
            }
            _ => {}
        }
        let spec: &'static Spec = registry()
            .get(name)
            .ok_or_else(|| WsError::UnknownCommand(name.into()))?;
        let cx = Cx::new(self, actor, spec);
        let out = (spec.call)(&cx, input);
        self.finish(cx, out, journal)
    }

    /// The saved project template `book` is the working copy of (编辑模板的
    /// 工作区, `WORKING-COPY-LOCAL`), when it is one and still stored.
    pub fn working_copy_template(&self, book: &str) -> Result<Option<String>> {
        Ok(self.working_copy_note(book)?.map(|n| n.template))
    }

    /// Whether `book` is a template's working copy (still stored).
    pub fn is_working_copy(&self, book: &str) -> Result<bool> {
        Ok(self.inner.lib.local_book(book)?.is_some())
    }

    /// The books the last `book.shelf` left out because their stored bytes
    /// are damaged: still in the library, on no list. Not one of an older
    /// format, and not one that was busy or going.
    pub fn unreadable_books(&self) -> Vec<BookId> {
        holder::lock(&self.inner.unreadable)
            .iter()
            .cloned()
            .collect()
    }

    /// Every book that is a template's working copy (still stored).
    pub fn working_copy_books(&self) -> Result<std::collections::BTreeSet<String>> {
        Ok(self
            .inner
            .lib
            .local_books()?
            .into_iter()
            .map(|b| b.book_id)
            .collect())
    }

    pub(crate) fn working_copy_note(
        &self,
        book: &str,
    ) -> Result<Option<crate::working_copy::CopyNote>> {
        Ok(self
            .inner
            .lib
            .local_book(book)?
            .map(|b| crate::working_copy::CopyNote::parse(&b.note)))
    }

    /// Save, now, every working copy with writes not yet saved over its
    /// template (they save themselves a moment after each write;
    /// [`Self::close`] and [`Self::before_quit`] call this).
    pub fn flush_working_copies(&self) -> Result<()> {
        self.inner.saver.flush(self)
    }

    /// Attach (or clear) the runtime sync controller backing `sync.status` and `sync.now`.
    pub fn set_sync_controller(&self, controller: Option<Arc<dyn SyncController>>) {
        *lock(&self.inner.sync_controller) = controller;
    }

    /// Current sync health and pending local upload counts for this workspace.
    pub fn sync_status(&self) -> SyncStatusSnapshot {
        if let Some(ctrl) = lock(&self.inner.sync_controller).clone() {
            return ctrl.status();
        }
        let pending_docs = self
            .inner
            .lib
            .docs_with_local_changes()
            .map(|d| d.len())
            .unwrap_or(0);
        let pending_assets = self
            .inner
            .lib
            .assets_pending_upload()
            .map(|a| a.len())
            .unwrap_or(0);
        let pending_purges = self
            .inner
            .lib
            .purges_to_upload()
            .map(|p| p.len())
            .unwrap_or(0);
        SyncStatusSnapshot {
            pending_docs,
            pending_assets,
            pending_purges,
            ..SyncStatusSnapshot::default()
        }
    }

    /// Trigger an immediate sync cycle when Hosted Sync is active.
    pub fn sync_now(&self) -> Result<SyncNowOutput> {
        let Some(ctrl) = lock(&self.inner.sync_controller).clone() else {
            return Err(WsError::Conflict(
                "Hosted Sync is not active in local-only mode".into(),
            ));
        };
        ctrl.sync_now()
    }

    /// Bring this device and its account in step; `None` when they are not
    /// afterwards, whatever kept them.
    pub(crate) fn sync_settle(&self) -> Option<crate::sync::Settled> {
        let ctrl = lock(&self.inner.sync_controller).clone()?;
        ctrl.settle()
    }

    /// Record which book is currently open on screen in the shell so remote
    /// purges never close an active book's cached slots behind the author's back.
    pub fn set_active_book(&self, book: Option<BookId>) {
        *lock(&self.inner.active_book) = book;
    }

    pub fn active_book(&self) -> Option<BookId> {
        lock(&self.inner.active_book).clone()
    }

    pub(crate) fn publish_purged(&self, book: BookId) {
        publish_purged(&self.inner.bus, book);
    }

    /// Release an unheld cached slot in `Workspace` right before a remote
    /// `DocPurge` runs on `doc_id`. Never releases a document held by an open
    /// editor (`ProseSession`), an active book on screen, or another reader.
    pub fn release_idle_doc_for_remote_purge(&self, doc_id: &str) -> bool {
        let Ok(doc) = DocId::parse(doc_id) else {
            return false;
        };
        let active_book = lock(&self.inner.active_book).clone();
        match doc {
            DocId::Book(book) => {
                if active_book.as_ref() == Some(&book) {
                    return false;
                }
                {
                    let prose = lock(&self.inner.prose);
                    if prose.map.values().any(|(_, s)| {
                        s.book.as_ref() == Some(&book)
                            && (Arc::strong_count(s) > 1 || s.handle.has_unpersisted())
                    }) {
                        return false;
                    }
                }
                let removed = {
                    let mut books = lock(&self.inner.books);
                    if books
                        .get(&book)
                        .is_some_and(|s| Arc::strong_count(s) == 1 && !s.handle.has_unpersisted())
                    {
                        books.remove(&book)
                    } else {
                        None
                    }
                };
                if let Some(slot) = removed
                    && let Ok(slot) = Arc::try_unwrap(slot)
                {
                    slot.handle.close();
                    return true;
                }
                false
            }
            side @ (DocId::Stats(_) | DocId::Checkpoints(_) | DocId::Layout(_)) => {
                let removed = {
                    let mut map = lock(&self.inner.side);
                    match map.get(&side) {
                        Some(slot)
                            if Some(&slot.book) != active_book.as_ref()
                                && Arc::strong_count(slot) == 1
                                && !slot.handle.has_unpersisted() =>
                        {
                            map.remove(&side)
                        }
                        _ => None,
                    }
                };
                if let Some(slot) = removed
                    && let Ok(slot) = Arc::try_unwrap(slot)
                {
                    slot.handle.close();
                    return true;
                }
                false
            }
            DocId::Conversation(_)
            | DocId::ProjectTemplate(_)
            | DocId::Module(_)
            | DocId::Skill(_) => false,
            other => {
                let removed = {
                    let mut prose = lock(&self.inner.prose);
                    if let Some((_, slot)) = prose.map.get(&other) {
                        if (slot.book.is_some() && slot.book == active_book)
                            || Arc::strong_count(slot) > 1
                            || slot.handle.has_unpersisted()
                        {
                            None
                        } else {
                            prose.map.remove(&other).map(|(_, s)| s)
                        }
                    } else {
                        None
                    }
                };
                if let Some(slot) = removed
                    && let Ok(slot) = Arc::try_unwrap(slot)
                {
                    slot.handle.close();
                    return true;
                }
                false
            }
        }
    }

    /// Run dr-doc's post-merge deterministic repair on `doc_id` if its slot is
    /// currently open in `Workspace`.
    pub fn repair_after_sync(&self, doc_id: &str) {
        let Ok(doc) = DocId::parse(doc_id) else {
            return;
        };
        match doc {
            DocId::Book(book) => {
                let slot = lock(&self.inner.books).get(&book).cloned();
                if let Some(slot) = slot {
                    let _ = repair_book(&self.inner, &slot);
                }
            }
            DocId::Module(id) => crate::commands::v3::custom_module::sync_open_books(self, &id),
            DocId::Conversation(_) | DocId::ProjectTemplate(_) | DocId::Skill(_) => {}
            other => {
                let slot = lock(&self.inner.prose)
                    .map
                    .get(&other)
                    .map(|(_, s)| s.clone());
                if let Some(slot) = slot {
                    let _ = repair_prose(&slot);
                }
            }
        }
    }

    /// What repairs saved since this was last asked, for the author to be told
    /// (after [`WsEvent::Rescued`], and once for what came before).
    pub fn take_rescued(&self) -> Vec<Rescued> {
        std::mem::take(&mut *lock(&self.inner.rescued))
    }

    /// What went with entries deleted for good since this was last asked, as
    /// [`Self::take_rescued`].
    pub fn take_lost(&self) -> Vec<Lost> {
        std::mem::take(&mut lock(&self.inner.lost).0)
    }

    /// Another device deleted the body `doc_id` for good, and with it words
    /// that were only here ([`crate::sync::unsent_words`]).
    pub fn words_lost(&self, book: &str, doc_id: &str) {
        let (Ok(book), Ok(DocId::Body(body))) = (BookId::parse(book), DocId::parse(doc_id)) else {
            return;
        };
        let entry = body.entry().clone();
        let slot = lock(&self.inner.books).get(&book).cloned();
        let title = match slot {
            Some(slot) => slot.reader_v3.view().title_even_gone(&entry),
            None => self
                .library()
                .load_copy(&format!("book:{book}"))
                .ok()
                .and_then(|doc| {
                    let b = dr_doc::v3::BorrowedBookV3::new(&doc, &book).ok()?;
                    b.view().title_even_gone(&entry)
                }),
        };
        self.inner.tell_lost(vec![Lost {
            book,
            entry,
            title: title.unwrap_or_default(),
        }]);
    }

    /// Forget undo journal rows and per-book concurrency gates after a book is
    /// permanently purged via remote sync.
    pub fn cleanup_purged_book(&self, book_id: &str) {
        let _ = self.inner.journal.forget_book(book_id);
        if let Ok(book) = BookId::parse(book_id) {
            lock(&self.inner.gates).remove(&book);
        }
    }

    fn finish<T>(&self, cx: Cx<'_>, out: Result<T>, journal: bool) -> Result<Outcome<T>> {
        let spec = cx.spec;
        let actor = cx.actor().clone();
        let faults = cx.faults();
        let done = cx.finish();
        let output = out?;
        let mut row = None;
        let mut undo = done.undo;
        if journal && done.journaled && spec.access == Access::Write && !done.effects.is_empty() {
            // Step 4 of the write order: the local journal row, one SQLite
            // transaction. The document writes are durable already; if this
            // fails the command still succeeded, only without an undo entry.
            let r = faults.check("journal").and_then(|_| {
                self.inner.journal.record(
                    &actor.journal_key(),
                    spec.name,
                    done.book.as_ref().map(|b| b.as_str()),
                    &done.effects,
                    undo.as_deref(),
                )
            });
            match r {
                Ok(seq) => row = Some(seq),
                Err(e) => {
                    log::warn!("{}: journal write failed ({e}); no undo entry", spec.name);
                    undo = None;
                }
            }
        }
        drop(done.leases);
        Ok(Outcome {
            output,
            effects: done.effects,
            undo,
            journal: row,
            kept: done.kept,
        })
    }

    /// Undo `actor`'s latest command that has an undo (object level: runs
    /// the inverse commands it declared). `None` when there is nothing.
    pub fn undo(&self, actor: &Actor) -> Result<Option<Outcome<Value>>> {
        let key = actor.journal_key();
        loop {
            let Some((seq, inverses)) = self.inner.journal.last_undoable(&key)? else {
                return Ok(None);
            };
            let Some(done) = self.run_step(actor, seq, &inverses)? else {
                continue;
            };
            if !done.is_retired() {
                self.inner.journal.mark_undone(seq, done.back.as_deref())?;
            }
            return Ok(Some(done.outcome(Some(seq))));
        }
    }

    /// Redo the command `actor` undid last.
    pub fn redo(&self, actor: &Actor) -> Result<Option<Outcome<Value>>> {
        let key = actor.journal_key();
        loop {
            let Some((seq, redo)) = self.inner.journal.last_redoable(&key)? else {
                return Ok(None);
            };
            let Some(done) = self.run_step(actor, seq, &redo)? else {
                continue;
            };
            if !done.is_retired() {
                self.inner.journal.mark_redone(seq, done.back.as_deref())?;
            }
            return Ok(Some(done.outcome(Some(seq))));
        }
    }

    /// [`Workspace::undo`] within one book: `actor`'s latest undoable
    /// command in `book`, whatever `actor` did in other books since. Only the
    /// book's own commands count: a library-level one recorded under it (the
    /// book's creation) is never taken back this way. With `only`, it undoes
    /// nothing unless that command is journal row `only` (an offer to undo a
    /// given step must not take back another one). `None` when nothing was
    /// undone.
    pub fn undo_in(&self, actor: &Actor, book: &str, only: Option<i64>) -> Result<Option<Undone>> {
        let key = actor.journal_key();
        loop {
            let Some((entry, inverses)) =
                Self::book_own(self.inner.journal.undoable_in(&key, book, 1)?)
            else {
                return Ok(None);
            };
            if only.is_some_and(|seq| seq != entry.seq) {
                return Ok(None);
            }
            let Some(done) = self.run_step(actor, entry.seq, &inverses)? else {
                // The step asked for is retired: nothing was undone.
                if only.is_some() {
                    return Ok(None);
                }
                continue;
            };
            if !done.is_retired() {
                self.inner
                    .journal
                    .mark_undone(entry.seq, done.back.as_deref())?;
            }
            let state = if done.is_retired() { "dead" } else { "undone" };
            return Ok(Some(Undone {
                entry: JournalEntry {
                    state: state.into(),
                    ..entry
                },
                outcome: done.outcome(None),
            }));
        }
    }

    /// The command [`Workspace::undo_in`] would take back now, left as it
    /// is. `None` when there is nothing in `book` to undo.
    pub fn next_undo_in(&self, actor: &Actor, book: &str) -> Result<Option<JournalEntry>> {
        let rows = self
            .inner
            .journal
            .undoable_in(&actor.journal_key(), book, 1)?;
        Ok(Self::book_own(rows).map(|(entry, _)| entry))
    }

    /// [`Workspace::redo`] within one book, as [`Workspace::undo_in`].
    pub fn redo_in(&self, actor: &Actor, book: &str, only: Option<i64>) -> Result<Option<Undone>> {
        let key = actor.journal_key();
        loop {
            let Some((entry, redo)) =
                Self::book_own(self.inner.journal.redoable_in(&key, book, 1)?)
            else {
                return Ok(None);
            };
            if only.is_some_and(|seq| seq != entry.seq) {
                return Ok(None);
            }
            let Some(done) = self.run_step(actor, entry.seq, &redo)? else {
                // The step asked for is retired: nothing was redone.
                if only.is_some() {
                    return Ok(None);
                }
                continue;
            };
            if !done.is_retired() {
                self.inner
                    .journal
                    .mark_redone(entry.seq, done.back.as_deref())?;
            }
            let state = if done.is_retired() { "dead" } else { "live" };
            return Ok(Some(Undone {
                entry: JournalEntry {
                    state: state.into(),
                    ..entry
                },
                outcome: done.outcome(None),
            }));
        }
    }

    /// The newest of `rows` when it is a book-level command. A library-level
    /// one (`project.create`) stops undo and redo in the book there: the
    /// book is not taken back from inside it.
    fn book_own(
        rows: Vec<(JournalEntry, Vec<Invocation>)>,
    ) -> Option<(JournalEntry, Vec<Invocation>)> {
        let row = rows.into_iter().next()?;
        let book_level = registry()
            .get(&row.0.command)
            .is_some_and(|spec| spec.concurrency == crate::registry::Concurrency::Book);
        book_level.then_some(row)
    }

    /// Run the inverses of journal row `seq` (an undo or a redo). `None`
    /// when what the step would change is no longer there (`NotFound`: a
    /// comment that went with its checklist line, a file purged on another
    /// device): the row is retired, so Undo and Redo go on to the next step
    /// instead of failing on this one for ever. So is a step nothing of which
    /// can go back, because all it wrote was written again since
    /// ([`StepDone::is_retired`]): the caller says so. Any other error leaves
    /// the row as it is (a refused write can be tried again).
    fn run_step(
        &self,
        actor: &Actor,
        seq: i64,
        inverses: &[Invocation],
    ) -> Result<Option<StepDone>> {
        let Some(done) = self.run_inverses(actor, seq, inverses)? else {
            self.inner.journal.retire(seq)?;
            return Ok(None);
        };
        if done.is_retired() {
            self.inner.journal.retire(seq)?;
        }
        Ok(Some(done))
    }

    /// `None` when all that the inverses would change is gone.
    fn run_inverses(
        &self,
        actor: &Actor,
        seq: i64,
        inverses: &[Invocation],
    ) -> Result<Option<StepDone>> {
        let mut gone = 0;
        let mut effects = Vec::new();
        let mut back: Vec<Vec<Invocation>> = Vec::new();
        let mut reversible = true;
        let mut kept = false;
        for inv in inverses {
            let o = match self.call_outcome(actor, &inv.command, inv.input.clone(), false) {
                Ok(o) => o,
                Err(WsError::NotFound { .. }) => {
                    gone += 1;
                    continue;
                }
                // It could be done when it was recorded: what was written
                // since is in its way, and stays there. The other parts of
                // the step go back.
                Err(why @ (WsError::Conflict(_) | WsError::Invalid(_) | WsError::Violation(_))) => {
                    log::info!("part of journal step {seq} is not taken back: {why}");
                    kept = true;
                    continue;
                }
                Err(e) => return Err(e),
            };
            effects.extend(o.effects);
            kept |= o.kept;
            match o.undo {
                Some(u) => back.push(u),
                None => reversible = false,
            }
        }
        if gone > 0 && gone == inverses.len() {
            return Ok(None);
        }
        back.reverse();
        Ok(Some(StepDone {
            effects,
            back: reversible.then(|| back.into_iter().flatten().collect()),
            kept,
        }))
    }

    /// The journal, newest first (`actor`: one actor's key, see
    /// [`Actor::journal_key`]).
    pub fn journal(&self, actor: Option<&str>, limit: usize) -> Result<Vec<JournalEntry>> {
        self.inner.journal.entries(actor, limit)
    }

    /// Listen to every persisted change, as fine-grained events.
    pub fn subscribe(&self, f: impl Fn(&WsEvent) + Send + Sync + 'static) -> Subscription {
        events::subscribe(&self.inner.bus, Arc::new(f))
    }

    /// Import remote updates of `doc_id` (sync) through its holder, then run
    /// dr-doc's repair for what a merge can produce (duplicate block ids,
    /// semantic duplicate relations, chapters without a book order). Creates
    /// the document (from its genesis) when it is new here.
    ///
    /// Returns false, writing nothing, when the document or its book was
    /// purged on this device (dr-store's `purged_doc`): a book deleted for
    /// good stays deleted however its updates arrive. Bringing it back on
    /// purpose is `Library::forget_purged_book` first (the sync module's
    /// call, M36).
    pub fn import_remote(
        &self,
        doc_id: &str,
        kind_book: Option<(&str, &str)>,
        bytes: Vec<u8>,
        actor: &Actor,
    ) -> Result<bool> {
        let owner = kind_book.map(|(_, book)| book);
        match self.with_remote_write(doc_id, owner, || {
            self.import_remote_inner(doc_id, kind_book, bytes, actor)
        }) {
            Ok(()) => Ok(true),
            Err(WsError::Store(StoreError::Purged(_))) => Ok(false),
            Err(e) => Err(e),
        }
    }

    // Both hosted delivery and direct workspace imports take this lease
    // before touching the holder. Module fan-out takes each book separately.
    pub(crate) fn with_remote_write<R>(
        &self,
        doc_id: &str,
        owner: Option<&str>,
        apply: impl FnOnce() -> R,
    ) -> R {
        let doc = DocId::parse(doc_id).ok();
        let book = doc
            .as_ref()
            .and_then(DocId::named_book)
            .cloned()
            .or_else(|| {
                if matches!(doc, Some(DocId::Body(_) | DocId::Template(_))) {
                    owner.and_then(|s| BookId::parse(s).ok())
                } else {
                    None
                }
            });
        match book {
            Some(book) => self.with_book_lease(&book, apply),
            None => apply(),
        }
    }

    fn import_remote_inner(
        &self,
        doc_id: &str,
        kind_book: Option<(&str, &str)>,
        bytes: Vec<u8>,
        actor: &Actor,
    ) -> Result<()> {
        let doc = DocId::parse(doc_id).map_err(|e| WsError::invalid(e.to_string()))?;
        if let DocId::Book(book) = &doc {
            validate_book_header(book, &bytes)?;
        }
        if let Some((kind, book)) = kind_book {
            let book_opt = if matches!(
                doc,
                DocId::ProjectTemplate(_) | DocId::Module(_) | DocId::Skill(_)
            ) || book.is_empty()
            {
                None
            } else {
                Some(book)
            };
            self.inner.lib.register(doc_id, kind, book_opt)?;
        }
        // dr-store's own import path: it records what the server has for a
        // sync import, persists, and announces the change (the caches follow
        // the event like any other).
        let origin = actor.store_origin();
        match &doc {
            DocId::Book(book) => {
                let slot = self.book_slot_or_create_v3(book)?;
                slot.handle.import(bytes, origin)?;
                repair_book(&self.inner, &slot)?;
            }
            DocId::Stats(book) | DocId::Checkpoints(book) | DocId::Layout(book) => {
                self.side_slot(&doc, book, true)?
                    .expect("created on demand")
                    .handle
                    .import(bytes, origin)?;
            }
            DocId::Conversation(id) => {
                let genesis = dr_doc::conversation::genesis(id);
                let info = self.inner.lib.doc_info(doc_id)?;
                let handle = self.inner.lib.open_doc(
                    doc_id,
                    OpenDoc::CreateIfMissing {
                        kind: "conversation",
                        book_id: info.as_ref().and_then(|i| i.book_id.as_deref()),
                        genesis: &move |d| {
                            d.import(&genesis).expect("conversation genesis");
                        },
                    },
                )?;
                handle.import(bytes, origin)?;
            }
            DocId::ProjectTemplate(id) => {
                let genesis = dr_doc::project_template::genesis(id);
                let handle = self.inner.lib.open_doc(
                    doc_id,
                    OpenDoc::CreateIfMissing {
                        kind: "project-template",
                        book_id: None,
                        genesis: &move |d| {
                            d.import(&genesis).expect("project-template genesis");
                        },
                    },
                )?;
                let res = handle.import(bytes, origin);
                handle.close();
                res?;
            }
            DocId::Module(id) => {
                let genesis = dr_doc::custom_module::genesis(id);
                let handle = self.inner.lib.open_doc(
                    doc_id,
                    OpenDoc::CreateIfMissing {
                        kind: crate::commands::v3::custom_module::DOC_KIND,
                        book_id: None,
                        genesis: &move |d| {
                            d.import(&genesis).expect("module genesis");
                        },
                    },
                )?;
                let res = handle.import(bytes, origin);
                handle.close();
                res?;
                // A module of mine changed on another device: the open
                // books using it take the new one (`custom-modules.md` §7).
                self.repair_after_sync(doc_id);
            }
            DocId::Skill(id) => {
                let genesis = dr_doc::skill::genesis(id);
                let handle = self.inner.lib.open_doc(
                    doc_id,
                    OpenDoc::CreateIfMissing {
                        kind: dr_store::index::DOC_KIND_SKILL,
                        book_id: None,
                        genesis: &move |d| {
                            d.import(&genesis).expect("skill genesis");
                        },
                    },
                )?;
                let res = handle.import(bytes, origin);
                handle.close();
                res?;
            }
            _ => {
                let slot = self.prose_slot(&doc)?;
                slot.handle.import(bytes, origin)?;
                repair_prose(&slot)?;
            }
        }
        Ok(())
    }

    // ---- slots ------------------------------------------------------------

    /// Whether words of `book` are on the screen and not on the disk yet.
    pub fn waits_to_save(&self, book: &str) -> bool {
        let of_book = |b: &Option<BookId>| b.as_ref().is_some_and(|b| b.as_str() == book);
        lock(&self.inner.prose)
            .map
            .values()
            .any(|(_, s)| of_book(&s.book) && s.handle.has_unpersisted())
    }

    /// Close every open document of `book` and delete everything stored for
    /// it on this device: its documents (updates, snapshots, history,
    /// derived rows), its assets and its journal rows (they can no longer be
    /// undone); the book is recorded as purged. Returns (documents, assets) deleted. Refused while one of
    /// its documents is in use (an editor holds it). The caller holds the
    /// book's lease.
    pub(crate) fn purge_book(&self, book: &BookId) -> Result<(usize, usize)> {
        struct Purging<'a>(&'a Inner, &'a BookId);
        impl Drop for Purging<'_> {
            fn drop(&mut self) {
                lock(&self.0.purging).remove(self.1);
            }
        }
        lock(&self.inner.purging).insert(book.clone());
        let _purging = Purging(&self.inner, book);
        // Readers finishing a query may hold a slot for a moment, and one
        // that was opening the book already puts it back once: closed again.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let purged = loop {
            self.close_book(book, deadline)?;
            match self.inner.lib.purge_book(book.as_str()) {
                Err(StoreError::AlreadyOpen(_)) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(StoreError::AlreadyOpen(d)) => {
                    return Err(WsError::Conflict(format!("{d} is in use; close it first")));
                }
                other => break other?,
            }
        };
        self.inner.journal.forget_book(book.as_str())?;
        lock(&self.inner.gates).remove(book);
        Ok((purged.documents, purged.assets))
    }

    /// Refuses to open a document of `book` while it is deleted for good.
    fn not_purging(&self, book: &BookId) -> Result<()> {
        if lock(&self.inner.purging).contains(book) {
            return Err(WsError::Conflict(format!(
                "book {book} is being deleted for good"
            )));
        }
        Ok(())
    }

    /// Close this workspace's slots of `book` and its documents, waiting for
    /// their readers until `deadline`.
    fn close_book(&self, book: &BookId, deadline: std::time::Instant) -> Result<()> {
        if lock(&self.inner.books)
            .get(book)
            .is_some_and(|s| s.handle.has_unpersisted())
            || lock(&self.inner.side)
                .values()
                .any(|s| &s.book == book && s.handle.has_unpersisted())
        {
            return Err(WsError::Conflict("book has unsaved changes".into()));
        }
        let bodies: Vec<_> = lock(&self.inner.prose)
            .map
            .iter()
            .filter(|(_, (_, s))| s.book.as_ref() == Some(book))
            .map(|(id, _)| id.clone())
            .collect();
        self.release_prose_docs(&bodies)?;
        let book_slot = lock(&self.inner.books).remove(book);
        let side_slots: Vec<Arc<SideSlot>> = {
            let mut map = lock(&self.inner.side);
            let ids: Vec<DocId> = map
                .iter()
                .filter(|(_, s)| &s.book == book)
                .map(|(d, _)| d.clone())
                .collect();
            ids.into_iter().filter_map(|d| map.remove(&d)).collect()
        };
        let mut handles = Vec::new();
        for s in side_slots {
            handles.push(unwrap_slot(s, deadline, |s| s.handle)?);
        }
        if let Some(s) = book_slot {
            handles.push(unwrap_slot(s, deadline, |s| s.handle)?);
        }
        for h in handles {
            h.close();
        }
        Ok(())
    }

    /// Close this workspace's slots of the prose documents `docs`, about to
    /// be deleted for good with their entry or book. Readers finishing a query may
    /// hold one for a moment; one still held after that (an editor has it)
    /// refuses the whole call before any slot is closed (`Conflict`).
    pub(crate) fn release_prose_docs(&self, docs: &[DocId]) -> Result<()> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            let busy = {
                let p = lock(&self.inner.prose);
                docs.iter()
                    .any(|d| p.map.get(d).is_some_and(|(_, s)| Arc::strong_count(s) > 1))
            };
            if !busy {
                break;
            }
            if std::time::Instant::now() >= deadline {
                return Err(WsError::Conflict(
                    "the entry is open in an editor; close it first".into(),
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let slots: Vec<Arc<ProseSlot>> = {
            let mut p = lock(&self.inner.prose);
            if docs.iter().any(|d| {
                p.map
                    .get(d)
                    .is_some_and(|(_, s)| s.handle.has_unpersisted() || Arc::strong_count(s) > 1)
            }) {
                return Err(WsError::Conflict(
                    "entry is busy or has unsaved prose".into(),
                ));
            }
            docs.iter()
                .filter_map(|d| p.map.remove(d).map(|(_, s)| s))
                .collect()
        };
        for s in slots {
            unwrap_slot(s, deadline, |s| s.handle)?.close();
        }
        Ok(())
    }

    /// Runs `f` holding `book`'s write lease, the one every `Write, Book`
    /// command and book metadata sync import hold: such writers wait until `f`
    /// returns, and a command `f` runs itself takes it again (the lease is
    /// re-entrant on this thread). For a writer outside the command layer
    /// (the Markdown folder's prose commit) whose checks of the book must
    /// still hold when it commits.
    pub fn with_book_lease<R>(&self, book: &BookId, f: impl FnOnce() -> R) -> R {
        let gate = self.book_gate(book);
        let _lease = gate.enter();
        f()
    }

    pub(crate) fn book_gate(&self, book: &BookId) -> Arc<Gate> {
        lock(&self.inner.gates)
            .entry(book.clone())
            .or_default()
            .clone()
    }

    pub(crate) fn book_slot(&self, book: &BookId) -> Result<Arc<BookSlot>> {
        self.book_slot_with(book, false)
    }

    /// Every book open in this workspace now.
    pub(crate) fn open_book_slots(&self) -> Vec<Arc<BookSlot>> {
        lock(&self.inner.books).values().cloned().collect()
    }

    pub(crate) fn flush_book_prose_indices(&self, book: &BookId) -> Result<()> {
        let handles: Vec<DocHandle> = {
            let p = lock(&self.inner.prose);
            p.map
                .values()
                .filter(|(_, s)| s.book.as_ref() == Some(book))
                .map(|(_, s)| s.handle.clone())
                .collect()
        };
        for handle in handles {
            handle.reindex_now()?;
        }
        let stale = self.inner.lib.stale_index_docs()?;
        if !stale.is_empty() {
            let stale_set: std::collections::HashSet<String> = stale.into_iter().collect();
            for doc in self.inner.lib.docs(Some(book.as_str()), Some("body"))? {
                if stale_set.contains(&doc.doc_id) {
                    self.inner.lib.reindex_doc(&doc.doc_id)?;
                }
            }
        }
        Ok(())
    }

    /// The open `stats:<book>` or `checkpoints:<book>` document `doc`.
    /// `create`: make it from its deterministic genesis when the library has
    /// none (a write, an import); otherwise a document the library has never
    /// stored is `None` (a read: nothing recorded yet). Registered under the
    /// book, so listing, exporting and purging the book take it along; a
    /// purged book refuses it (`dr-store`'s `check_creatable`).
    pub(crate) fn side_slot(
        &self,
        doc: &DocId,
        book: &BookId,
        create: bool,
    ) -> Result<Option<Arc<SideSlot>>> {
        if doc.named_book() != Some(book) || dr_doc::side::genesis(doc).is_none() {
            return Err(WsError::invalid(format!("{doc} is not beside book {book}")));
        }
        if let Some(s) = lock(&self.inner.side).get(doc).cloned() {
            return Ok(Some(s));
        }
        self.not_purging(book)?;
        let id = doc.to_string();
        let lib = &self.inner.lib;
        let handle = if create {
            let g = dr_doc::side::genesis(doc).expect("checked above");
            let genesis = move |d: &loro::LoroDoc| {
                if let Err(e) = d.import(&g) {
                    log::error!("side document genesis: {e}");
                }
            };
            lib.open_doc(
                &id,
                OpenDoc::CreateIfMissing {
                    kind: doc.kind().prefix(),
                    book_id: Some(book.as_str()),
                    genesis: &genesis,
                },
            )?
        } else {
            match lib.open_doc(&id, OpenDoc::Existing) {
                Ok(h) => h,
                Err(StoreError::NotFound(_)) => return Ok(None),
                Err(e) => return Err(e.into()),
            }
        };
        let slot = Arc::new(SideSlot {
            book: book.clone(),
            handle,
        });
        Ok(Some(
            lock(&self.inner.side)
                .entry(doc.clone())
                .or_insert(slot)
                .clone(),
        ))
    }

    /// The holder of an existing document beside `book`, for reading.
    fn side_handle(&self, doc: &DocId, book: &BookId) -> Result<DocHandle> {
        Ok(self
            .side_slot(doc, book, false)?
            .ok_or_else(|| WsError::not_found("document", doc.to_string()))?
            .handle
            .clone())
    }

    pub(crate) fn book_slot_or_create_v3(&self, book: &BookId) -> Result<Arc<BookSlot>> {
        self.book_slot_with(book, true)
    }

    fn book_slot_with(&self, book: &BookId, create: bool) -> Result<Arc<BookSlot>> {
        if let Some(s) = lock(&self.inner.books).get(book).cloned() {
            return Ok(s);
        }
        self.not_purging(book)?;
        let doc_id = DocId::Book(book.clone()).to_string();
        let lib = &self.inner.lib;
        let handle = if create {
            let g = dr_doc::v3::book_genesis(book);
            let genesis = move |d: &loro::LoroDoc| {
                if let Err(e) = d.import(&g) {
                    log::error!("book genesis: {e}");
                }
            };
            lib.open_doc(
                &doc_id,
                OpenDoc::CreateIfMissing {
                    kind: "book",
                    book_id: Some(book.as_str()),
                    genesis: &genesis,
                },
            )?
        } else {
            lib.open_doc(&doc_id, OpenDoc::Existing)
                .map_err(|e| match e {
                    StoreError::NotFound(_) => WsError::not_found("book", book.as_str()),
                    e => e.into(),
                })?
        };
        if !handle.doc().with_doc(dr_doc::v3::is_book_doc) {
            return Err(WsError::invalid(
                "only current-format books are supported; reimport to a new library",
            ));
        }
        let reader_v3 = handle
            .doc()
            .with_doc(|d| dr_doc::v3::BookReaderV3::from_loro(book.clone(), d))?;
        let switches = reader_v3.view().auto_link_tracks();
        let slot = Arc::new(BookSlot {
            book: book.clone(),
            handle,
            reader_v3,
            link_names: std::sync::Mutex::new((0, None)),
            switches: std::sync::Mutex::new(switches),
        });
        // dr-doc's deterministic background repair, once per open.
        repair_book(&self.inner, &slot)?;
        // Copies of my modules that changed since the book was last open
        // take the new ones (`custom-modules.md` §7 丙); a failure leaves
        // the copies as they are and the book opens.
        if let Err(e) = crate::commands::v3::custom_module::sync_slot_copies(self, &slot, None) {
            log::warn!("book {book}: copies of my modules not brought up to date: {e}");
        }
        let slot = lock(&self.inner.books)
            .entry(book.clone())
            .or_insert(slot)
            .clone();
        // Links a switch turned on asked for and this device did not finish.
        if crate::autolink::backfill::has_row(self, book) {
            self.inner
                .backfill
                .request(book.clone(), crate::autolink::backfill::Want::default());
        }
        Ok(slot)
    }

    /// `book`'s slot if it is open, without opening it.
    pub(crate) fn open_book_slot(&self, book: &BookId) -> Option<Arc<BookSlot>> {
        lock(&self.inner.books).get(book).cloned()
    }

    /// The prose documents an editing session holds now.
    pub(crate) fn prose_in_use(&self) -> std::collections::HashSet<DocId> {
        lock(&self.inner.prose)
            .map
            .iter()
            .filter(|(_, (_, s))| Arc::strong_count(s) > 1)
            .map(|(d, _)| d.clone())
            .collect()
    }

    /// Every automatic-link name of `book`, cached on its open slot until the
    /// book's committed frontiers advance.
    pub fn book_link_names(
        &self,
        book: &str,
    ) -> Result<Arc<Vec<dr_text::autolink::LinkName<dr_text::autolink::LinkTarget>>>> {
        let book_id = BookId::parse(book).map_err(|e| WsError::Invalid(e.to_string()))?;
        let slot = self.book_slot(&book_id)?;
        Ok(crate::autolink::book_names(&slot))
    }

    /// Cached `(frontiers_hex, names, full_matcher)` for `book`, reused by
    /// editor decorations and `@` completion until the book commits.
    pub fn book_link_cache(
        &self,
        book: &str,
    ) -> Result<(
        String,
        crate::autolink::CachedLinkNames,
        crate::autolink::CachedLinkMatcher,
    )> {
        let book_id = BookId::parse(book).map_err(|e| WsError::Invalid(e.to_string()))?;
        let slot = self.book_slot(&book_id)?;
        let (frontiers, names, matcher) = crate::autolink::book_cache(&slot);
        Ok((crate::naming::frontiers_hex(&frontiers), names, matcher))
    }

    /// Compiled automatic-link matcher for `book` excluding `own_entity_id`.
    /// Shares the book's cached Aho-Corasick automaton whenever `own_entity_id`
    /// is not itself an auto-linked entry.
    pub fn book_link_matcher(
        &self,
        book: &str,
        own_entity_id: &str,
    ) -> Result<Arc<dr_text::autolink::LinkMatcher<dr_text::autolink::LinkTarget>>> {
        let book_id = BookId::parse(book).map_err(|e| WsError::Invalid(e.to_string()))?;
        let slot = self.book_slot(&book_id)?;
        Ok(crate::autolink::book_matcher_for_owner(
            &slot,
            own_entity_id,
        ))
    }

    /// The file embeds `body:<entry>/<module>` holds now, for marking the
    /// comments on an embed that is gone as not located
    /// (`dr_doc::v3::BookViewV3::comments_with_embeds`). `None` when that
    /// prose is not in this library.
    pub fn prose_file_embeds(
        &self,
        entry: &dr_model::id::EntryId,
        module: &dr_model::id::ModuleId,
    ) -> Option<std::collections::HashSet<dr_model::id::EmbedId>> {
        let doc = DocId::Body(dr_model::id::BodyDocId::new(entry.clone(), module.clone()));
        self.library().doc_info(&doc.to_string()).ok()??;
        let slot = self.prose_slot(&doc).ok()?;
        let view = slot.reader.view();
        Some(
            view.embed_refs()
                .into_iter()
                .map(|(_, e)| e)
                .filter(|e| matches!(view.embed(e), Some(dr_doc::prose::EmbedView::Asset { .. })))
                .collect(),
        )
    }

    /// Read-only inspection of a prose document (`body:...` or `template:...`)
    /// without opening a new `ProseSlot`, running block-id repair, or mutating
    /// any document. Uses an already-open `ProseSlot` if warm, otherwise loads
    /// a read-only copy from `Library` (`Ok(None)` if not stored).
    pub(crate) fn read_prose_readonly<R: Send + 'static>(
        &self,
        doc: &DocId,
        f: impl FnOnce(&dr_doc::prose::ProseView<'_>) -> Result<R> + Send + 'static,
    ) -> Result<Option<R>> {
        let open_handle = lock(&self.inner.prose)
            .map
            .get(doc)
            .map(|(_, s)| s.handle.clone());
        if let Some(handle) = open_handle {
            let doc_cloned = doc.clone();
            let res = handle.read(move |raw_doc| {
                let borrowed = dr_doc::prose::BorrowedProse::new(raw_doc, &doc_cloned)?;
                f(&borrowed.view())
            })??;
            return Ok(Some(res));
        }
        let id = doc.to_string();
        if self.inner.lib.doc_info(&id)?.is_none() {
            return Ok(None);
        }
        let raw_doc = match self.inner.lib.load_copy(&id) {
            Ok(raw_doc) => raw_doc,
            // Registered with nothing stored yet (a prose module `project.create`
            // made empty and nobody wrote): there is nothing to read.
            Err(StoreError::NotFound(_)) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let borrowed = dr_doc::prose::BorrowedProse::new(&raw_doc, doc)?;
        Ok(Some(f(&borrowed.view())?))
    }

    /// Read a canonical v3 book document and its committed frontier version
    /// together in a single holder read job. Rejects non-v3 books without
    /// modifying them.
    pub fn read_book_v3<R: Send + 'static>(
        &self,
        book: &str,
        f: impl FnOnce(&loro::LoroDoc, String) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        let book_id = BookId::parse(book).map_err(|e| WsError::Invalid(e.to_string()))?;
        let slot = self.book_slot(&book_id)?;
        slot.handle.read(move |doc| {
            let version = crate::naming::frontiers_hex(&doc.oplog_frontiers());
            f(doc, version)
        })?
    }

    /// Compares a background-loaded `candidate_rev` against an optional
    /// `current_rev` already held on the UI thread and the live `book:<id>`
    /// holder frontier. Returns `(strictly_older_than_current, effective_behind_live)`.
    pub fn check_book_revision_freshness(
        &self,
        book: &str,
        candidate_rev: &str,
        current_rev: Option<&str>,
    ) -> Result<(bool, bool)> {
        let book_id = BookId::parse(book).map_err(|e| WsError::Invalid(e.to_string()))?;
        let candidate = crate::naming::frontiers_from_hex(candidate_rev)?;
        let current = current_rev
            .map(crate::naming::frontiers_from_hex)
            .transpose()?;
        let slot = self.book_slot(&book_id)?;
        Ok(slot.handle.read(move |doc| {
            let live = doc.oplog_frontiers();
            let strictly_older = match current.as_ref() {
                Some(cur) if *cur != candidate => matches!(
                    doc.cmp_frontiers(&candidate, cur),
                    Ok(Some(std::cmp::Ordering::Less))
                ),
                _ => false,
            };
            let behind_live = if strictly_older {
                current.as_ref().is_some_and(|cur| *cur != live)
            } else {
                candidate != live
            };
            (strictly_older, behind_live)
        })?)
    }

    /// Whether `entry` is a live (non-trashed) entry in `book`.
    pub fn is_live_entry(&self, book: &str, entry: &dr_model::id::EntryId) -> Result<bool> {
        let book_id = BookId::parse(book).map_err(|e| WsError::Invalid(e.to_string()))?;
        let slot = self.book_slot(&book_id)?;
        Ok(slot
            .reader_v3
            .view()
            .entry_raw(entry)
            .is_some_and(|e| !e.is_trashed()))
    }

    pub(crate) fn prose_slot(&self, doc: &DocId) -> Result<Arc<ProseSlot>> {
        let canonical = match doc {
            DocId::Body(_) => true,
            DocId::Template(t) => t.entry_module().is_some(),
            _ => false,
        };
        if !canonical {
            return Err(WsError::invalid(
                "only canonical body or template-module prose is supported",
            ));
        }
        {
            let mut p = lock(&self.inner.prose);
            p.tick += 1;
            let tick = p.tick;
            if let Some((t, s)) = p.map.get_mut(doc) {
                *t = tick;
                return Ok(s.clone());
            }
        }
        if doc.profile().is_none() {
            return Err(WsError::invalid(format!("{doc} is not a prose document")));
        }
        let lib = &self.inner.lib;
        let id = doc.to_string();
        let info = lib
            .doc_info(&id)?
            .ok_or_else(|| WsError::not_found("document", id.clone()))?;
        if let Some(book) = &info.book_id {
            let book = BookId::parse(book).map_err(|e| WsError::invalid(e.to_string()))?;
            self.book_slot(&book)?;
        } else {
            return Err(WsError::invalid("canonical prose needs its owning book"));
        }
        let g = dr_doc::prose::genesis(doc);
        let genesis = move |d: &loro::LoroDoc| {
            if let Err(e) = d.import(&g) {
                log::error!("prose genesis: {e}");
            }
        };
        let handle = lib.open_doc(
            &id,
            OpenDoc::CreateIfMissing {
                kind: doc.kind().prefix(),
                book_id: info.book_id.as_deref(),
                genesis: &genesis,
            },
        )?;
        let reader = handle
            .doc()
            .with_doc(|d| ProseReader::from_loro(doc.clone(), d))?;
        let slot = Arc::new(ProseSlot {
            doc: doc.clone(),
            book: info.book_id.as_deref().and_then(|b| BookId::parse(b).ok()),
            handle,
            reader,
            editors: Mutex::default(),
        });
        // dr-doc asks for one block-id repair after opening.
        repair_prose(&slot)?;
        let mut p = lock(&self.inner.prose);
        p.tick += 1;
        let tick = p.tick;
        let slot = p.map.entry(doc.clone()).or_insert((tick, slot)).1.clone();
        // Close the least recently used, but never one still in use (a
        // `ProseSession` holds its slot and its undo manager lives on the
        // holder's document). An unsuccessful append pins the slot until retry.
        while p.map.len() > self.inner.options.max_open_prose.max(1) {
            let Some(oldest) = p
                .map
                .iter()
                .filter(|(d, (_, s))| {
                    *d != doc && Arc::strong_count(s) == 1 && !s.handle.has_unpersisted()
                })
                .min_by_key(|(_, (t, _))| *t)
                .map(|(d, _)| d.clone())
            else {
                break;
            };
            p.map.remove(&oldest);
        }
        Ok(slot)
    }
}

impl StepDone {
    /// Nothing of the step went back, and nothing of it can.
    fn is_retired(&self) -> bool {
        self.kept && self.effects.is_empty()
    }

    fn outcome(self, journal: Option<i64>) -> Outcome<Value> {
        Outcome {
            output: Value::Null,
            effects: self.effects,
            undo: self.back,
            journal,
            kept: self.kept,
        }
    }
}

/// What [`Workspace::undo_in`] took back or [`Workspace::redo_in`] brought
/// back: the journal row (the command and what it did when it ran, `state`
/// as it is now) and what running its inverse did.
#[derive(Clone, Debug)]
pub struct Undone {
    pub entry: JournalEntry,
    pub outcome: Outcome<Value>,
}

/// What [`Workspace::before_quit`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuitReport {
    /// Documents closed (their holders finished, labelled and compacted).
    pub closed: usize,
    /// Documents left open because something still holds them.
    pub in_use: usize,
    pub ms: f64,
}

/// Collections whose entities a tab can show, and how a removal names them.
fn removable(c: Collection) -> bool {
    matches!(
        c,
        Collection::Entries | Collection::Templates | Collection::Meta
    )
}

/// `book` is deleted for good, or is to be once nothing here has it open.
fn publish_purged(bus: &events::Bus, book: BookId) {
    events::publish(
        bus,
        &WsEvent::Removed(Removed {
            book,
            seq: 0,
            origin: dr_store::Origin::Sync,
            entities: vec![RemovedEntity {
                target: NavTarget::Book,
                purged: true,
            }],
        }),
    );
}

/// Which of `changes` trashed or purged something a tab can show. Reads the
/// holder's document as it is right after the change (this runs on the
/// holder thread, in its event callback): only the entities whose trash
/// mark changed or that changed whole, one map lookup each. An entry deleted
/// for good names what went with it.
fn removed_by(slot: &BookSlot, changes: &[EntityChange]) -> Vec<RemovedEntity> {
    let mut out = Vec::new();
    let doc = slot.handle.doc();
    let trashed = |m: &loro::LoroMap| {
        matches!(
            m.get("deleted_at"),
            Some(loro::ValueOrContainer::Value(v)) if !v.is_null()
        )
    };
    let mut purged_entries = BTreeSet::new();
    for ch in changes.iter().filter(|c| removable(c.collection)) {
        let marks = ch
            .fields
            .as_ref()
            .is_none_or(|f| f.iter().any(|f| f == "deleted_at"));
        if !marks {
            continue;
        }
        if ch.collection == Collection::Meta {
            if trashed(&doc.get_map(Collection::Meta.root())) {
                out.push(RemovedEntity {
                    target: NavTarget::Book,
                    purged: false,
                });
            }
            continue;
        }
        let Some(id) = &ch.id else { continue };
        let (target, purged) = match ch.collection {
            Collection::Entries => {
                let Ok(id) = id.parse::<EntryId>() else {
                    continue;
                };
                match slot.reader_v3.view().entry(&id) {
                    Some(e) if e.is_trashed() => (NavTarget::Entry { id, module: None }, false),
                    Some(_) => continue,
                    None => {
                        purged_entries.insert(id);
                        continue;
                    }
                }
            }
            Collection::Templates => {
                let Ok(target) = id.parse().map(NavTarget::Template) else {
                    continue;
                };
                match doc.get_map(ch.collection.root()).get(id) {
                    Some(loro::ValueOrContainer::Container(loro::Container::Map(m)))
                        if trashed(&m) =>
                    {
                        (target, false)
                    }
                    Some(_) => continue,
                    None => (target, true),
                }
            }
            _ => continue,
        };
        out.push(RemovedEntity { target, purged });
    }
    if !purged_entries.is_empty() {
        let went = slot.reader_v3.view().purged_with(&purged_entries);
        out.extend(went.into_iter().map(|id| RemovedEntity {
            target: NavTarget::Entry { id, module: None },
            purged: true,
        }));
    }
    out
}

impl Inner {
    fn tell_lost(&self, lost: Vec<Lost>) {
        let mut told = Vec::new();
        {
            let mut known = lock(&self.lost);
            for l in lost {
                if known.1.insert(l.entry.clone()) {
                    log::warn!("book {}: entry {} went with its changes", l.book, l.entry);
                    told.push(l.book.clone());
                    known.0.push(l);
                }
            }
        }
        told.dedup();
        for book in told {
            events::publish(&self.bus, &WsEvent::Rescued(book));
        }
    }

    /// After a commit of `slot`'s book that can change an entry's
    /// 「自动链接」 (on the holder thread, right after it): the switches it
    /// turned on, of entries that were there and stay out of Recently
    /// Deleted, ask for their names to be linked in what is written, unless
    /// the commit came by sync or the author's setting is off
    /// ([`crate::autolink::backfill`]).
    fn follow_switches(&self, slot: &BookSlot, origin: &dr_store::Origin) {
        let now = slot.reader_v3.view().auto_link_tracks();
        let (turned_on, name_updated): (Vec<dr_model::id::EntryId>, Vec<dr_model::id::EntryId>) = {
            let mut before = lock(&slot.switches);
            let mut turned_on = Vec::new();
            let mut name_updated = Vec::new();
            for (id, (on, live, title, aliases)) in &now {
                if !*on || !*live {
                    continue;
                }
                match before.get(id) {
                    Some((was_on, _, _, _)) if !*was_on => {
                        turned_on.push(id.clone());
                    }
                    Some((_, was_live, was_title, was_aliases)) => {
                        if !*was_live
                            || was_title != title
                            || aliases.iter().any(|a| !was_aliases.contains(a))
                        {
                            name_updated.push(id.clone());
                        }
                    }
                    None => {
                        name_updated.push(id.clone());
                    }
                }
            }
            *before = now;
            (turned_on, name_updated)
        };
        if (turned_on.is_empty() && name_updated.is_empty())
            || *origin == dr_store::Origin::Sync
            || !self.auto_links.load(std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        if !turned_on.is_empty() {
            self.backfill.request(
                slot.book.clone(),
                crate::autolink::backfill::Want::entries(turned_on),
            );
        }
        if !name_updated.is_empty() {
            self.backfill.request(
                slot.book.clone(),
                crate::autolink::backfill::Want::prose_entries(name_updated),
            );
        }
    }

    fn on_store_event(&self, e: &StoreEvent) {
        match e {
            StoreEvent::Doc(ev) => {
                let Ok(doc) = DocId::parse(&ev.doc_id) else {
                    return;
                };
                match &doc {
                    DocId::Book(book) => {
                        let slot = lock(&self.books).get(book).cloned();
                        if let Some(slot) = &slot {
                            let names_touched = events::touches_autolink_names(&ev.changes);
                            {
                                let mut guard = lock(&slot.link_names);
                                if names_touched {
                                    guard.0 = guard.0.wrapping_add(1);
                                    guard.1 = None;
                                } else if let Some((cached_at, _, _)) = &mut guard.1 {
                                    *cached_at = slot.handle.doc().oplog_frontiers();
                                }
                            }
                            if names_touched {
                                self.follow_switches(slot, &ev.origin);
                            }
                        }
                        let changes = slot.as_ref().map_or_else(
                            || book_changes(&ev.changes, None),
                            |slot| {
                                slot.handle
                                    .doc()
                                    .with_doc(|doc| book_changes(&ev.changes, Some(doc)))
                            },
                        );
                        // Before the caches forget what a purged node was.
                        let removed = slot
                            .as_ref()
                            .map(|s| removed_by(s, &changes))
                            .unwrap_or_default();
                        events::publish(
                            &self.bus,
                            &WsEvent::Book(BookChanged {
                                book: book.clone(),
                                seq: ev.seq,
                                origin: ev.origin.clone(),
                                changes,
                            }),
                        );
                        if !removed.is_empty() {
                            events::publish(
                                &self.bus,
                                &WsEvent::Removed(Removed {
                                    book: book.clone(),
                                    seq: ev.seq,
                                    origin: ev.origin.clone(),
                                    entities: removed,
                                }),
                            );
                        }
                    }
                    DocId::Stats(book) => events::publish(
                        &self.bus,
                        &WsEvent::Stats(StatsChanged {
                            book: book.clone(),
                            seq: ev.seq,
                            origin: ev.origin.clone(),
                            days: side_keys(&ev.changes, dr_doc::schema::side::WRITING_DAYS),
                        }),
                    ),
                    DocId::Checkpoints(book) => events::publish(
                        &self.bus,
                        &WsEvent::Checkpoints(CheckpointsChanged {
                            book: book.clone(),
                            seq: ev.seq,
                            origin: ev.origin.clone(),
                            points: side_keys(&ev.changes, dr_doc::schema::side::ENTRY_CHECKPOINTS),
                        }),
                    ),
                    DocId::Layout(book) => events::publish(
                        &self.bus,
                        &WsEvent::Layout(LayoutChanged {
                            book: book.clone(),
                            seq: ev.seq,
                            origin: ev.origin.clone(),
                            scopes: layout_scopes(&ev.changes, dr_doc::schema::side::POSITIONS),
                            tab: ev.changes.is_empty()
                                || !side_keys(&ev.changes, dr_doc::schema::side::TAB).is_empty(),
                        }),
                    ),
                    // Conversation, project-template, module and skill documents are never prose events.
                    DocId::Conversation(_)
                    | DocId::ProjectTemplate(_)
                    | DocId::Module(_)
                    | DocId::Skill(_) => {}
                    _ => {
                        let (ranges, embeds) = prose_ranges(&ev.changes);
                        let slot = lock(&self.prose).map.get(&doc).map(|(_, s)| s.clone());
                        let (book, blocks) = match slot {
                            Some(s) => {
                                // On the holder thread, right after the
                                // commit: the reader shows exactly it.
                                let blocks = if ranges.is_empty() {
                                    Vec::new()
                                } else {
                                    touched_blocks_near(&s.reader.view(), &ranges)
                                };
                                (s.book.clone(), blocks)
                            }
                            None => (
                                self.lib
                                    .doc_info(&ev.doc_id)
                                    .ok()
                                    .flatten()
                                    .and_then(|i| i.book_id)
                                    .and_then(|b| BookId::parse(&b).ok()),
                                Vec::new(),
                            ),
                        };
                        events::publish(
                            &self.bus,
                            &WsEvent::Prose(ProseChanged {
                                doc: doc.clone(),
                                book: book.clone(),
                                seq: ev.seq,
                                origin: ev.origin.clone(),
                                ranges,
                                blocks,
                                embeds,
                            }),
                        );
                    }
                }
            }
            StoreEvent::Local(c) => {
                events::publish(&self.bus, &WsEvent::Local(c.clone()));
                if c.table == "purged_doc"
                    && let Ok(DocId::Book(book)) = DocId::parse(&c.key)
                {
                    lock(&self.shelf).remove(&book);
                    publish_purged(&self.bus, book);
                }
            }
        }
    }
}

/// The slot's own value once nobody else holds it (waiting until
/// `deadline`); a conflict when someone still does.
fn unwrap_slot<S, T>(
    mut slot: Arc<S>,
    deadline: std::time::Instant,
    take: impl FnOnce(S) -> T,
) -> Result<T> {
    loop {
        match Arc::try_unwrap(slot) {
            Ok(s) => return Ok(take(s)),
            Err(s) if std::time::Instant::now() < deadline => {
                slot = s;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(_) => {
                return Err(WsError::Conflict(
                    "the book is open in an editor; close it first".into(),
                ));
            }
        }
    }
}
