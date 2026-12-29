//! Drifting's paint layers on the open documents: what gpui-prose's
//! decorations (F4d) show in Drifting, and the two F3 commands that follow
//! the editor (F3 round three). One [`Layers`] per editor, one part per
//! chapter of it: a [`ChapterEditor`] has one, the whole book
//! ([`BookEditor`], M05) one per chapter.
//!
//! | group | what | from |
//! | --- | --- | --- |
//! | `comments` | each open comment's and TODO's dry swash, with a tick | the book document's comments, anchors resolved on each prose document's holder thread |
//! | `agent` | the Agent's words in green (new) or purple (rewritten), another editor's in blue; the pointer's touch lets them go | [`ledger::AgentMarks`] (settlement records) |
//! | `links` | entity links' dry underline (gone targets in grey; none for a link that reads as text: an automatic one whose entry's 「自动链接」 is off, or any while the author's setting is off, `kernel-v5.md` §16; none at all while the page's 「链接」 switch is off) | the entity marks on the text, through [`DriftingExtension::show`] |
//! | `suggestions` | names [`dr_text`]'s matcher finds that are not linked yet: grains only, none while the author's setting or the 「链接」 switch is off | `book_link_names` of the book (the entries whose switch is on) |
//! | `todo-marks` | the `TODO` / `待办` keyword in the TODO colour | the TODO markers |
//! | find | F4c's matches, the current one stronger | gpui-prose reads them itself ([`DecorLooks::find_wash`]) |
//!
//! Comments talk to the Review panel through [`focus::ReviewFocus`]:
//! pointing at a card turns its sand hot, resting the pointer on sand in the
//! prose lights its card, and jumping to a comment (from its card or its
//! tick) shows it and draws it again along its rows until the author clicks
//! in the prose or types.
//!
//! The commands: an undo that brings anchored text back re-anchors the
//! comments (`comment.reanchor`, sent again freely); the TODO markers are
//! projected into TODOs whenever they change, the caret moves to another
//! paragraph or the editor loses focus (`todo.project`, always the whole
//! list of the chapter; `editing` names the caret's paragraph only while the
//! editor has focus). Nothing here decides authorship by an origin prefix:
//! Agent marks come from settlement records, which only Agent writes leave,
//! so the author's commands (`user:command`) are never coloured.
//!
//! In the whole book the links are found a slice of chapters at a time
//! (the caret's chapter first), so opening a long book does not stall a
//! frame.

pub mod focus;
pub mod ledger;
pub mod looks;
pub mod original;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dr_doc::v3::CollectionV3 as Collection;
use dr_model::id::BookId;
use dr_model::kind::{CommentOrigin, CommentStatus};
use dr_model::shared::EncodedAnchor;
use dr_store::OpenDoc;

use dr_text::{LinkMatcher, LinkTarget};
use dr_workspace::commands::comment::{
    CommentProject, CommentProjectIn, CommentReanchor, CommentReanchorIn, CommentTaskIn,
    TodoMarkerIn,
};
use dr_workspace::dto::AnchorBytes;
use dr_workspace::{Actor, Workspace, WsEvent};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{App, AppContext, Context, Entity, Focusable, Subscription, Task, WeakEntity, Window};
use gpui_prose::render::{Decoration, DecorationEvent, Emphasis, Look, Tick, TickLane, Touch};
use gpui_prose::schema::inline;
use gpui_prose::{EditorEvent, HostStep, ProseEditor};

use crate::anchors;
use crate::book::{BookEditor, BookEditorEvent};
use crate::links::{DriftingExtension, link_kind};
use crate::source::{EventCount, SessionSource};
use crate::todo::{self, TodoMarker};
use crate::view::{ChapterEditor, ChapterEditorEvent};

pub use focus::ReviewFocus;
pub use ledger::{AgentMarks, Mark, MarkKind};
pub use looks::{DecorLooks, block_style};
pub use original::{Original, original};

/// How long the links wait after the last keystroke before they are found
/// again (the old client's anchors waited 150 ms).
const LINKS_SETTLE: Duration = Duration::from_millis(150);

/// How many characters the links are looked for in before the next slice
/// waits for a frame (the whole book is found a slice at a time).
const LINKS_SLICE: usize = 60_000;

/// Ranges are found on the documents' holder threads; when the editor shows
/// another state of a document by the time they arrive (an Agent's write
/// in between), they are found again after this long, a few times at most.
const RESOLVE_AGAIN: Duration = Duration::from_millis(20);
const RESOLVE_TRIES: u32 = 8;

/// Timing for temporarily revealing a comment anchor during a Review jump
/// when comment marks are hidden (or the comment is resolved), matching
/// `gpui_prose::render::motion::{DRAW, DRAW_PER_ROW}` plus a short readable
/// hold before fading back out.
const TRANSIENT_DRAW_BASE: Duration = Duration::from_millis(380);
const TRANSIENT_DRAW_PER_ROW: Duration = Duration::from_millis(120);
const TRANSIENT_HOLD: Duration = Duration::from_millis(450);
const TRANSIENT_REDUCED_HOLD: Duration = Duration::from_millis(650);

fn transient_jump_duration(range_len: usize, reduce_motion: bool) -> Duration {
    if reduce_motion {
        return TRANSIENT_REDUCED_HOLD;
    }
    let rows = (range_len.max(1) as f32 / 34.0).ceil().clamp(1.0, 8.0) as u32;
    TRANSIENT_DRAW_BASE + TRANSIENT_DRAW_PER_ROW * rows.saturating_sub(1) + TRANSIENT_HOLD
}

/// An anchored comment on a document, where it is.
#[derive(Clone, Debug, PartialEq)]
struct CommentMark {
    id: String,
    todo: bool,
    resolved: bool,
    /// Where it was found (empty: where its words were); once handed to the
    /// editor, the editor moves it with every edit and
    /// [`Layers::current_comments`] reads it back. While it is not drawn
    /// (resolved, or the marks are off) [`Layers::find_again`] does.
    range: Range<usize>,
    anchor: Option<gpui_prose::text::Anchor>,
    /// Handed to the editor.
    drawn: bool,
}

#[derive(Clone, Debug)]
struct TransientJump {
    serial: u64,
    comment: String,
    chapter: usize,
    range_len: usize,
}

/// One chapter of the editor.
struct Part {
    doc: String,
    comments: Vec<CommentMark>,
    /// Block ids of the chapter's TODO markers last seen.
    marker_rows: Vec<Option<String>>,
    /// `(block id, checked)` of the chapter's checklist items last seen.
    task_rows: Vec<(Option<String>, bool)>,
    /// Comments or Agent marks were handed to the editor (so an empty list
    /// has to be handed too, to take them away).
    had_comments: bool,
    had_agent: bool,
    /// Its links are to be found again.
    links_dirty: bool,
}

impl Part {
    fn new(doc: String) -> Part {
        Part {
            doc,
            comments: Vec::new(),
            marker_rows: Vec::new(),
            task_rows: Vec::new(),
            had_comments: false,
            had_agent: false,
            links_dirty: true,
        }
    }
}

/// What a host keeps: its editor's [`Layers`] and the forwarding of its own
/// events (the TODO markers) to them.
pub(crate) struct Decor {
    layers: Entity<Layers>,
    _host: Subscription,
}

impl Decor {
    /// The paint layers of a chapter editor showing `doc` of `book`.
    pub(crate) fn new(
        ws: &Workspace,
        book: &str,
        doc: &str,
        editor: &Entity<ProseEditor>,
        extension: Rc<DriftingExtension>,
        window: &mut Window,
        cx: &mut Context<ChapterEditor>,
    ) -> Decor {
        let docs = vec![doc.to_owned()];
        let layers = cx.new(|cx| Layers::new(ws, book, docs, editor, extension, window, cx));
        let l = layers.clone();
        let host = cx.subscribe_self(move |_, e: &ChapterEditorEvent, cx| {
            if let ChapterEditorEvent::TodoMarkers(markers) = e {
                let markers = markers.clone();
                l.update(cx, |l, cx| l.markers_changed(0, &markers, cx));
            }
        });
        Decor {
            layers,
            _host: host,
        }
    }

