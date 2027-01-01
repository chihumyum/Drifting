//! The right sidebar's 「关系」 (RL; `kernel-v5.md` §19 「右栏的『关系』」,
//! the prototype's third version): one card a relation, one row a group of
//! entries on each side.
//!
//! - The head: how many relations are shown, 「当前」, ＋ (a new card, the
//!   caret in its name). A card: its name (pressed: renamed in place; a name
//!   another relation has is refused like an entry title that did not save,
//!   the draft kept, 「未能保存」 and 「重试」), the direction (→ or ↔, the
//!   whole card's), how many pairs (the same pair once), and ＋ while the
//!   pointer is on the card (a row). Under the name the description with its
//!   links, edited in place; with none, a pen while the pointer is on the
//!   card.
//! - A row: the left names, the direction, the right names, each name with
//!   its entry's mark, a press opening it. With the pointer on the row: ×
//!   after each name (out of this row), ＋ at each side's end (an `@` field
//!   over the book's live entries, the ones on that side left out), a bin at
//!   the end (the row). The prose draws the row's pairs meanwhile
//!   ([`dr_shell::relations::set_rail_hover`]).
//! - A new row is a draft here until both sides have an entry; it is written
//!   then, in one `relation_row.create_group` command. The
//!   last row of a card going (a draft included, no hidden rows left) takes
//!   the relation with it; a relation left without rows when its entries were
//!   purged keeps its card.
//! - Cards come newest first. Each write is one step of the book's undo
//!   (the commands' own receipts). The Agent's and other devices' writes
//!   come in through the book's events.
//! - 「当前」 keeps the rows with the page in front's entry, or an entry its
//!   prose links to (a whole-book page: the entries it shows).
//! - [`dr_shell::actions::RevealRelationRow`]: once drawn, the row scrolls
//!   into view and flashes ([`dr_shell::relations::pending_reveal`]).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use dr_editor::entity_links::EntrySearch;
use dr_i18n::keys;
use dr_model::v3::{EntryTextLink, LinkedText, RelationDirection, RelationSide};
use dr_shell::book::Book;
use dr_shell::nav::{Open, Target};
use dr_shell::relations::{self as shell_rel, RailRow};
use dr_shell::strings::hint;
use dr_shell::{Workspace, pages::LeftPanel};
use dr_ui::anim::Tween;
use dr_ui::input::{FieldEvent, TextField};
use dr_ui::linked::{AtItem, Candidates, Draft, Link, LinkedArea, LinkedEvent};
use dr_ui::sand;
use dr_workspace::commands::v3::relations::{
    Create, CreateGroup, CreateTypeIn, GroupIn, RelationInfo,
};
use dr_workspace::dto::LinkedTextIn;
use dr_workspace::events::is_text_index;
use dr_workspace::{Actor, Workspace as Library, WritePreconditions, WsEvent};
use gpui::{
    App, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable, ListAlignment,
    ListState, Pixels, SharedString, Subscription, Task, WeakEntity, Window, px,
};
use serde_json::json;

mod guarded;
mod peek;

/// Where a phone's Tab is kept, on this device alone.
const PREFS_SCOPE: &str = "relations_prefs";
const PREFS_TAB: &str = "tab";
const TAB_LIST: &str = "list";
const TAB_GRAPH: &str = "graph";

/// Logical identity of one virtualized item in the Relations rail list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RelItemKey {
    WholeCard(String),
    CardHead(String),
    StoredRow(String),
    DraftRow(u64),
}

/// Which row: one in the book, or a draft only the rail has.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RowKey {
    Stored(String),
    Draft(u64),
}

/// A row being made here: written once both sides have an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftRow {
    pub key: u64,
    /// `None` while its card is still being named (a new card).
    pub relation: Option<String>,
    pub left: Vec<String>,
    pub right: Vec<String>,
    pub pending: bool,
    pub failed: bool,
    pub duplicate: Option<DuplicatePair>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicatePair {
    pub row: String,
    pub left: String,
    pub right: String,
}

/// A name being edited: `relation` is `None` for a new card.
pub struct Rename {
    pub relation: Option<String>,
    pub field: Entity<TextField>,
    pub failed: bool,
    pub pending: bool,
    start: String,
    guard: WritePreconditions,
    _sub: Subscription,
}

/// A description being edited.
pub struct Describe {
    pub relation: String,
    pub area: Entity<LinkedArea>,
    pub start: Draft,
    pub failed: bool,
    pub pending: bool,
    guard: WritePreconditions,
    _sub: Subscription,
}

/// The ＋ of a side, open: an `@` field and the entries it finds.
pub struct Picker {
    pub row: RowKey,
    pub relation: String,
    pub side: RelationSide,
    pub field: Entity<TextField>,
    pub query: String,
    /// Where the ＋ is (window coordinates), for the list to open under.
    pub anchor: Bounds<Pixels>,
    _sub: Subscription,
}

/// What opens an entry (the shell's tab, by default).
pub type OpenEntry = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// One entry as the rail names it.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryLook {
    pub title: SharedString,
    pub mark: sand::Kind,
    pub template: Option<SharedString>,
}

pub struct RelationsRail {
    pub(crate) shell: WeakEntity<Workspace>,
    pub(crate) lib: Option<Library>,
    pub(crate) book: Rc<Book>,
    epoch: u64,
    pub(crate) relations: Vec<RelationInfo>,
    /// Those of them no longer in the book, kept for what the author has not
    /// stored in them.
    pub(crate) gone: HashSet<String>,
    /// A row that could not be turned round, and the row that already says
    /// it that way.
    pub(crate) swap_taken: Option<(String, DuplicatePair)>,
    shown: WritePreconditions,
    shown_rows: Vec<dr_model::v3::RelationRow>,
    search: EntrySearch,
    pub(crate) loaded: bool,
    load_gen: u64,
    load_task: Option<Task<()>>,
    /// The page in front ([`Target::key`]) and its entries for 「当前」.
    pub(crate) front: Option<Target>,
    /// The page in front's key and the entries 「当前」 keeps rows of.
    pub page: Option<(String, HashSet<String>)>,
    page_task: Option<Task<()>>,
    pub(crate) current: bool,
    /// The name being edited.
    pub rename: Option<Rename>,
    /// The description being edited.
    pub describe: Option<Describe>,
    pub(crate) drafts: Vec<DraftRow>,
    next_draft: u64,
    pub(crate) picker: Option<Picker>,
    pub(crate) hover_card: Option<String>,
    /// What a finger is held on (a phone): its card is open.
    pub(crate) held: Option<crate::rail_phone::Held>,
    pub(crate) hover: Option<RowKey>,
    /// How far each row's controls (＋, ×, the bin) have faded in: the row
    /// under the pointer towards 1, the one it left towards 0.
    pub(crate) row_fades: Vec<(RowKey, Tween)>,
    /// The row last revealed, and when its flash began.
    pub(crate) flash: Option<(String, Instant)>,
    pub(crate) list: ListState,
    pub(crate) list_keys: Vec<RelItemKey>,
    /// The list goes to its top when it is next laid out instead of
    /// keeping the card that was on top in place: the head's ＋ puts the
    /// new card there.
    pub(crate) list_to_top: bool,
    /// A write that has not come back.
    pub(crate) writing: usize,
    pub(crate) open: OpenEntry,
    pub(crate) focus: FocusHandle,
    bus: Option<dr_workspace::events::Subscription>,
    bus_task: Option<Task<()>>,
    /// The author's 「自动要素链接」 the shown relations were read under.
    auto_links: bool,
    /// Quick search/filter over relation names, descriptions, and linked entries.
    pub(crate) filter_field: Entity<TextField>,
    pub(crate) filter_query: String,
    /// Current Fill width when the right sidebar fills the workspace (`None` when narrow).
    pub(crate) fill_width: Option<f32>,
    /// On a phone the graph is shown, not the list: the head's two Tabs.
    graph_tab: bool,
    /// The row to be seen the list last came for, by its serial.
    listed_for: Option<u64>,
    /// On a phone the head is the field that looks for relations.
    pub(crate) finding: bool,
    /// The force-directed graph shown beside the cards in Fill mode.
    pub(crate) graph: Entity<crate::graph_fill::RelationGraph>,
    /// The accent the graph was last handed these cards in, until anything
    /// here changes: its own frames read nothing again.
    pub(crate) graph_has: Option<dr_ui::tokens::Rgb>,
    /// The detail card a click on a name in the graph opens (r1206).
    pub(crate) peek: Option<peek::RailPeek>,
    _subs: Vec<Subscription>,
}