    /// The paint layers of the whole book, one part per chapter (`docs` in
    /// reading order).
    pub(crate) fn for_book(
        ws: &Workspace,
        book: &str,
        docs: Vec<String>,
        editor: &Entity<ProseEditor>,
        extension: Rc<DriftingExtension>,
        window: &mut Window,
        cx: &mut Context<BookEditor>,
    ) -> Decor {
        let layers = cx.new(|cx| Layers::new(ws, book, docs, editor, extension, window, cx));
        let l = layers.clone();
        let host = cx.subscribe_self(move |_, e: &BookEditorEvent, cx| {
            if let BookEditorEvent::TodoMarkers { doc, markers } = e {
                let (doc, markers) = (doc.clone(), markers.clone());
                l.update(cx, |l, cx| {
                    if let Some(chapter) = l.index.get(&doc).copied() {
                        l.markers_changed(chapter, &markers, cx);
                    }
                });
            }
        });
        Decor {
            layers,
            _host: host,
        }
    }

    /// The same layers on another document (the chapter view switched).
    pub(crate) fn rebind(
        &mut self,
        ws: &Workspace,
        book: &str,
        doc: &str,
        editor: &Entity<ProseEditor>,
        window: &mut Window,
        cx: &mut Context<ChapterEditor>,
    ) {
        self.layers.update(cx, |l, cx| l.flush_editing(cx));
        let (looks, extension) = self.carried(cx);
        *self = Decor::new(ws, book, doc, editor, extension, window, cx);
        self.keep_looks(looks, cx);
    }

    /// The same layers on a rebuilt book view.
    pub(crate) fn rebind_book(
        &mut self,
        ws: &Workspace,
        book: &str,
        docs: Vec<String>,
        editor: &Entity<ProseEditor>,
        window: &mut Window,
        cx: &mut Context<BookEditor>,
    ) {
        self.layers.update(cx, |l, cx| l.flush_editing(cx));
        let (looks, extension) = self.carried(cx);
        *self = Decor::for_book(ws, book, docs, editor, extension, window, cx);
        self.keep_looks(looks, cx);
    }

    fn carried(&self, cx: &App) -> (Option<Rc<DecorLooks>>, Rc<DriftingExtension>) {
        let l = self.layers.read(cx);
        (l.looks.clone(), l.extension.clone())
    }

    fn keep_looks(&self, looks: Option<Rc<DecorLooks>>, cx: &mut App) {
        if let Some(looks) = looks {
            self.layers.update(cx, |l, cx| l.apply_looks(looks, cx));
        }
    }

    /// Takes the theme's looks and shows everything with them.
    pub(crate) fn set_looks(&self, looks: DecorLooks, cx: &mut App) {
        self.layers
            .update(cx, |l, cx| l.apply_looks(Rc::new(looks), cx));
    }

    /// The layers (tests and hosts that want to look).
    pub fn layers(&self) -> &Entity<Layers> {
        &self.layers
    }
}

/// The paint layers of one editor.
pub struct Layers {
    ws: Workspace,
    book: String,
    editor: WeakEntity<ProseEditor>,
    extension: Rc<DriftingExtension>,
    looks: Option<Rc<DecorLooks>>,
    marks: Entity<AgentMarks>,
    parts: Vec<Part>,
    index: HashMap<String, usize>,
    names: Option<std::sync::Arc<LinkMatcher<LinkTarget>>>,
    /// How many times the book's names were read (for tests).
    pub name_reads: usize,
    /// The jump last shown, so a repeated notice does not scroll again.
    shown_jump: u64,
    /// A single jumped comment temporarily revealed while comment marks are
    /// hidden (or while jumping to a resolved comment), hidden again once its
    /// draw animation completes.
    transient_jump: Option<TransientJump>,
    transient_hide_task: Option<Task<()>>,
    /// The paragraph last sent as `editing` with `todo.project`, and its
    /// chapter.
    editing: Option<(usize, String)>,
    dirty_editing: bool,
    focused: bool,
    comment_marks_visible: bool,
    remote_origin: Arc<Mutex<HashMap<String, bool>>>,
    links_task: Option<Task<()>>,
    _subs: Vec<Subscription>,
    _ws: dr_workspace::events::Subscription,
}

/// What the workspace told the layers.
#[derive(Clone, PartialEq, Eq)]
enum Notice {
    Comments,
    Book,
    Prose(String),
}

impl Layers {
    fn new(
        ws: &Workspace,
        book: &str,
        docs: Vec<String>,
        editor: &Entity<ProseEditor>,
        extension: Rc<DriftingExtension>,
        window: &mut Window,
        cx: &mut Context<Layers>,
    ) -> Layers {
        let marks = AgentMarks::of(ws, cx);
        let focus = editor.read(cx).focus_handle(cx);
        let subs = vec![
            cx.subscribe_in(
                editor,
                window,
                |this, _, e: &DecorationEvent, window, cx| this.on_decoration(e, window, cx),
            ),
            cx.subscribe_in(
                editor,
                window,
                |this, _, e: &EditorEvent, window, cx| match e {
                    EditorEvent::SelectionChanged => this.on_selection(cx),
                    EditorEvent::Edited { chapter } => {
                        this.mark_local(*chapter);
                        this.links_soon(Some(*chapter), window, cx);
                    }
                    // An undo brought anchored text back: the comments' new
                    // anchors are stored.
                    EditorEvent::AnchorsChanged { changes, .. } => {
                        let changes: Vec<(String, EncodedAnchor)> = changes
                            .iter()
                            .map(|c| (c.id.to_string(), anchors::encode(&c.anchor)))
                            .collect();
                        this.reanchor(&changes, cx);
                    }
                    EditorEvent::HandleLeft => {}
                },
            ),
            cx.subscribe(&marks, |this, _, e: &ledger::MarksChanged, cx| {
                if let Some(chapter) = this.index.get(&e.doc).copied() {
                    this.load_agent(chapter, 0, cx);
                }
            }),
            cx.observe_global_in::<ReviewFocus>(window, |this, window, cx| {
                this.on_review_focus(window, cx)
            }),
            cx.on_focus_in(&focus, window, |this, _, cx| {
                this.focused = true;
                this.on_selection(cx);
            }),
            cx.on_focus_out(&focus, window, |this, _, _, cx| {
                this.focused = false;
                this.flush_editing(cx);
            }),
        ];
        let index = docs
            .iter()
            .enumerate()
            .map(|(i, d)| (d.clone(), i))
            .collect();
        let remote_origin = Arc::new(Mutex::new(HashMap::new()));
        let ws_sub = Self::watch(ws, book, &docs, remote_origin.clone(), window, cx);
        let mut layers = Layers {
            ws: ws.clone(),
            book: book.to_owned(),
            editor: editor.downgrade(),
            extension,
            looks: None,
            marks,
            parts: docs.into_iter().map(Part::new).collect(),
            index,
            names: None,
            name_reads: 0,
            shown_jump: 0,
            transient_jump: None,
            transient_hide_task: None,
            editing: None,
            dirty_editing: false,
            focused: false,
            comment_marks_visible: true,
            remote_origin,
            links_task: None,
            _subs: subs,
            _ws: ws_sub,
        };
        for chapter in 0..layers.parts.len() {
            let markers = layers.markers(chapter, cx);
            let task_rows = layers.task_rows(chapter, cx);
            let has_any = !markers.is_empty() || !task_rows.is_empty();
            layers.parts[chapter].marker_rows = markers.iter().map(|m| m.block.clone()).collect();
            layers.parts[chapter].task_rows = task_rows;
            if has_any {
                layers.send_projection(chapter, &markers, None, cx);
            }
        }
        layers.load_comments(0, window, cx);
        layers.load_names(cx);
        layers
    }

    /// Comment and book changes, and others' writes to the documents, moved
    /// to the main thread.
    fn watch(
        ws: &Workspace,
        book: &str,
        docs: &[String],
        remote_origin: Arc<Mutex<HashMap<String, bool>>>,
        window: &mut Window,
        cx: &mut Context<Layers>,
    ) -> dr_workspace::events::Subscription {
        let (tx, mut rx) = mpsc::unbounded::<Notice>();
        let book = book.to_owned();
        let docs: HashSet<String> = docs.iter().cloned().collect();
        let sub = ws.subscribe(move |e| {
            let notice = match e {
                // Comments and names are the book's content: a writing day
                // or a saved checkpoint changes neither.
                WsEvent::Book(b) if b.book.to_string() == book => {
                    if b.changes
                        .iter()
                        .any(|c| c.collection == Collection::Comments)
                    {
                        Some(Notice::Comments)
                    } else {
                        Some(Notice::Book)
                    }
                }
                WsEvent::Prose(p) => {
                    let doc = p.doc.to_string();
                    if docs.contains(&doc) {
                        if let Ok(mut origins) = remote_origin.lock() {
                            origins.insert(doc.clone(), p.origin == dr_store::Origin::Sync);
                        }
                        Some(Notice::Prose(doc))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(n) = notice {
                let _ = tx.unbounded_send(n);
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(first) = rx.next().await {
                let mut notices = vec![first];
                while let Ok(n) = rx.try_recv() {
                    notices.push(n);
                }
                let alive = this.update_in(cx, |this, window, cx| {
                    if notices.contains(&Notice::Comments) {
                        this.load_comments(0, window, cx);
                    }
                    if notices.contains(&Notice::Book) || notices.contains(&Notice::Comments) {
                        this.load_names(cx);
                    }
                    if notices.contains(&Notice::Book) {
                        this.extension.invalidate();
                        this.links_soon(None, window, cx);
                        if let Some(editor) = this.editor.upgrade() {
                            editor.update(cx, |_, cx| cx.notify());
                        }
                    }
                    for n in &notices {
                        if let Notice::Prose(doc) = n
                            && let Some(chapter) = this.index.get(doc).copied()
                        {
                            this.links_soon(Some(chapter), window, cx);
                        }
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        sub
    }

    fn apply_looks(&mut self, looks: Rc<DecorLooks>, cx: &mut Context<Layers>) {
        self.extension.set_dry_underline(true);
        if let Some(editor) = self.editor.upgrade() {
            let l = looks.clone();
            editor.update(cx, |e, cx| {
                e.set_tick_seals(l.seals(), cx);
                e.set_block_style(l.block.clone(), cx);
                e.set_reduce_motion(l.reduce_motion, cx);
                e.set_find_look(Some(l.find_wash()), cx);
            });
        }
        self.looks = Some(looks);
        for chapter in 0..self.parts.len() {
            self.submit_comments(chapter, cx);
            self.load_agent(chapter, 0, cx);
            self.parts[chapter].links_dirty = true;
        }
        if self.transient_jump.is_some() && self.transient_hide_task.is_none() {
            self.schedule_transient_hide(cx);
        }
        self.run_links_now(cx);
    }

    /// The chapter of `doc`.
    pub fn chapter_of(&self, doc: &str) -> Option<usize> {
        self.index.get(doc).copied()
    }

    /// Whether any chapter in this editor currently holds an anchor range for
    /// `comment_id` (open or resolved).
    pub fn has_comment(&self, comment_id: &str) -> bool {
        self.parts
            .iter()
            .any(|part| part.comments.iter().any(|c| c.id == comment_id))
    }

    /// Whether chapter `doc` in this editor currently holds an anchor range for
    /// `comment_id` (open or resolved).
    pub fn has_comment_in(&self, doc: &str, comment_id: &str) -> bool {
        self.index
            .get(doc)
            .and_then(|&ix| self.parts.get(ix))
            .is_some_and(|part| part.comments.iter().any(|c| c.id == comment_id))
    }

    // ----- comments -------------------------------------------------------------------

    /// Reads every anchored comment's anchor and where it is now.
    fn load_comments(&mut self, tried: u32, window: &mut Window, cx: &mut Context<Layers>) {
        let (ws, book) = (self.ws.clone(), self.book.clone());
        let docs: Vec<(String, Option<EventCount>)> = (0..self.parts.len())
            .map(|c| (self.parts[c].doc.clone(), self.event_count(c, cx)))
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            if tried > 0 {
                cx.background_executor().timer(RESOLVE_AGAIN).await;
            }
            let found = cx
                .background_executor()
                .spawn(async move { comment_ranges(&ws, &book, docs) })
                .await;
            this.update_in(cx, |this, window, cx| match found {
                Ok(read) => {
                    let stale = read
                        .chapters
                        .iter()
                        .any(|(chapter, (_, seen))| !this.shows(*chapter, *seen, cx));
                    if stale && tried < RESOLVE_TRIES {
                        this.load_comments(tried + 1, window, cx);
                    } else {
                        this.took_comments(read.chapters, window, cx);
                    }
                }
                Err(e) => log::warn!("dr-editor: comment anchors: {e}"),
            })
            .ok();
        })
        .detach();
    }

    /// The holder's event count of chapter `chapter`'s document.
    fn event_count(&self, chapter: usize, cx: &App) -> Option<EventCount> {
        let editor = self.editor.upgrade()?;
        editor
            .read(cx)
            .book()
            .chapters
            .get(chapter)?
            .doc
            .source_as::<SessionSource>()
            .map(SessionSource::event_count)
    }

    /// Whether the editor shows the state of a chapter's document a holder
    /// job saw (`seen` events); positions found in that job fit only then.
    fn shows(&self, chapter: usize, seen: Option<u64>, cx: &App) -> bool {
        let Some(seen) = seen else {
            return true;
        };
        self.editor
            .upgrade()
            .and_then(|e| {
                e.read(cx)
                    .book()
                    .chapters
                    .get(chapter)?
                    .doc
                    .source_as::<SessionSource>()
                    .map(|s| s.taken() == seen)
            })
            .unwrap_or(true)
    }

    fn took_comments(
        &mut self,
        found: Vec<(usize, Seen<CommentFound>)>,
        window: &mut Window,
        cx: &mut Context<Layers>,
    ) {
        let mut found: HashMap<usize, CommentFound> =
            found.into_iter().map(|(c, (f, _))| (c, f)).collect();
        // The editor carries open anchors through deletions and undo.
        if let Some(editor) = self.editor.upgrade() {
            editor.update(cx, |e, _| {
                for (chapter, list) in &found {
                    let Some(c) = e.book_mut().chapters.get_mut(*chapter) else {
                        continue;
                    };
                    for (id, _, resolved, anchor, _) in list {
                        if !*resolved && let Some(a) = anchors::decode(anchor) {
                            c.doc.set_anchor(id.clone(), a);
                        }
                    }
                }
            });
        }
        for chapter in 0..self.parts.len() {
            let list = found.remove(&chapter).unwrap_or_default();
            let part = &mut self.parts[chapter];
            if list.is_empty() && !part.had_comments && part.comments.is_empty() {
                continue;
            }
            part.comments = list
                .into_iter()
                .filter_map(|(id, todo, resolved, anchor, range)| {
                    Some(CommentMark {
                        id,
                        todo,
                        resolved,
                        range: range?,
                        anchor: anchors::decode(&anchor),
                        drawn: false,
                    })
                })
                .collect();
            self.submit_comments(chapter, cx);
        }
        self.apply_review_jump(window, cx);
    }

    /// Brings a chapter's drawn comment ranges up to where the editor has
    /// moved them (typing, undo, an Agent's write); one whose words the
    /// edits took away is not drawn any more, as the editor dropped it.
    fn current_comments(&mut self, chapter: usize, cx: &App) {
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        let e = editor.read(cx);
        for c in self.parts[chapter].comments.iter_mut().filter(|c| c.drawn) {
            match e.decoration_range(chapter, "comments", &c.id) {
                Some(r) => c.range = r,
                None => {
                    c.range.end = c.range.start;
                    c.drawn = false;
                }
            }
        }
    }

    /// Where the comments of `chapter` that are not drawn and that `wanted`
    /// names are now, from their anchors: nothing moved them with the edits
    /// since they were found.
    fn find_again(&mut self, chapter: usize, wanted: impl Fn(&CommentMark) -> bool, cx: &mut App) {
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        let comments = &mut self.parts[chapter].comments;
        editor.update(cx, |e, _| {
            let Some(c) = e.book_mut().chapters.get_mut(chapter) else {
                return;
            };
            for mark in comments.iter_mut().filter(|c| !c.drawn && wanted(c)) {
                // The editor's own copy follows an open one through undo.
                let found = c.doc.anchor(&mark.id).or_else(|| {
                    let anchor = mark.anchor.as_ref()?;
                    c.doc.source().resolve(anchor)
                });
                if let Some(found) = found {
                    mark.range = found.range;
                }
            }
        });
    }

    /// Shows or hides comment sand highlights and comment scrollbar ticks.
    pub fn set_comment_marks_visible(&mut self, visible: bool, cx: &mut Context<Layers>) {
        if self.comment_marks_visible == visible {
            return;
        }
        self.comment_marks_visible = visible;
        if visible
            && let Some(transient) = &self.transient_jump
            && self
                .parts
                .get(transient.chapter)
                .and_then(|p| p.comments.iter().find(|c| c.id == transient.comment))
                .is_some_and(|c| !c.resolved)
        {
            self.transient_jump = None;
            self.transient_hide_task = None;
        }
        for chapter in 0..self.parts.len() {
            self.submit_comments(chapter, cx);
        }
    }

    fn schedule_transient_hide(&mut self, cx: &mut Context<Layers>) {
        let (Some(looks), Some(transient)) = (self.looks.as_ref(), self.transient_jump.clone())
        else {
            return;
        };
        let wait = transient_jump_duration(transient.range_len, looks.reduce_motion);
        let serial = transient.serial;
        let comment = transient.comment;
        let chapter = transient.chapter;
        self.transient_hide_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                if this
                    .transient_jump
                    .as_ref()
                    .is_some_and(|t| t.serial == serial)
                {
                    this.transient_jump = None;
                    this.transient_hide_task = None;
                    if ReviewFocus::get(cx)
                        .jump
                        .as_ref()
                        .is_some_and(|j| j.serial == serial)
                    {
                        ReviewFocus::settle(&comment, cx);
                    }
                    if chapter < this.parts.len() {
                        this.submit_comments(chapter, cx);
                    }
                }
            })
            .ok();
        }));
    }

    fn submit_comments(&mut self, chapter: usize, cx: &mut Context<Layers>) {
        let (Some(looks), Some(editor)) = (self.looks.clone(), self.editor.upgrade()) else {
            return;
        };
        let transient = self
            .transient_jump
            .as_ref()
            .filter(|t| t.chapter == chapter)
            .cloned();
        let show_all_open = self.comment_marks_visible;
        let any_wanted = self.parts[chapter].comments.iter().any(|c| {
            (show_all_open && !c.resolved) || transient.as_ref().is_some_and(|t| t.comment == c.id)
        });
        if !any_wanted {
            if self.parts[chapter].had_comments {
                self.current_comments(chapter, cx);
                for c in &mut self.parts[chapter].comments {
                    c.drawn = false;
                }
                self.parts[chapter].had_comments = false;
                editor.update(cx, |e, cx| {
                    e.set_decorations(chapter, "comments", Vec::new(), cx)
                });
            }
            return;
        }
        self.current_comments(chapter, cx);
        let wanted = |c: &CommentMark| {
            let is_transient = transient.as_ref().is_some_and(|t| t.comment == c.id);
            ((show_all_open && !c.resolved) || is_transient) && !c.range.is_empty()
        };
        self.find_again(chapter, wanted, cx);
        let part = &mut self.parts[chapter];
        let focus = ReviewFocus::get(cx);
        let mut decorations = Vec::new();
        for c in &mut part.comments {
            let is_transient = transient.as_ref().is_some_and(|t| t.comment == c.id);
            c.drawn = wanted(c);
            if !c.drawn {
                continue;
            }
            let (wash, color) = if c.todo {
                (looks.todo_wash(), looks.todo_ink)
            } else {
                (looks.comment_wash(), looks.comment)
            };
            let emphasis = match &focus.jump {
                Some(j) if j.comment == c.id => Emphasis::Drawn(j.serial),
                _ if is_transient => Emphasis::Drawn(transient.as_ref().map_or(0, |t| t.serial)),
                _ if focus.cards.contains(&c.id) => Emphasis::Hot,
                _ => Emphasis::Rest,
            };
            decorations.push(
                Decoration::new(c.id.clone(), c.range.clone(), Look::Wash(wash))
                    .touch(Touch::POINT)
                    .emphasis(emphasis)
                    .tick(Tick {
                        color,
                        lane: TickLane::Span,
                    }),
            );
        }
        part.had_comments = !decorations.is_empty();
        editor.update(cx, |e, cx| {
            e.set_decorations(chapter, "comments", decorations, cx)
        });
    }

    fn apply_review_jump(&mut self, window: &mut Window, cx: &mut Context<Layers>) {
        let focus = ReviewFocus::get(cx);
        let Some(jump) = focus.jump.filter(|j| j.serial != self.shown_jump) else {
            return;
        };
        let found = (0..self.parts.len()).find_map(|chapter| {
            self.current_comments(chapter, cx);
            self.find_again(chapter, |c| c.id == jump.comment, cx);
            self.parts[chapter]
                .comments
                .iter()
                .find(|c| c.id == jump.comment)
                .map(|c| (chapter, c.range.clone(), c.resolved))
        });
        let Some((chapter, range, resolved)) = found else {
            if let Some((chapter, at)) = self.projected_line(&jump.comment, cx)
                && let Some(editor) = self.editor.upgrade()
            {
                self.shown_jump = jump.serial;
                editor.update(cx, |e, cx| e.select(chapter, at..at, window, cx));
            }
            return;
        };
        self.shown_jump = jump.serial;
        if !self.comment_marks_visible || resolved {
            let prev_chapter = self.transient_jump.as_ref().map(|t| t.chapter);
            self.transient_jump = Some(TransientJump {
                serial: jump.serial,
                comment: jump.comment.clone(),
                chapter,
                range_len: range.len(),
            });
            self.transient_hide_task = None;
            if let Some(prev) = prev_chapter
                && prev != chapter
            {
                self.submit_comments(prev, cx);
            }
            self.submit_comments(chapter, cx);
            self.schedule_transient_hide(cx);
        } else {
            if let Some(prev) = self.transient_jump.take() {
                self.transient_hide_task = None;
                if prev.chapter != chapter {
                    self.submit_comments(prev.chapter, cx);
                }
            }
            self.submit_comments(chapter, cx);
        }
        if let Some(editor) = self.editor.upgrade() {
            editor.update(cx, |e, cx| {
                // The caret at its start brings it into view; the sand is
                // drawn along its rows (`Emphasis::Drawn`).
                e.select(chapter, range.start..range.start, window, cx);
            });
        }
    }

    /// Where the line of a comment projected from the prose (a TODO, a
    /// checklist item) starts: it has no anchor, its id names the line
    /// (`CommentId::for_projection`).
    fn projected_line(&self, comment: &str, cx: &App) -> Option<(usize, usize)> {
        let projected = comment.strip_prefix("todo:")?;
        let editor = self.editor.upgrade()?;
        let book = editor.read(cx).book();
        self.parts.iter().enumerate().find_map(|(chapter, part)| {
            let (_, block) = projected.split_once(&format!(":{}#", part.doc))?;
            let doc = &book.chapters.get(chapter)?.doc;
            let line = doc.lines()[..doc.visible_lines()]
                .iter()
                .position(|l| l.bid() == Some(block))?;
            Some((chapter, doc.line_start(line)))
        })
    }

    fn on_review_focus(&mut self, window: &mut Window, cx: &mut Context<Layers>) {
        self.apply_review_jump(window, cx);
        for chapter in 0..self.parts.len() {
            self.submit_comments(chapter, cx);
        }
    }

    fn on_decoration(
        &mut self,
        e: &DecorationEvent,
        window: &mut Window,
        cx: &mut Context<Layers>,
    ) {
        match e {
            DecorationEvent::TaskClicked { chapter, line } => {
                self.tick_task(*chapter, *line, window, cx)
            }
            DecorationEvent::Pointed { ids } => {
                let comments = ids
                    .iter()
                    .filter(|(_, k)| k.group == "comments")
                    .map(|(_, k)| k.id.to_string())
                    .collect();
                ReviewFocus::point_prose(comments, cx);
            }
            DecorationEvent::Touched { chapter, key } if key.group == "agent" => {
                let Some(doc) = self.parts.get(*chapter).map(|p| p.doc.clone()) else {
                    return;
                };
                let id = key.id.to_string();
                self.marks
                    .update(cx, |m, cx| m.forget(&doc, &[id.as_str()], cx));
            }
            DecorationEvent::Settled { key, .. } if key.group == "comments" => {
                let cleared = self
                    .transient_jump
                    .as_ref()
                    .is_some_and(|t| t.comment == key.id.as_ref())
                    .then(|| {
                        self.transient_hide_task = None;
                        self.transient_jump.take()
                    })
                    .flatten();
                ReviewFocus::settle(&key.id, cx);
                if let Some(prev) = cleared
                    && prev.chapter < self.parts.len()
                {
                    self.submit_comments(prev.chapter, cx);
                }
            }
            DecorationEvent::TickClicked { key, .. } if key.group == "comments" => {
                ReviewFocus::jump(&key.id, cx);
            }
            _ => {}
        }
    }

    /// A task item's box was clicked: a task linked to a TODO completes or
    /// reopens that TODO (`comment.update`); any other task flips its
    /// `checked` (one undo step of its own).
    fn tick_task(
        &mut self,
        chapter: usize,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Layers>,
    ) {
        self.editing = None;
        self.dirty_editing = false;
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        let checked = {
            let e = editor.read(cx);
            let Some(c) = e.book().chapters.get(chapter) else {
                return;
            };
            if line >= c.doc.visible_lines() {
                return;
            }
            let attrs = &c.doc.line(line).block;
            matches!(
                attrs.get(gpui_prose::schema::block::CHECKED),
                Some(loro::LoroValue::Bool(true))
            )
        };
        editor.update(cx, |e, cx| {
            e.edit_chapter(chapter, HostStep::Own, window, cx, |doc| {
                let value = (!checked).then_some(loro::LoroValue::Bool(true));
                doc.set_block_attr(
                    line,
                    gpui_prose::schema::block::CHECKED,
                    value,
                    gpui_prose::text::ORIGIN_USER,
                );
                None
            });
        });
    }

    // ----- Agent marks ----------------------------------------------------------------

    fn load_agent(&mut self, chapter: usize, tried: u32, cx: &mut Context<Layers>) {
        if self.looks.is_none() {
            return;
        }
        let part = &self.parts[chapter];
        let marks: Vec<Mark> = self.marks.read(cx).marks(&part.doc).to_vec();
        if marks.is_empty() && !part.had_agent {
            return;
        }
        let (ws, doc) = (self.ws.clone(), part.doc.clone());
        let count = self.event_count(chapter, cx);
        cx.spawn(async move |this, cx| {
            if tried > 0 {
                cx.background_executor().timer(RESOLVE_AGAIN).await;
            }
            let found = cx
                .background_executor()
                .spawn(async move { resolve_marks(&ws, &doc, marks, count) })
                .await;
            this.update(cx, |this, cx| match found {
                Ok((_, seen)) if !this.shows(chapter, seen, cx) && tried < RESOLVE_TRIES => {
                    this.load_agent(chapter, tried + 1, cx);
                }
                Ok((found, _)) => this.took_agent(chapter, found, cx),
                Err(e) => log::warn!("dr-editor: Agent marks: {e}"),
            })
            .ok();
        })
        .detach();
    }

    fn took_agent(&mut self, chapter: usize, found: Vec<Placed>, cx: &mut Context<Layers>) {
        let (Some(looks), Some(editor)) = (self.looks.clone(), self.editor.upgrade()) else {
            return;
        };
        // Words edited away, and older marks a newer Agent change covers.
        let mut gone: Vec<String> = Vec::new();
        let mut kept: Vec<(Mark, Range<usize>)> = Vec::new();
        for (mark, range) in found {
            match range {
                Some(r) if !r.is_empty() => kept.push((mark, r)),
                _ => gone.push(mark.id.clone()),
            }
        }
        let serial = |m: &Mark| m.id.trim_start_matches('m').parse::<u64>().unwrap_or(0);
        let covered: HashSet<String> = kept
            .iter()
            .filter(|(old, r)| {
                kept.iter()
                    .any(|(new, s)| serial(new) > serial(old) && s.start < r.end && r.start < s.end)
            })
            .map(|(m, _)| m.id.clone())
            .collect();
        gone.extend(covered.iter().cloned());
        kept.retain(|(m, _)| !covered.contains(&m.id));
        let doc = self.parts[chapter].doc.clone();
        if !gone.is_empty() {
            let ids: Vec<&str> = gone.iter().map(String::as_str).collect();
            self.marks.update(cx, |m, cx| m.forget(&doc, &ids, cx));
        }
        self.parts[chapter].had_agent = !kept.is_empty();
        let decorations = kept
            .into_iter()
            .map(|(mark, range)| {
                let (color, lane) = match mark.kind {
                    MarkKind::New => (looks.agent_new, 0),
                    MarkKind::Changed => (looks.agent_changed, 1),
                    MarkKind::External => (looks.external, 1),
                };
                Decoration::new(mark.id, range, Look::Ink(color))
                    .touch(Touch::Fade)
                    .tick(Tick {
                        color,
                        lane: TickLane::Lane(lane),
                    })
            })
            .collect();
        editor.update(cx, |e, cx| {
            e.set_decorations(chapter, "agent", decorations, cx)
        });
    }

    // ----- links, suggestions, TODO keywords ---------------------------------------------

    /// The author's setting `editor.auto_entity_links`, or what links look
    /// like, changed: every link and the grains are drawn again under it at
    /// once (`kernel-v5.md` §16), nothing in the text changes.
    pub fn refresh_links(&mut self, cx: &mut Context<Layers>) {
        self.extension.invalidate();
        for part in &mut self.parts {
            part.links_dirty = true;
        }
        if self.extension.appearance().hidden {
            self.hide_links(cx);
        }
        self.run_links_now(cx);
        if let Some(editor) = self.editor.upgrade() {
            editor.update(cx, |_, cx| cx.notify());
        }
    }

    /// The links of the whole book go at once, not a slice at a time.
    fn hide_links(&mut self, cx: &mut Context<Layers>) {
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        editor.update(cx, |e, cx| {
            for chapter in 0..self.parts.len() {
                self.extension.set_file_link_badges(chapter, Vec::new());
                e.set_decorations(chapter, "links", Vec::new(), cx);
                e.set_decorations(chapter, "suggestions", Vec::new(), cx);
            }
        });
    }

    fn load_names(&mut self, cx: &mut Context<Layers>) {
        self.name_reads += 1;
        let (ws, book) = (self.ws.clone(), self.book.clone());
        // A single document's own entity is not suggested in its own text.
        let own = match self.parts.as_slice() {
            [one] => one.doc.clone(),
            _ => String::new(),
        };
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { link_names(&ws, &book, &own) })
                .await;
            this.update(cx, |this, cx| match found {
                Ok(matcher) => {
                    this.names = Some(matcher);
                    for part in &mut this.parts {
                        part.links_dirty = true;
                    }
                    this.run_links_now(cx);
                }
                Err(e) => log::warn!("dr-editor: link names: {e}"),
            })
            .ok();
        })
        .detach();
    }