impl Focusable for RelationsRail {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The rails the shell has made, for tests and the debug bridge.
#[derive(Default)]
struct Rails(Vec<WeakEntity<RelationsRail>>);

impl gpui::Global for Rails {}

/// The rails the shell has made that are still open.
pub fn open_rails(cx: &App) -> Vec<Entity<RelationsRail>> {
    cx.try_global::<Rails>()
        .map(|r| r.0.iter().filter_map(WeakEntity::upgrade).collect())
        .unwrap_or_default()
}

/// The panel and its head for the shell (`dr_shell::pages::set_relations`).
pub fn make(shell: WeakEntity<Workspace>, window: &mut Window, cx: &mut App) -> LeftPanel {
    let lib = cx
        .try_global::<dr_shell::Services>()
        .and_then(|s| s.library.clone());
    let rail = cx.new(|cx| RelationsRail::new(shell, lib, Rc::default(), window, cx));
    let made = cx.default_global::<Rails>();
    made.0.retain(|r| r.upgrade().is_some());
    made.0.push(rail.downgrade());
    let head = cx.new(|cx| crate::rail_view::RailHead::new(rail.clone(), cx));
    LeftPanel {
        head: head.into(),
        body: rail.into(),
    }
}

impl RelationsRail {
    pub fn new(
        shell: WeakEntity<Workspace>,
        lib: Option<Library>,
        book: Rc<Book>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> RelationsRail {
        let mut subs = vec![cx.on_release(|rail, cx| {
            if rail.owns_hover(cx) {
                shell_rel::set_rail_hover(None, cx);
            }
        })];
        let graph_tab = lib
            .as_ref()
            .and_then(|lib| {
                lib.library()
                    .local_get(PREFS_SCOPE, PREFS_TAB)
                    .ok()
                    .flatten()
            })
            .is_some_and(|tab| tab == TAB_GRAPH);
        let filter_field = cx.new(|cx| {
            TextField::new("relations-filter", window, cx)
                .small()
                .icon(sand::Icon::Search)
                .placeholder(hint(keys::v5_relations::FIND))
        });
        subs.push(cx.subscribe_in(
            &filter_field,
            window,
            |rail, field, event: &FieldEvent, _, cx| match event {
                FieldEvent::Changed(text) => {
                    if rail.filter_query != *text {
                        rail.filter_query = text.clone();
                        cx.notify();
                    }
                }
                FieldEvent::Cancelled => {
                    rail.finding = false;
                    if !rail.filter_query.is_empty() {
                        rail.filter_query.clear();
                        field.update(cx, |f, cx| f.set_text("", cx));
                    }
                    cx.notify();
                }
                // What it was looking for stays; the head has its Tabs again.
                FieldEvent::Blurred => {
                    if std::mem::take(&mut rail.finding) {
                        cx.notify();
                    }
                }
                FieldEvent::Submitted(_) => {}
            },
        ));
        if let Some(ws) = shell.upgrade() {
            subs.push(cx.observe(&ws, |rail, ws, cx| {
                let (book, front) = {
                    let w = ws.read(cx);
                    (w.book.clone(), w.nav.current().cloned())
                };
                let hidden = {
                    let w = ws.read(cx);
                    !w.right.open
                        || !rail.owns_shell(cx)
                        || w.covered()
                        || !w
                            .right
                            .panes
                            .panes
                            .iter()
                            .any(|p| p.tab == dr_shell::workspace::RightTab::Relations)
                };
                if hidden {
                    rail.set_hover(None, cx);
                }
                if !Rc::ptr_eq(&book, &rail.book) {
                    rail.set_book(book, cx);
                }
                rail.set_front(front, cx);
                rail.follow_auto_links(cx);
                cx.notify();
            }));
            cx.spawn(async move |this, cx| {
                this.update(cx, |rail, cx| {
                    if let Some(ws) = rail.shell.upgrade() {
                        let (book, front) = {
                            let w = ws.read(cx);
                            (w.book.clone(), w.nav.current().cloned())
                        };
                        rail.set_book(book, cx);
                        rail.set_front(front, cx);
                    }
                })
                .ok()
            })
            .detach();
        }
        subs.push(cx.observe_global::<shell_rel::PendingReveal>(|_, cx| cx.notify()));
        let open: OpenEntry = {
            let shell = shell.clone();
            Rc::new(move |id, _, cx| {
                let Ok(id) = id.parse() else {
                    return;
                };
                shell
                    .update(cx, |ws, cx| {
                        let target = Target::Entry { id, module: None };
                        if ws.book.exists(&target) {
                            ws.open(target, Open::KEEP, cx);
                        }
                    })
                    .ok();
            })
        };
        let auto_links = lib.as_ref().is_none_or(Library::auto_links);
        let mut rail = RelationsRail {
            shell,
            lib,
            book: Rc::default(),
            epoch: 0,
            relations: Vec::new(),
            gone: HashSet::new(),
            swap_taken: None,
            shown: WritePreconditions::default(),
            shown_rows: Vec::new(),
            search: EntrySearch::default(),
            loaded: false,
            load_gen: 0,
            load_task: None,
            front: None,
            page: None,
            page_task: None,
            current: false,
            rename: None,
            describe: None,
            drafts: Vec::new(),
            next_draft: 0,
            picker: None,
            hover_card: None,
            held: None,
            hover: None,
            row_fades: Vec::new(),
            flash: None,
            list: ListState::new(0, ListAlignment::Top, px(200.0)),
            list_keys: Vec::new(),
            list_to_top: false,
            writing: 0,
            open,
            focus: cx.focus_handle(),
            bus: None,
            bus_task: None,
            auto_links,
            filter_field,
            filter_query: String::new(),
            fill_width: None,
            graph_tab,
            listed_for: None,
            finding: false,
            graph: cx.new(|_| crate::graph_fill::RelationGraph::new()),
            graph_has: None,
            peek: None,
            _subs: subs,
        };
        rail.peek = rail.make_peek(cx);
        cx.observe_self(|rail, _| rail.graph_has = None).detach();
        if !book.id.is_empty() {
            rail.set_book(book, cx);
        }
        rail
    }

    /// What a press on a name opens instead of the shell's tab (tests).
    pub fn set_open(&mut self, open: OpenEntry) {
        self.open = open;
    }

    /// A callback from this frame cannot navigate a different book/library.
    pub fn entry_opener(&self, cx: &Context<Self>) -> OpenEntry {
        let rail = cx.weak_entity();
        let epoch = self.epoch;
        let open = self.open.clone();
        Rc::new(move |entry, window, cx| {
            let valid = rail.upgrade().is_some_and(|rail| {
                let rail = rail.read(cx);
                rail.epoch == epoch && rail.owns_shell(cx)
            });
            if valid {
                open(entry, window, cx);
            }
        })
    }

    fn owns_shell(&self, cx: &App) -> bool {
        self.shell.upgrade().is_none_or(|shell| {
            let shell = shell.read(cx);
            shell.book.id == self.book.id
                && shell.book_id == self.book.id
                && shell.library.as_ref().map(Library::instance_id)
                    == self.lib.as_ref().map(Library::instance_id)
        })
    }

    pub fn book(&self) -> &Rc<Book> {
        &self.book
    }

    /// The relations as last read.
    pub fn relations(&self) -> &[RelationInfo] {
        &self.relations
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded && self.writing == 0
    }

    pub fn drafts(&self) -> &[DraftRow] {
        &self.drafts
    }

    pub fn current_only(&self) -> bool {
        self.current
    }

    pub fn set_fill_width(&mut self, width: Option<f32>, cx: &mut Context<Self>) {
        if self.fill_width == width {
            return;
        }
        self.fill_width = width;
        if !self.shows_graph(cx) {
            self.close_peek(cx);
        }
        cx.notify();
    }

    /// Whether the graph is shown: beside the cards when the rail fills wide
    /// enough, on a phone in their place.
    pub(crate) fn shows_graph(&self, cx: &App) -> bool {
        if dr_ui::touch::is_phone(cx) {
            return self.graph_tab;
        }
        self.fill_width.is_some_and(|w| w >= 620.0)
    }

    /// On a phone the panel is the list or the graph, whichever Tab is on,
    /// however wide it stands (the author, 2026-12-30).
    pub(crate) fn graph_alone(&self, cx: &App) -> bool {
        self.graph_tab && dr_ui::touch::is_phone(cx)
    }

    /// The list (`false`) or the graph, on a phone; kept for the next time.
    pub fn set_graph_tab(&mut self, graph: bool, cx: &mut Context<Self>) {
        if self.graph_tab == graph {
            return;
        }
        self.graph_tab = graph;
        self.held = None;
        self.close_picker(cx);
        if !graph {
            self.close_peek(cx);
        }
        if let Some(lib) = &self.lib {
            let tab = if graph { TAB_GRAPH } else { TAB_LIST };
            let _ = lib.library().local_set(PREFS_SCOPE, PREFS_TAB, tab, None);
        }
        cx.notify();
    }

    /// A row to be seen is in the list: a phone's graph gives way to it, once
    /// for each, so one that is gone does not keep the graph away.
    pub(crate) fn list_for_reveal(&mut self, cx: &mut Context<Self>) {
        let waits = shell_rel::pending_reveal(&self.book.id, cx).map(|r| r.serial);
        if waits.is_some() && self.listed_for != waits {
            self.listed_for = waits;
            self.set_graph_tab(false, cx);
        }
    }

    pub fn graph_tab(&self) -> bool {
        self.graph_tab
    }

    pub fn fill_width(&self) -> Option<f32> {
        self.fill_width
    }

    /// The graph beside the cards while the rail fills the workspace.
    pub fn graph(&self) -> &Entity<crate::graph_fill::RelationGraph> {
        &self.graph
    }

    /// What is looked for; empty: nothing is.
    pub fn filter_query(&self) -> &str {
        &self.filter_query
    }

    pub fn set_filter_query(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        let next = query.into();
        if self.filter_query == next {
            return;
        }
        self.filter_query = next.clone();
        self.filter_field.update(cx, |f, cx| f.set_text(next, cx));
        cx.notify();
    }

    /// Shows another book (the shell's, or a test's).
    pub fn set_book(&mut self, book: Rc<Book>, cx: &mut Context<Self>) {
        if self.book.id != book.id {
            self.set_hover(None, cx);
            self.epoch += 1;
            self.writing = 0;
            self.relations.clear();
            self.gone.clear();
            self.swap_taken = None;
            self.shown = WritePreconditions::default();
            self.shown_rows.clear();
            self.search = EntrySearch::default();
            self.loaded = false;
            self.rename = None;
            self.describe = None;
            self.drafts.clear();
            self.picker = None;
            self.hover = None;
            self.hover_card = None;
            self.flash = None;
            self.page = None;
            self.finding = false;
            self.filter_query.clear();
            self.filter_field.update(cx, |f, cx| f.set_text("", cx));
            self.graph.update(cx, |g, cx| g.reset(cx));
            self.book = book;
            self.watch(cx);
            self.reload(cx);
            self.reload_page(cx);
        } else {
            self.book = book;
            self.reload_page(cx);
        }
        self.refresh_peek(true, cx);
        cx.notify();
    }

    /// The page in front changed (the shell's navigation, or a test's).
    pub fn set_front(&mut self, front: Option<Target>, cx: &mut Context<Self>) {
        if self.front != front {
            self.set_hover(None, cx);
            self.front = front;
            self.reload_page(cx);
        }
    }

    fn watch(&mut self, cx: &mut Context<Self>) {
        self.bus = None;
        self.bus_task = None;
        let (Some(lib), false) = (self.lib.clone(), self.book.id.is_empty()) else {
            return;
        };
        let book = self.book.id.clone();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<bool>();
        self.bus = Some(lib.subscribe(move |e| match e {
            WsEvent::Book(b) if b.book.to_string() == book => {
                let _ = tx.unbounded_send(true);
            }
            WsEvent::Local(change) if is_text_index(change) && change.key.starts_with("body:") => {
                let _ = tx.unbounded_send(false);
            }
            _ => {}
        }));
        let epoch = self.epoch;
        self.bus_task = Some(cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while let Some(first) = rx.next().await {
                let mut book_changed = first;
                while let Ok(more) = rx.try_recv() {
                    book_changed |= more;
                }
                let alive = this
                    .update(cx, |rail, cx| {
                        if rail.epoch != epoch {
                            return;
                        }
                        if book_changed {
                            rail.reload(cx);
                        }
                        rail.reload_page(cx);
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        }));
    }

    /// The author's 「自动要素链接」 changed (the shell passes it on to the
    /// library before it notifies): the descriptions' and the page's
    /// automatic links show, or read as text, at once (`kernel-v5.md` §16).
    pub fn follow_auto_links(&mut self, cx: &mut Context<Self>) {
        let Some(on) = self.lib.as_ref().map(Library::auto_links) else {
            return;
        };
        if on != self.auto_links {
            self.auto_links = on;
            self.reload(cx);
            self.reload_page(cx);
        }
    }

    /// Reads the relations again.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.clone() else {
            return;
        };
        if self.book.id.is_empty() {
            return;
        }
        self.loaded = false;
        self.load_gen += 1;
        let (generation, epoch, book) = (self.load_gen, self.epoch, self.book.id.clone());
        // While the author's setting is off an automatic link in a
        // description reads as text, one picked with @ stays a link
        // (`kernel-v5.md` §16); the book gave the rest under their entries'
        // own switches.
        let auto_links = lib.auto_links();
        let task = cx.background_executor().spawn(async move {
            guarded::load(&lib, &book).map(|mut snapshot| {
                if !auto_links {
                    for relation in &mut snapshot.relations {
                        relation.description.links.retain(|l| l.manual);
                    }
                }
                snapshot
            })
        });
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let out = task.await;
            this.update(cx, |rail, cx| {
                if rail.epoch != epoch || rail.load_gen != generation {
                    return;
                }
                match out {
                    Ok(guarded::Snapshot {
                        mut relations,
                        book,
                        shown,
                        rows,
                        search,
                    }) => {
                        if let Some(RowKey::Stored(row)) = &rail.hover
                            && !relations
                                .iter()
                                .any(|r| r.rows.iter().any(|r| &r.id == row))
                        {
                            rail.set_hover(None, cx);
                        }
                        // A remote deletion must not erase an unsaved local edit.
                        // Keep its last card until the author cancels; writes still
                        // validate the live relation and fail without discarding it.
                        rail.gone.clear();
                        rail.swap_taken = None;
                        for old in &rail.relations {
                            let edited = rail
                                .drafts
                                .iter()
                                .any(|d| d.relation.as_deref() == Some(old.id.as_str()))
                                || rail.rename.as_ref().is_some_and(|r| {
                                    r.relation.as_deref() == Some(old.id.as_str())
                                })
                                || rail.describe.as_ref().is_some_and(|d| d.relation == old.id);
                            if edited && !relations.iter().any(|r| r.id == old.id) {
                                rail.gone.insert(old.id.clone());
                                relations.push(old.clone());
                            }
                        }
                        for draft in &mut rail.drafts {
                            if draft.duplicate.is_some() {
                                draft.duplicate = relations
                                    .iter()
                                    .find(|info| {
                                        draft.relation.as_deref() == Some(info.id.as_str())
                                    })
                                    .and_then(|info| first_duplicate(info, draft));
                            }
                        }
                        rail.relations = relations;
                        rail.shown = shown;
                        rail.shown_rows = rows;
                        rail.search = search;
                        rail.book = Rc::new(book);
                        rail.loaded = true;
                        rail.forget_gone(cx);
                        rail.reload_page(cx);
                    }
                    Err(e) => log::warn!("relations rail: relation_type.list: {e}"),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Drafts, edits and the hovered row of relations no longer there go.
    fn forget_gone(&mut self, cx: &mut Context<Self>) {
        let ids: HashSet<&str> = self.relations.iter().map(|r| r.id.as_str()).collect();
        self.drafts
            .retain(|d| d.relation.as_deref().is_none_or(|r| ids.contains(r)));
        if self
            .describe
            .as_ref()
            .is_some_and(|d| !ids.contains(d.relation.as_str()))
        {
            self.describe = None;
        }
        if self
            .rename
            .as_ref()
            .and_then(|r| r.relation.as_deref())
            .is_some_and(|r| !ids.contains(r))
        {
            self.rename = None;
        }
        if self
            .picker
            .as_ref()
            .is_some_and(|p| !ids.contains(p.relation.as_str()))
        {
            self.picker = None;
        }
        // Refresh the hovered row too: remote removal/direction/name edits
        // cannot leave old pairs or labels painted in the prose.
        let row = self.hover.as_ref().and_then(|key| match key {
            RowKey::Stored(id) => self.rail_row(id),
            RowKey::Draft(_) => None,
        });
        if row.is_none() {
            self.hover = None;
        }
        if self.owns_hover(cx) {
            shell_rel::set_rail_hover(row, cx);
        }
    }

    /// The entries of the page in front, for 「当前」: its entry (or what a
    /// whole-book page shows) and the entries their prose links to.
    fn reload_page(&mut self, cx: &mut Context<Self>) {
        let Some(front) = self.front.clone() else {
            self.page = None;
            self.page_task = None;
            cx.notify();
            return;
        };
        let roots = self.page_roots(&front);
        let key = front.key();
        let Some(lib) = self.lib.clone() else {
            self.page = Some((key, roots.into_iter().collect()));
            return;
        };
        let epoch = self.epoch;
        let from = front.flatten_from();
        let book = self.book.id.clone();
        let task = cx.background_executor().spawn(async move {
            let roots = if let Some(from) = from {
                let id = book.parse::<dr_model::id::BookId>();
                id.ok()
                    .and_then(|id| {
                        lib.read_book_v3(&book, move |doc, _| {
                            let b = dr_doc::v3::BorrowedBookV3::new(doc, &id)
                                .map_err(|e| dr_workspace::WsError::Invalid(e.to_string()))?;
                            let structure = b.view().structure_snapshot();
                            Ok(structure
                                .sequence(&from, false)
                                .map(|rows| {
                                    rows.into_iter()
                                        .map(|r| r.entry.id.to_string())
                                        .collect::<Vec<_>>()
                                })
                                .unwrap_or_default())
                        })
                        .ok()
                    })
                    .unwrap_or_default()
            } else {
                roots
            };
            // Only the links that read as links on the page count
            // (`kernel-v5.md` §16): one picked with @, or an automatic one
            // while its entry's 「自动链接」 and the author's setting are on.
            let auto_links = lib.auto_links();
            let states = book
                .parse::<dr_model::id::BookId>()
                .ok()
                .and_then(|id| {
                    lib.read_book_v3(&book, move |doc, _| {
                        let b = dr_doc::v3::BorrowedBookV3::new(doc, &id)
                            .map_err(|e| dr_workspace::WsError::Invalid(e.to_string()))?;
                        Ok(dr_model::v3::LinkEntries::of(
                            b.view().graph().entries.values(),
                        ))
                    })
                    .ok()
                })
                .unwrap_or_default();
            let mut set: HashSet<String> = roots.iter().cloned().collect();
            for entry in &roots {
                if let Ok(refs) = lib.library().references_from_entry(entry) {
                    set.extend(
                        refs.into_iter()
                            .filter(|r| {
                                r.target_kind == "entry"
                                    && dr_workspace::autolink::reference_counts(
                                        r.kind,
                                        states.get(&r.target_id),
                                        auto_links,
                                    )
                            })
                            .map(|r| r.target_id),
                    );
                }
            }
            set
        });
        self.page_task = Some(cx.spawn(async move |this, cx| {
            let set = task.await;
            this.update(cx, |rail, cx| {
                if rail.epoch == epoch && rail.front.as_ref().map(Target::key) == Some(key.clone())
                {
                    rail.page = Some((key, set));
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// The entries a page shows itself.
    fn page_roots(&self, front: &Target) -> Vec<String> {
        let Some(v3) = self.book.v3() else {
            return Vec::new();
        };
        match front {
            Target::Entry { id, .. } => vec![id.to_string()],
            Target::Book(root) => {
                let root = root.to_string();
                let parent: HashMap<&str, Option<&str>> = v3
                    .entries
                    .iter()
                    .map(|e| (e.id.as_str(), e.parent.as_deref()))
                    .collect();
                v3.entries
                    .iter()
                    .filter(|e| {
                        let mut at = Some(e.id.as_str());
                        while let Some(id) = at {
                            if id == root {
                                return true;
                            }
                            at = parent.get(id).copied().flatten();
                        }
                        false
                    })
                    .map(|e| e.id.clone())
                    .collect()
            }
            Target::BookView(view) => v3
                .timeline_view(view.as_str())
                .map(|v| {
                    v.lanes
                        .iter()
                        .flat_map(|l| std::iter::once(l.clone()).chain(v3.lane_entries(v, l)))
                        .collect()
                })
                .unwrap_or_default(),
            Target::BookLane { view, entry } => v3
                .timeline_view(view.as_str())
                .map(|v| {
                    std::iter::once(entry.to_string())
                        .chain(v3.lane_entries(v, entry.as_str()))
                        .collect()
                })
                .unwrap_or_default(),
            Target::Template(_) | Target::Material(_) | Target::Module(_) => Vec::new(),
        }
    }

    /// An entry's title, mark and template name, if it is live.
    pub fn entry_look(&self, id: &str) -> Option<EntryLook> {
        let v3 = self.book.v3()?;
        let entry = v3.entry(id)?;
        let target = Target::Entry {
            id: id.parse().ok()?,
            module: None,
        };
        Some(EntryLook {
            title: entry.title.clone().into(),
            mark: self.book.mark(&target).0,
            template: v3.template_of(id).map(|t| t.name.clone().into()),
        })
    }

    /// The book's live entries matching `query`, the ones in
    /// `except` left out, as the `@` field lists them.
    pub fn find_entries(&self, query: &str, except: &[String]) -> Vec<AtItem> {
        entry_candidates(&self.book, &self.search, query, except)
    }

    /// The cards shown, newest first, each with the rows shown.
    pub fn cards(&self) -> Vec<Card> {
        let page = self.current.then(|| {
            self.page
                .as_ref()
                .map(|(_, set)| set.clone())
                .unwrap_or_default()
        });
        let mut relations: Vec<&RelationInfo> = self.relations.iter().collect();
        relations.sort_by(|a, b| {
            b.created_at
                .unwrap_or(i64::MIN)
                .cmp(&a.created_at.unwrap_or(i64::MIN))
                .then_with(|| b.id.cmp(&a.id))
        });
        let mut out = Vec::new();
        if let Some(r) = &self.rename
            && r.relation.is_none()
        {
            out.push(Card {
                relation: None,
                rows: Vec::new(),
                drafts: self
                    .drafts
                    .iter()
                    .filter(|d| d.relation.is_none())
                    .cloned()
                    .collect(),
            });
        }
        let query = self.filter_query.trim().to_lowercase();
        let has_query = !query.is_empty();
        for relation in relations {
            let card_matches_query = !has_query
                || relation.name.to_lowercase().contains(&query)
                || relation.description.text.to_lowercase().contains(&query);
            let rows: Vec<_> = relation
                .rows
                .iter()
                .filter(|row| {
                    page.as_ref().is_none_or(|page| {
                        row.left.iter().chain(&row.right).any(|e| page.contains(e))
                    })
                })
                .filter(|row| {
                    card_matches_query
                        || row.left.iter().chain(&row.right).any(|id| {
                            self.entry_look(id)
                                .is_some_and(|look| look.title.to_lowercase().contains(&query))
                        })
                })
                .cloned()
                .collect();
            let drafts: Vec<DraftRow> = self
                .drafts
                .iter()
                .filter(|d| d.relation.as_deref() == Some(relation.id.as_str()))
                .cloned()
                .collect();
            let editing = self
                .rename
                .as_ref()
                .is_some_and(|r| r.relation.as_deref() == Some(relation.id.as_str()))
                || self
                    .describe
                    .as_ref()
                    .is_some_and(|d| d.relation == relation.id);
            // What kept it here has been let go.
            if self.gone.contains(&relation.id) && drafts.is_empty() && !editing {
                continue;
            }
            if (page.is_some() || has_query)
                && !card_matches_query
                && rows.is_empty()
                && drafts.is_empty()
                && !editing
            {
                continue;
            }
            if page.is_some() && rows.is_empty() && drafts.is_empty() && !editing {
                continue;
            }
            out.push(Card {
                relation: Some(relation.clone()),
                rows,
                drafts,
            });
        }
        out
    }

    pub fn set_current_only(&mut self, on: bool, cx: &mut Context<Self>) {
        self.set_hover(None, cx);
        self.current = on;
        cx.notify();
    }

    // ── Writes ──────────────────────────────────────────────────────

    /// Runs `work` on the library off the main thread; reads the relations
    /// again and calls `done` with the outcome.
    fn write<R: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&Library, String) -> dr_workspace::Result<R> + Send + 'static,
        done: impl FnOnce(&mut Self, dr_workspace::Result<R>, &mut Context<Self>) + 'static,
    ) {
        if !self.owns_shell(cx) {
            done(
                self,
                Err(dr_workspace::WsError::Conflict(
                    "the open library changed".into(),
                )),
                cx,
            );
            cx.notify();
            return;
        }
        let Some(lib) = self.lib.clone() else {
            return;
        };
        let book = self.book.id.clone();
        if book.is_empty() {
            return;
        }
        self.writing += 1;
        self.swap_taken = None;
        let epoch = self.epoch;
        let task = cx
            .background_executor()
            .spawn(async move { work(&lib, book) });
        cx.spawn(async move |this, cx| {
            let out = task.await;
            this.update(cx, |rail, cx| {
                if rail.epoch != epoch {
                    return;
                }
                rail.writing = rail.writing.saturating_sub(1);
                if let Err(e) = &out {
                    log::warn!("relations rail: {e}");
                }
                done(rail, out, cx);
                rail.reload(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// A write that stored nothing and has no line of its own to say so on:
    /// the window says it, as it does for the timeline.
    fn say_unsaved<R>(&mut self, out: dr_workspace::Result<R>, cx: &mut Context<Self>) {
        if out.is_err() && self.owns_shell(cx) {
            let text = dr_shell::t(cx, keys::common::SAVE_FAILED);
            self.shell
                .update(cx, |ws, cx| ws.toast_error(text, cx))
                .ok();
        }
    }

    /// ＋ in the head: a new card, the caret in its name. From a phone's graph
    /// the list comes, where it is written.
    pub fn new_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rename.as_ref().is_some_and(|r| r.pending)
            || self.describe.as_ref().is_some_and(|d| d.pending)
        {
            return;
        }
        self.set_graph_tab(false, cx);
        self.drafts.retain(|d| d.relation.is_some());
        self.describe = None;
        self.next_draft += 1;
        self.drafts.push(DraftRow {
            key: self.next_draft,
            relation: None,
            left: Vec::new(),
            right: Vec::new(),
            pending: false,
            failed: false,
            duplicate: None,
        });
        self.start_rename(None, window, cx);
        // Not just now: the next layout keeps the card that was on top in
        // place, which would leave the new card above the view.
        self.list_to_top = true;
        cx.notify();
    }

    /// Starts editing a card's name (`None`: the new card's).
    pub fn start_rename(
        &mut self,
        relation: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rename.as_ref().is_some_and(|r| r.pending) {
            return;
        }
        let name = relation
            .as_deref()
            .and_then(|id| self.relations.iter().find(|r| r.id == id))
            .map(|r| r.name.clone())
            .unwrap_or_default();
        let field = cx.new(|cx| {
            TextField::new(
                SharedString::from(format!(
                    "relations-name-{}",
                    relation.as_deref().unwrap_or("new")
                )),
                window,
                cx,
            )
            .bare()
            .with_text(name.clone())
        });
        let sub = cx.subscribe_in(
            &field,
            window,
            |rail, _, e: &FieldEvent, window, cx| match e {
                FieldEvent::Submitted(_) | FieldEvent::Blurred => rail.commit_rename(window, cx),
                FieldEvent::Cancelled => rail.cancel_rename(cx),
                FieldEvent::Changed(_) => {}
            },
        );
        field.update(cx, |f, cx| f.select_all_text(cx));
        let handle = field.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        self.rename = Some(Rename {
            relation,
            field,
            failed: false,
            pending: false,
            start: name,
            guard: self.shown.clone(),
            _sub: sub,
        });
        cx.notify();
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.rename.as_ref().is_some_and(|r| r.pending) {
            return;
        }
        if let Some(r) = self.rename.take()
            && r.relation.is_none()
        {
            self.drafts.retain(|d| d.relation.is_some());
        }
        cx.notify();
    }

    /// Saves the name being edited; an empty new card is not made, an empty
    /// or unchanged name puts the old one back.
    pub fn commit_rename(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = &self.rename else {
            return;
        };
        if r.pending {
            return;
        }
        let field = r.field.clone();
        let name = r.field.read(cx).text().trim().to_owned();
        let relation = r.relation.clone();
        let guard = r.guard.clone();
        if name.is_empty() || r.start == name {
            self.cancel_rename(cx);
            return;
        }
        if let Some(r) = &mut self.rename {
            r.pending = true;
            r.failed = false;
        }
        field.update(cx, |f, cx| f.set_disabled(true, cx));
        match relation {
            None => self.write(
                cx,
                move |lib, book| {
                    lib.run::<Create>(
                        &Actor::User,
                        CreateTypeIn {
                            book,
                            name,
                            description: LinkedTextIn::default(),
                            direction: RelationDirection::Directed,
                        },
                    )
                    .map(|o| o.output.id)
                },
                |rail, out, cx| match out {
                    Ok(id) => {
                        for d in rail.drafts.iter_mut().filter(|d| d.relation.is_none()) {
                            d.relation = Some(id.clone());
                        }
                        rail.rename = None;
                    }
                    Err(_) => rail.rename_failed(cx),
                },
            ),
            Some(id) => self.write(
                cx,
                move |lib, book| {
                    lib.call_guarded(
                        &Actor::User,
                        "relation_type.rename",
                        json!({"book": book, "id": id, "name": name}),
                        guard,
                    )
                },
                |rail, out, cx| match out {
                    Ok(_) => rail.rename = None,
                    Err(_) => rail.rename_failed(cx),
                },
            ),
        }
    }

    fn rename_failed(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = &mut self.rename {
            r.failed = true;
            r.pending = false;
            r.field.update(cx, |f, cx| f.set_disabled(false, cx));
        }
        cx.notify();
    }

    /// The card's direction button: one-way ↔ two-way, every row with it.
    pub fn toggle_direction(&mut self, relation: &str, cx: &mut Context<Self>) {
        let Some(r) = self.relations.iter().find(|r| r.id == relation) else {
            return;
        };
        let direction = match r.direction {
            RelationDirection::Directed => RelationDirection::Symmetric,
            RelationDirection::Symmetric => RelationDirection::Directed,
        };
        let id = relation.to_owned();
        let guard = self.shown.clone();
        self.write(
            cx,
            move |lib, book| {
                lib.call_guarded(
                    &Actor::User,
                    "relation_type.set_direction",
                    json!({"book": book, "id": id, "direction": direction}),
                    guard,
                )
            },
            Self::say_unsaved,
        );
    }

    /// Starts editing a card's description.
    pub fn start_describe(&mut self, relation: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.describe.as_ref().is_some_and(|d| d.pending)
            || self.rename.as_ref().is_some_and(|r| r.pending)
        {
            return;
        }
        let Some(r) = self.relations.iter().find(|r| r.id == relation) else {
            return;
        };
        let start = draft_of(&r.description);
        let rail = cx.weak_entity();
        let candidates: Candidates = Rc::new(move |query, cx| {
            rail.upgrade()
                .map(|rail| rail.read(cx).find_entries(query, &[]))
                .unwrap_or_default()
        });
        let id = SharedString::from(format!("relations-desc-{relation}"));
        let draft = start.clone();
        let area = cx
            .new(|cx| LinkedArea::new(id, draft, candidates, |a| a.submit_on_enter(), window, cx));
        let sub = cx.subscribe_in(&area, window, |rail, _, e: &LinkedEvent, _, cx| match e {
            LinkedEvent::Submitted | LinkedEvent::Blurred => rail.commit_describe(cx),
            LinkedEvent::Cancelled if !rail.describe.as_ref().is_some_and(|d| d.pending) => {
                rail.describe = None;
                cx.notify();
            }
            LinkedEvent::Cancelled | LinkedEvent::Command { .. } => {}
        });
        area.update(cx, |a, cx| a.focus(window, cx));
        self.rename = None;
        self.describe = Some(Describe {
            relation: relation.to_owned(),
            area,
            start,
            failed: false,
            pending: false,
            guard: self.shown.clone(),
            _sub: sub,
        });
        cx.notify();
    }

    /// Saves the description being edited, if it changed: its words and the
    /// links it still has (the book links the names written in it).
    pub fn commit_describe(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.describe else {
            return;
        };
        if d.pending {
            return;
        }
        let draft = d.area.read(cx).draft().clone();
        if draft == d.start {
            self.describe = None;
            cx.notify();
            return;
        }
        let id = d.relation.clone();
        let description = LinkedTextIn::Linked(linked_text(&draft));
        let guard = d.guard.clone();
        if let Some(d) = &mut self.describe {
            d.pending = true;
            d.failed = false;
            d.area.update(cx, |a, cx| a.set_disabled(true, cx));
        }
        self.write(
            cx,
            move |lib, book| {
                lib.call_guarded(
                    &Actor::User,
                    "relation_type.set_description",
                    json!({"book": book, "id": id, "description": description}),
                    guard,
                )
            },
            |rail, out, cx| match out {
                Ok(_) => rail.describe = None,
                Err(_) => {
                    if let Some(d) = &mut rail.describe {
                        d.failed = true;
                        d.pending = false;
                        d.area.update(cx, |a, cx| a.set_disabled(false, cx));
                    }
                    cx.notify();
                }
            },
        );
    }

    /// 重试 under a name or a description that did not save.
    pub fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rename.as_ref().is_some_and(|r| r.failed) {
            if let Some(r) = &mut self.rename {
                r.guard = self.shown.clone();
            }
            self.commit_rename(window, cx);
        } else if self.describe.as_ref().is_some_and(|d| d.failed) {
            if let Some(d) = &mut self.describe {
                d.guard = self.shown.clone();
            }
            self.commit_describe(cx);
        }
    }

    /// The card's ＋: a new row, a draft until both sides have an entry.
    pub fn add_row(&mut self, relation: &str, cx: &mut Context<Self>) {
        self.next_draft += 1;
        self.drafts.push(DraftRow {
            key: self.next_draft,
            relation: Some(relation.to_owned()),
            left: Vec::new(),
            right: Vec::new(),
            pending: false,
            failed: false,
            duplicate: None,
        });
        cx.notify();
    }

    /// Opens a side's ＋ list.
    pub fn open_picker(
        &mut self,
        row: RowKey,
        relation: &str,
        side: RelationSide,
        anchor: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.draft_pending(&row) {
            return;
        }
        let field = cx.new(|cx| {
            TextField::new(SharedString::from("relations-pick-field"), window, cx).bare()
        });
        let sub = cx.subscribe_in(
            &field,
            window,
            |rail, _, e: &FieldEvent, window, cx| match e {
                FieldEvent::Changed(text) => {
                    if let Some(p) = &mut rail.picker {
                        p.query = text.clone();
                    }
                    cx.notify();
                }
                FieldEvent::Submitted(_) => {
                    if let Some(first) = rail.picker_items().first().cloned() {
                        rail.pick(&first.target, window, cx);
                    }
                }
                FieldEvent::Cancelled => rail.close_picker(cx),
                FieldEvent::Blurred => {}
            },
        );
        let handle = field.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        self.picker = Some(Picker {
            row,
            relation: relation.to_owned(),
            side,
            field,
            query: String::new(),
            anchor,
            _sub: sub,
        });
        cx.notify();
    }

    /// The row and side whose ＋ list is open.
    pub fn picking(&self) -> Option<(&RowKey, RelationSide)> {
        self.picker.as_ref().map(|p| (&p.row, p.side))
    }

    pub fn close_picker(&mut self, cx: &mut Context<Self>) {
        self.picker = None;
        cx.notify();
    }

    /// The entries the open ＋ list shows.
    pub fn picker_items(&self) -> Vec<AtItem> {
        let Some(p) = &self.picker else {
            return Vec::new();
        };
        // Neither what this side has nor what the other has: nothing is
        // related to itself.
        let mut there = self.side_members(&p.row, RelationSide::Left);
        there.extend(self.side_members(&p.row, RelationSide::Right));
        self.find_entries(p.query.trim(), &there)
    }

    fn side_members(&self, row: &RowKey, side: RelationSide) -> Vec<String> {
        match row {
            RowKey::Stored(id) => self
                .relations
                .iter()
                .flat_map(|r| &r.rows)
                .find(|r| &r.id == id)
                .map(|r| match side {
                    RelationSide::Left => r.left.clone(),
                    RelationSide::Right => r.right.clone(),
                })
                .unwrap_or_default(),
            RowKey::Draft(key) => self
                .drafts
                .iter()
                .find(|d| d.key == *key)
                .map(|d| match side {
                    RelationSide::Left => d.left.clone(),
                    RelationSide::Right => d.right.clone(),
                })
                .unwrap_or_default(),
        }
    }

    /// Picks `entry` in the open ＋ list.
    pub fn pick(&mut self, entry: &str, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.picker.take() else {
            return;
        };
        self.add_entry(&p.row, p.side, entry, cx);
        cx.notify();
    }

    /// Adds `entry` to a side of a row: written at once to a row in the
    /// book; a draft keeps it until both sides have an entry, then is
    /// written.
    pub fn add_entry(
        &mut self,
        row: &RowKey,
        side: RelationSide,
        entry: &str,
        cx: &mut Context<Self>,
    ) {
        match row {
            RowKey::Stored(id) => {
                let Some(relation) = self
                    .relations
                    .iter()
                    .find(|r| r.rows.iter().any(|row| &row.id == id))
                else {
                    return;
                };
                let Some(shown) = self
                    .shown_rows
                    .iter()
                    .find(|r| r.id.as_str() == id)
                    .cloned()
                else {
                    return;
                };
                let relation_id = relation.id.clone();
                let direction = relation.direction;
                let (id, entry) = (id.clone(), entry.to_owned());
                self.write(
                    cx,
                    move |lib, book| {
                        lib.call_guarded(
                            &Actor::User,
                            "relation_row.add_entry",
                            json!({"book": book, "id": id, "side": side, "entry": entry}),
                            guarded::adding(lib, &book, shown, relation_id, direction, side)?,
                        )
                    },
                    Self::say_unsaved,
                );
            }
            RowKey::Draft(key) => {
                let Some(d) = self.drafts.iter_mut().find(|d| d.key == *key) else {
                    return;
                };
                if d.pending {
                    return;
                }
                let (mine, other) = match side {
                    RelationSide::Left => (&mut d.left, &d.right),
                    RelationSide::Right => (&mut d.right, &d.left),
                };
                if mine.iter().any(|e| e == entry) || other.iter().any(|e| e == entry) {
                    return;
                }
                mine.push(entry.to_owned());
                d.failed = false;
                d.duplicate = None;
                if !d.left.is_empty() && !d.right.is_empty() {
                    let d = d.clone();
                    self.write_draft(d, cx);
                }
            }
        }
    }

    /// One explicit group, one command/receipt. The draft stays until success;
    /// any rejected member, duplicate pair or stale direction keeps both sides.
    fn write_draft(&mut self, d: DraftRow, cx: &mut Context<Self>) {
        let Some(relation) = d.relation.clone() else {
            return;
        };
        let Some(info) = self.relations.iter().find(|r| r.id == relation) else {
            return;
        };
        if d.pending || d.left.is_empty() || d.right.is_empty() {
            return;
        }
        let duplicate = first_duplicate(info, &d);
        if let Some(pair) = duplicate {
            if let Some(draft) = self.drafts.iter_mut().find(|draft| draft.key == d.key) {
                draft.failed = false;
                draft.duplicate = Some(pair.clone());
            }
            shell_rel::request_reveal(&self.book.id, &pair.row, cx);
            cx.notify();
            return;
        }
        let direction = info.direction;
        let key = d.key;
        if let Some(draft) = self.drafts.iter_mut().find(|d| d.key == key) {
            draft.pending = true;
            draft.failed = false;
            draft.duplicate = None;
        }
        self.write(
            cx,
            move |lib, book| {
                lib.run::<CreateGroup>(
                    &Actor::User,
                    GroupIn {
                        book,
                        relation_type: relation,
                        expected_direction: direction,
                        left: d.left,
                        right: d.right,
                    },
                )
                .map(|o| o.output.id)
            },
            move |rail, out, cx| match out {
                Ok(row) => {
                    rail.drafts.retain(|d| d.key != key);
                    // With 「当前」 or a search on, the new row may be one
                    // they hide: the reveal turns them off for it.
                    if rail.current || !rail.filter_query.trim().is_empty() {
                        shell_rel::request_reveal(&rail.book.id, &row, cx);
                    }
                }
                Err(_) => {
                    if let Some(d) = rail.drafts.iter_mut().find(|d| d.key == key) {
                        d.pending = false;
                        d.failed = true;
                    }
                }
            },
        );
    }

    pub fn retry_draft(&mut self, key: u64, cx: &mut Context<Self>) {
        if let Some(d) = self.drafts.iter().find(|d| d.key == key).cloned() {
            if d.left.is_empty() || d.right.is_empty() {
                self.delete_row(&RowKey::Draft(key), cx);
            } else {
                self.write_draft(d, cx);
            }
        }
    }

    fn draft_pending(&self, row: &RowKey) -> bool {
        matches!(row, RowKey::Draft(key) if self.drafts.iter().any(|d| {
            d.key == *key && (d.pending || (d.relation.is_none() && self.rename.as_ref().is_some_and(|r| r.pending)))
        }))
    }

    /// × after a name: out of this row (the row goes when its side empties).
    pub fn remove_entry(&mut self, row: &RowKey, entry: &str, cx: &mut Context<Self>) {
        if self.draft_pending(row) {
            return;
        }
        match row {
            RowKey::Stored(id) => {
                let (id, entry) = (id.clone(), entry.to_owned());
                let guard = self.shown.clone();
                self.write(
                    cx,
                    move |lib, book| {
                        lib.call_guarded(
                            &Actor::User,
                            "relation_row.remove_entry",
                            json!({"book": book, "id": id, "entry": entry}),
                            guard,
                        )
                    },
                    Self::say_unsaved,
                );
            }
            RowKey::Draft(key) => {
                if let Some(d) = self.drafts.iter_mut().find(|d| d.key == *key) {
                    let left = d.left.iter().any(|e| e == entry);
                    let right = d.right.iter().any(|e| e == entry);
                    d.left.retain(|e| e != entry);
                    d.right.retain(|e| e != entry);
                    let replacing_duplicate = d.duplicate.is_some();
                    if replacing_duplicate {
                        d.duplicate = self
                            .relations
                            .iter()
                            .find(|info| d.relation.as_deref() == Some(info.id.as_str()))
                            .and_then(|info| first_duplicate(info, d));
                    }
                    if !replacing_duplicate
                        && ((left && d.left.is_empty()) || (right && d.right.is_empty()))
                    {
                        self.delete_row(row, cx);
                    }
                }
                cx.notify();
            }
        }
    }

    /// The row's bin. A draft going that was its card's last row takes the
    /// relation with it (one with no rows in the book, hidden ones neither).
    pub fn delete_row(&mut self, row: &RowKey, cx: &mut Context<Self>) {
        if self.draft_pending(row) {
            return;
        }
        if self.hover.as_ref() == Some(row) {
            self.set_hover(None, cx);
        }
        match row {
            RowKey::Stored(id) => {
                let id = id.clone();
                let guard = self.shown.clone();
                self.write(
                    cx,
                    move |lib, book| {
                        lib.call_guarded(
                            &Actor::User,
                            "relation_row.delete",
                            json!({"book": book, "id": id}),
                            guard,
                        )
                    },
                    Self::say_unsaved,
                );
            }
            RowKey::Draft(key) => {
                let Some(d) = self.drafts.iter().find(|d| d.key == *key).cloned() else {
                    return;
                };
                let Some(relation) = d.relation else {
                    // The new card's only row: the card goes with it.
                    self.drafts.retain(|x| x.key != *key);
                    self.rename = None;
                    cx.notify();
                    return;
                };
                let last = !self.gone.contains(&relation)
                    && self
                        .drafts
                        .iter()
                        .all(|x| x.key == *key || x.relation.as_ref() != Some(&relation))
                    && self
                        .relations
                        .iter()
                        .find(|r| r.id == relation)
                        .is_some_and(|r| r.rows.is_empty() && r.hidden_rows.is_empty());
                if last {
                    let key = *key;
                    let guard = self.shown.clone();
                    if let Some(d) = self.drafts.iter_mut().find(|d| d.key == key) {
                        d.pending = true;
                        d.failed = false;
                    }
                    self.write(
                        cx,
                        move |lib, book| {
                            lib.call_guarded(
                                &Actor::User,
                                "relation_type.delete",
                                json!({"book": book, "id": relation}),
                                guard,
                            )
                        },
                        move |rail, out, _| match out {
                            Ok(_) => rail.drafts.retain(|d| d.key != key),
                            Err(_) => {
                                if let Some(d) = rail.drafts.iter_mut().find(|d| d.key == key) {
                                    d.pending = false;
                                    d.failed = true;
                                }
                            }
                        },
                    );
                } else {
                    self.drafts.retain(|x| x.key != *key);
                }
                cx.notify();
            }
        }
    }

    /// Deletes an entire relation type card (used on empty orphaned cards).
    pub fn delete_relation(&mut self, relation_id: &str, cx: &mut Context<Self>) {
        let id = relation_id.to_owned();
        let guard = self.shown.clone();
        self.drafts
            .retain(|d| d.relation.as_deref() != Some(relation_id));
        self.write(
            cx,
            move |lib, book| {
                lib.call_guarded(
                    &Actor::User,
                    "relation_type.delete",
                    json!({"book": book, "id": id}),
                    guard,
                )
            },
            Self::say_unsaved,
        );
    }

    /// Swaps the left and right sides of a directed relation row, in place.
    ///
    /// 2026-12-06 author: reversing a row must not move it (it used to be
    /// made again and so went to the end of its card: rows are shown in the
    /// order they were made, `created_at`). The row keeps its id and when
    /// it was made: every pair is taken out of it and put back the other way
    /// round in one `relation_type.restore` step (the command that undoes
    /// and redoes relation writes, which puts and takes pairs of one row),
    /// guarded by what the rail shows. One undo step turns it back. A
    /// reversed pair already in another row refuses it, as before.
    pub fn swap_row(&mut self, row: &RowKey, cx: &mut Context<Self>) {
        if self.draft_pending(row) {
            return;
        }
        match row {
            RowKey::Draft(key) => {
                let mut to_write = None;
                if let Some(d) = self.drafts.iter_mut().find(|d| d.key == *key) {
                    std::mem::swap(&mut d.left, &mut d.right);
                    d.failed = false;
                    d.duplicate = None;
                    if !d.left.is_empty() && !d.right.is_empty() {
                        to_write = Some(d.clone());
                    }
                }
                if let Some(d) = to_write {
                    self.write_draft(d, cx);
                } else {
                    cx.notify();
                }
            }
            RowKey::Stored(id) => {
                let Some(info) = self.relations.iter().find(|r| {
                    r.direction == RelationDirection::Directed
                        && r.rows.iter().any(|row| &row.id == id)
                }) else {
                    return;
                };
                let Some(shown) = info.rows.iter().find(|row| &row.id == id) else {
                    return;
                };
                if shown.left.is_empty() || shown.right.is_empty() {
                    return;
                }
                let taken = info.rows.iter().filter(|other| &other.id != id);
                let taken = taken.into_iter().find_map(|other| {
                    let pairs = shown
                        .right
                        .iter()
                        .flat_map(|left| shown.left.iter().map(move |right| (left, right)));
                    let mut pairs = pairs.filter(|(left, right)| {
                        other.left.contains(left) && other.right.contains(right)
                    });
                    pairs.next().map(|(left, right)| DuplicatePair {
                        row: other.id.clone(),
                        left: left.clone(),
                        right: right.clone(),
                    })
                });
                if let Some(pair) = taken {
                    shell_rel::request_reveal(&self.book.id, &pair.row, cx);
                    self.swap_taken = Some((id.clone(), pair));
                    cx.notify();
                    return;
                }
                let Some(stored) = self.shown_rows.iter().find(|r| r.id.as_str() == id) else {
                    return;
                };
                let take: Vec<(String, String)> = stored
                    .pairs()
                    .map(|(l, r)| (l.to_string(), r.to_string()))
                    .collect();
                let put: Vec<(String, String)> =
                    take.iter().map(|(l, r)| (r.clone(), l.clone())).collect();
                let step = json!({
                    "id": id,
                    "relation_type": stored.relation_type.to_string(),
                    "created_at": stored.created_at.map(|t| t.0),
                    "take": take,
                    "put": put,
                });
                let guard = self.shown.clone();
                self.write(
                    cx,
                    move |lib, book| {
                        lib.call_guarded(
                            &Actor::User,
                            "relation_type.restore",
                            json!({"book": book, "rows": [step]}),
                            guard,
                        )
                    },
                    Self::say_unsaved,
                );
            }
        }
    }

    /// The pointer came onto a row (or left them all): the prose draws it.
    pub fn set_hover(&mut self, row: Option<RowKey>, cx: &mut Context<Self>) {
        if self.hover == row {
            return;
        }
        let owned = self.owns_hover(cx);
        self.fade_row_controls(row.as_ref());
        self.hover = row.clone();
        let rail_row = match &row {
            Some(RowKey::Stored(id)) => self.rail_row(id),
            _ => None,
        };
        if rail_row.is_some() || owned {
            shell_rel::set_rail_hover(rail_row, cx);
        }
        cx.notify();
    }

    /// The controls of `row` fade in, every other row's fade out
    /// (2026-12-06 author: 「hover时给个显隐效果」).
    fn fade_row_controls(&mut self, row: Option<&RowKey>) {
        let now = dr_ui::anim::now();
        let m = dr_ui::tokens::motion::FLOAT_IN;
        for (key, tween) in &mut self.row_fades {
            if Some(&*key) != row {
                tween.retarget(0.0, now, m.duration, m.easing);
            }
        }
        if let Some(row) = row {
            match self.row_fades.iter_mut().find(|(k, _)| k == row) {
                Some((_, tween)) => tween.retarget(1.0, now, m.duration, m.easing),
                None => {
                    let mut tween = Tween::still(0.0);
                    tween.retarget(1.0, now, m.duration, m.easing);
                    self.row_fades.push((row.clone(), tween));
                }
            }
        }
        self.row_fades
            .retain(|(_, t)| !(t.to == 0.0 && t.settled(now)));
    }

    /// How far `row`'s controls have faded in (0 to 1), and whether they
    /// are still fading. Reduced motion lands at once.
    pub fn row_controls_level(&self, row: &RowKey, reduce: bool) -> (f32, bool) {
        let Some((_, tween)) = self.row_fades.iter().find(|(k, _)| k == row) else {
            return (0.0, false);
        };
        if reduce {
            return (tween.to, false);
        }
        let now = dr_ui::anim::now();
        (tween.value(now), !tween.settled(now))
    }

    fn owns_hover(&self, cx: &App) -> bool {
        let Some(RowKey::Stored(row)) = &self.hover else {
            return false;
        };
        shell_rel::rail_hover(cx)
            .is_some_and(|hover| hover.book == self.book.id && hover.row == *row)
    }

    /// A row as the prose draws it.
    pub fn rail_row(&self, id: &str) -> Option<RailRow> {
        self.relations.iter().find_map(|r| {
            r.rows.iter().find(|row| row.id == id).map(|row| RailRow {
                book: self.book.id.clone(),
                row: row.id.clone(),
                name: r.name.clone(),
                directed: r.direction == RelationDirection::Directed,
                left: row.left.clone(),
                right: row.right.clone(),
            })
        })
    }

    /// Reveals the waiting row once it is drawn: scrolls it into view and
    /// flashes it. Called after a frame recorded the rows' bounds.
    /// Checks a pending reveal request (`dr_shell::relations::pending_reveal`)
    /// before building the virtualized list. If the row is hidden by active
    /// filters, clears them; otherwise returns `(row_id, serial)` so the list
    /// scrolls directly to the row's index and starts its flash.
    pub(crate) fn check_pending_reveal(
        &mut self,
        visible_row_ids: &HashSet<&str>,
        cx: &mut Context<Self>,
    ) -> Option<(String, u64)> {
        let reveal = shell_rel::pending_reveal(&self.book.id, cx)?;
        if !self.loaded || self.writing > 0 {
            return None;
        }
        if visible_row_ids.contains(reveal.row.as_str()) {
            return Some((reveal.row, reveal.serial));
        }
        let known = self
            .relations
            .iter()
            .any(|r| r.rows.iter().any(|row| row.id == reveal.row));
        if known && (self.current || !self.filter_query.is_empty()) {
            self.current = false;
            if !self.filter_query.is_empty() {
                self.filter_query.clear();
                self.filter_field.update(cx, |f, cx| f.set_text("", cx));
            }
            cx.notify();
        }
        None
    }

    pub(crate) fn complete_reveal(&mut self, row_id: String, serial: u64, cx: &mut Context<Self>) {
        self.flash = Some((row_id, Instant::now()));
        shell_rel::take_reveal(serial, cx);
    }

    /// The row flashing now and how far through (0 to 1).
    pub(crate) fn flash_of(&self, row: &str) -> Option<f32> {
        let (id, at) = self.flash.as_ref()?;
        (id == row).then(|| (at.elapsed().as_secs_f32() / FLASH_SECS).min(1.0))
    }

    /// The row flashing, for tests.
    pub fn flashing(&self) -> Option<&str> {
        self.flash
            .as_ref()
            .filter(|(_, at)| at.elapsed().as_secs_f32() < FLASH_SECS)
            .map(|(id, _)| id.as_str())
    }
}

/// How long a revealed row flashes (the prototype's 1.6 s).
pub(crate) const FLASH_SECS: f32 = 1.6;

/// One card as shown: its relation (`None`: the new card being named), its
/// rows that are shown, its drafts.
#[derive(Clone, Debug)]
pub struct Card {
    pub relation: Option<RelationInfo>,
    pub rows: Vec<dr_workspace::commands::v3::relations::RowInfo>,
    pub drafts: Vec<DraftRow>,
}

fn first_duplicate(relation: &RelationInfo, draft: &DraftRow) -> Option<DuplicatePair> {
    let symmetric = relation.direction == RelationDirection::Symmetric;
    for left in &draft.left {
        for right in &draft.right {
            if let Some(row) = relation.rows.iter().find(|row| {
                (row.left.contains(left) && row.right.contains(right))
                    || (symmetric && row.left.contains(right) && row.right.contains(left))
            }) {
                return Some(DuplicatePair {
                    row: row.id.clone(),
                    left: left.clone(),
                    right: right.clone(),
                });
            }
        }
    }
    None
}

/// The `@` list over the book's live entries.
fn entry_candidates(
    book: &Book,
    search: &EntrySearch,
    query: &str,
    except: &[String],
) -> Vec<AtItem> {
    let Some(v3) = book.v3() else {
        return Vec::new();
    };
    let eligible = v3
        .entries
        .iter()
        .filter(|e| !e.title.trim().is_empty() && !except.contains(&e.id))
        .map(|e| e.id.as_str());
    search
        .search(query, eligible)
        .into_iter()
        .filter_map(|id| {
            let e = v3.entry(id)?;
            let target = Target::Entry {
                id: id.parse().ok()?,
                module: None,
            };
            Some(AtItem {
                target: e.id.clone().into(),
                label: e.title.clone().into(),
                detail: v3.template_of(id).map(|t| t.name.clone().into()),
                description: None,
                mark: Some(book.mark(&target).0),
            })
        })
        .collect()
}

/// A stored text with its links as the editor takes it.
pub fn draft_of(text: &LinkedText) -> Draft {
    Draft::from_chars(
        text.text.clone(),
        text.links
            .iter()
            .map(|l| (l.start, l.end, SharedString::from(l.entry.to_string()))),
    )
}

/// An edited text with its links as the book takes it (links whose target
/// is not an entry id are dropped).
pub fn linked_text(draft: &Draft) -> LinkedText {
    LinkedText {
        text: draft.text.clone(),
        links: draft
            .char_links()
            .into_iter()
            .filter_map(|(start, end, target)| {
                Some(EntryTextLink {
                    start,
                    end,
                    entry: target.parse().ok()?,
                    manual: false,
                })
            })
            .collect(),
    }
}

/// A description's words and links for [`dr_ui::linked::linked`].
pub fn shown_text(text: &LinkedText) -> Draft {
    draft_of(text)
}

/// The links of a draft by target, for tests.
pub fn link_targets(draft: &Draft) -> BTreeSet<String> {
    draft
        .links
        .iter()
        .map(|l: &Link| l.target.to_string())
        .collect()
}