    /// Finds a chapter's links again (`None`: every chapter's) once the
    /// typing settles.
    fn links_soon(
        &mut self,
        chapter: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Layers>,
    ) {
        match chapter {
            Some(c) if c < self.parts.len() => self.parts[c].links_dirty = true,
            Some(_) => return,
            None => self.parts.iter_mut().for_each(|p| p.links_dirty = true),
        }
        self.links_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(LINKS_SETTLE).await;
            Self::links_slices(this, cx).await;
        }));
    }

    /// Finds the dirty chapters' links now, a slice at a time.
    fn run_links_now(&mut self, cx: &mut Context<Layers>) {
        if self.looks.is_none() || !self.parts.iter().any(|p| p.links_dirty) {
            return;
        }
        if self.parts.len() == 1 {
            // One chapter: at once (its marks show with the looks).
            self.links_slice(cx);
            return;
        }
        self.links_task = Some(cx.spawn(async move |this, cx| {
            Self::links_slices(this, cx).await;
        }));
    }

    async fn links_slices(this: WeakEntity<Layers>, cx: &mut gpui::AsyncApp) {
        loop {
            let more = this.update(cx, |this, cx| this.links_slice(cx));
            match more {
                Ok(true) => {
                    cx.background_executor()
                        .timer(Duration::from_millis(1))
                        .await
                }
                _ => break,
            }
        }
    }

    /// One slice of dirty chapters, the caret's first. Whether any are left.
    fn links_slice(&mut self, cx: &mut Context<Layers>) -> bool {
        let (Some(looks), Some(editor)) = (self.looks.clone(), self.editor.upgrade()) else {
            return false;
        };
        let caret = editor.read(cx).selection().chapter;
        let mut order: Vec<usize> = (0..self.parts.len())
            .filter(|c| self.parts[*c].links_dirty)
            .collect();
        order.sort_by_key(|c| (*c != caret, c.abs_diff(caret)));
        let mut budget = LINKS_SLICE;
        for chapter in order {
            if budget == 0 {
                return true;
            }
            let found = {
                let e = editor.read(cx);
                let Some(c) = e.book().chapters.get(chapter) else {
                    continue;
                };
                budget = budget.saturating_sub(c.doc.len_chars().max(1));
                find_links(e, chapter, &self.extension, self.names.as_deref())
            };
            self.parts[chapter].links_dirty = false;
            let mut badges = Vec::new();
            let appearance = self.extension.appearance();
            let links = found
                .links
                .into_iter()
                .enumerate()
                .map(|(ix, (range, alive, file_pdf, color))| {
                    let id: gpui::SharedString = if let Some(is_pdf) = file_pdf {
                        let id = gpui::SharedString::from(format!("f{ix}"));
                        badges.push((id.clone(), is_pdf));
                        id
                    } else {
                        gpui::SharedString::from(format!("l{ix}"))
                    };
                    let ul = looks.entity_underline_for(
                        color.unwrap_or(looks.entity),
                        alive,
                        &appearance,
                    );
                    Decoration::new(id, range, Look::Underline(ul)).touch(Touch::HOVER)
                })
                .collect();
            self.extension.set_file_link_badges(chapter, badges);
            let suggestions = found
                .suggestions
                .into_iter()
                .enumerate()
                .map(|(ix, range)| {
                    Decoration::new(format!("s{ix}"), range, Look::Underline(looks.suggestion()))
                })
                .collect();
            let keywords = found
                .keywords
                .into_iter()
                .enumerate()
                .map(|(ix, range)| {
                    Decoration::new(format!("t{ix}"), range, Look::Ink(looks.todo_ink))
                })
                .collect();
            editor.update(cx, |e, cx| {
                e.set_decorations(chapter, "links", links, cx);
                e.set_decorations(chapter, "suggestions", suggestions, cx);
                e.set_decorations(chapter, "todo-marks", keywords, cx);
            });
        }
        false
    }

    // ----- the F3 commands ----------------------------------------------------------------

    fn reanchor(&self, changes: &[(String, EncodedAnchor)], cx: &mut Context<Layers>) {
        let (ws, book) = (self.ws.clone(), self.book.clone());
        let changes = changes.to_vec();
        cx.background_executor()
            .spawn(async move {
                for (id, anchor) in changes {
                    let input = CommentReanchorIn {
                        book: book.clone(),
                        id: id.clone(),
                        anchor: Some(Some(AnchorBytes::from(&anchor))),
                    };
                    if let Err(e) = ws.run::<CommentReanchor>(&Actor::User, input) {
                        log::warn!("dr-editor: comment.reanchor {id}: {e}");
                    }
                }
            })
            .detach();
    }

    /// The caret's chapter and paragraph, while the editor has focus.
    fn caret_block(&self, cx: &App) -> Option<(usize, String)> {
        if !self.focused {
            return None;
        }
        let editor = self.editor.upgrade()?;
        let e = editor.read(cx);
        let sel = e.selection();
        let doc = &e.book().chapters.get(sel.chapter)?.doc;
        let line = doc.line_of(sel.head);
        let block = doc.lines().get(line)?.bid()?.to_owned();
        Some((sel.chapter, block))
    }

    /// A chapter's TODO markers, as the editor holds the text.
    fn markers(&self, chapter: usize, cx: &App) -> Vec<TodoMarker> {
        let Some(editor) = self.editor.upgrade() else {
            return Vec::new();
        };
        let e = editor.read(cx);
        let Some(c) = e.book().chapters.get(chapter) else {
            return Vec::new();
        };
        let doc = &c.doc;
        todo::markers(
            doc.lines()[..doc.visible_lines()]
                .iter()
                .map(|l| (l.text.as_ref(), l.bid())),
        )
    }

    /// Whether paragraph `block` of `chapter` is a checklist item, as the
    /// editor holds the text.
    fn is_task(&self, chapter: usize, block: &str, cx: &App) -> bool {
        self.task_rows(chapter, cx)
            .iter()
            .any(|(b, _)| b.as_deref() == Some(block))
    }

    fn task_rows(&self, chapter: usize, cx: &App) -> Vec<(Option<String>, bool)> {
        let Some(editor) = self.editor.upgrade() else {
            return Vec::new();
        };
        let e = editor.read(cx);
        let Some(c) = e.book().chapters.get(chapter) else {
            return Vec::new();
        };
        let doc = &c.doc;
        todo::task_items(doc.lines()[..doc.visible_lines()].iter())
            .into_iter()
            .map(|t| (t.block, t.checked))
            .collect()
    }

    fn mark_local(&self, chapter: usize) {
        if let Some(part) = self.parts.get(chapter)
            && let Ok(mut origins) = self.remote_origin.lock()
        {
            origins.insert(part.doc.clone(), false);
        }
    }

    fn is_remote_change(&self, chapter: usize) -> bool {
        let Some(part) = self.parts.get(chapter) else {
            return false;
        };
        self.remote_origin
            .lock()
            .ok()
            .and_then(|o| o.get(&part.doc).copied())
            == Some(true)
    }

    fn flush_editing(&mut self, cx: &mut Context<Layers>) {
        let dirty = std::mem::replace(&mut self.dirty_editing, false);
        if let Some((chapter, block)) = self.editing.take()
            && dirty
        {
            let markers = self.markers(chapter, cx);
            if markers
                .iter()
                .any(|m| m.block.as_deref() == Some(block.as_str()))
                || self.is_task(chapter, &block, cx)
            {
                self.send_projection(chapter, &markers, None, cx);
            }
        }
    }

    /// The caret moved (or the editor got focus): a TODO or a checklist
    /// item typed in the paragraph it left is written now (while the caret
    /// is in it, the projection leaves its words alone).
    fn on_selection(&mut self, cx: &mut Context<Layers>) {
        let editing = self.caret_block(cx);
        if editing == self.editing {
            return;
        }
        let left = std::mem::replace(&mut self.editing, editing.clone());
        let dirty = std::mem::replace(&mut self.dirty_editing, false);
        let Some((chapter, block)) = left else {
            return;
        };
        if !dirty {
            return;
        }
        let markers = self.markers(chapter, cx);
        if markers
            .iter()
            .any(|m| m.block.as_deref() == Some(block.as_str()))
            || self.is_task(chapter, &block, cx)
        {
            let still = editing.filter(|(c, _)| *c == chapter).map(|(_, b)| b);
            self.send_projection(chapter, &markers, still, cx);
        }
    }

    /// A chapter's TODO markers or checklist items changed.
    fn markers_changed(
        &mut self,
        chapter: usize,
        markers: &[TodoMarker],
        cx: &mut Context<Layers>,
    ) {
        if chapter >= self.parts.len() {
            return;
        }
        let next_markers: Vec<Option<String>> = markers.iter().map(|m| m.block.clone()).collect();
        let next_tasks = self.task_rows(chapter, cx);
        let marker_rows_changed = self.parts[chapter].marker_rows != next_markers;
        let task_rows_changed = self.parts[chapter].task_rows != next_tasks;
        self.parts[chapter].marker_rows = next_markers;
        self.parts[chapter].task_rows = next_tasks;

        if self.is_remote_change(chapter) {
            if marker_rows_changed {
                self.parts[chapter].links_dirty = true;
                self.run_links_now(cx);
            }
            return;
        }

        let editing = self.caret_block(cx);
        self.editing = editing.clone();
        if let Some((c, ref block)) = editing
            && c == chapter
            && (markers
                .iter()
                .any(|m| m.block.as_deref() == Some(block.as_str()))
                || self.parts[chapter]
                    .task_rows
                    .iter()
                    .any(|(b, _)| b.as_deref() == Some(block.as_str())))
        {
            self.dirty_editing = true;
        }
        if !self.focused || marker_rows_changed || task_rows_changed {
            let still = editing.filter(|(c, _)| *c == chapter).map(|(_, b)| b);
            self.send_projection(chapter, markers, still, cx);
        }
        if marker_rows_changed {
            // The keyword's colour at once.
            self.parts[chapter].links_dirty = true;
            self.run_links_now(cx);
        }
    }

    fn send_projection(
        &self,
        chapter: usize,
        markers: &[TodoMarker],
        editing: Option<String>,
        cx: &mut Context<Layers>,
    ) {
        let Some(part) = self.parts.get(chapter) else {
            return;
        };
        // Every checklist item of every prose module becomes a comment
        // (`kernel-v5.md` §7); the workspace reads their text and tick from
        // the document itself.
        let tasks = self
            .editor
            .upgrade()
            .and_then(|editor| {
                let e = editor.read(cx);
                let doc = &e.book().chapters.get(chapter)?.doc;
                Some(crate::todo::task_items(
                    doc.lines()[..doc.visible_lines()].iter(),
                ))
            })
            .unwrap_or_default()
            .into_iter()
            .filter_map(|t| {
                Some(CommentTaskIn {
                    block: t.block?,
                    task: t.task,
                    checked: t.checked,
                })
            })
            .collect();
        let input = CommentProjectIn {
            doc: part.doc.clone(),
            markers: markers
                .iter()
                .filter_map(|m| {
                    Some(TodoMarkerIn {
                        block: m.block.clone()?,
                        task: m.task.clone(),
                    })
                })
                .collect(),
            tasks: Some(tasks),
            editing,
        };
        let ws = self.ws.clone();
        cx.background_executor()
            .spawn(async move {
                if let Err(e) = ws.run::<CommentProject>(&Actor::User, input) {
                    log::warn!("dr-editor: comment.project: {e}");
                }
            })
            .detach();
    }
}

impl ChapterEditor {
    /// The theme's looks for the paint layers (call again when the theme or
    /// the reduce-motion setting changes). Until then nothing is drawn.
    pub fn set_decor_looks(&mut self, looks: DecorLooks, cx: &mut Context<Self>) {
        self.decor.set_looks(looks, cx);
    }

    /// The editor's paint layers.
    pub fn decor_layers(&self) -> &Entity<Layers> {
        self.decor.layers()
    }
}

impl BookEditor {
    /// The theme's looks for the paint layers of every chapter (call again
    /// when the theme or the reduce-motion setting changes).
    pub fn set_decor_looks(&mut self, looks: DecorLooks, cx: &mut Context<Self>) {
        self.decor.set_looks(looks, cx);
    }

    /// The book's paint layers.
    pub fn decor_layers(&self) -> &Entity<Layers> {
        self.decor.layers()
    }
}

// ----- work off the main thread ---------------------------------------------------------

/// `(id, is TODO, resolved, anchor, range now)` of every anchored comment on a
/// document; ranges are resolved on the document's holder thread.
type CommentFound = Vec<(String, bool, bool, EncodedAnchor, Option<Range<usize>>)>;

/// Found on the holder thread, with the event count it saw there.
type Seen<T> = (T, Option<u64>);

/// The open anchored comments of `docs` (one read of the book document),
/// each document's resolved on its holder: `(chapter, (found, seen))` for
/// every chapter, empty where there are none.
/// What one read of the comments gives: each chapter's open anchored
/// comments.
struct CommentsRead {
    chapters: Vec<(usize, Seen<CommentFound>)>,
}

fn comment_ranges(
    ws: &Workspace,
    book: &str,
    docs: Vec<(String, Option<EventCount>)>,
) -> Result<CommentsRead, String> {
    let book_id = BookId::parse(book).map_err(|e| e.to_string())?;
    let handle = ws
        .library()
        .open_doc(&format!("book:{book}"), OpenDoc::Existing)
        .map_err(|e| e.to_string())?;
    let wanted: HashSet<String> = docs.iter().map(|(d, _)| d.clone()).collect();
    let mut by_doc = handle
        .read(move |d| {
            let mut out: HashMap<String, Vec<(String, bool, bool, EncodedAnchor)>> = HashMap::new();

            let reader = dr_doc::v3::BookReaderV3::from_loro(book_id, d)?;
            for c in reader.view().comments() {
                if !matches!(c.status, CommentStatus::Open | CommentStatus::Resolved)
                    || c.target_missing
                {
                    continue;
                }
                let (Some(target), Some(anchor)) = (c.target.as_ref(), c.anchor.as_ref()) else {
                    continue;
                };
                let doc = if target.kind == dr_model::kind::EntityKind::Entry {
                    let Some(module) = c.target_module.as_ref() else {
                        continue;
                    };
                    format!("body:{}/{}", target.id, module)
                } else {
                    format!("{}:{}", target.kind.as_str(), target.id)
                };
                if wanted.contains(&doc) {
                    out.entry(doc).or_default().push((
                        c.id.to_string(),
                        matches!(c.origin, CommentOrigin::Marker | CommentOrigin::Task),
                        c.status == CommentStatus::Resolved,
                        anchor.clone(),
                    ));
                }
            }
            Ok::<_, dr_doc::DocError>(out)
        })
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(docs.len());
    for (chapter, (doc, count)) in docs.into_iter().enumerate() {
        let Some(open) = by_doc.remove(&doc) else {
            out.push((chapter, (Vec::new(), None)));
            continue;
        };
        let handle = ws
            .library()
            .open_doc(&doc, OpenDoc::Existing)
            .map_err(|e| e.to_string())?;
        let found = handle
            .read(move |d| {
                let found = open
                    .into_iter()
                    .map(|(id, todo, resolved, enc)| {
                        let range = anchors::decode(&enc)
                            .and_then(|a| a.resolve(d))
                            .map(|r| r.range);
                        (id, todo, resolved, enc, range)
                    })
                    .collect();
                (found, count.as_ref().map(EventCount::now))
            })
            .map_err(|e| e.to_string())?;
        out.push((chapter, found));
    }
    Ok(CommentsRead { chapters: out })
}

/// A mark and where it is now (`None`: its words are gone).
type Placed = (Mark, Option<Range<usize>>);

fn resolve_marks(
    ws: &Workspace,
    doc: &str,
    marks: Vec<Mark>,
    count: Option<EventCount>,
) -> Result<Seen<Vec<Placed>>, String> {
    if marks.is_empty() {
        return Ok((Vec::new(), None));
    }
    let handle = ws
        .library()
        .open_doc(doc, OpenDoc::Existing)
        .map_err(|e| e.to_string())?;
    handle
        .read(move |d| {
            let placed = marks
                .into_iter()
                .map(|m| {
                    let range = anchors::decode(&m.anchor)
                        .and_then(|a| a.resolve(d))
                        .filter(|r| !r.collapsed)
                        .map(|r| r.range);
                    (m, range)
                })
                .collect();
            (placed, count.as_ref().map(EventCount::now))
        })
        .map_err(|e| e.to_string())
}

/// The names the book's links can go to, for suggestions (the document's own
/// entity left out).
fn link_names(
    ws: &Workspace,
    book: &str,
    doc: &str,
) -> Result<std::sync::Arc<LinkMatcher<LinkTarget>>, String> {
    let book_id = BookId::parse(book).map_err(|e| e.to_string())?;
    let own_doc = if doc.is_empty() {
        dr_model::DocId::Book(book_id)
    } else {
        dr_model::DocId::parse(doc).map_err(|e| e.to_string())?
    };
    let own = match &own_doc {
        dr_model::DocId::Body(b) => b.entry().as_str(),
        dr_model::DocId::Book(_) => "",
        _ => own_doc.entity_id(),
    };
    ws.book_link_matcher(book, own).map_err(|e| e.to_string())
}

/// One discovered entity-linked run: `(range, target_alive, file_is_pdf, custom_color)`.
pub(crate) type FoundLinkRun = (Range<usize>, bool, Option<bool>, Option<gpui::Hsla>);

/// What the text says about links, suggestions and TODO keywords.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct FoundLinks {
    /// Entity-linked runs, whether their target is alive, `Some(is_pdf)`
    /// when the run points to a live file (`Asset` / `Material`), and optional
    /// resolved per-kind colour.
    pub links: Vec<FoundLinkRun>,
    /// Names not linked yet.
    pub suggestions: Vec<Range<usize>>,
    /// TODO keywords.
    pub keywords: Vec<Range<usize>>,
}

/// One pass over a chapter's paragraphs (scalar offsets of the chapter).
pub(crate) fn find_links(
    editor: &ProseEditor,
    chapter: usize,
    extension: &DriftingExtension,
    names: Option<&LinkMatcher<LinkTarget>>,
) -> FoundLinks {
    let doc = &editor.book().chapters[chapter].doc;
    let default_link = editor.style().link;
    let mut found = FoundLinks::default();
    let mut start = 0;
    type ShowKey = (dr_model::kind::EntityKind, String, bool);
    let show_memo: RefCell<std::collections::HashMap<ShowKey, dr_model::v3::LinkShow>> =
        RefCell::default();
    // With links switched off a name is the text around it, linked or not.
    let hidden = extension.appearance().hidden;
    // The dotted grains follow the author's setting too (`kernel-v5.md` §16).
    let names = names.filter(|_| !hidden && extension.auto_links());
    for line in &doc.lines()[..doc.visible_lines()] {
        let mut linked: Vec<Range<usize>> = Vec::new();
        let mut prev_file_id: Option<String> = None;
        for span in line.spans.iter().take_while(|_| !hidden) {
            let mut target = None;
            let mut file_link: Option<(String, bool)> = None;
            let mut resolved_color: Option<gpui::Hsla> = None;
            let mut marked = false;
            for (key, value) in span.marks.iter() {
                if let Some(id) = inline::entity_target(key) {
                    marked = true;
                    let kind = link_kind(value);
                    let manual = crate::links::link_manual(value);
                    // The one rule for what a link shows as: an automatic
                    // link whose entry's 「自动链接」 is off, or any while the
                    // author's setting is off, is ordinary text; a trashed
                    // file's link too.
                    let show = *show_memo
                        .borrow_mut()
                        .entry((kind.clone(), id.to_owned(), manual))
                        .or_insert_with(|| extension.show(&kind, id, value));
                    if show == dr_model::v3::LinkShow::Plain {
                        continue;
                    }
                    if show == dr_model::v3::LinkShow::Live {
                        resolved_color =
                            Some(extension.resolve_link_color(&kind, id, default_link));
                    }
                    if matches!(
                        kind,
                        dr_model::kind::EntityKind::Asset | dr_model::kind::EntityKind::Material
                    ) {
                        file_link = Some((id.to_owned(), extension.is_pdf_asset(id)));
                        target = Some(true);
                    } else {
                        target =
                            Some(target.unwrap_or(false) || show == dr_model::v3::LinkShow::Live);
                    }
                }
            }
            let range = line.char_of_byte(span.range.start)..line.char_of_byte(span.range.end);
            if marked && target.is_none() {
                // A link that reads as text still is one to the matcher:
                // no grains over it.
                linked.push(range.clone());
            }
            if let Some(alive) = target {
                let abs = start + range.start..start + range.end;
                if let Some((fid, is_pdf)) = file_link {
                    if prev_file_id.as_deref() == Some(fid.as_str())
                        && let Some((last_range, _, Some(_), _)) = found.links.last_mut()
                        && last_range.end == abs.start
                    {
                        last_range.end = abs.end;
                    } else {
                        found.links.push((abs, true, Some(is_pdf), resolved_color));
                    }
                    prev_file_id = Some(fid);
                } else {
                    found.links.push((abs, alive, None, resolved_color));
                    prev_file_id = None;
                }
                linked.push(range);
            } else {
                prev_file_id = None;
            }
        }
        if let Some(matcher) = names {
            for m in matcher.find(&line.text) {
                if !linked
                    .iter()
                    .any(|l| l.start < m.range.end && m.range.start < l.end)
                {
                    found
                        .suggestions
                        .push(start + m.range.start..start + m.range.end);
                }
            }
        }
        if let Some((marker, _)) = todo::parse(&line.text) {
            let keyword_end = line
                .text
                .chars()
                .skip(marker.start)
                .take(marker.len())
                .take_while(|c| c.is_alphanumeric())
                .count();
            found
                .keywords
                .push(start + marker.start..start + marker.start + keyword_end.max(1));
        }
        start += line.chars + 1;
    }
    found
}
