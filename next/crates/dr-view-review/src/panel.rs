//! The Review tab: format-5 comments of the book (`kernel-v5.md` §7,
//! `docs/rust-rewrite/modules/m18-review.md`).
//!
//! - Two filter rows over the list:
//!   1. Status (`未解决 n` / `已解决 n` / `全部`) + scope toggle (`当前`).
//!   2. Origin (`全部` / `手写` / `标记` / `清单` / `Agent` / `读者`).
//! - Grouped by entry (or standalone asset), never by `entry · module`; each
//!   card names `模块名 · 那一处` above its quoted text (omitted on whole-entry
//!   cards, module name only on whole-module cards, no quote on `marker` cards,
//!   struck through with `找不到原处` when the sub-target is gone while its
//!   entry remains live).
//! - Checklist (`task`) items inside each entry group collapse into `清单 n`
//!   unless the origin filter is `清单`; resolving a `task` card calls
//!   `comment.update`, which ticks or clears the prose checkbox on the data
//!   layer (`edit` and `delete` are not offered on `task` cards).
//! - Every card uses the round `.ring` completion circle (hover previews a
//!   faint check; clicking draws the check stroke over `0.38s`).
//! - Resting on a card floats its source hover card beside it: entry mark +
//!   title, `模块 · 那一处`, passage slip, and actions (`编辑`, `展开`/`收起`
//!   where the list is a column, `解决`/`未解决`,
//!   `交给 Agent ›` with a side note flyout `写给 Agent…`, `打开对话` once
//!   linked, and `删除`).
//! - A click on a card's words writes in them where they stand. Opened out
//!   (`展开`, or a double click off its words) the card has the paragraphs
//!   around what it is on (`passage`) and a tall field with the caret in it;
//!   the sheet beside the filled list has those paragraphs too.
//! - After handing a comment to Agent, a bottom-right hollow pinwheel spins
//!   counter-clockwise (`1.6s`/turn), decelerates uniformly over `3.0s` when
//!   finished, cross-fades over `0.6s` to a solid pinwheel until viewed, and
//!   opens the conversation on click (`‹ 回审阅` in the Agent header).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use dr_editor::decor::{Original, ReviewFocus};
use dr_editor::{CommentEditor, CommentEditorEvent, CommentEditorOptions};
use dr_i18n::{I18n, Locale, Platform, keys};
use dr_model::id::CommentId;
use dr_model::v3::RichText;
use dr_ui::Theme;
use dr_ui::anim::{self, Tween};
use dr_ui::components::{
    Button, CardAction, CardBody, CardKeys, DEFAULT_WIDTH_RATIO, Dialog, EmptyState, HoverCard,
    PanelIconButton, REVIEW_SHEET_MIN_WIDTH, ScopeToggle, SectionHeader, Segmented,
    SheetResizeDrag, caret_push, hover_card,
    menu::{float_shadow, slab_edge},
    on_second_click,
    overlay::{self, Layer, Place as OverlayPlace},
    resize_ratio_from_drag, scroll_x, scroll_y, side_sheet_width, with_side_sheet,
};
use dr_ui::fonts::Role;
use dr_ui::glass::{self, Ground, Kind, Mode, Spec, Tone};
use dr_ui::input::{FieldEvent, TextArea, TextField};
use dr_ui::sand::{self, Icon, KindMark};
use dr_ui::style::DrStyled;
use dr_ui::tokens::{Easing, Motion, Rgb, menu as menu_tokens, motion, radius, surface};
use dr_workspace::commands::comment::{CommentCreateIn, CommentUpdateIn};
use dr_workspace::dto::{CommentBodyIn, CommentInfo, Target as WsTarget};
use dr_workspace::{Actor, RecordKey, RecordPrecondition, Workspace, WritePreconditions, WsError};
use gpui::{
    AnyElement, AppContext, Bounds, ClickEvent, Context, DragMoveEvent, ElementId, Entity,
    FocusHandle, Focusable as _, InteractiveElement, IntoElement, KeyDownEvent, ListAlignment,
    ListOffset, ListState, MouseButton, ParentElement, Pixels, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, canvas, div, list, point,
    prelude::FluentBuilder, px,
};

use crate::agent_bridge::{self, CommentAgentRequest, CompanionFocusRequest, ConversationPinwheel};
use crate::model::{
    Filter, Group, GroupMode, Listing, OriginFilter, Place, SortOrder, StatusFilter,
};
use crate::sheet::{SheetDraft, SheetSaveError};
use crate::v3::PartWhere;

pub(crate) mod passage;
mod phone;

/// Trailing debounce delay before an open comment body edit auto-saves.
pub const AUTOSAVE_AFTER: Duration = Duration::from_millis(600);

const EXPAND_MOTION: Motion = Motion::new(motion::PUSH.duration, motion::STRUCTURAL.easing);
const COLLAPSED_BODY_MAX_H: f32 = 128.0;
/// The room of a card opened out besides the prose and its own words: its
/// head, the lines between, the link to the prose, its date, and its group's
/// name over it.
const OPENED_CHROME: f32 = 176.0;
/// How high the column is taken to be where another page draws the cards
/// itself (a picture's comments).
const HOSTED_COLUMN: f32 = 440.0;
/// Frames a card just opened out is still followed for once it has grown:
/// the list knows how high its rows are a frame after they are drawn.
const SETTLES: u8 = 4;
const MIN_COLLAPSED_CARD_H: f32 = 56.0;
pub(crate) const PAPER_PAD_X: f32 = 10.0;
pub(crate) const PAPER_PAD_Y: f32 = 7.0;

#[derive(Clone)]
struct CardResizeDrag {
    id: String,
}

impl Render for CardResizeDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(1.0)).h(px(1.0))
    }
}

struct CardResizeAnchor {
    id: String,
    start_y: f32,
    start_h: f32,
    min_h: f32,
    max_h: f32,
    dragging: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct InlineCardMetrics {
    pub(crate) collapsed_quote_h: Option<f32>,
    pub(crate) full_quote_h: Option<f32>,
    pub(crate) collapsed_body_h: Option<f32>,
    pub(crate) natural_body_h: Option<f32>,
    pub(crate) full_body_h: Option<f32>,
    pub(crate) retarget_h: Option<f32>,
    pub(crate) lower_h: Option<f32>,
}

pub(crate) struct CollapsingCard {
    pub(crate) body_rich: RichText,
    pub(crate) anim: Tween,
}

enum InlineExpand<'a> {
    Open {
        progress: f32,
        settled: bool,
    },
    Collapsing {
        body_rich: &'a RichText,
        progress: f32,
    },
}

/// How high something was last drawn, told by what draws it.
type Height = Rc<Cell<Option<f32>>>;

/// How high the words of a card are at the most in the list: as many rows as
/// there is room for, each of them whole.
fn collapsed_rows(theme: &Theme, window: &Window, cx: &gpui::App) -> Pixels {
    let (style, ..) = dr_editor::resolved_prose_style(theme, cx);
    // A line of text is a whole number of points high, on any screen.
    let row = window.pixel_snap((style.body_size * style.body_line_height).round());
    let room = COLLAPSED_BODY_MAX_H - 2.0 * (surface::HAIRLINE + PAPER_PAD_Y);
    row * (px(room) / row).floor().max(1.0)
}

fn reduce_motion(cx: &gpui::App) -> bool {
    cx.try_global::<dr_ui::theme::ThemeSettings>()
        .and_then(|s| s.reduce_motion)
        .unwrap_or_else(|| cx.reduce_motion())
}

/// Side sub-flyout (`写给 Agent…`) opened when resting on `交给 Agent ›`.
struct AgentSubFlyout {
    comment_id: String,
    card_bounds: Option<Bounds<Pixels>>,
    row_bounds: Option<Bounds<Pixels>>,
    review_bounds: Option<Bounds<Pixels>>,
    hop_started: Option<Instant>,
    over_row: bool,
    over_box: bool,
    force_closed: bool,
    grace: Option<Task<()>>,
    field: Entity<TextArea>,
    _subs: Vec<Subscription>,
}

fn fill_columns(width: Option<f32>) -> usize {
    width
        .map_or(1, |width| ((width - 24.0) / 310.0).floor() as usize)
        .clamp(1, 6)
}

/// Stable logical identity of one virtualized Review list row, used to keep
/// scroll anchoring when items insert/remove above the viewport.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ReviewRowKey {
    FloatingComposer,
    Empty,
    GroupHeader(String),
    Item(String),
    TaskFold(String),
    TileRow(Vec<String>),
}

/// The row `key` is in now: itself, or, when the filled list's columns
/// changed (its side sheet opened, closed or was dragged) and its groups were
/// dealt into other rows, the one holding its first group.
fn row_of(rows: &[ReviewRowKey], key: &ReviewRowKey) -> Option<usize> {
    let same = rows.iter().position(|k| k == key);
    let group = match key {
        ReviewRowKey::TileRow(groups) => groups.first(),
        ReviewRowKey::GroupHeader(group) | ReviewRowKey::TaskFold(group) => Some(group),
        _ => None,
    };
    same.or_else(|| {
        let group = group?;
        rows.iter().position(|k| match k {
            ReviewRowKey::TileRow(groups) => groups.contains(group),
            ReviewRowKey::GroupHeader(g) => g == group,
            _ => false,
        })
    })
}

/// Lightweight data descriptor for one virtualized Review row. Elements are
/// constructed on demand inside `gpui::list` only for visible items.
#[derive(Clone)]
enum ReviewRow {
    FloatingComposer,
    Empty,
    GroupHeader {
        group_key: String,
        mark: Option<sand::Kind>,
        mark_color: Option<Rgb>,
        title: SharedString,
        jump_target: Option<crate::v3::Target>,
        count: usize,
        collapsed: bool,
    },
    Item {
        item: Box<CommentInfo>,
        is_resolved: bool,
        indented: bool,
    },
    TaskFold {
        group_key: String,
        count: usize,
        open: bool,
    },
    TileRow {
        columns: usize,
        /// The groups' keys, in the order of `groups`.
        keys: Vec<String>,
        groups: Vec<Vec<ReviewRow>>,
    },
}

enum WriteKind {
    Body { book: String, id: String },
    Command,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BodyWait {
    FlushAndDrain,
    DrainOnly,
}

struct ActiveBodyWrite {
    write_id: u64,
    draft_gen: u64,
    book_epoch: u64,
    sent: RichText,
}

struct SheetBodyWrite {
    book: String,
    book_epoch: u64,
    draft_gen: u64,
    id: String,
    sent: RichText,
    base_precondition: Option<RecordPrecondition>,
    force_overwrite: bool,
}

struct InFlightWrite {
    kind: WriteKind,
    done: Rc<Cell<bool>>,
    waiter: futures::future::Shared<futures::channel::oneshot::Receiver<Result<(), String>>>,
}

struct DoneSignal {
    done: Rc<Cell<bool>>,
    outcome: Result<(), String>,
    tx: Option<futures::channel::oneshot::Sender<Result<(), String>>>,
}

impl DoneSignal {
    fn new(kind: WriteKind) -> (Self, InFlightWrite) {
        let done = Rc::new(Cell::new(false));
        let (tx, rx) = futures::channel::oneshot::channel();
        (
            Self {
                done: done.clone(),
                outcome: Ok(()),
                tx: Some(tx),
            },
            InFlightWrite {
                kind,
                done,
                waiter: futures::FutureExt::shared(rx),
            },
        )
    }

    fn mark_done(&mut self, outcome: Result<(), String>) {
        self.done.set(true);
        self.outcome = outcome;
    }
}

impl Drop for DoneSignal {
    fn drop(&mut self) {
        self.done.set(true);
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(std::mem::replace(&mut self.outcome, Ok(())));
        }
    }
}

/// The Review tab of one pane.
pub struct ReviewView {
    pub(crate) id: SharedString,
    lib: Option<Workspace>,
    pub(crate) book: String,
    book_epoch: u64,
    pub(crate) v3: Option<crate::v3_panel::State>,
    v3_load: u64,
    data_rev: u64,
    pub(crate) i18n: I18n,
    pub(crate) items: Vec<CommentInfo>,
    filter: Filter,
    status_filter: StatusFilter,
    origin_filter: OriginFilter,
    sort_order: SortOrder,
    group_mode: GroupMode,
    current_only: bool,
    pub(crate) is_filled: bool,
    fill_width: Option<f32>,
    columns: usize,
    pub(crate) sheet_id: Option<String>,
    pub(crate) sheet_width_ratio: f32,
    pub(crate) sheet_draft: Option<SheetDraft>,
    pub(crate) expanded_ids: HashSet<String>,
    pub(crate) expanding: HashMap<String, Tween>,
    /// Of `expanded_ids` (and of the ones closing), the ones opened to write
    /// in ([`Self::open_out`]): their field has the rest of the column.
    roomy: HashSet<String>,
    /// Where the words of each of those are scrolled to in it, written in or
    /// read.
    body_scrolls: RefCell<HashMap<String, ScrollHandle>>,
    /// The card opened out last: the next one opened puts it back.
    opened_out: Option<String>,
    /// One of them just opened: the list goes along as it grows.
    opening: Option<(String, u8)>,
    /// How high the prose in each open card and in the sheet was last drawn.
    passage_heights: RefCell<HashMap<(String, bool), Height>>,
    /// How high the list was last drawn: its rows cannot ask it as they are.
    column: f32,
    pub(crate) inline_metrics: RefCell<HashMap<String, InlineCardMetrics>>,
    pub(crate) collapsing: HashMap<String, CollapsingCard>,
    custom_card_heights: HashMap<String, f32>,
    resize_anchor: Option<CardResizeAnchor>,
    pub(crate) hovered_card: Option<String>,
    pub(crate) over_editing_body: Option<String>,
    expanded_tasks: HashSet<String>,
    collapsed_groups: HashSet<String>,
    reveal: Option<Reveal>,
    reveal_serial: u64,
    list: ListState,
    list_keys: Vec<ReviewRowKey>,
    /// The columns `list_keys` was dealt into.
    list_columns: usize,
    /// The comment its sheet was open on when the list was last built.
    list_subject: Option<String>,
    /// How tall each group of the filled list was last drawn.
    group_heights: Rc<RefCell<HashMap<String, f32>>>,
    focus: FocusHandle,
    selected_id: Option<String>,
    auto_scroll_id: Option<String>,
    last_prose_focus: Vec<String>,
    floating_composer: Option<FloatingComposer>,
    /// It was asked for: the list goes to its head, where it is.
    composer_due: bool,
    pub(crate) retarget_for: Option<String>,
    snapshot_modal: Option<SnapshotModal>,
    toolbar_menu_open: bool,
    panel_width: Cell<f32>,
    agent_flyout: Option<AgentSubFlyout>,
    /// The note to the Agent (comment, words) that waits for the author's
    /// consent to the provider: shown again if they said not now, let go
    /// with Esc.
    unsent_note: Option<(String, String)>,
    pub(crate) writing: HashSet<String>,
    command_executing: HashSet<String>,
    in_flight: Vec<InFlightWrite>,
    /// The open sheet's body on its way to the library (cleared by the write
    /// itself, off the main thread), for a quit nothing can be asked in.
    pub(crate) sheet_write: Option<Arc<AtomicBool>>,
    next_draft_gen: u64,
    next_write_id: u64,
    active_body_writes: HashMap<(String, String), ActiveBodyWrite>,
    recent_body_commits: HashMap<(String, String), (RichText, Option<RecordPrecondition>, u64)>,
    trailing_flushes: HashMap<(String, String), RichText>,
    pub(crate) write_errors: HashMap<String, String>,
    /// Check strokes currently animating (`0.38s`).
    checks: HashMap<String, Tween>,
    hovered_check: Option<String>,
    /// Per-card pinwheel animation tracks (`Running` -> `3.0s` slow -> `0.6s` solid).
    pinwheels: RefCell<HashMap<String, sand::PinwheelTrack>>,
    card_bounds: RefCell<HashMap<String, Bounds<Pixels>>>,
    pending: Option<Task<()>>,
    loaded: bool,
    /// The passages source cards show (`原文`), read for the cards on
    /// screen, and when (`None`: something changed since, read again).
    originals: HashMap<String, (Option<Instant>, Option<Original>)>,
    /// The prose around what comments are on, read for the ones opened
    /// (and a phone's pages), and when.
    passages: HashMap<String, (Option<Instant>, Option<crate::v3::Passage>)>,
    asking_passages: HashSet<String>,
    /// The prose changed: the passages are read again once it rests.
    prose_changed: Option<Task<()>>,
    asking: HashSet<String>,
    /// Each card's place in the keyboard's Tab order (2026-12-17).
    card_focus: RefCell<HashMap<String, FocusHandle>>,
    /// The keyboard in the card Shift+F10 or the menu key opened, and whose
    /// card it is.
    card_keys: Entity<CardKeys>,
    keyed_card: Option<String>,
    /// What the tab keeps for its drawing on a phone.
    phone: phone::PhoneReview,
}

/// 创建时快照: what the words of a comment were when it was written, over the
/// window. It has the keyboard while it is there: Esc and Enter put it away,
/// and nothing typed reaches the text behind it.
struct SnapshotModal {
    id: String,
    focus: FocusHandle,
    /// Where the keyboard was, and is again.
    back: Option<FocusHandle>,
    _left: Subscription,
}

/// 「新建批注」 over the list: a comment on nothing.
struct FloatingComposer {
    field: Entity<CommentEditor>,
    /// The comment's, from the first try on ([`CommentCreateIn::id`]).
    id: CommentId,
    saving: bool,
    failed: bool,
    _events: Subscription,
}

const PREFS_SCOPE: &str = "review_prefs";
const PREFS_KEY: &str = "global";

/// How long a source card trusts the passage it read.
const ORIGINAL_FRESH: Duration = Duration::from_secs(2);

/// How long after the last change to the prose the cards look at it again.
const PROSE_RESTS: Duration = Duration::from_millis(400);

struct Reveal {
    id: String,
    serial: u64,
    ready: bool,
    reply: futures::channel::oneshot::Sender<bool>,
}

impl ReviewView {
    pub(crate) fn new(
        id: SharedString,
        lib: Option<Workspace>,
        cx: &mut Context<Self>,
    ) -> ReviewView {
        // On a phone what is settled is out of the way until it is asked for.
        let mut status_filter = if dr_ui::touch::is_phone(cx) {
            StatusFilter::Open
        } else {
            StatusFilter::All
        };
        let mut origin_filter = OriginFilter::All;
        let mut sort_order = SortOrder::Position;
        let mut group_mode = GroupMode::ByTarget;
        let mut current_only = false;
        if let Some(ws) = &lib
            && let Ok(Some(raw)) = ws.library().local_get(PREFS_SCOPE, PREFS_KEY)
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
        {
            if let Some(s) = val.get("status").and_then(|v| v.as_str()) {
                status_filter = match s {
                    "open" => StatusFilter::Open,
                    _ => StatusFilter::All,
                };
            }
            if let Some(o) = val.get("origin").and_then(|v| v.as_str()) {
                origin_filter = match o {
                    "manual" => OriginFilter::Manual,
                    "marker" => OriginFilter::Marker,
                    "task" => OriginFilter::Task,
                    "agent" => OriginFilter::Agent,
                    "reader" => OriginFilter::Reader,
                    _ => OriginFilter::All,
                };
            }
            if let Some(s) = val
                .get("sort")
                .and_then(|v| v.as_str())
                .and_then(SortOrder::parse)
            {
                sort_order = s;
            }
            if let Some(g) = val
                .get("group")
                .and_then(|v| v.as_str())
                .and_then(GroupMode::parse)
            {
                group_mode = g;
            }
            if let Some(c) = val.get("current_only").and_then(|v| v.as_bool()) {
                current_only = c;
            }
        }
        ReviewView {
            id,
            lib,
            book: String::new(),
            book_epoch: 0,
            v3: Some(crate::v3_panel::State {
                scope: None,
                snapshot: crate::v3::Snapshot::default(),
                open: Rc::new(|_, _, _| {}),
                open_agent: None,
                marks: Rc::new(|_| None),
                mark_colors: None,
            }),
            v3_load: 0,
            data_rev: 0,
            i18n: I18n::new(Locale::default(), Platform::current()),
            items: Vec::new(),
            filter: Filter::All,
            status_filter,
            origin_filter,
            sort_order,
            group_mode,
            current_only,
            is_filled: false,
            fill_width: None,
            columns: 1,
            sheet_id: None,
            sheet_width_ratio: DEFAULT_WIDTH_RATIO,
            sheet_draft: None,
            expanded_ids: HashSet::new(),
            roomy: HashSet::new(),
            body_scrolls: RefCell::default(),
            opened_out: None,
            opening: None,
            passage_heights: RefCell::default(),
            column: HOSTED_COLUMN,
            expanding: HashMap::new(),
            inline_metrics: RefCell::new(HashMap::new()),
            collapsing: HashMap::new(),
            custom_card_heights: HashMap::new(),
            resize_anchor: None,
            hovered_card: None,
            over_editing_body: None,
            expanded_tasks: HashSet::new(),
            collapsed_groups: HashSet::new(),
            reveal: None,
            reveal_serial: 0,
            list: ListState::new(0, ListAlignment::Top, px(200.0)),
            list_keys: Vec::new(),
            list_columns: 1,
            list_subject: None,
            group_heights: Rc::default(),
            focus: cx.focus_handle(),
            selected_id: None,
            auto_scroll_id: None,
            last_prose_focus: Vec::new(),
            floating_composer: None,
            composer_due: false,
            retarget_for: None,
            snapshot_modal: None,
            toolbar_menu_open: false,
            panel_width: Cell::new(320.0),
            agent_flyout: None,
            unsent_note: None,
            writing: HashSet::new(),
            command_executing: HashSet::new(),
            in_flight: Vec::new(),
            sheet_write: None,
            next_draft_gen: 0,
            next_write_id: 0,
            active_body_writes: HashMap::new(),
            recent_body_commits: HashMap::new(),
            trailing_flushes: HashMap::new(),
            write_errors: HashMap::new(),
            checks: HashMap::new(),
            hovered_check: None,
            pinwheels: RefCell::new(HashMap::new()),
            card_bounds: RefCell::new(HashMap::new()),
            pending: None,
            loaded: false,
            originals: HashMap::new(),
            passages: HashMap::new(),
            asking_passages: HashSet::new(),
            prose_changed: None,
            asking: HashSet::new(),
            card_focus: RefCell::new(HashMap::new()),
            card_keys: CardKeys::make(cx),
            keyed_card: None,
            phone: phone::PhoneReview::default(),
        }
    }

    fn save_prefs(&self) {
        let Some(ws) = &self.lib else { return };
        let status = match self.status_filter {
            StatusFilter::Open => "open",
            StatusFilter::Resolved => "resolved",
            StatusFilter::All => "all",
        };
        let origin = match self.origin_filter {
            OriginFilter::All => "all",
            OriginFilter::Manual => "manual",
            OriginFilter::Marker => "marker",
            OriginFilter::Task => "task",
            OriginFilter::Agent => "agent",
            OriginFilter::Reader => "reader",
        };
        let raw = serde_json::json!({
            "status": status,
            "origin": origin,
            "sort": self.sort_order.as_str(),
            "group": self.group_mode.as_str(),
            "current_only": self.current_only,
        })
        .to_string();
        let _ = ws.library().local_set(PREFS_SCOPE, PREFS_KEY, &raw, None);
    }

    pub(crate) fn sync_prose_focus(&mut self, cx: &mut Context<Self>) {
        let prose = ReviewFocus::get(cx).prose.clone();
        if prose != self.last_prose_focus {
            if let Some(first) = prose.first() {
                self.auto_scroll_id = Some(first.clone());
            }
            self.last_prose_focus = prose;
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_v3(
        &mut self,
        book: &str,
        target: Option<crate::v3::Target>,
        locale: Locale,
        platform: Platform,
        open: crate::v3_panel::Open,
        marks: crate::v3_panel::Marks,
        cx: &mut Context<Self>,
    ) {
        let changed_book = self.book != book || self.v3.is_none();
        if changed_book {
            let _ = self.detach_and_flush_sheet_draft(cx);
            self.book_epoch += 1;
            self.pending = None;
            self.v3_load += 1;
            self.book = book.to_owned();
            self.items.clear();
            self.originals.clear();
            self.asking.clear();
            self.passages.clear();
            self.asking_passages.clear();
            self.passage_heights.borrow_mut().clear();
            self.roomy.clear();
            self.body_scrolls.borrow_mut().clear();
            self.opened_out = None;
            self.recent_body_commits.clear();
            self.close_sheet_state();
            self.expanded_ids.clear();
            self.expanding.clear();
            self.collapsing.clear();
            self.inline_metrics.borrow_mut().clear();
            self.custom_card_heights.clear();
            self.resize_anchor = None;
            self.hovered_card = None;
            self.over_editing_body = None;
            self.agent_flyout = None;
            self.expanded_tasks.clear();
            self.pinwheels.borrow_mut().clear();
            self.card_bounds.borrow_mut().clear();
            self.writing.clear();
            self.command_executing.clear();
            self.write_errors.clear();
            self.phone.forget();
            self.reveal = None;
            self.loaded = false;
            let prev_open_agent = self.v3.as_ref().and_then(|s| s.open_agent.clone());
            let prev_mark_colors = self.v3.as_ref().and_then(|s| s.mark_colors.clone());
            self.v3 = Some(crate::v3_panel::State {
                scope: target.clone(),
                snapshot: crate::v3::Snapshot::default(),
                open: open.clone(),
                open_agent: prev_open_agent,
                marks: marks.clone(),
                mark_colors: prev_mark_colors,
            });
        }
        let state = self.v3.as_mut().expect("v3 state");
        let changed_target = state.scope != target;
        state.scope = target;
        state.open = open;
        state.marks = marks;
        self.data_rev += 1;
        if self.i18n.locale() != locale {
            self.i18n = I18n::new(locale, platform);
        }
        if changed_book {
            self.reload(cx);
        } else if changed_target {
            self.dismiss_hidden_inline_sheet(cx);
        }
        if changed_book || changed_target {
            cx.notify();
        }
    }

    /// The list's width when the panel is `total_w` wide: what the side
    /// sheet leaves it.
    fn effective_list_width(&self, total_w: f32) -> f32 {
        if self.has_side_sheet() {
            total_w - side_sheet_width(total_w, self.sheet_width_ratio, REVIEW_SHEET_MIN_WIDTH)
        } else {
            total_w
        }
    }

    fn recompute_fill_columns(&mut self) {
        if self.is_filled {
            let total = self.fill_width.unwrap_or_else(|| self.panel_width.get());
            self.columns = fill_columns(Some(self.effective_list_width(total)));
        }
    }

    /// The field as where it stands has it: with an edge of its own in the
    /// sheet; as high as the card gives it where one is opened out; and in a
    /// card as it is, no higher than the words were, scrolled inside.
    fn sync_sheet_editor_chrome(&self, window: &Window, cx: &mut Context<Self>) {
        let Some((id, area)) = self
            .sheet_draft
            .as_ref()
            .and_then(|d| Some((d.id.clone(), d.area.clone()?)))
        else {
            return;
        };
        let borderless = !self.is_filled;
        let (min, max) = if self.is_filled {
            (px(68.0), None)
        } else if self.opens_in_list(cx) && !self.expanded_ids.contains(&id) {
            let given = self
                .custom_card_heights
                .contains_key(&id)
                .then(|| self.inline_metrics.borrow().get(&id)?.collapsed_body_h)
                .flatten()
                .map(|h| px(h - 2.0 * (surface::HAIRLINE + PAPER_PAD_Y)));
            let theme = Theme::of(window, cx);
            (
                px(20.0),
                Some(given.unwrap_or_else(|| collapsed_rows(&theme, window, cx))),
            )
        } else {
            let (least, most) = self.body_room(&id);
            (px(least), most.map(px))
        };
        area.update(cx, |a, cx| {
            a.set_borderless(borderless, cx);
            a.set_min_height(min, cx);
            a.set_max_height(max, cx);
        });
    }

    /// How high the words of comment `id` are in its open card, at the least
    /// and at the most. Where it was opened to write in they have what the
    /// prose over them leaves of the column, and more of them are scrolled
    /// inside: the prose stays in sight over a long comment too. Else they
    /// are as high as they are.
    pub(crate) fn body_room(&self, id: &str) -> (f32, Option<f32>) {
        if !self.roomy.contains(id) {
            return (20.0, None);
        }
        let column = self.column;
        let prose = self
            .passage_heights
            .borrow()
            .get(&(id.to_owned(), false))
            .and_then(|h| h.get())
            .unwrap_or(0.0);
        let left = (column - prose - OPENED_CHROME).max(120.0);
        (left.min(560.0), Some(left))
    }

    /// Where the words of comment `id` are scrolled to in its open card.
    pub(crate) fn body_scroll(&self, id: &str) -> ScrollHandle {
        self.body_scrolls
            .borrow_mut()
            .entry(id.to_owned())
            .or_default()
            .clone()
    }

    /// Keeps the card just opened out in sight as it grows, its head before
    /// its foot.
    fn follow_opening(&self, rows: &[(ReviewRowKey, ReviewRow)]) {
        let Some((id, _)) = &self.opening else {
            return;
        };
        let Some(row) = rows
            .iter()
            .position(|(_, row)| matches!(row, ReviewRow::Item { item, .. } if item.id == *id))
        else {
            return;
        };
        let room = self.list.viewport_bounds();
        let Some(at) = self.list.bounds_for_item(row) else {
            return;
        };
        let over = at.top() - room.top();
        let under = at.bottom() - room.bottom();
        if over < px(0.0) {
            self.list.scroll_by(over);
        } else if under > px(0.0) {
            self.list.scroll_by(under.min(over));
        }
    }

    /// How high the prose around a comment's words is, in its open card or in
    /// the sheet.
    pub(crate) fn passage_room(&self) -> f32 {
        (self.column * 0.36).clamp(110.0, 340.0)
    }

    pub(crate) fn passage_height(&self, id: &str, sheet: bool) -> Height {
        self.passage_heights
            .borrow_mut()
            .entry((id.to_owned(), sheet))
            .or_default()
            .clone()
    }

    pub(crate) fn set_fill_width(&mut self, width: Option<f32>, cx: &mut Context<Self>) {
        if dr_ui::touch::is_phone(cx) {
            // A phone's panel is as it was, a little wider.
            return;
        }
        let Some(w) = width else {
            let was_filled = self.is_filled;
            let changed = was_filled || self.columns != 1;
            self.is_filled = false;
            self.fill_width = None;
            self.columns = 1;
            if was_filled {
                self.collapsing.clear();
                self.expanding.clear();
                if let Some(sid) = self.sheet_id.clone() {
                    self.put_back_opened(&sid, cx);
                    self.expanded_ids.insert(sid.clone());
                    self.roomy.insert(sid.clone());
                    if let Some(area) = self.sheet_draft.as_ref().and_then(|d| d.area.clone()) {
                        self.keep_scroll(&sid, area.read(cx).scroll());
                    }
                    self.auto_scroll_id = Some(sid);
                }
            }
            if changed {
                cx.notify();
            }
            return;
        };
        let was_filled = self.is_filled;
        let changed = !was_filled || self.fill_width.is_none_or(|prev| (prev - w).abs() > 2.0);
        self.is_filled = true;
        self.fill_width = Some(w);
        if !was_filled {
            self.collapsing.clear();
            self.expanding.clear();
            self.resize_anchor = None;
            self.over_editing_body = None;
        }
        if changed {
            self.columns = fill_columns(Some(self.effective_list_width(w)));
            cx.notify();
        }
    }

    fn close_sheet_state(&mut self) {
        self.sheet_id = None;
        self.sheet_draft = None;
        self.over_editing_body = None;
    }

    pub(crate) fn latest_rich_body(&self, cid: &str) -> Option<RichText> {
        if let Some(draft) = self
            .sheet_draft
            .as_ref()
            .filter(|d| d.id == cid && d.area.is_some())
        {
            return Some(draft.desired_rich.clone().normalized());
        }
        let key = (self.book.clone(), cid.to_owned());
        if let Some(trailing) = self.trailing_flushes.get(&key) {
            return Some(trailing.clone().normalized());
        }
        if let Some(active) = self.active_body_writes.get(&key) {
            return Some(active.sent.clone().normalized());
        }
        if let Some((recent, _, _)) = self.recent_body_commits.get(&key) {
            return Some(recent.clone().normalized());
        }
        if let Some(rich) = self.v3.as_ref().and_then(|st| st.snapshot.rich_body(cid)) {
            return Some(rich.clone().normalized());
        }
        self.items
            .iter()
            .find(|i| i.id == cid)
            .map(|item| RichText::from_linked(&item.body).normalized())
    }

    fn detach_and_flush_sheet_draft(&mut self, cx: &mut Context<Self>) -> Option<RichText> {
        self.flush_sheet_edit(false, cx);
        let closing = self
            .sheet_id
            .as_deref()
            .and_then(|cid| self.latest_rich_body(cid));
        if let Some(draft) = &mut self.sheet_draft {
            draft.debounce = None;
            if let Some(in_flight) = &draft.in_flight_rich
                && draft.desired_rich != *in_flight
                && !draft.desired_rich.is_plain_empty()
                && !draft.is_held()
            {
                self.trailing_flushes.insert(
                    (self.book.clone(), draft.id.clone()),
                    draft.desired_rich.clone(),
                );
            }
        }
        closing
    }

    fn start_collapsing(&mut self, id: String, body_rich: RichText, start_p: f32, now: Instant) {
        let start_p = start_p.clamp(0.0, 1.0);
        if start_p > 0.001 {
            let mut anim = Tween::still(start_p);
            anim.retarget_motion(0.0, now, EXPAND_MOTION, false);
            self.collapsing
                .insert(id, CollapsingCard { body_rich, anim });
        } else {
            self.collapsing.remove(&id);
        }
    }

    /// Opens comment `id` out in the list to be written in (「展开」 in its
    /// hover card): the prose around what it is on comes in over and under
    /// that, its field has the rest of the column, and the caret is in it.
    /// The filled list has its sheet for it.
    pub fn open_out(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_filled {
            self.open_sheet(id, window, cx);
            return;
        }
        let Some(item) = self.items.iter().find(|i| i.id == id) else {
            return;
        };
        let written = item.origin != "task";
        self.put_back_opened(id, cx);
        self.expand_card(id, window, cx);
        self.opening = Some((id.to_owned(), SETTLES));
        if written {
            self.roomy.insert(id.to_owned());
            self.open_sheet(id, window, cx);
        }
    }

    /// `id` is opened out now: the one before it goes back, as each has the
    /// whole column. The ones 「全部展开」 opened stay.
    fn put_back_opened(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(before) = self.opened_out.replace(id.to_owned())
            && before != id
        {
            self.collapse_card(&before, cx);
        }
    }

    /// Shows the words of comment `id` by `scroll` wherever its open card
    /// does, read or written in.
    fn keep_scroll(&self, id: &str, scroll: &ScrollHandle) {
        self.body_scrolls
            .borrow_mut()
            .insert(id.to_owned(), scroll.clone());
    }

    /// Expands card `id` in place in unfilled Review (without collapsing other
    /// expanded cards or stealing keyboard focus into editing).
    pub fn expand_card(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_filled {
            self.open_sheet(id, window, cx);
            return;
        }
        let Some(item) = self.items.iter().find(|i| i.id == id).cloned() else {
            return;
        };
        self.selected_id = Some(id.to_owned());
        let now = anim::now();
        let reduce = Theme::of(window, cx).reduce_motion;
        if self.expanded_ids.contains(id) {
            if let Some(tw) = self.expanding.get_mut(id) {
                tw.retarget_motion(1.0, now, EXPAND_MOTION, reduce);
            }
            cx.notify();
            return;
        }
        let resume_from = self
            .collapsing
            .remove(id)
            .map(|c| c.anim.value(now).clamp(0.0, 1.0));
        self.expanded_ids.insert(id.to_owned());
        self.roomy.remove(id);
        // From the top, or as it was being written in where it stood.
        self.body_scrolls.borrow_mut().remove(id);
        if self.sheet_id.as_deref() == Some(id)
            && let Some(area) = self.sheet_draft.as_ref().and_then(|d| d.area.clone())
        {
            self.keep_scroll(id, area.read(cx).scroll());
        }
        if item.origin != "marker" {
            self.want_original(id, cx);
        }
        if self.can_jump(id) {
            self.want_passage(id, cx);
        }
        if !reduce {
            let mut tw = Tween::still(resume_from.unwrap_or(0.0));
            tw.retarget_motion(1.0, now, EXPAND_MOTION, false);
            self.expanding.insert(id.to_owned(), tw);
        }
        cx.notify();
    }

    /// Collapses card `id` in place in unfilled Review, flushing any active edit
    /// on that card first without affecting other expanded cards.
    pub fn collapse_card(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        if !self.expanded_ids.contains(id) {
            return false;
        }
        if self.opened_out.as_deref() == Some(id) {
            self.opened_out = None;
        }
        let closing = if self.sheet_id.as_deref() == Some(id) {
            let body = self.detach_and_flush_sheet_draft(cx);
            self.close_sheet_state();
            body
        } else {
            self.latest_rich_body(id)
        };
        let now = anim::now();
        let start_p = self
            .expanding
            .remove(id)
            .map(|t| t.value(now).clamp(0.0, 1.0))
            .unwrap_or(1.0);
        self.expanded_ids.remove(id);
        if !self.is_filled && !reduce_motion(cx) && self.is_inline_item_visible(id) {
            if let Some(detail) = closing {
                self.start_collapsing(id.to_owned(), detail, start_p, now);
            }
        } else {
            self.collapsing.remove(id);
        }
        cx.notify();
        true
    }

    pub fn toggle_card_expand(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_filled {
            self.toggle_sheet(id, window, cx);
        } else if self.expanded_ids.contains(id) {
            self.collapse_card(id, cx);
        } else {
            self.open_out(id, window, cx);
        }
    }

    pub fn is_card_expanded(&self, id: &str) -> bool {
        !self.is_filled && self.expanded_ids.contains(id)
    }

    pub fn expanded_count(&self) -> usize {
        self.expanded_ids.len()
    }

    /// The listed comments under each entry, as the filters leave them.
    fn shown_groups(&self) -> Vec<Group> {
        let listing = self.listing();
        match self.status_filter {
            StatusFilter::Open => listing.open,
            StatusFilter::Resolved => listing.resolved,
            StatusFilter::All => merge_all_groups(&listing.open, &listing.resolved),
        }
    }

    fn visible_inline_item_ids(&self) -> Vec<String> {
        let fold_tasks = self.origin_filter != OriginFilter::Task;
        let groups = self.shown_groups();
        let mut ids = Vec::new();
        let shown = groups.len();
        for group in groups {
            let gk = group.key();
            if self.group_mode != GroupMode::Flat && self.is_folded(&gk, shown) {
                continue;
            }
            for item in group.items {
                if self.group_mode != GroupMode::Flat
                    && fold_tasks
                    && item.origin == "task"
                    && !self.expanded_tasks.contains(&gk)
                {
                    continue;
                }
                ids.push(item.id);
            }
        }
        ids
    }

    /// Expands every visible card when none are expanded, or collapses all
    /// currently expanded visible cards.
    pub fn toggle_all_cards(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_filled {
            return;
        }
        let visible = self.visible_inline_item_ids();
        if visible.is_empty() {
            return;
        }
        if visible.iter().any(|id| self.expanded_ids.contains(id)) {
            let to_collapse: Vec<String> = visible
                .into_iter()
                .filter(|id| self.expanded_ids.contains(id))
                .collect();
            for cid in to_collapse {
                self.collapse_card(&cid, cx);
            }
        } else {
            for cid in visible {
                self.expand_card(&cid, window, cx);
            }
        }
    }

    /// Exits content editing mode in unfilled Review while keeping the card's
    /// Toggle expanded. Flushes pending edits first.
    pub fn exit_inline_edit(&mut self, cx: &mut Context<Self>) -> bool {
        if self.sheet_id.is_none() && self.sheet_draft.is_none() {
            return false;
        }
        let _ = self.detach_and_flush_sheet_draft(cx);
        self.close_sheet_state();
        cx.notify();
        true
    }

    /// Closes the filled side sheet or exits inline content editing, flushing
    /// any pending edit first. In unfilled mode, exiting editing keeps the
    /// card expanded (collapse uses [`Self::collapse_card`]).
    pub fn dismiss_sheet(&mut self, cx: &mut Context<Self>) -> bool {
        if self.sheet_id.is_none() && self.sheet_draft.is_none() {
            return false;
        }
        if !self.is_filled {
            return self.exit_inline_edit(cx);
        }
        let _ = self.detach_and_flush_sheet_draft(cx);
        self.close_sheet_state();
        self.recompute_fill_columns();
        cx.notify();
        true
    }

    pub fn sheet_id(&self) -> Option<&str> {
        self.sheet_id.as_deref()
    }

    /// Live `CommentEditor` of the open in-place expanded card or side sheet (non-task comments).
    pub fn sheet_editor(&self) -> Option<Entity<CommentEditor>> {
        self.sheet_draft.as_ref().and_then(|d| d.area.clone())
    }

    fn has_sheet_error(&self) -> bool {
        self.sheet_draft.as_ref().is_some_and(|d| d.error.is_some())
    }

    /// Whether the currently open detail draft is paused on a guarded write conflict.
    pub fn has_sheet_conflict(&self) -> bool {
        self.sheet_draft
            .as_ref()
            .is_some_and(|d| matches!(d.error, Some(SheetSaveError::Conflict(_))))
    }

    /// Latest error on the currently open detail draft, if any.
    pub fn sheet_error(&self) -> Option<&str> {
        self.sheet_draft
            .as_ref()
            .and_then(|d| d.error.as_ref())
            .map(SheetSaveError::message)
    }

    pub fn sheet_width_ratio(&self) -> f32 {
        self.sheet_width_ratio
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    /// Whether the side sheet is open beside the filled list.
    pub fn has_side_sheet(&self) -> bool {
        self.is_filled && self.sheet_id.is_some()
    }

    pub fn open_sheet(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_sheet_at(id, None, window, cx);
    }

    /// Whether a card can be opened out in the list: not in columns, which
    /// have the sheet beside them, nor on a phone, whose comments have pages.
    fn opens_in_list(&self, cx: &gpui::App) -> bool {
        !self.is_filled && !dr_ui::touch::is_phone(cx)
    }

    pub(crate) fn open_sheet_at(
        &mut self,
        id: &str,
        click_pos: Option<gpui::Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.items.iter().find(|i| i.id == id).cloned() else {
            return;
        };
        self.selected_id = Some(id.to_owned());
        if click_pos.is_none() {
            self.auto_scroll_id = Some(id.to_owned());
        }
        if self
            .agent_flyout
            .as_ref()
            .is_some_and(|f| f.comment_id == id)
        {
            self.agent_flyout = None;
        }
        if self.sheet_id.as_deref() == Some(id)
            && self.sheet_draft.as_ref().is_some_and(|d| d.id == id)
        {
            if let Some(area) = self.sheet_draft.as_ref().and_then(|d| d.area.clone()) {
                area.update(cx, |a, cx| {
                    if let Some(pos) = click_pos {
                        a.place_caret_at_point(pos, window, cx);
                    } else {
                        a.focus(window, cx);
                    }
                });
            } else if !self.is_filled {
                window.focus(&self.focus, cx);
            }
            cx.notify();
            return;
        }
        // Its card is written in as it stands, open or not.
        self.collapsing.remove(id);
        if self.sheet_id.is_some() || self.sheet_draft.is_some() {
            let _ = self.detach_and_flush_sheet_draft(cx);
            self.over_editing_body = None;
        }
        if !self.is_filled && item.origin == "task" {
            self.close_sheet_state();
            self.expand_card(id, window, cx);
            return;
        }
        self.sheet_id = Some(id.to_owned());
        if item.origin != "marker" {
            self.want_original(id, cx);
        }
        if !dr_ui::touch::is_phone(cx) && self.can_jump(id) {
            self.want_passage(id, cx);
        }
        // The pointer that chose the place is over the field: its card's
        // menu makes way.
        if click_pos.is_some() && self.opens_in_list(cx) {
            self.over_editing_body = Some(id.to_owned());
        }

        let mut subs = Vec::new();
        let note_ph = self.i18n.t(keys::v3_review::NOTE_FOR_AGENT).to_owned();
        let note_id = ElementId::Name(format!("{}-sheet-agent-note-{id}", self.id).into());
        let agent_note = cx.new(|cx| {
            TextField::new(note_id, window, cx)
                .small()
                .placeholder(note_ph)
        });
        let cid_note = id.to_owned();
        subs.push(cx.subscribe_in(
            &agent_note,
            window,
            move |this, _, ev: &FieldEvent, _, cx| match ev {
                FieldEvent::Submitted(text) => {
                    this.hand_to_agent(&cid_note, text.clone(), cx);
                }
                FieldEvent::Cancelled => {
                    this.dismiss_sheet(cx);
                }
                FieldEvent::Changed(_) => cx.notify(),
                _ => {}
            },
        ));

        self.next_draft_gen += 1;
        let draft_gen = self.next_draft_gen;
        let snapshot_rich = self
            .v3
            .as_ref()
            .and_then(|st| st.snapshot.rich_body(id))
            .cloned()
            .unwrap_or_else(|| RichText::from_linked(&item.body))
            .normalized();
        let snapshot_prec = self
            .v3
            .as_ref()
            .and_then(|st| st.snapshot.precondition(id))
            .cloned();
        let key = (self.book.clone(), id.to_owned());
        let (pending_trailing, adopted_in_flight, recent_commit) = if item.origin != "task" {
            let trailing = self.trailing_flushes.remove(&key);
            let in_flight = self.active_body_writes.get_mut(&key).map(|active| {
                active.draft_gen = draft_gen;
                active.book_epoch = self.book_epoch;
                active.sent.clone()
            });
            let recent = self
                .recent_body_commits
                .get(&key)
                .map(|(rich, prec, _)| (rich.clone(), prec.clone()));
            (trailing, in_flight, recent)
        } else {
            (None, None, None)
        };
        let base_precondition = recent_commit
            .as_ref()
            .and_then(|(_, prec)| prec.clone())
            .or(snapshot_prec);
        let base_server_rich = recent_commit
            .as_ref()
            .map(|(rich, _)| rich.clone())
            .unwrap_or(snapshot_rich);
        let initial_rich = pending_trailing
            .or_else(|| adopted_in_flight.clone())
            .unwrap_or_else(|| base_server_rich.clone());
        let (area, editor_rich) = if item.origin != "task"
            && let Some(lib) = self.lib.clone()
        {
            let owner_entry = item
                .target
                .as_ref()
                .filter(|t| t.kind == "entry")
                .map(|t| t.id.clone());
            let placeholder: SharedString = self
                .i18n
                .t(keys::review_panel::COMMENT_PLACEHOLDER)
                .to_owned()
                .into();
            let field_id = ElementId::Name(format!("{}-sheet-edit-{id}", self.id).into());
            let book = self.book.clone();
            let inline_editor = !self.is_filled;
            let scroll = if inline_editor && self.roomy.contains(id) {
                self.body_scroll(id)
            } else {
                ScrollHandle::new()
            };
            let field = cx.new(|cx| {
                CommentEditor::new(
                    CommentEditorOptions {
                        id: field_id,
                        initial: initial_rich.clone(),
                        book: Some(book),
                        owner_entry,
                        placeholder,
                        min_height: if inline_editor { px(20.0) } else { px(68.0) },
                        max_height: None,
                        borderless: inline_editor,
                        initial_caret_point: if inline_editor { click_pos } else { None },
                        workspace: Some(lib),
                    },
                    window,
                    cx,
                )
                .with_debug_selector("review-sheet-editor")
                .scrolled_by(scroll)
            });
            let editor_rich = field.read(cx).rich_value(cx);
            let cid_ev = id.to_owned();
            subs.push(cx.subscribe_in(
                &field,
                window,
                move |this, field, ev: &CommentEditorEvent, window, cx| {
                    match ev {
                        CommentEditorEvent::Changed => {
                            this.on_sheet_editor_changed(&cid_ev, draft_gen, field, cx);
                        }
                        CommentEditorEvent::Blurred => {
                            if this
                                .sheet_draft
                                .as_ref()
                                .is_some_and(|d| d.id == cid_ev && d.draft_gen == draft_gen)
                            {
                                if this.is_filled {
                                    this.flush_sheet_edit(false, cx);
                                } else {
                                    let _ = this.detach_and_flush_sheet_draft(cx);
                                    if !this.has_sheet_error() {
                                        this.close_sheet_state();
                                    }
                                    cx.notify();
                                }
                            }
                        }
                        CommentEditorEvent::Submitted => {
                            if this
                                .sheet_draft
                                .as_ref()
                                .is_some_and(|d| d.id == cid_ev && d.draft_gen == draft_gen)
                            {
                                this.flush_sheet_edit(false, cx);
                            }
                        }
                        CommentEditorEvent::Cancelled => {
                            if this
                                .sheet_draft
                                .as_ref()
                                .is_some_and(|d| d.id == cid_ev && d.draft_gen == draft_gen)
                            {
                                if this.is_filled {
                                    this.dismiss_sheet(cx);
                                } else {
                                    this.exit_inline_edit(cx);
                                    // Back on the card being edited, as the
                                    // keyboard left it (2026-12-17).
                                    let focus = this.card_focus(&cid_ev, cx);
                                    window.focus(&focus, cx);
                                }
                            }
                        }
                    }
                },
            ));
            if !self.is_filled {
                field.update(cx, |a, cx| a.focus(window, cx));
            }
            (Some(field), editor_rich)
        } else {
            if !self.is_filled {
                window.focus(&self.focus, cx);
            }
            (None, initial_rich)
        };

        let (acked_rich, dirty) = if adopted_in_flight.is_some() {
            (base_server_rich.clone(), true)
        } else {
            (editor_rich.clone(), false)
        };
        self.sheet_draft = Some(SheetDraft {
            id: id.to_owned(),
            draft_gen,
            area,
            acked_rich,
            in_flight_rich: adopted_in_flight,
            desired_rich: editor_rich,
            dirty,
            base_precondition,
            base_server_rich,
            debounce: None,
            error: None,
            left_in_book: false,
            last: None,
            agent_note,
            _subs: subs,
        });
        self.data_rev += 1;
        self.sync_sheet_error(id, cx);
        if !self.opens_in_list(cx) {
            self.recompute_fill_columns();
        }
        cx.notify();
    }

    fn on_sheet_editor_changed(
        &mut self,
        cid: &str,
        draft_gen: u64,
        field: &Entity<CommentEditor>,
        cx: &mut Context<Self>,
    ) {
        let next_rich = field.read(cx).rich_value(cx);
        let Some(draft) = &mut self.sheet_draft else {
            return;
        };
        if draft.id != cid || draft.draft_gen != draft_gen {
            return;
        }
        draft.desired_rich = next_rich;
        let gone = matches!(draft.error, Some(SheetSaveError::Gone(_)));
        if draft.desired_rich == draft.acked_rich
            && draft.in_flight_rich.is_none()
            && !gone
            && !draft.left_in_book
        {
            draft.dirty = false;
            draft.debounce = None;
            draft.error = None;
            self.write_errors.remove(cid);
            self.sync_sheet_error(cid, cx);
            cx.notify();
            return;
        }
        draft.dirty = true;
        if matches!(draft.error, Some(SheetSaveError::Failed(_))) {
            draft.error = None;
            self.write_errors.remove(cid);
        }
        if !draft.is_held() {
            let expected_id = cid.to_owned();
            draft.debounce = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(AUTOSAVE_AFTER).await;
                this.update(cx, |this, cx| {
                    if this
                        .sheet_draft
                        .as_ref()
                        .is_some_and(|d| d.id == expected_id && d.draft_gen == draft_gen)
                    {
                        this.flush_sheet_edit(false, cx);
                    }
                })
                .ok();
            }));
        } else {
            draft.debounce = None;
        }
        self.sync_sheet_error(cid, cx);
        cx.notify();
    }

    fn sync_sheet_error(&self, id: &str, cx: &mut Context<Self>) {
        if let Some(draft) = &self.sheet_draft
            && draft.id == id
            && let Some(area) = &draft.area
        {
            let has_error = draft.error.is_some() || self.write_errors.contains_key(id);
            area.update(cx, |a, cx| a.set_error(has_error, cx));
        }
    }

    pub fn toggle_sheet(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet_id.as_deref() == Some(id) {
            self.dismiss_sheet(cx);
        } else {
            self.open_sheet(id, window, cx);
        }
    }

    /// Cancels any pending debounce and flushes the open detail editor via
    /// guarded `comment.update` (or unguarded overwrite when `force_overwrite` is true).
    pub fn flush_sheet_edit(&mut self, force_overwrite: bool, cx: &mut Context<Self>) {
        if let Some(draft) = &mut self.sheet_draft {
            draft.debounce = None;
        }
        self.pump_sheet_save(force_overwrite, cx);
    }

    pub(crate) fn pump_sheet_save(&mut self, force_overwrite: bool, cx: &mut Context<Self>) {
        self.pump_sheet_save_inner(force_overwrite, false, cx);
    }

    fn pump_sheet_save_inner(
        &mut self,
        force_overwrite: bool,
        allow_during_wait: bool,
        cx: &mut Context<Self>,
    ) {
        if self.lib.is_none() || self.book.is_empty() {
            return;
        }
        let current_rich = self
            .sheet_draft
            .as_ref()
            .and_then(|d| d.area.as_ref())
            .map(|a| a.read(cx).rich_value(cx));
        let Some(draft) = &mut self.sheet_draft else {
            return;
        };
        if draft.area.is_none() {
            return;
        }
        if let Some(rich) = current_rich {
            draft.desired_rich = rich;
        }
        let blocked_by_cmd = if allow_during_wait {
            self.command_executing.contains(&draft.id)
        } else {
            self.writing.contains(&draft.id)
        };
        if draft.in_flight_rich.is_some() || blocked_by_cmd {
            return;
        }
        draft.debounce = None;
        if draft.is_held()
            && !(force_overwrite && matches!(draft.error, Some(SheetSaveError::Conflict(_))))
        {
            return;
        }
        if draft.desired_rich == draft.acked_rich
            && !draft.left_in_book
            && !(force_overwrite && draft.error.is_some())
        {
            let id = draft.id.clone();
            draft.dirty = false;
            if matches!(draft.error, Some(SheetSaveError::Failed(_))) {
                draft.error = None;
                self.write_errors.remove(&id);
                self.sync_sheet_error(&id, cx);
                cx.notify();
            }
            return;
        }
        if draft.desired_rich.is_plain_empty() {
            draft.dirty = true;
            return;
        }
        let id = draft.id.clone();
        let draft_gen = draft.draft_gen;
        let sent = draft.desired_rich.clone();
        let base_precondition = draft.base_precondition.clone();
        draft.in_flight_rich = Some(sent.clone());
        if force_overwrite || matches!(draft.error, Some(SheetSaveError::Failed(_))) {
            draft.error = None;
            self.write_errors.remove(&id);
        }
        self.sync_sheet_error(&id, cx);
        let req = SheetBodyWrite {
            book: self.book.clone(),
            book_epoch: self.book_epoch,
            draft_gen,
            id,
            sent,
            base_precondition,
            force_overwrite,
        };
        self.spawn_sheet_body_write(req, cx);
        cx.notify();
    }

    fn spawn_sheet_body_write(&mut self, req: SheetBodyWrite, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.clone() else { return };
        let SheetBodyWrite {
            book,
            book_epoch,
            draft_gen,
            id,
            sent,
            base_precondition,
            force_overwrite,
        } = req;
        let input = CommentUpdateIn {
            book: book.clone(),
            id: id.clone(),
            body: Some(CommentBodyIn::Rich(sent.clone())),
            status: None,
            agent_conversation: None,
            target: None,
        };
        let payload = serde_json::to_value(input).expect("serializable comment update");
        self.in_flight.retain(|w| !w.done.get());
        self.next_write_id += 1;
        let write_id = self.next_write_id;
        self.active_body_writes.insert(
            (book.clone(), id.clone()),
            ActiveBodyWrite {
                write_id,
                draft_gen,
                book_epoch,
                sent: sent.clone(),
            },
        );
        let (mut done_signal, in_flight) = DoneSignal::new(WriteKind::Body {
            book: book.clone(),
            id: id.clone(),
        });
        self.in_flight.push(in_flight);
        let book_obs = book.clone();
        let cid_obs = id.clone();
        let writing = Arc::new(AtomicBool::new(true));
        self.sheet_write = Some(writing.clone());
        let job = cx.background_spawn(async move {
            let call_res = if !force_overwrite && let Some(prec) = base_precondition {
                let mut preconditions = WritePreconditions::default();
                preconditions.records.push(prec);
                lib.call_guarded(&Actor::User, "comment.update", payload, preconditions)
            } else {
                lib.call(&Actor::User, "comment.update", payload)
            };
            writing.store(false, Ordering::SeqCst);
            // Read back whether it was saved or not: the next try starts from it.
            let state = crate::v3::read_comment_state(&lib, &book_obs, &cid_obs);
            (call_res, state)
        });
        cx.spawn(async move |this, cx| {
            let (result, (new_prec, new_server_rich)) = job.await;
            let outcome = result.as_ref().map(|_| ()).map_err(ToString::to_string);
            this.update(cx, |v, cx| {
                done_signal.mark_done(outcome);
                let key = (book.clone(), id.clone());
                let (target_gen, target_epoch) = if v
                    .active_body_writes
                    .get(&key)
                    .is_some_and(|a| a.write_id == write_id)
                {
                    let active = v.active_body_writes.remove(&key).expect("checked active");
                    (active.draft_gen, active.book_epoch)
                } else {
                    (draft_gen, book_epoch)
                };
                let same_book = v.book == book && v.book_epoch == target_epoch && v.v3.is_some();
                let still_open = same_book
                    && v.sheet_draft
                        .as_ref()
                        .is_some_and(|d| d.id == id && d.draft_gen == target_gen);
                match result {
                    Ok(_) => {
                        let committed_rich = new_server_rich.unwrap_or_else(|| sent.clone());
                        if still_open {
                            v.write_errors.remove(&id);
                            let needs_repump = if let Some(draft) = &mut v.sheet_draft
                                && draft.id == id
                                && draft.draft_gen == target_gen
                            {
                                draft.in_flight_rich = None;
                                draft.acked_rich = sent.clone();
                                draft.base_server_rich = committed_rich.clone();
                                if new_prec.is_some() {
                                    draft.base_precondition = new_prec.clone();
                                }
                                draft.error = None;
                                draft.left_in_book = false;
                                if draft.desired_rich != draft.acked_rich {
                                    draft.dirty = true;
                                    true
                                } else {
                                    draft.dirty = false;
                                    false
                                }
                            } else {
                                false
                            };
                            v.sync_sheet_error(&id, cx);
                            if needs_repump && !v.writing.contains(&id) {
                                v.pump_sheet_save(false, cx);
                            }
                            v.reload(cx);
                            v.recent_body_commits
                                .insert(key, (committed_rich, new_prec, v.v3_load));
                        } else if let Some(next_rich) = v.trailing_flushes.remove(&key)
                            && next_rich != sent
                            && !next_rich.is_plain_empty()
                        {
                            v.spawn_sheet_body_write(
                                SheetBodyWrite {
                                    book,
                                    book_epoch: target_epoch,
                                    draft_gen: target_gen,
                                    id,
                                    sent: next_rich,
                                    base_precondition: new_prec,
                                    force_overwrite: false,
                                },
                                cx,
                            );
                        } else if same_book {
                            v.write_errors.remove(&id);
                            v.reload(cx);
                            if !v.writing.contains(&id) {
                                v.recent_body_commits
                                    .insert(key, (committed_rich, new_prec, v.v3_load));
                            }
                        }
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        if still_open {
                            let sheet_err = match err {
                                // Guarded, the write is refused as a
                                // conflict; overwriting, as not found.
                                WsError::Conflict(_) | WsError::NotFound { .. }
                                    if new_server_rich.is_none() =>
                                {
                                    SheetSaveError::Gone(CommentId::new_v7())
                                }
                                WsError::Conflict(c) => SheetSaveError::Conflict(c),
                                other => SheetSaveError::Failed(other.to_string()),
                            };
                            let gone = matches!(sheet_err, SheetSaveError::Gone(_));
                            if let Some(draft) = &mut v.sheet_draft
                                && draft.id == id
                                && draft.draft_gen == target_gen
                            {
                                draft.in_flight_rich = None;
                                draft.debounce = None;
                                draft.dirty = true;
                                // A write the disk refused stays in the open
                                // book: trying again is over that, and it is
                                // not someone else's change.
                                if matches!(sheet_err, SheetSaveError::Failed(_))
                                    && new_prec.is_some()
                                    && new_prec != draft.base_precondition
                                    && new_server_rich
                                        .is_some_and(|r| r.plain_text() == sent.plain_text())
                                {
                                    draft.base_precondition = new_prec;
                                    draft.left_in_book = true;
                                }
                                draft.error = Some(sheet_err);
                            }
                            if !gone {
                                v.write_errors.insert(id.clone(), msg);
                            }
                            v.sync_sheet_error(&id, cx);
                        } else {
                            v.trailing_flushes.remove(&key);
                            if same_book && !v.writing.contains(&id) {
                                v.write_errors.insert(id.clone(), msg);
                            }
                        }
                    }
                }
                v.in_flight.retain(|w| !w.done.get());
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn has_in_flight_writes(&self) -> bool {
        self.in_flight.iter().any(|w| !w.done.get())
    }

    pub(crate) fn drain_writes_checked(
        &self,
    ) -> futures::future::LocalBoxFuture<'static, Result<(), String>> {
        use futures::FutureExt as _;
        let waiters: Vec<_> = self
            .in_flight
            .iter()
            .filter(|w| !w.done.get())
            .map(|w| w.waiter.clone())
            .collect();
        async move {
            let mut first_err = None;
            for rx in waiters {
                if let Ok(Err(err)) = rx.await
                    && first_err.is_none()
                {
                    first_err = Some(err);
                }
            }
            match first_err {
                Some(err) => Err(err),
                None => Ok(()),
            }
        }
        .boxed_local()
    }

    fn has_in_flight_body_writes_for(&self, book: &str, id: &str) -> bool {
        self.in_flight.iter().any(|w| {
            !w.done.get()
                && matches!(&w.kind, WriteKind::Body { book: b, id: cid } if b == book && cid == id)
        })
    }

    fn drain_body_writes_checked_for(
        &self,
        book: &str,
        id: &str,
    ) -> futures::future::LocalBoxFuture<'static, Result<(), String>> {
        use futures::FutureExt as _;
        let waiters: Vec<_> = self
            .in_flight
            .iter()
            .filter(|w| {
                !w.done.get()
                    && matches!(
                        &w.kind,
                        WriteKind::Body { book: b, id: cid } if b == book && cid == id
                    )
            })
            .map(|w| w.waiter.clone())
            .collect();
        async move {
            let mut first_err = None;
            for rx in waiters {
                if let Ok(Err(err)) = rx.await
                    && first_err.is_none()
                {
                    first_err = Some(err);
                }
            }
            match first_err {
                Some(err) => Err(err),
                None => Ok(()),
            }
        }
        .boxed_local()
    }

    /// What is said when the app cannot quit or let the library go for a
    /// comment that is not saved.
    pub(crate) fn unsaved_message(&self) -> String {
        self.i18n.t(keys::v3_review::UNSAVED_COMMENT).to_owned()
    }

    pub(crate) fn open_draft_error(&self) -> Option<String> {
        self.sheet_draft
            .as_ref()
            .and_then(|d| d.error.as_ref())
            .map(|err| err.message().to_owned())
    }

    pub(crate) fn resize_sheet(
        &mut self,
        event: &DragMoveEvent<SheetResizeDrag>,
        cx: &mut Context<Self>,
    ) {
        if let Some(ratio) = resize_ratio_from_drag(event)
            && (self.sheet_width_ratio - ratio).abs() > 0.002
        {
            self.sheet_width_ratio = ratio;
            self.recompute_fill_columns();
            cx.notify();
        }
    }

    pub(crate) fn set_open_agent(&mut self, open_agent: Option<crate::v3_panel::OpenAgent>) {
        if let Some(state) = &mut self.v3 {
            state.open_agent = open_agent;
        }
    }

    pub(crate) fn set_mark_colors(&mut self, mark_colors: Option<crate::v3_panel::MarkColors>) {
        if let Some(state) = &mut self.v3 {
            state.mark_colors = mark_colors;
        }
    }

    /// Accept navigation to a comment, including when this pane has not yet
    /// loaded it. Only filters and folds which conceal this item are relaxed.
    pub fn reveal_comment(
        &mut self,
        book: &str,
        id: &str,
        cx: &mut Context<Self>,
    ) -> futures::channel::oneshot::Receiver<bool> {
        if self.book != book {
            let _ = self.detach_and_flush_sheet_draft(cx);
            self.book_epoch += 1;
            self.book = book.to_owned();
            self.items.clear();
            self.data_rev += 1;
            if self.v3.is_some() {
                self.recent_body_commits.clear();
                self.close_sheet_state();
                self.expanded_ids.clear();
                self.expanding.clear();
                self.collapsing.clear();
                self.inline_metrics.borrow_mut().clear();
                self.custom_card_heights.clear();
                self.resize_anchor = None;
                self.hovered_card = None;
                self.agent_flyout = None;
                self.expanded_tasks.clear();
                self.writing.clear();
                self.command_executing.clear();
                self.write_errors.clear();
                if let Some(state) = &mut self.v3 {
                    state.snapshot = crate::v3::Snapshot::default();
                    state.scope = None;
                }
                self.originals.clear();
                self.asking.clear();
                self.passages.clear();
                self.asking_passages.clear();
            }
            self.loaded = false;
        } else if !self.is_filled && self.sheet_id.is_some() {
            let _ = self.detach_and_flush_sheet_draft(cx);
            self.close_sheet_state();
        }
        let (reply, received) = futures::channel::oneshot::channel();
        if self.lib.is_none() || book.is_empty() {
            self.reveal = None;
            let _ = reply.send(false);
            return received;
        }
        self.show_list();
        self.reveal_serial += 1;
        self.reveal = Some(Reveal {
            id: id.to_owned(),
            serial: self.reveal_serial,
            ready: false,
            reply,
        });
        self.reload(cx);
        received
    }

    fn apply_reveal(&mut self) {
        let Some(mut reveal) = self.reveal.take() else {
            return;
        };
        if reveal.reply.is_canceled() {
            return;
        }
        let Some(item) = self.items.iter().find(|item| item.id == reveal.id).cloned() else {
            let _ = reveal.reply.send(false);
            return;
        };
        let is_projected = matches!(item.origin.as_str(), "marker" | "task");
        if (self.filter == Filter::Todos && !is_projected)
            || (self.filter == Filter::Comments && is_projected)
        {
            self.filter = Filter::All;
        }
        if !self.origin_filter.matches(&item.origin) {
            self.origin_filter = OriginFilter::All;
        }
        if (item.status == "resolved" && self.status_filter == StatusFilter::Open)
            || (item.status != "resolved" && self.status_filter == StatusFilter::Resolved)
        {
            self.status_filter = StatusFilter::All;
        }
        let listing = self.listing();
        if self.current_only
            && !listing
                .open
                .iter()
                .chain(&listing.resolved)
                .flat_map(|group| &group.items)
                .any(|c| c.id == reveal.id)
        {
            self.current_only = false;
        }
        if item.origin == "task" && self.origin_filter != OriginFilter::Task {
            let refreshed = self.listing();
            for group in refreshed.open.iter().chain(&refreshed.resolved) {
                if group.items.iter().any(|c| c.id == reveal.id) {
                    self.expanded_tasks.insert(group.key());
                }
            }
        }
        reveal.ready = true;
        self.reveal = Some(reveal);
    }

    /// The comments changed: read them again shortly.
    pub(crate) fn schedule(&mut self, cx: &mut Context<Self>) {
        if self.v3.is_some() {
            self.v3_load += 1;
        }
        self.pending = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            this.update(cx, |this, cx| this.reload(cx)).ok();
        }));
    }

    /// Reloads the current book's v3 review snapshot immediately.
    pub fn reload_now(&mut self, cx: &mut Context<Self>) {
        self.reload(cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload_v3(cx);
    }

    fn reload_v3(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.clone() else { return };
        if self.book.is_empty() {
            return;
        }
        self.v3_load += 1;
        let serial = self.v3_load;
        let book = self.book.clone();
        let requested = book.clone();
        let task = cx
            .background_executor()
            .spawn(async move { crate::v3::load(&lib, &requested) });
        self.pending = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if this.book != book || this.v3_load != serial {
                    return;
                }
                this.pending = None;
                if this.v3.is_none() {
                    return;
                }
                match result {
                    Ok(snapshot) => {
                        this.recent_body_commits
                            .retain(|_, (_, _, req_load)| *req_load > serial);
                        let sheet_dirty_card = this
                            .sheet_draft
                            .as_ref()
                            .filter(|d| {
                                d.has_unsaved_work() || this.write_errors.contains_key(&d.id)
                            })
                            .and_then(|d| this.items.iter().find(|item| item.id == d.id).cloned());
                        this.items = snapshot.items.iter().map(crate::v3::Item::card).collect();
                        if let Some(card) = sheet_dirty_card
                            && !this.items.iter().any(|item| item.id == card.id)
                        {
                            // An external deletion must not remove the author's
                            // unsaved field from the UI. This card is display-only.
                            this.items.push(card);
                        }
                        let live_ids: HashSet<&str> =
                            this.items.iter().map(|i| i.id.as_str()).collect();
                        this.expanded_ids
                            .retain(|id| live_ids.contains(id.as_str()));
                        this.expanding
                            .retain(|id, _| live_ids.contains(id.as_str()));
                        this.collapsing
                            .retain(|id, _| live_ids.contains(id.as_str()));
                        this.inline_metrics
                            .borrow_mut()
                            .retain(|id, _| live_ids.contains(id.as_str()));
                        this.body_scrolls
                            .borrow_mut()
                            .retain(|id, _| live_ids.contains(id.as_str()));
                        this.custom_card_heights
                            .retain(|id, _| live_ids.contains(id.as_str()));
                        this.follow_deletion(&snapshot, cx);
                        if let Some(sid) = this.sheet_id.clone() {
                            if let Some(item) = this.items.iter().find(|i| i.id == sid).cloned() {
                                let can_sync = this.sheet_draft.as_ref().is_some_and(|d| {
                                    d.id == sid
                                        && !d.dirty
                                        && d.in_flight_rich.is_none()
                                        && d.error.is_none()
                                        && !this.writing.contains(&sid)
                                });
                                if can_sync {
                                    let fresh_prec = snapshot.precondition(&sid).cloned();
                                    let updated = snapshot
                                        .rich_body(&sid)
                                        .cloned()
                                        .unwrap_or_else(|| RichText::from_linked(&item.body))
                                        .normalized();
                                    let area =
                                        this.sheet_draft.as_ref().and_then(|d| d.area.clone());
                                    if let Some(draft) = &mut this.sheet_draft
                                        && draft.id == sid
                                    {
                                        if fresh_prec.is_some() {
                                            draft.base_precondition = fresh_prec;
                                        }
                                        if updated != draft.base_server_rich {
                                            draft.base_server_rich = updated.clone();
                                            if let Some(area) = area {
                                                let current = area.read(cx).rich_value(cx);
                                                if updated != current {
                                                    area.update(cx, |a, cx| {
                                                        a.set_rich(updated, cx)
                                                    });
                                                    let normalized = area.read(cx).rich_value(cx);
                                                    draft.acked_rich = normalized.clone();
                                                    draft.desired_rich = normalized;
                                                    draft.dirty = false;
                                                    draft.debounce = None;
                                                }
                                            }
                                        }
                                    }
                                }
                            } else {
                                this.close_sheet_state();
                                this.recompute_fill_columns();
                            }
                        }
                        if let Some(state) = &mut this.v3 {
                            state.snapshot = snapshot;
                        }
                        this.data_rev += 1;
                        this.loaded = true;
                        this.passages_changed();
                        this.apply_reveal();
                        this.dismiss_hidden_inline_sheet(cx);
                    }
                    Err(e) => {
                        log::warn!("review: v3 load: {e}");
                        if this
                            .sheet_draft
                            .as_ref()
                            .is_none_or(|d| !d.has_unsaved_work())
                        {
                            this.items.clear();
                            if let Some(state) = &mut this.v3 {
                                state.snapshot = crate::v3::Snapshot::default();
                            }
                        }
                        this.data_rev += 1;
                        this.loaded = false;
                        if let Some(reveal) = this.reveal.take() {
                            let _ = reveal.reply.send(false);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Notices that the comment written in was deleted elsewhere, or is back
    /// (its deletion undone).
    fn follow_deletion(&mut self, loaded: &crate::v3::Snapshot, cx: &mut Context<Self>) {
        let held = self.v3.as_ref().map(|state| &state.snapshot);
        let Some(draft) = &mut self.sheet_draft else {
            return;
        };
        let id = draft.id.clone();
        let gone = matches!(draft.error, Some(SheetSaveError::Gone(_)));
        if loaded.item(&id).is_some() {
            draft.last = None;
            if gone {
                draft.error = None;
                self.write_errors.remove(&id);
                self.sync_sheet_error(&id, cx);
                self.pump_sheet_save(false, cx);
            }
            return;
        }
        if draft.last.is_none() {
            draft.last = held.and_then(|s| s.item(&id)).cloned().map(Box::new);
        }
        if draft.area.is_some()
            && draft.has_unsaved_work()
            && draft.in_flight_rich.is_none()
            && !gone
        {
            draft.debounce = None;
            draft.dirty = true;
            draft.error = Some(SheetSaveError::Gone(CommentId::new_v7()));
            self.sync_sheet_error(&id, cx);
        }
    }

    /// Saves the words written in a comment that was deleted elsewhere as a
    /// new comment, where the deleted one was as far as that is still there.
    pub(crate) fn save_gone_as_new(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.clone() else { return };
        let Some(draft) = &self.sheet_draft else {
            return;
        };
        let (Some(SheetSaveError::Gone(new_id)), Some(area)) = (&draft.error, &draft.area) else {
            return;
        };
        let (id, draft_gen) = (draft.id.clone(), draft.draft_gen);
        let (new_id, area) = (new_id.clone(), area.clone());
        let rich = area.read(cx).rich_value(cx).normalized();
        if rich.is_plain_empty() || self.writing.contains(&id) {
            return;
        }
        let snapshot = self.v3.as_ref().map(|state| &state.snapshot);
        let place = draft
            .last
            .as_deref()
            .or_else(|| snapshot.and_then(|s| s.item(&id)));
        let floating = CommentCreateIn {
            book: self.book.clone(),
            id: Some(new_id.to_string()),
            module: None,
            part: None,
            origin: Some("manual".into()),
            target: None,
            block_id: None,
            range: None,
            anchor: None,
            body: CommentBodyIn::Rich(rich),
            author_name: None,
        };
        // Its exact place, then the entry or file it was on, then nowhere:
        // the first that still stands.
        let mut inputs = Vec::new();
        if let Some(item) = place {
            let card = item.card();
            let on = CommentCreateIn {
                target: (item.comment.target.as_ref())
                    .map(dr_workspace::commands::comment::Target::from),
                ..floating.clone()
            };
            let anchor = item.comment.anchor.as_ref().map(Into::into);
            inputs.push(CommentCreateIn {
                module: card.module,
                part: card.part,
                block_id: anchor.is_none().then_some(card.target_block).flatten(),
                anchor,
                ..on.clone()
            });
            inputs.push(on);
        }
        inputs.push(floating);
        self.write_errors.remove(&id);
        self.writing.insert(id.clone());
        area.update(cx, |a, cx| a.set_disabled(true, cx));
        self.in_flight.retain(|w| !w.done.get());
        let (mut done_signal, in_flight) = DoneSignal::new(WriteKind::Command);
        self.in_flight.push(in_flight);
        let (book, book_epoch) = (self.book.clone(), self.book_epoch);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut result = Ok(());
                    for input in inputs {
                        let input =
                            serde_json::to_value(input).expect("serializable comment create");
                        result = lib.call(&Actor::User, "comment.create", input).map(|_| ());
                        if !matches!(
                            result,
                            Err(WsError::NotFound { .. }
                                | WsError::Invalid(_)
                                | WsError::Violation(_))
                        ) {
                            break;
                        }
                    }
                    result
                })
                .await;
            this.update(cx, |v, cx| {
                done_signal.mark_done(result.as_ref().map(|_| ()).map_err(ToString::to_string));
                v.in_flight.retain(|w| !w.done.get());
                if v.book != book || v.book_epoch != book_epoch {
                    return;
                }
                v.writing.remove(&id);
                match result {
                    Ok(()) => {
                        v.write_errors.remove(&id);
                        if v.sheet_draft
                            .as_ref()
                            .is_some_and(|d| d.id == id && d.draft_gen == draft_gen)
                        {
                            v.close_sheet_state();
                            v.recompute_fill_columns();
                        }
                        let shown = v.reveal_comment(&book, new_id.as_str(), cx);
                        cx.spawn(async move |_, _| shown.await.ok()).detach();
                    }
                    Err(e) => {
                        log::warn!("review: save a deleted comment's words: {e}");
                        v.write_errors.insert(id.clone(), e.to_string());
                        area.update(cx, |a, cx| a.set_disabled(false, cx));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Whether the first v3 snapshot load for the current book has completed.
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Monotonic counter incremented whenever loaded snapshot, items, detail
    /// draft state or locale/marks bindings change.
    pub fn data_revision(&self) -> u64 {
        self.data_rev
    }

    /// Current v3 snapshot (comments and targets).
    pub fn v3_snapshot(&self) -> Option<&crate::v3::Snapshot> {
        self.v3.as_ref().map(|s| &s.snapshot)
    }

    /// Comment currently open in an editable in-place expanded card or side sheet, if any (`task` comments report `None`).
    pub fn editing_id(&self) -> Option<&str> {
        self.sheet_draft
            .as_ref()
            .filter(|d| d.area.is_some())
            .map(|d| d.id.as_str())
    }

    /// Whether comment `id` has a partial write or body auto-save in flight.
    pub fn is_writing(&self, id: &str) -> bool {
        self.writing.contains(id)
            || self
                .sheet_draft
                .as_ref()
                .is_some_and(|d| d.id == id && d.in_flight_rich.is_some())
            || self
                .active_body_writes
                .contains_key(&(self.book.clone(), id.to_owned()))
    }

    /// Waits for all in-flight comment writes launched by this view to settle.
    pub fn drain_writes(&self) -> futures::future::LocalBoxFuture<'static, ()> {
        use futures::FutureExt as _;
        let fut = self.drain_writes_checked();
        async move {
            let _ = fut.await;
        }
        .boxed_local()
    }

    /// Cards for `filter` and explicit `scope`, preserving any unsaved draft
    /// card whose persisted comment was externally removed while being edited.
    pub fn cards_for(&self, filter: Filter, scope: Option<&crate::v3::Target>) -> Listing {
        let mut listing = self
            .v3
            .as_ref()
            .map(|state| state.snapshot.cards(filter, scope))
            .unwrap_or_default();
        if self.v3.is_some()
            && let Some(draft) = self
                .sheet_draft
                .as_ref()
                .filter(|d| d.has_unsaved_work() || self.write_errors.contains_key(&d.id))
            && !listing
                .open
                .iter()
                .chain(&listing.resolved)
                .flat_map(|g| &g.items)
                .any(|item| item.id == draft.id)
            && let Some(card) = self.items.iter().find(|item| item.id == draft.id)
        {
            let is_projected = matches!(card.origin.as_str(), "marker" | "task");
            let matches_kind = match filter {
                Filter::All => true,
                Filter::Comments => !is_projected,
                Filter::Todos => is_projected,
            };
            if matches_kind {
                listing.open.insert(
                    0,
                    Group {
                        place: Place::Floating,
                        items: vec![card.clone()],
                    },
                );
            }
        }
        listing
    }

    /// Group header metadata `(mark, title, jump_target)` for multi-column hosts.
    pub fn group_header(
        &self,
        group: &Group,
    ) -> (Option<sand::Kind>, SharedString, Option<crate::v3::Target>) {
        match &group.place {
            Place::V3(target) => {
                let mark = self.v3.as_ref().and_then(|s| (s.marks)(target));
                (mark, self.group_title(group), Some(target.clone()))
            }
            Place::Gone | Place::Floating => (None, self.group_title(group), None),
        }
    }

    /// Renders a single review card with its write-error state and source hover card.
    pub fn render_card(
        &self,
        item: &CommentInfo,
        resolved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.card(item, resolved, window, cx)
    }

    /// What is listed now (filtered by `origin_filter`, legacy `filter`, `current_only`, and sorted by `sort_order`).
    pub fn listing(&self) -> Listing {
        let scope = self
            .v3
            .as_ref()
            .and_then(|state| self.current_only.then_some(state.scope.as_ref()).flatten());
        let mut listing = self
            .v3
            .as_ref()
            .map(|state| {
                state
                    .snapshot
                    .cards_sorted(self.origin_filter, self.filter, scope, self.sort_order)
            })
            .unwrap_or_default();
        self.inject_preserved_draft(&mut listing, self.origin_filter, self.filter, scope);
        listing
    }

    fn inject_preserved_draft(
        &self,
        listing: &mut Listing,
        origin_filter: OriginFilter,
        filter: Filter,
        scope: Option<&crate::v3::Target>,
    ) {
        let Some(state) = &self.v3 else { return };
        let Some(draft) = self
            .sheet_draft
            .as_ref()
            .filter(|d| d.has_unsaved_work() || self.write_errors.contains_key(&d.id))
        else {
            return;
        };
        if state.snapshot.item(&draft.id).is_some()
            || listing
                .open
                .iter()
                .chain(&listing.resolved)
                .flat_map(|g| &g.items)
                .any(|item| item.id == draft.id)
        {
            return;
        }
        let Some(card) = self.items.iter().find(|item| item.id == draft.id) else {
            return;
        };
        let is_projected = matches!(card.origin.as_str(), "marker" | "task");
        let matches_kind = match filter {
            Filter::All => true,
            Filter::Comments => !is_projected,
            Filter::Todos => is_projected,
        };
        if !matches_kind
            || !origin_filter.matches(&card.origin)
            || scope.is_some_and(|sc| !card_matches_scope(card, sc))
        {
            return;
        }
        let place = preserved_draft_place(state, card);
        let bucket = if card.status == "resolved" {
            listing.resolved_count += 1;
            &mut listing.resolved
        } else {
            &mut listing.open
        };
        insert_card_into_groups(
            bucket,
            place,
            card.clone(),
            self.sort_order,
            Some(&state.snapshot),
        );
    }

    fn is_inline_item_visible(&self, id: &str) -> bool {
        let listing = self.listing();
        let fold_tasks = self.origin_filter != OriginFilter::Task;
        let shown = merge_all_groups(&listing.open, &listing.resolved).len();
        for group in listing.open.iter().chain(&listing.resolved) {
            let Some(item) = group.items.iter().find(|i| i.id == id) else {
                continue;
            };
            if self.group_mode == GroupMode::Flat {
                return true;
            }
            let group_key = group.key();
            if self.is_folded(&group_key, shown) {
                return false;
            }
            if fold_tasks && item.origin == "task" && !self.expanded_tasks.contains(&group_key) {
                return false;
            }
            return true;
        }
        false
    }

    fn dismiss_hidden_inline_sheet(&mut self, cx: &mut Context<Self>) {
        if self.is_filled {
            return;
        }
        let keep_err_id = self
            .has_sheet_error()
            .then(|| self.sheet_id.clone())
            .flatten();
        let hidden_collapsing: Vec<String> = self
            .collapsing
            .keys()
            .filter(|id| !self.is_inline_item_visible(id))
            .cloned()
            .collect();
        for id in hidden_collapsing {
            self.collapsing.remove(&id);
        }
        let hidden_expanded: Vec<String> = self
            .expanded_ids
            .iter()
            .filter(|id| {
                keep_err_id.as_deref() != Some(id.as_str()) && !self.is_inline_item_visible(id)
            })
            .cloned()
            .collect();
        for id in hidden_expanded {
            self.expanded_ids.remove(&id);
            self.expanding.remove(&id);
        }
        let Some(sid) = self.sheet_id.clone() else {
            return;
        };
        if self.is_inline_item_visible(&sid) || self.has_sheet_error() {
            return;
        }
        let _ = self.detach_and_flush_sheet_draft(cx);
        self.close_sheet_state();
    }

    pub fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.dismiss_hidden_inline_sheet(cx);
        cx.notify();
    }

    pub fn status_filter(&self) -> StatusFilter {
        self.status_filter
    }

    pub fn set_status_filter(&mut self, status: StatusFilter, cx: &mut Context<Self>) {
        self.status_filter = status;
        self.save_prefs();
        cx.notify();
    }

    pub fn origin_filter(&self) -> OriginFilter {
        self.origin_filter
    }

    pub fn set_origin_filter(&mut self, origin: OriginFilter, cx: &mut Context<Self>) {
        self.origin_filter = origin;
        self.save_prefs();
        self.dismiss_hidden_inline_sheet(cx);
        cx.notify();
    }

    pub fn current_only(&self) -> bool {
        self.current_only
    }

    pub fn set_current_only(&mut self, on: bool, cx: &mut Context<Self>) {
        self.current_only = on;
        self.save_prefs();
        self.dismiss_hidden_inline_sheet(cx);
        cx.notify();
    }

    pub fn sort_order(&self) -> SortOrder {
        self.sort_order
    }

    pub fn set_sort_order(&mut self, order: SortOrder, cx: &mut Context<Self>) {
        self.sort_order = order;
        self.save_prefs();
        cx.notify();
    }

    pub fn group_mode(&self) -> GroupMode {
        self.group_mode
    }

    /// What the button that groups the list says: one group an entry (a file
    /// of the library, what was deleted and what hangs on nothing have
    /// their own), or none.
    pub fn group_label(&self) -> &'static str {
        self.i18n.t(match self.group_mode {
            GroupMode::ByTarget => keys::v3_review::GROUP_ENTRY,
            GroupMode::Flat => keys::review_panel::group_by::FLAT,
        })
    }

    pub fn set_group_mode(&mut self, mode: GroupMode, cx: &mut Context<Self>) {
        self.group_mode = mode;
        self.save_prefs();
        cx.notify();
    }

    /// 「当前」 with one group: it is the page in front, its name is not
    /// written over its cards.
    fn is_alone(&self, groups: usize) -> bool {
        self.current_only && groups == 1
    }

    /// Whether a group is folded, `groups` being shown: one without a name
    /// has nothing to unfold it by, and shows its cards.
    fn is_folded(&self, group_key: &str, groups: usize) -> bool {
        !self.is_alone(groups) && self.collapsed_groups.contains(group_key)
    }

    pub fn toggle_group_collapse(&mut self, group_key: &str, cx: &mut Context<Self>) {
        if !self.collapsed_groups.remove(group_key) {
            self.collapsed_groups.insert(group_key.to_owned());
            if !self.is_filled
                && let Some(sid) = self.sheet_id.clone()
                && !self.is_inline_item_visible(&sid)
                && self.has_sheet_error()
            {
                self.collapsed_groups.remove(group_key);
            } else {
                self.dismiss_hidden_inline_sheet(cx);
            }
        }
        cx.notify();
    }

    pub fn open_floating_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_list();
        self.composer_due = true;
        cx.notify();
        if let Some(open) = &self.floating_composer {
            open.field.update(cx, |field, cx| field.focus(window, cx));
            return;
        }
        let ph: SharedString = self
            .i18n
            .t(keys::review_panel::COMMENT_PLACEHOLDER)
            .to_owned()
            .into();
        let field_id = ElementId::Name(format!("{}-floating-new", self.id).into());
        let book = (!self.book.is_empty()).then(|| self.book.clone());
        let ws = self.lib.clone();
        let field = cx.new(|cx| {
            CommentEditor::new(
                CommentEditorOptions {
                    id: field_id,
                    initial: RichText::default(),
                    book,
                    owner_entry: None,
                    placeholder: ph,
                    min_height: px(68.0),
                    max_height: Some(px(220.0)),
                    borderless: false,
                    initial_caret_point: None,
                    workspace: ws,
                },
                window,
                cx,
            )
        });
        let sub = cx.subscribe_in(
            &field,
            window,
            |this, field, ev: &CommentEditorEvent, _, cx| match ev {
                CommentEditorEvent::Submitted => {
                    let rich = field.read(cx).rich_value(cx);
                    this.submit_floating_rich_comment(rich, cx);
                }
                CommentEditorEvent::Cancelled => {
                    this.floating_composer = None;
                    cx.notify();
                }
                CommentEditorEvent::Changed | CommentEditorEvent::Blurred => {
                    cx.notify();
                }
            },
        );
        field.update(cx, |f, cx| f.focus(window, cx));
        self.floating_composer = Some(FloatingComposer {
            field,
            id: CommentId::new_v7(),
            saving: false,
            failed: false,
            _events: sub,
        });
    }

    pub fn submit_floating_rich_comment(&mut self, rich: RichText, cx: &mut Context<Self>) {
        if rich.is_plain_empty() || self.book.is_empty() {
            return;
        }
        let Some(lib) = self.lib.clone() else { return };
        let id = match &mut self.floating_composer {
            Some(open) if open.saving => return,
            Some(open) => {
                (open.saving, open.failed) = (true, false);
                open.field.update(cx, |f, cx| f.set_disabled(true, cx));
                open.id.clone()
            }
            None => CommentId::new_v7(),
        };
        let input = CommentCreateIn {
            book: self.book.clone(),
            id: Some(id.to_string()),
            module: None,
            part: None,
            origin: Some("manual".into()),
            target: None,
            block_id: None,
            range: None,
            anchor: None,
            body: CommentBodyIn::Rich(rich.normalized()),
            author_name: None,
        };
        let book = self.book.clone();
        let book_epoch = self.book_epoch;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    lib.call(
                        &Actor::User,
                        "comment.create",
                        serde_json::to_value(input).expect("serializable comment create"),
                    )
                })
                .await;
            this.update(cx, |v, cx| {
                let written = res
                    .inspect_err(|e| log::warn!("review: create floating comment: {e}"))
                    .is_ok();
                if let Some(open) = v.floating_composer.as_mut().filter(|open| open.id == id) {
                    if written {
                        v.floating_composer = None;
                    } else {
                        // What was written in it stays, to be tried again.
                        (open.saving, open.failed) = (false, true);
                        open.field.update(cx, |f, cx| f.set_disabled(false, cx));
                    }
                }
                if written && v.book == book && v.book_epoch == book_epoch {
                    // A filter that hides it would look like it was lost.
                    let shown = v.reveal_comment(&book, id.as_str(), cx);
                    cx.spawn(async move |_, _| shown.await.ok()).detach();
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn retarget_comment(&mut self, id: &str, entry_id: Option<String>, cx: &mut Context<Self>) {
        self.retarget_for = None;
        let mut input = self.update_in(id);
        input.target = Some(entry_id.map(|eid| WsTarget {
            kind: "entry".into(),
            id: eid,
        }));
        self.write_v3(
            input.id.clone(),
            "comment.update",
            serde_json::to_value(input).expect("serializable comment update"),
            BodyWait::FlushAndDrain,
            cx,
        );
    }

    pub fn open_snapshot_modal(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.want_original(id, cx);
        let focus = cx.focus_handle();
        let back = window.focused(cx);
        window.focus(&focus, cx);
        // Settings or a search over it takes the keyboard: it is done.
        let left = cx.on_focus_out(&focus, window, |this, _, window, cx| {
            if window.is_window_active() {
                this.snapshot_modal = None;
                cx.notify();
            }
        });
        self.snapshot_modal = Some(SnapshotModal {
            id: id.to_owned(),
            focus,
            back,
            _left: left,
        });
        cx.notify();
    }

    fn close_snapshot_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(modal) = self.snapshot_modal.take() {
            if let Some(back) = modal.back {
                window.focus(&back, cx);
            }
            cx.notify();
        }
    }

    fn jump_to_group(
        &mut self,
        target: crate::v3::Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = &self.v3 {
            (state.open)(target, window, cx);
        }
    }

    fn group_color(&self, group: &Group) -> Option<Rgb> {
        match &group.place {
            Place::V3(target) => self
                .v3
                .as_ref()
                .and_then(|s| s.mark_colors.as_ref())
                .and_then(|f| f(target)),
            Place::Gone | Place::Floating => None,
        }
    }

    pub fn is_task_fold_open(&self, group_key: &str) -> bool {
        self.expanded_tasks.contains(group_key)
    }

    pub fn toggle_task_fold(&mut self, group_key: &str, cx: &mut Context<Self>) {
        if !self.expanded_tasks.remove(group_key) {
            self.expanded_tasks.insert(group_key.to_owned());
        } else {
            self.dismiss_hidden_inline_sheet(cx);
        }
        cx.notify();
    }

    /// Partial commands only. The read projection is never written back,
    /// and a refused write keeps both the persisted card and the draft.
    fn write_v3(
        &mut self,
        id: String,
        command: &'static str,
        input: serde_json::Value,
        body_wait: BodyWait,
        cx: &mut Context<Self>,
    ) {
        let Some(lib) = self.lib.clone() else { return };
        if self.writing.contains(&id) {
            return;
        }
        if body_wait == BodyWait::FlushAndDrain
            && self
                .sheet_draft
                .as_ref()
                .is_some_and(|d| d.id == id && (d.dirty || d.in_flight_rich.is_some()))
        {
            self.flush_sheet_edit(false, cx);
        }
        self.writing.insert(id.clone());
        self.write_errors.remove(&id);
        self.sync_sheet_error(&id, cx);
        let book = self.book.clone();
        let book_epoch = self.book_epoch;
        self.in_flight.retain(|w| !w.done.get());
        let (mut done_signal, in_flight) = DoneSignal::new(WriteKind::Command);
        self.in_flight.push(in_flight);
        let book_doc = format!("book:{book}");
        let cid_obs = id.clone();
        cx.spawn(async move |this, cx| {
            let mut can_pump = body_wait == BodyWait::FlushAndDrain;
            loop {
                let drain = this
                    .update(cx, |v, cx| {
                        if v.book != book || v.book_epoch != book_epoch || v.v3.is_none() {
                            return None;
                        }
                        if can_pump
                            && v.sheet_draft.as_ref().is_some_and(|d| {
                                d.id == id
                                    && d.in_flight_rich.is_none()
                                    && d.desired_rich != d.acked_rich
                                    && !d.is_held()
                            })
                        {
                            v.pump_sheet_save_inner(false, true, cx);
                        }
                        if v.has_in_flight_body_writes_for(&book, &id) {
                            Some(v.drain_body_writes_checked_for(&book, &id))
                        } else {
                            v.command_executing.insert(id.clone());
                            None
                        }
                    })
                    .ok()
                    .flatten();
                match drain {
                    Some(fut) => {
                        if fut.await.is_err() {
                            can_pump = false;
                        }
                    }
                    None => break,
                }
            }
            let result = cx
                .background_executor()
                .spawn(async move {
                    let res = lib.call(&Actor::User, command, input);
                    res.map(|_| {
                        (command == "comment.update")
                            .then(|| {
                                lib.observe_records(
                                    &book_doc,
                                    &[RecordKey::record("comments", &cid_obs)],
                                )
                                .ok()
                                .and_then(|mut v| v.pop())
                                .map(RecordPrecondition::from)
                            })
                            .flatten()
                    })
                })
                .await;
            let outcome = result.as_ref().map(|_| ()).map_err(ToString::to_string);
            this.update(cx, |v, cx| {
                done_signal.mark_done(outcome);
                if v.book != book || v.book_epoch != book_epoch || v.v3.is_none() {
                    v.in_flight.retain(|w| !w.done.get());
                    return;
                }
                v.writing.remove(&id);
                v.command_executing.remove(&id);
                // Deleted elsewhere already: what was asked for is so.
                let result = match result {
                    Err(WsError::NotFound { .. }) if command == "comment.delete" => Ok(None),
                    other => other,
                };
                match result {
                    Ok(new_prec) => {
                        if command == "comment.delete" && v.sheet_id.as_deref() == Some(id.as_str())
                        {
                            v.close_sheet_state();
                            v.recompute_fill_columns();
                        } else if let Some(prec) = new_prec
                            && let Some(draft) = &mut v.sheet_draft
                            && draft.id == id
                            && draft.in_flight_rich.is_none()
                            && !draft.is_held()
                        {
                            draft.base_precondition = Some(prec);
                        }
                        if command != "comment.delete"
                            && v.sheet_draft.as_ref().is_some_and(|d| {
                                d.id == id
                                    && d.in_flight_rich.is_none()
                                    && d.debounce.is_none()
                                    && d.desired_rich != d.acked_rich
                                    && !d.is_held()
                            })
                        {
                            v.pump_sheet_save(false, cx);
                        }
                        v.reload(cx);
                    }
                    Err(error) => {
                        v.write_errors.insert(id.clone(), error.to_string());
                        v.sync_sheet_error(&id, cx);
                    }
                }
                v.in_flight.retain(|w| !w.done.get());
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn update_in(&self, id: &str) -> CommentUpdateIn {
        CommentUpdateIn {
            book: self.book.clone(),
            id: id.to_owned(),
            body: None,
            status: None,
            agent_conversation: None,
            target: None,
        }
    }

    /// Completes or reopens a comment; animates the `.ring` check stroke over `0.38s`.
    pub fn set_done(&mut self, id: &str, done: bool, cx: &mut Context<Self>) {
        let now = anim::now();
        let mut tween = Tween::still(if done { 0.0 } else { 1.0 });
        tween.retarget(
            if done { 1.0 } else { 0.0 },
            now,
            CHECK_DRAW,
            Easing::EASE_OUT,
        );
        self.checks.insert(id.to_owned(), tween);
        let mut input = self.update_in(id);
        input.status = Some(if done { "resolved" } else { "open" }.into());
        self.write_v3(
            input.id.clone(),
            "comment.update",
            serde_json::to_value(input).expect("serializable comment update"),
            BodyWait::FlushAndDrain,
            cx,
        );
    }

    /// Opens the in-place expanded card or side sheet to edit a comment (`task` cards cannot be edited here).
    pub fn edit(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.items.iter().find(|i| i.id == id) else {
            return;
        };
        if item.origin == "task" {
            return;
        }
        self.open_sheet(id, window, cx);
        if self.is_filled
            && let Some(area) = self.sheet_draft.as_ref().and_then(|d| d.area.clone())
        {
            area.update(cx, |a, cx| a.focus(window, cx));
        }
    }

    /// Deletes a comment (`task` cards cannot be deleted here). Cancels any
    /// pending auto-save debounce without flushing.
    pub fn delete(&mut self, id: &str, cx: &mut Context<Self>) {
        if self
            .items
            .iter()
            .find(|i| i.id == id)
            .is_some_and(|i| i.origin == "task")
        {
            return;
        }
        if self.writing.contains(id) {
            return;
        }
        let key = (self.book.clone(), id.to_owned());
        self.trailing_flushes.remove(&key);
        self.recent_body_commits.remove(&key);
        self.active_body_writes.remove(&key);
        if self.sheet_id.as_deref() == Some(id)
            || self.sheet_draft.as_ref().is_some_and(|d| d.id == id)
        {
            if let Some(draft) = &mut self.sheet_draft {
                draft.debounce = None;
            }
            self.close_sheet_state();
            self.recompute_fill_columns();
        }
        self.expanded_ids.remove(id);
        self.expanding.remove(id);
        self.collapsing.remove(id);
        self.inline_metrics.borrow_mut().remove(id);
        self.custom_card_heights.remove(id);
        if self.hovered_card.as_deref() == Some(id) {
            self.hovered_card = None;
        }
        self.write_v3(
            id.to_owned(),
            "comment.delete",
            serde_json::json!({"book": self.book, "id": id}),
            BodyWait::DrainOnly,
            cx,
        );
    }

    /// Dispatches comment `id` (with optional `extra_note`) to the Agent runtime.
    pub fn hand_to_agent(&mut self, id: &str, extra_note: String, cx: &mut Context<Self>) {
        let (this, again, note) = (cx.weak_entity(), id.to_owned(), extra_note.clone());
        if !agent_bridge::ready(
            move |cx| {
                let _ = this.update(cx, |v, cx| v.hand_to_agent(&again, note, cx));
            },
            cx,
        ) {
            // Not now: the note is there when the comment is next handed over.
            self.unsent_note = Some((id.to_owned(), extra_note));
            return;
        }
        self.unsent_note = None;
        // The sheet's note goes with it, now that it does go.
        if let Some(field) = self
            .sheet_draft
            .as_ref()
            .filter(|d| d.id == id)
            .map(|d| d.agent_note.clone())
            .filter(|field| field.read(cx).text() == extra_note)
        {
            field.update(cx, |field, cx| field.set_text("", cx));
        }
        if self.sheet_draft.as_ref().is_some_and(|d| d.id == id) {
            self.flush_sheet_edit(false, cx);
        }
        let Some(state) = &self.v3 else { return };
        let Some(v3_item) = state.snapshot.item(id).cloned() else {
            return;
        };
        let body = self
            .sheet_draft
            .as_ref()
            .filter(|d| d.id == id && d.area.is_some() && !d.desired_rich.is_plain_empty())
            .map(|d| d.desired_rich.plain_text())
            .unwrap_or_else(|| v3_item.comment.body.text.clone());
        let where_str = self.format_where(&v3_item);
        let header_place = if !where_str.is_empty() {
            Some(where_str.to_string())
        } else if !v3_item.title.trim().is_empty() {
            Some(v3_item.title.clone())
        } else {
            None
        };
        let header = match header_place {
            Some(place) => self
                .i18n
                .fmt(keys::v3_review::COMMENT_FROM_HEADER, &[("where", &place)]),
            None => self.i18n.t(keys::v3_review::COMMENT_FROM_SIMPLE).to_owned(),
        };
        let quote = if v3_item.comment.origin == dr_model::kind::CommentOrigin::Marker {
            None
        } else {
            v3_item
                .part_quote
                .clone()
                .or_else(|| v3_item.comment.quote.clone())
        };
        let mut req = CommentAgentRequest {
            book_id: self.book.clone(),
            book_name: state.snapshot.book_name.clone(),
            comment_id: id.to_owned(),
            existing_conversation: v3_item.comment.agent_conversation.clone(),
            header,
            quote,
            body,
            extra_note: extra_note.trim().to_owned(),
        };
        if let Some(flyout) = &mut self.agent_flyout
            && flyout.comment_id == id
        {
            flyout.force_closed = true;
            flyout.over_row = false;
            flyout.over_box = false;
        }
        if !self.has_in_flight_body_writes_for(&self.book, id) {
            let _ = agent_bridge::dispatch(req, cx);
            cx.notify();
            return;
        }
        let book = self.book.clone();
        let book_epoch = self.book_epoch;
        let cid = id.to_owned();
        cx.spawn(async move |this, cx| {
            let mut can_pump = true;
            loop {
                let drain = this
                    .update(cx, |v, cx| {
                        if v.book != book || v.book_epoch != book_epoch || v.v3.is_none() {
                            return None;
                        }
                        if can_pump
                            && v.sheet_draft.as_ref().is_some_and(|d| {
                                d.id == cid
                                    && d.in_flight_rich.is_none()
                                    && d.desired_rich != d.acked_rich
                                    && !d.is_held()
                            })
                        {
                            v.pump_sheet_save(false, cx);
                        }
                        v.has_in_flight_body_writes_for(&book, &cid)
                            .then(|| v.drain_body_writes_checked_for(&book, &cid))
                    })
                    .ok()
                    .flatten();
                match drain {
                    Some(fut) => {
                        if fut.await.is_err() {
                            can_pump = false;
                        }
                    }
                    None => break,
                }
            }
            this.update(cx, |v, cx| {
                if v.book != book || v.book_epoch != book_epoch || v.v3.is_none() {
                    return;
                }
                if let Some(body) = v
                    .sheet_draft
                    .as_ref()
                    .filter(|d| d.id == cid && d.area.is_some() && !d.desired_rich.is_plain_empty())
                    .map(|d| d.desired_rich.plain_text())
                {
                    req.body = body;
                }
                let _ = agent_bridge::dispatch(req, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Marks the linked Agent conversation of comment `id` as viewed and opens it in the Agent tab.
    pub fn open_agent_conversation(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = &self.v3 else { return };
        let Some(v3_item) = state.snapshot.item(id) else {
            return;
        };
        let Some(conversation_id) = v3_item.comment.agent_conversation.clone() else {
            return;
        };
        let return_title = self.return_title(v3_item);
        let open_agent = state.open_agent.clone();
        let book_id = self.book.clone();
        agent_bridge::mark_viewed(&book_id, &conversation_id, cx);
        self.pinwheels.borrow_mut().remove(id);
        let req = CompanionFocusRequest {
            book_id,
            conversation_id,
            comment_id: id.to_owned(),
            return_title: return_title.to_string(),
        };
        agent_bridge::request_open_conversation(req.clone(), cx);
        if let Some(open_cb) = open_agent {
            open_cb(req, window, cx);
        }
        cx.notify();
    }

    fn return_title(&self, item: &crate::v3::Item) -> SharedString {
        let where_str = self.format_where(item);
        match (&item.place, where_str.is_empty()) {
            (crate::v3::Place::On(_), false) if !item.title.is_empty() => {
                format!("{} · {where_str}", item.title).into()
            }
            (crate::v3::Place::On(_), true) if !item.title.is_empty() => item.title.clone().into(),
            (crate::v3::Place::Gone, _) => self.i18n.t(keys::review_panel::groups::DELETED).into(),
            _ => self.i18n.t(keys::review_panel::SOURCE_FLOATING).into(),
        }
    }

    fn format_where(&self, item: &crate::v3::Item) -> SharedString {
        let mod_label = item
            .module_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                item.retained
                    .then(|| self.i18n.t(keys::k4_book::RETAINED_CONTENT))
            });
        let region_str = |r: Option<u32>| -> String {
            match r {
                Some(page) => self
                    .i18n
                    .fmt(keys::v3_review::REGION_PLACE_PAGED, &[("page", &page)]),
                None => self.i18n.t(keys::v3_review::REGION_PLACE).to_owned(),
            }
        };
        match &item.part_where {
            PartWhere::Floating | PartWhere::WholeEntry => SharedString::default(),
            PartWhere::WholeModule | PartWhere::Prose => {
                mod_label.unwrap_or_default().to_owned().into()
            }
            PartWhere::NamedPart(label) => match (mod_label, label.trim()) {
                (Some(m), l) if !l.is_empty() => format!("{m} · {l}").into(),
                (Some(m), _) => m.to_owned().into(),
                (None, l) if !l.is_empty() => l.to_owned().into(),
                _ => SharedString::default(),
            },
            PartWhere::EntryAsset {
                asset_title,
                region,
            } => {
                let mut parts: Vec<String> = Vec::new();
                if let Some(m) = mod_label {
                    parts.push(m.to_owned());
                }
                if let Some(t) = asset_title.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(t.to_owned());
                }
                if let Some(r) = *region {
                    parts.push(region_str(r));
                }
                parts.join(" · ").into()
            }
            PartWhere::StandaloneAsset { region } => match *region {
                None => self.i18n.t(keys::v3_review::WHOLE_FILE).to_owned().into(),
                Some(r) => region_str(r).into(),
            },
        }
    }

    /// Sub-target label (`模块名 · 那一处`) for comment `id`.
    pub fn where_label(&self, id: &str) -> SharedString {
        self.v3
            .as_ref()
            .and_then(|s| s.snapshot.item(id))
            .map(|i| self.format_where(i))
            .unwrap_or_default()
    }

    /// What the source card of comment `id` says: where it is (`条目 · 模块 · 那一处`),
    /// and the passage/value it is anchored to.
    pub fn source_summary(&self, id: &str) -> Option<(SharedString, Option<SharedString>)> {
        if let Some(state) = &self.v3
            && let Some(item) = state.snapshot.item(id)
        {
            let title = self.return_title(item);
            let quote = if item.comment.origin == dr_model::kind::CommentOrigin::Marker {
                None
            } else {
                item.part_quote
                    .clone()
                    .or_else(|| item.comment.quote.clone())
                    .map(Into::into)
            };
            return Some((title, quote));
        }
        let item = self.items.iter().find(|i| i.id == id)?;
        let source = self.source_of(item);
        Some((source.title, source.quote))
    }

    /// The passage comment `id` was written on, as last read (see
    /// [`Self::want_original`]).
    pub fn original_of(&self, id: &str) -> Option<&Original> {
        self.originals.get(id).and_then(|(_, o)| o.as_ref())
    }

    /// Whether the prose under comment `id` is not what it was written on, as
    /// a card says it (「正文已改动」). A card on screen whose passage is not
    /// known, or may not be what it was, has it read.
    pub(crate) fn original_changed(&self, id: &str, cx: &mut Context<Self>) -> bool {
        let known = self.originals.get(id);
        if known.is_none_or(|(at, _)| at.is_none()) && !self.asking.contains(id) {
            let (view, id) = (cx.weak_entity(), id.to_owned());
            cx.defer(move |cx| {
                view.update(cx, |v, cx| v.want_original(&id, cx)).ok();
            });
        }
        known.is_some_and(|(_, o)| o.as_ref().is_some_and(|o| o.changed == Some(true)))
    }

    /// The passages read may not be what they were: the cards on screen have
    /// theirs read again.
    fn passages_changed(&mut self) {
        let live: HashSet<&str> = self.items.iter().map(|i| i.id.as_str()).collect();
        self.originals.retain(|id, _| live.contains(id.as_str()));
        self.passages.retain(|id, _| live.contains(id.as_str()));
        for (at, _) in self.originals.values_mut() {
            *at = None;
        }
        for (at, _) in self.passages.values_mut() {
            *at = None;
        }
    }

    /// The prose comment `id` is on with what is written before and after it,
    /// for its open card and the sheet; `None` where nothing is around it (a
    /// field, a cell, a whole entry, words that are gone). One not known, or
    /// that may not be what it was, is read.
    pub(crate) fn passage_around(
        &self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Option<crate::v3::Passage> {
        let known = self.passages.get(id);
        if known.is_none_or(|(at, _)| at.is_none()) && !self.asking_passages.contains(id) {
            let (view, id) = (cx.weak_entity(), id.to_owned());
            cx.defer(move |cx| {
                view.update(cx, |v, cx| v.want_passage(&id, cx)).ok();
            });
        }
        let found = known?.1.as_ref()?;
        let words = |text: &str| text.chars().any(|c| !c.is_whitespace() && c != '\u{FFFC}');
        (words(&found.before) || words(&found.after)).then(|| found.clone())
    }

    /// Reads the passage of comment `id`, unless it was read just now.
    fn want_passage(&mut self, id: &str, cx: &mut Context<Self>) {
        let fresh = self
            .passages
            .get(id)
            .and_then(|(at, _)| *at)
            .is_some_and(|at| at.elapsed() < ORIGINAL_FRESH);
        let Some(lib) = self.lib.clone() else {
            return;
        };
        if fresh || !self.asking_passages.insert(id.to_owned()) {
            return;
        }
        let (book, id) = (self.book.clone(), id.to_owned());
        let (asked, comment) = (book.clone(), id.clone());
        let task = cx.background_executor().spawn(async move {
            crate::v3::passage(&lib, &book, &comment).map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            this.update(cx, |this, cx| {
                this.asking_passages.remove(&id);
                if this.book != asked {
                    return;
                }
                let found = found.unwrap_or_else(|e| {
                    log::warn!("review: the passage of {id}: {e}");
                    None
                });
                let changed = this.passages.get(&id).map(|(_, p)| p) != Some(&found);
                this.passages.insert(id, (Some(Instant::now()), found));
                if changed {
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The book's prose changed: its cards say whether their words did, once
    /// the writing rests.
    pub(crate) fn prose_changed(&mut self, cx: &mut Context<Self>) {
        self.prose_changed = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PROSE_RESTS).await;
            this.update(cx, |this, cx| {
                this.prose_changed = None;
                // What is being read may have been read before the change.
                this.asking.clear();
                this.asking_passages.clear();
                this.passages_changed();
                cx.notify();
            })
            .ok();
        }));
    }

    /// Reads comment `id`'s passage (`原文` snapshot, and whether the prose has
    /// changed under it) unless a fresh one is at hand.
    pub fn want_original(&mut self, id: &str, cx: &mut Context<Self>) {
        let fresh = self
            .originals
            .get(id)
            .and_then(|(at, _)| *at)
            .is_some_and(|at| at.elapsed() < ORIGINAL_FRESH);
        let Some(lib) = self.lib.clone() else {
            return;
        };
        if fresh || !self.asking.insert(id.to_owned()) {
            return;
        }
        let (book, comment) = (self.book.clone(), id.to_owned());
        let requested_book = book.clone();
        let v3 = self.v3.is_some();
        let v3_load = self.v3_load;
        let task = cx.background_executor().spawn(async move {
            crate::v3::original(&lib, &book, &comment).map_err(|e| e.to_string())
        });
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            let found = task.await;
            this.update(cx, |this, cx| {
                if (v3 || this.v3.is_some())
                    && (this.book != requested_book || this.v3.is_some() != v3)
                {
                    return;
                }
                this.asking.remove(&id);
                if v3 && this.v3_load != v3_load {
                    return;
                }
                let found = found.unwrap_or_else(|e| {
                    log::warn!("review: the passage of {id}: {e}");
                    None
                });
                let changed = this.originals.get(&id).map(|(_, o)| o) != Some(&found);
                this.originals.insert(id, (Some(Instant::now()), found));
                if changed {
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn source_of(&self, item: &CommentInfo) -> Source {
        self.source_of_id(&item.id, item.quote.as_deref())
    }

    pub(crate) fn source_of_id(&self, id: &str, quote: Option<&str>) -> Source {
        if let Some(state) = &self.v3
            && let Some(item) = state.snapshot.item(id)
        {
            let title: SharedString = match &item.place {
                crate::v3::Place::On(_) => item.title.clone().into(),
                crate::v3::Place::Gone => self.i18n.t(keys::review_panel::groups::DELETED).into(),
                crate::v3::Place::Floating => {
                    self.i18n.t(keys::review_panel::SOURCE_FLOATING).into()
                }
            };
            let mark_target = match &item.place {
                crate::v3::Place::On(t) => Some(t),
                _ => item.target.as_ref(),
            };
            let where_label = self.format_where(item);
            let quote = if item.comment.origin == dr_model::kind::CommentOrigin::Marker {
                None
            } else {
                item.part_quote
                    .as_deref()
                    .or(quote)
                    .map(|q| q.to_owned().into())
            };
            return Source {
                title,
                where_label: (!where_label.is_empty()).then_some(where_label),
                mark: mark_target.and_then(|t| (state.marks)(t)),
                quote,
            };
        }
        Source {
            title: self.i18n.t(keys::review_panel::SOURCE_FLOATING).into(),
            where_label: None,
            mark: None,
            quote: None,
        }
    }

    /// Jumps to a comment's place: opens its entry (or standalone asset) and
    /// replays the sand underline / anchor draw-in.
    pub fn jump(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = &self.v3
            && let Some(item) = state.snapshot.item(id)
            && matches!(item.place, crate::v3::Place::On(_))
            && let Some(target) = item.target.clone()
        {
            ReviewFocus::jump(id, cx);
            (state.open)(target, window, cx);
        }
    }

    fn group_title(&self, group: &Group) -> SharedString {
        match &group.place {
            Place::V3(target) => self
                .v3
                .as_ref()
                .and_then(|s| s.snapshot.item_for_target(target))
                .map(|i| i.title.clone().into())
                .unwrap_or_default(),
            Place::Gone => self.i18n.t(keys::review_panel::groups::DELETED).into(),
            Place::Floating => self.i18n.t(keys::review_panel::groups::FLOATING).into(),
        }
    }

    fn enter_agent_row(
        &mut self,
        comment_id: &str,
        review_bounds: Option<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same = self
            .agent_flyout
            .as_ref()
            .is_some_and(|f| f.comment_id == comment_id);
        if same {
            if let Some(flyout) = &mut self.agent_flyout {
                flyout.over_row = true;
                flyout.force_closed = false;
                flyout.grace = None;
                flyout.hop_started = Some(anim::now());
                if review_bounds.is_some() {
                    flyout.review_bounds = review_bounds;
                }
            }
            cx.notify();
            return;
        }
        let cid = comment_id.to_owned();
        let placeholder = self.i18n.t(keys::v3_review::NOTE_FOR_AGENT).to_owned();
        let field_id = ElementId::Name(format!("{}-agent-note-{cid}", self.id).into());
        let field = cx.new(|cx| TextArea::new(field_id, window, cx).placeholder(placeholder));
        if let Some((_, note)) = self.unsent_note.as_ref().filter(|(id, _)| id == comment_id) {
            field.update(cx, |field, cx| field.set_text(note.clone(), cx));
        }
        let sub_cid = cid.clone();
        let sub = cx.subscribe_in(
            &field,
            window,
            move |this, _, ev: &FieldEvent, _, cx| match ev {
                FieldEvent::Submitted(text) => this.hand_to_agent(&sub_cid, text.clone(), cx),
                FieldEvent::Cancelled => {
                    if let Some(f) = &mut this.agent_flyout
                        && f.comment_id == sub_cid
                    {
                        f.force_closed = true;
                        f.over_row = false;
                        f.over_box = false;
                    }
                    this.unsent_note = None;
                    cx.notify();
                }
                _ => {}
            },
        );
        let blur_cid = cid.clone();
        let blur_sub = cx.on_blur(
            &field.read(cx).focus_handle(cx),
            window,
            move |this, window, cx| {
                this.schedule_agent_flyout_close(&blur_cid, window, cx);
            },
        );
        self.agent_flyout = Some(AgentSubFlyout {
            comment_id: cid,
            card_bounds: None,
            row_bounds: None,
            review_bounds,
            hop_started: Some(anim::now()),
            over_row: true,
            over_box: false,
            force_closed: false,
            grace: None,
            field,
            _subs: vec![sub, blur_sub],
        });
        cx.notify();
    }

    fn schedule_agent_flyout_close(
        &mut self,
        comment_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(flyout) = &mut self.agent_flyout else {
            return;
        };
        if flyout.comment_id != comment_id || flyout.over_row || flyout.over_box {
            return;
        }
        let cid = comment_id.to_owned();
        flyout.grace = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(320))
                .await;
            this.update_in(cx, |this, window, cx| {
                let close = this.agent_flyout.as_ref().is_some_and(|f| {
                    f.comment_id == cid
                        && !f.over_row
                        && !f.over_box
                        && !f.field.read(cx).focus_handle(cx).is_focused(window)
                });
                if close {
                    this.agent_flyout = None;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn leave_agent_part(
        &mut self,
        comment_id: &str,
        from_box: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(flyout) = &mut self.agent_flyout else {
            return;
        };
        if flyout.comment_id != comment_id {
            return;
        }
        if from_box {
            flyout.over_box = false;
        } else {
            flyout.over_row = false;
        }
        self.schedule_agent_flyout_close(comment_id, window, cx);
        cx.notify();
    }

    fn is_holding_hover_card(&self, comment_id: &str, window: &Window, cx: &gpui::App) -> bool {
        self.agent_flyout.as_ref().is_some_and(|f| {
            f.comment_id == comment_id
                && !f.force_closed
                && (f.over_row
                    || f.over_box
                    || f.grace.is_some()
                    || f.field.read(cx).focus_handle(cx).is_focused(window))
        })
    }

    pub(crate) fn origin_word(&self, item: &CommentInfo) -> Option<SharedString> {
        match item.origin.as_str() {
            "manual" => None,
            "marker" => Some(self.i18n.t(keys::v3_review::ORIGIN_MARKER).into()),
            "task" => Some(self.i18n.t(keys::v3_review::ORIGIN_TASK).into()),
            "agent" => Some(self.i18n.t(keys::v3_review::ORIGIN_AGENT).into()),
            "reader" => match item.author_name.as_deref().map(str::trim) {
                Some(name) if !name.is_empty() => Some(
                    self.i18n
                        .fmt(keys::v3_review::ORIGIN_READER_NAMED, &[("name", &name)])
                        .into(),
                ),
                _ => Some(self.i18n.t(keys::v3_review::ORIGIN_READER).into()),
            },
            _ => None,
        }
    }

    fn pinwheel_corner(
        &self,
        item: &CommentInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let conv_id = item.agent_conversation.as_deref()?;
        if self.book.is_empty() {
            return None;
        }
        agent_bridge::ensure_watched(&self.book, conv_id, cx);
        let state = agent_bridge::pinwheel_state(&self.book, conv_id, cx);
        let now = anim::now();
        let sample = match state {
            ConversationPinwheel::Hidden => {
                self.pinwheels.borrow_mut().remove(&item.id);
                return None;
            }
            ConversationPinwheel::Running => {
                let mut map = self.pinwheels.borrow_mut();
                let track = map
                    .entry(item.id.clone())
                    .or_insert_with(|| sand::PinwheelTrack::spinning(now));
                track.sync(true, now);
                track.sample(now)
            }
            ConversationPinwheel::UnviewedDone => {
                let mut map = self.pinwheels.borrow_mut();
                let track = map
                    .entry(item.id.clone())
                    .or_insert_with(sand::PinwheelTrack::finished);
                track.sync(false, now);
                track.sample(now)
            }
        };
        let p = Theme::of(window, cx).palette;
        let entity = cx.entity();
        let comment = item.id.clone();
        let open_label: SharedString = self.i18n.t(keys::v3_review::OPEN_CONVERSATION).into();
        Some(
            div()
                .id(ElementId::Name(
                    format!("{}-pinwheel-{}", self.id, item.id).into(),
                ))
                .debug_selector({
                    let id = self.id.clone();
                    let cid = item.id.clone();
                    move || format!("{id}-pinwheel-{cid}")
                })
                .role(gpui::Role::Button)
                .aria_label(open_label)
                .absolute()
                .right(px(8.0))
                .bottom(px(8.0))
                .size(px(22.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(sand::pinwheel_element(
                    sample,
                    16.0,
                    p.ink(2).solid(),
                    window,
                ))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    entity.update(cx, |this, cx| {
                        this.open_agent_conversation(&comment, window, cx);
                    });
                })
                .into_any_element(),
        )
    }

    fn inline_expand_state(&self, id: &str, now: Instant) -> Option<InlineExpand<'_>> {
        if self.is_filled {
            return None;
        }
        if self.expanded_ids.contains(id) {
            let (progress, settled) = match self.expanding.get(id) {
                Some(tw) => (tw.value(now).clamp(0.0, 1.0), tw.settled(now)),
                None => (1.0, true),
            };
            return Some(InlineExpand::Open { progress, settled });
        }
        if let Some(c) = self.collapsing.get(id) {
            let progress = c.anim.value(now).clamp(0.0, 1.0);
            return Some(InlineExpand::Collapsing {
                body_rich: &c.body_rich,
                progress,
            });
        }
        None
    }

    fn is_card_lit(&self, id: &str, cx: &gpui::App) -> bool {
        let focus = ReviewFocus::get(cx);
        focus.prose.iter().any(|s| s == id)
            || focus.cards.iter().any(|s| s == id)
            || self.selected_id.as_deref() == Some(id)
            || self.sheet_id.as_deref() == Some(id)
            || (!self.is_filled && self.expanded_ids.contains(id))
    }

    fn card_head_meta(
        &self,
        item: &CommentInfo,
        where_label: SharedString,
        strike_where: bool,
        theme: &Theme,
    ) -> impl IntoElement + use<> {
        let (p, s) = (theme.palette, theme.scale);
        let origin_word = self.origin_word(item);
        let meta_sel = format!("{}-card-meta-{}", self.id, item.id);
        let where_sel = format!("{}-card-where-{}", self.id, item.id);
        div()
            .debug_selector(move || meta_sel.clone())
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .when(!where_label.is_empty(), |d| {
                d.child(
                    div()
                        .debug_selector(move || where_sel.clone())
                        .min_w_0()
                        .truncate()
                        .font_role(Role::Ui)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(4).solid())
                        .when(strike_where, |d| d.line_through())
                        .child(where_label),
                )
            })
            .when_some(origin_word, |d, word| {
                d.child(
                    div()
                        .flex_none()
                        .font_role(Role::Ui)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.comment.solid())
                        .child(word),
                )
            })
    }

    /// Comment `id`'s place in the keyboard's Tab order.
    fn card_focus(&self, id: &str, cx: &mut gpui::App) -> FocusHandle {
        self.card_focus
            .borrow_mut()
            .entry(id.to_owned())
            .or_insert_with(|| cx.focus_handle().tab_index(0).tab_stop(true))
            .clone()
    }

    /// Chooses comment `id`'s card (it is lit as a chosen card is), for a
    /// host that chose the comment itself (a rectangle on a picture).
    pub fn choose(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.selected_id.as_deref() != Some(id) {
            self.selected_id = Some(id.to_owned());
            cx.notify();
        }
    }

    /// The comment whose card is chosen.
    pub fn chosen(&self) -> Option<&str> {
        self.selected_id.as_deref()
    }

    /// The card the keyboard is on, if it is on one.
    pub fn focused_card(&self, window: &Window) -> Option<String> {
        self.card_focus
            .borrow()
            .iter()
            .find(|(_, f)| f.is_focused(window))
            .map(|(id, _)| id.clone())
    }

    /// ↑↓ chose card `id`: the keyboard goes with the choice when it is on
    /// a card.
    fn keyboard_follows(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.focused_card(window).is_some() {
            let focus = self.card_focus(id, cx);
            window.focus(&focus, cx);
        }
    }

    /// The card Tab moved to is the one chosen.
    fn select_focused_card(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(id) = self.focused_card(window)
            && self.selected_id.as_deref() != Some(id.as_str())
        {
            self.selected_id = Some(id);
            cx.notify();
        }
    }

    /// Opens comment `id`'s card for the keyboard (Shift+F10 or the menu
    /// key on the card): the keyboard goes into it, on its first row; ↑↓
    /// walk the rows, Enter runs one, Esc or Space close it.
    pub fn open_card_keys(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.keyed_card = Some(id.to_owned());
        self.selected_id = Some(id.to_owned());
        self.card_keys.update(cx, |k, cx| {
            k.set_rows(Vec::new());
            k.open(window, cx);
            cx.notify();
        });
        cx.notify();
    }

    /// The card the keyboard opened, while it is open.
    pub fn keyed_card(&self, cx: &gpui::App) -> Option<&str> {
        self.keyed_card
            .as_deref()
            .filter(|_| self.card_keys.read(cx).is_open())
    }

    /// The row of that card the keyboard is on.
    pub fn keyed_row(&self, cx: &gpui::App) -> Option<SharedString> {
        self.keyed_card(cx)?;
        self.card_keys.read(cx).at_id()
    }

    /// Esc or Space in the card: it closes, the keyboard back on its card.
    fn card_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.card_keys.update(cx, |k, cx| {
            k.close();
            cx.notify();
        });
        if let Some(id) = self.keyed_card.take() {
            let focus = self.card_focus(&id, cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// Enter in the card: the row the keyboard is on runs, as a click on it
    /// would; the card closes first. Deleting leaves the keyboard on the
    /// list.
    fn card_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(id), Some(row)) = (self.keyed_card.clone(), self.keyed_row(cx)) else {
            return;
        };
        self.card_close(window, cx);
        match row.as_ref() {
            ROW_EDIT => self.edit(&id, window, cx),
            ROW_EXPAND => self.toggle_card_expand(&id, window, cx),
            ROW_VIEW_ORIGINAL => self.open_snapshot_modal(&id, window, cx),
            ROW_RETARGET => {
                self.retarget_for = Some(id);
                cx.notify();
            }
            ROW_UNBIND => self.retarget_comment(&id, None, cx),
            ROW_STATUS => {
                let done = self
                    .items
                    .iter()
                    .find(|i| i.id == id)
                    .is_some_and(|i| i.status == "resolved");
                self.set_done(&id, !done, cx);
            }
            ROW_HAND_TO_AGENT => self.hand_to_agent(&id, String::new(), cx),
            ROW_OPEN_CONVERSATION => self.open_agent_conversation(&id, window, cx),
            ROW_DELETE => {
                window.focus(&self.focus, cx);
                self.delete(&id, cx);
            }
            _ => {}
        }
    }

    /// A card and its source card, for the pointer or for the keyboard.
    #[allow(clippy::too_many_arguments)]
    fn with_source_card(
        &self,
        id: ElementId,
        item_id: &str,
        card: impl IntoElement,
        source_card: impl Fn(&mut Window, &mut gpui::App) -> AnyElement + 'static,
        hold_open: bool,
        suppress: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let keyed = self.keyed_card(cx) == Some(item_id);
        let hc = HoverCard::new(id, card, source_card)
            .beside()
            .keep_open(hold_open);
        let hc = if keyed {
            hc.keys(self.card_keys.clone())
        } else if suppress {
            hc.force_open(false)
        } else {
            hc
        };
        div()
            .on_action(cx.listener(|this, _: &hover_card::Confirm, window, cx| {
                this.card_confirm(window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &hover_card::Close, window, cx| this.card_close(window, cx)),
            )
            .child(hc)
            .into_any_element()
    }

    fn wrap_card(
        &self,
        wrap_id: ElementId,
        item_id: &str,
        inner: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let pointed = item_id.to_owned();
        let hover_cid = item_id.to_owned();
        let hover_view = cx.weak_entity();
        let bounds_cid = item_id.to_owned();
        let bounds_view = cx.weak_entity();
        let card_sel = format!("{}-comment-{item_id}", self.id);
        let focus = self.card_focus(item_id, cx);
        let (keys_focus, keys_view, keys_cid) =
            (focus.clone(), cx.weak_entity(), item_id.to_owned());
        div()
            .id(wrap_id)
            .debug_selector(move || card_sel.clone())
            .relative()
            .w_full()
            // 2026-12-17 作者定 (D.md 1.3): a card is a stop for Tab, and
            // Shift+F10 or the menu key opens its card for the keyboard, as
            // the 0.1 client's `ReviewItemCard` did.
            .track_focus(&focus)
            .on_key_down(move |e: &KeyDownEvent, window, cx| {
                if !keys_focus.is_focused(window) {
                    return;
                }
                let (key, m) = (e.keystroke.key.as_str(), &e.keystroke.modifiers);
                if m.control || m.alt || m.platform || m.function {
                    return;
                }
                let Some(view) = keys_view.upgrade() else {
                    return;
                };
                match key {
                    "f10" if m.shift => {}
                    "menu" if !m.shift => {}
                    "tab" => {
                        cx.stop_propagation();
                        if m.shift {
                            window.focus_prev(cx);
                        } else {
                            window.focus_next(cx);
                        }
                        view.update(cx, |this, cx| this.select_focused_card(window, cx));
                        return;
                    }
                    _ => return,
                }
                cx.stop_propagation();
                view.update(cx, |this, cx| this.open_card_keys(&keys_cid, window, cx));
            })
            .child(
                canvas(
                    move |b, _, cx| {
                        if let Some(v) = bounds_view.upgrade() {
                            v.read(cx)
                                .card_bounds
                                .borrow_mut()
                                .insert(bounds_cid.clone(), b);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            // A finger that went by points at nothing.
            .when(!dr_ui::touch::is_phone(cx), |d| {
                d.on_hover(move |hovered, _, cx| {
                    let ids = if *hovered {
                        vec![pointed.clone()]
                    } else {
                        Vec::new()
                    };
                    ReviewFocus::point_cards(ids, cx);
                    if let Some(v) = hover_view.upgrade() {
                        v.update(cx, |this, cx| {
                            if *hovered {
                                if this.hovered_card.as_deref() != Some(hover_cid.as_str()) {
                                    this.hovered_card = Some(hover_cid.clone());
                                    cx.notify();
                                }
                            } else if this.hovered_card.as_deref() == Some(hover_cid.as_str()) {
                                this.hovered_card = None;
                                if this.over_editing_body.as_deref() == Some(hover_cid.as_str()) {
                                    this.over_editing_body = None;
                                }
                                cx.notify();
                            }
                        });
                    }
                })
            })
            .child(inner)
            .when_some(
                self.reveal
                    .as_ref()
                    .filter(|request| request.ready && request.id == item_id),
                |card, request| self.attach_reveal_probe(card, request, cx),
            )
    }

    fn collapsed_height_bounds(&self, id: &str) -> Option<(f32, f32)> {
        let card_h = f32::from(self.card_bounds.borrow().get(id)?.size.height);
        let metrics = self.inline_metrics.borrow().get(id).copied()?;
        let visible_box_h = metrics.collapsed_body_h?;
        let natural_inner_h = metrics.natural_body_h?;
        let chrome_h = (card_h - visible_box_h).max(0.0);
        let full_box_h = natural_inner_h + 2.0 * surface::HAIRLINE;
        let max_h = (chrome_h + full_box_h).max(1.0);
        let min_h = (chrome_h + 36.0).max(MIN_COLLAPSED_CARD_H).min(max_h);
        Some((min_h, max_h))
    }

    fn card_resize_handle(
        &self,
        item_id: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let entity_down = cx.entity();
        let entity_dbl = cx.entity();
        let cid_down = item_id.to_owned();
        let cid_dbl = item_id.to_owned();
        let cid_drag = item_id.to_owned();
        let active = self.resize_anchor.as_ref().is_some_and(|a| a.id == item_id);
        let resize_sel = format!("{}-card-resize-{item_id}", self.id);
        let group = SharedString::from(format!("{}-card-resize-grp-{item_id}", self.id));
        div()
            .id(ElementId::Name(
                format!("{}-card-resize-{item_id}", self.id).into(),
            ))
            .debug_selector(move || resize_sel.clone())
            .group(group.clone())
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_row_resize()
            .on_mouse_down(MouseButton::Left, move |e, _, cx| {
                cx.stop_propagation();
                entity_down.update(cx, |this, cx| {
                    let start_h = this
                        .card_bounds
                        .borrow()
                        .get(&cid_down)
                        .map(|b| f32::from(b.size.height))
                        .or_else(|| this.custom_card_heights.get(&cid_down).copied())
                        .unwrap_or(MIN_COLLAPSED_CARD_H);
                    let (min_h, max_h) = this
                        .collapsed_height_bounds(&cid_down)
                        .unwrap_or((MIN_COLLAPSED_CARD_H.min(start_h), start_h));
                    this.resize_anchor = Some(CardResizeAnchor {
                        id: cid_down.clone(),
                        start_y: f32::from(e.position.y),
                        start_h,
                        min_h,
                        max_h,
                        dragging: false,
                    });
                    cx.notify();
                });
            })
            .on_click(move |e: &ClickEvent, _, cx| {
                cx.stop_propagation();
                if e.click_count() == 2 {
                    entity_dbl.update(cx, |this, cx| {
                        this.custom_card_heights.remove(&cid_dbl);
                        cx.notify();
                    });
                }
            })
            .on_drag(CardResizeDrag { id: cid_drag }, |drag, _, _, cx| {
                cx.new(|_| drag.clone())
            })
            .child(
                div()
                    .w(px(28.0))
                    .h(px(2.0))
                    .rounded_full()
                    .when(active, |d| d.bg(p.ink(3).alpha(0.45)))
                    .when(!active, |d| {
                        d.group_hover(group, move |st| st.bg(p.ink(3).alpha(0.32)))
                    }),
            )
            .into_any_element()
    }

    /// Opens a card out, at its head beside the ring: there while the
    /// pointer is on the card.
    fn expand_button(
        &self,
        item_id: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.opens_in_list(cx) {
            return None;
        }
        // Its room is there all along: the head does not move as the pointer
        // comes and goes.
        let room = div().flex_none().size(px(theme.density.controls().panel));
        if self.hovered_card.as_deref() != Some(item_id) {
            return Some(room.into_any_element());
        }
        let (entity, cid) = (cx.entity(), item_id.to_owned());
        let sel = format!("{}-card-open-{item_id}", self.id);
        let btn = PanelIconButton::new(
            ElementId::Name(format!("{}-card-open-{item_id}", self.id).into()),
            Icon::ChevronDown,
        )
        .label(self.i18n.t(keys::v3_review::EXPAND).to_owned())
        // The card's menu, which comes in beside it, has the word.
        .no_tooltip()
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            entity.update(cx, |this, cx| this.open_out(&cid, window, cx));
        });
        Some(
            room.debug_selector(move || sel.clone())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(btn)
                .into_any_element(),
        )
    }

    /// Puts an open card back, at its head: there only while it is open.
    fn collapse_button(
        &self,
        item_id: &str,
        interactive: bool,
        shown: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let noun = self.i18n.t(keys::v3_review::COMMENT_FROM_SIMPLE);
        let label = self.i18n.fmt(keys::v3_levels::COLLAPSE, &[("name", &noun)]);
        let part = if interactive {
            "card-toggle"
        } else {
            "card-toggle-closing"
        };
        let mut btn = PanelIconButton::new(
            ElementId::Name(format!("{}-{part}-{item_id}", self.id).into()),
            Icon::ChevronUp,
        )
        .label(label)
        .disabled(!interactive);
        if interactive {
            let (entity, cid) = (cx.entity(), item_id.to_owned());
            btn = btn.on_click(move |_, _, cx| {
                cx.stop_propagation();
                entity.update(cx, |this, cx| {
                    this.collapse_card(&cid, cx);
                });
            });
        }
        let toggle_sel = format!("{}-card-toggle-{item_id}", self.id);
        div()
            .flex_none()
            .opacity(shown)
            .when(interactive, |d| {
                d.debug_selector(move || toggle_sel.clone())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            })
            .child(
                div()
                    .when(interactive, |d| {
                        d.debug_selector(|| "review-card-collapse".into())
                    })
                    .child(btn),
            )
            .into_any_element()
    }

    fn expanded_card(
        &self,
        item: &CommentInfo,
        resolved: bool,
        expand: InlineExpand<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let rail = theme.density.rail();
        let interactive = matches!(expand, InlineExpand::Open { .. });
        let id = |part: &str| ElementId::Name(format!("{}-{part}-{}", self.id, item.id).into());
        let entity = cx.entity();
        let comment = item.id.clone();

        let v3_item = self.v3.as_ref().and_then(|st| st.snapshot.item(&item.id));
        let target_missing =
            v3_item.is_some_and(|i| i.target_missing && i.place != crate::v3::Place::Gone);
        let where_label = v3_item.map(|i| self.format_where(i)).unwrap_or_default();
        let quote_text = (item.origin != "marker")
            .then(|| {
                item.quote
                    .as_deref()
                    .map(str::trim)
                    .filter(|q| !q.is_empty())
            })
            .flatten();
        let strike_where = target_missing && quote_text.is_none();
        let done = item.status == "resolved";
        let head_meta = self.card_head_meta(item, where_label, strike_where, &theme);
        let (progress, settled, closing_rich) = match expand {
            InlineExpand::Open { progress, settled } => (progress, settled, None),
            InlineExpand::Collapsing {
                body_rich,
                progress,
            } => (progress, false, Some(body_rich)),
        };
        let toggle_wrap = self.collapse_button(&item.id, interactive, progress, cx);

        let head_sel = format!("{}-card-head-{}", self.id, item.id);
        let check_sel = format!("{}-card-check-{}", self.id, item.id);
        let e_head = entity.clone();
        let cid_head = comment.clone();
        let head = div()
            .id(id("expanded-head"))
            .debug_selector(move || head_sel.clone())
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .when(interactive, |d| {
                d.cursor_pointer().on_click(move |e: &ClickEvent, _, cx| {
                    if e.click_count() == 2 {
                        cx.stop_propagation();
                        e_head.update(cx, |this, cx| {
                            this.collapse_card(&cid_head, cx);
                        });
                    }
                })
            })
            .child(head_meta)
            .child(toggle_wrap)
            .child(
                div()
                    .when(interactive, |d| d.debug_selector(move || check_sel.clone()))
                    .flex_none()
                    .child(self.check(item, done, interactive, window, cx)),
            );

        let is_editing = interactive && self.sheet_id.as_deref() == Some(item.id.as_str());
        // A finger rests on nothing: they are in the held card.
        let show_retarget =
            !theme.touch() && self.hovered_card.as_deref() == Some(item.id.as_str());
        let detail_body = self.build_inline_expand_body(
            item,
            closing_rich,
            interactive,
            show_retarget,
            is_editing,
            progress,
            settled,
            &theme,
            cx,
        );
        let drawer = div()
            .id(if interactive {
                id("expanded-drawer")
            } else {
                id("expanded-drawer-closing")
            })
            .debug_selector(move || {
                if interactive {
                    "review-card-expanded".into()
                } else {
                    "review-card-expanded-closing".into()
                }
            })
            .w_full()
            .flex()
            .flex_col()
            .child(detail_body);

        let pinwheel = interactive
            .then(|| self.pinwheel_corner(item, window, cx))
            .flatten();
        let lit = interactive || self.is_card_lit(&item.id, cx);
        let card_box = glass::glass_box(
            id("card"),
            Kind::Surface,
            Mode::default(),
            lit,
            Spec::new(Tone::Clear, radius::MD),
            window,
            cx,
        )
        .relative()
        .w_full()
        .px(px(rail.card_pad_x))
        .py(px(rail.card_pad_y))
        .when(!interactive, |d| {
            let click_entity = entity.clone();
            let click_cid = comment.clone();
            d.cursor_pointer()
                .on_click(move |e: &ClickEvent, window, cx| {
                    if e.click_count() == 2 {
                        cx.stop_propagation();
                        click_entity.update(cx, |this, cx| {
                            this.open_out(&click_cid, window, cx);
                        });
                    }
                })
        })
        .child(
            div()
                .w_full()
                .when(resolved && !is_editing, |d| d.opacity(0.58))
                .flex()
                .flex_col()
                .child(head)
                .child(drawer),
        )
        .children(pinwheel);

        let card = self.wrap_card(id("wrap"), &item.id, card_box, cx);
        let is_task = item.origin == "task";
        let source_card = self.build_source_card_closure(item, done, is_task, entity);
        let hold_open = self.is_holding_hover_card(&item.id, window, cx);
        let suppress_hover = !interactive
            || self.resize_anchor.is_some()
            || (is_editing && self.over_editing_body.as_deref() == Some(item.id.as_str()))
            || self
                .agent_flyout
                .as_ref()
                .is_some_and(|f| f.comment_id == item.id && f.force_closed);
        self.with_source_card(
            id("source"),
            &item.id,
            card,
            source_card,
            hold_open,
            suppress_hover,
            cx,
        )
    }

    fn card(
        &self,
        item: &CommentInfo,
        resolved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(expand) = self.inline_expand_state(&item.id, anim::now()) {
            return self.expanded_card(item, resolved, expand, window, cx);
        }
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let rail = theme.density.rail();
        let is_task = item.origin == "task";
        let lit = self.is_card_lit(&item.id, cx);
        let id = |part: &str| ElementId::Name(format!("{}-{part}-{}", self.id, item.id).into());
        let entity = cx.entity();
        let comment = item.id.clone();

        let v3_item = self.v3.as_ref().and_then(|st| st.snapshot.item(&item.id));
        let target_missing =
            v3_item.is_some_and(|i| i.target_missing && i.place != crate::v3::Place::Gone);
        let can_jump = v3_item
            .map(|i| matches!(i.place, crate::v3::Place::On(_)) && i.target.is_some())
            .unwrap_or(item.target.is_some() && !item.unlocated);

        let where_label = v3_item.map(|i| self.format_where(i)).unwrap_or_default();
        let quote_text = if item.origin == "marker" {
            None
        } else {
            item.quote
                .as_deref()
                .map(str::trim)
                .filter(|q| !q.is_empty())
        };
        let strike_where = target_missing && quote_text.is_none();
        let head_meta = self.card_head_meta(item, where_label, strike_where, &theme);
        // Written in as it stands: no more of the card than its words is.
        let is_editing = !self.is_filled
            && self
                .sheet_draft
                .as_ref()
                .is_some_and(|d| d.id == item.id && d.area.is_some());

        let head_sel = format!("{}-card-head-{}", self.id, item.id);
        let done = item.status == "resolved";
        let check_sel = format!("{}-card-check-{}", self.id, item.id);
        let head = div()
            .debug_selector(move || head_sel.clone())
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .child(head_meta)
            .children(self.expand_button(&item.id, &theme, cx))
            .child(
                div()
                    .debug_selector(move || check_sel.clone())
                    .flex_none()
                    .child(self.check(item, done, true, window, cx)),
            );

        let height_bounds = (!self.is_filled)
            .then(|| self.collapsed_height_bounds(&item.id))
            .flatten();
        let custom_h = (!self.is_filled)
            .then(|| self.custom_card_heights.get(&item.id).copied())
            .flatten()
            .map(|h| match height_bounds {
                Some((min_h, max_h)) => h.clamp(min_h, max_h),
                None => h.max(MIN_COLLAPSED_CARD_H),
            });
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .when(custom_h.is_some(), |d| d.h_full().min_h_0())
            .child(head);
        if self.write_errors.contains_key(&item.id) {
            body = body.child(
                div()
                    .flex_none()
                    .text_color(p.danger.solid())
                    .child(self.i18n.t(keys::common::SAVE_FAILED).to_owned()),
            );
        }

        let show_orig = can_jump;
        let orig_changed = show_orig && quote_text.is_some() && self.original_changed(&item.id, cx);
        if quote_text.is_some() || target_missing || show_orig {
            let mut q_col = div().flex_none().flex().flex_col().gap(px(2.0));
            if let Some(q) = quote_text {
                let short: String = q.chars().take(60).collect();
                let quote_probe = (!self.is_filled).then(|| {
                    let probe_view = cx.weak_entity();
                    let probe_cid = item.id.clone();
                    canvas(
                        move |bounds, _, cx| {
                            let h = f32::from(bounds.size.height);
                            if h > 0.0
                                && let Some(v) = probe_view.upgrade()
                            {
                                v.read(cx)
                                    .inline_metrics
                                    .borrow_mut()
                                    .entry(probe_cid.clone())
                                    .or_default()
                                    .collapsed_quote_h = Some(h);
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0()
                    .size_full()
                });
                q_col = q_col.child(
                    div()
                        .relative()
                        .font_role(Role::Prose)
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(3).solid())
                        .when(target_missing, |d| d.line_through())
                        .children(quote_probe)
                        .child(dr_ui::text::wrapped(short)),
                );
            }
            if target_missing {
                q_col = q_col.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .font_role(Role::Ui)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(3).solid())
                        .child(sand::icon(Icon::StatusWarning, 12.0, p.ink(3).solid()))
                        .child(self.i18n.t(keys::v3_review::UNLOCATED).to_owned()),
                );
            }
            if show_orig {
                let jump_entity = entity.clone();
                let jump_cid = comment.clone();
                let orig_sel = format!("{}-card-view-orig-{}", self.id, item.id);
                let jump_label: SharedString = if orig_changed {
                    self.i18n.t(keys::comment_rail::original::CHANGED).into()
                } else {
                    self.i18n.t(keys::v3_review::VIEW_ORIGINAL).into()
                };
                q_col = q_col.child(
                    div()
                        .id(id("view-orig"))
                        .debug_selector(move || orig_sel.clone())
                        .role(gpui::Role::Button)
                        .aria_label(jump_label.clone())
                        .self_start()
                        .cursor_pointer()
                        .font_role(Role::Ui)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.accent.solid())
                        .hover(|st| st.underline())
                        .child(jump_label)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            jump_entity.update(cx, |this, cx| this.jump(&jump_cid, window, cx));
                        }),
                );
            }
            body = body.child(q_col);
        }

        let pinwheel = self.pinwheel_corner(item, window, cx);
        let has_pinwheel = pinwheel.is_some();

        let text: SharedString = if item.body.text.trim().is_empty() {
            self.i18n.t(keys::comment_rail::card::EMPTY_COMMENT).into()
        } else {
            item.body.text.clone().into()
        };
        let body_sel = format!("{}-card-body-{}", self.id, item.id);
        let body_probe = (!self.is_filled).then(|| {
            let probe_view = cx.weak_entity();
            let probe_cid = item.id.clone();
            canvas(
                move |bounds, _, cx| {
                    let h = f32::from(bounds.size.height);
                    if h > 0.0
                        && let Some(v) = probe_view.upgrade()
                    {
                        v.read(cx)
                            .inline_metrics
                            .borrow_mut()
                            .entry(probe_cid.clone())
                            .or_default()
                            .collapsed_body_h = Some(h);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full()
        });
        let natural_probe = (!self.is_filled).then(|| {
            let probe_view = cx.weak_entity();
            let probe_cid = item.id.clone();
            canvas(
                move |bounds, _, cx| {
                    let h = f32::from(bounds.size.height);
                    if h > 0.0
                        && let Some(v) = probe_view.upgrade()
                    {
                        v.read(cx)
                            .inline_metrics
                            .borrow_mut()
                            .entry(probe_cid.clone())
                            .or_default()
                            .natural_body_h = Some(h + 2.0 * PAPER_PAD_Y);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full()
        });
        let mut words = div()
            .w_full()
            .flex_none()
            .relative()
            .children(natural_probe);
        let rich = self.rich_body(item, id("rich-body"), text.clone(), &theme, cx);
        let words = if !self.is_filled && custom_h.is_none() {
            // As many rows as there is room for, each of them whole.
            let cut = dr_ui::rich_text::RowCut::default();
            words = words.child(rich.cut_at(&cut));
            dr_ui::rich_text::WholeRows::new(collapsed_rows(&theme, window, cx), cut, words)
                .into_any_element()
        } else {
            words.child(rich).into_any_element()
        };
        let field = is_editing.then(|| {
            let hovered = self.over_the_field(item, cx);
            div()
                .id(id("body-field"))
                .debug_selector(|| "review-card-field".into())
                .w_full()
                .flex_none()
                .on_hover(hovered)
                .child(self.page_field(item, &theme, cx))
        });
        let writes = !self.is_filled && !is_task && !self.writing.contains(&item.id);
        let (write_view, write_id) = (entity.clone(), item.id.clone());
        let read = field.is_none().then(|| {
            div()
                .id(id("body"))
                .debug_selector(move || body_sel.clone())
                .when(writes, |d| {
                    // The click goes on to the card and what it stands in:
                    // a picture chooses the place the comment is on.
                    d.cursor_text().on_click(move |e: &ClickEvent, window, cx| {
                        let at = e.position();
                        write_view.update(cx, |this, cx| {
                            this.open_sheet_at(&write_id, Some(at), window, cx);
                        });
                    })
                })
                .relative()
                .w_full()
                .rounded(px(radius::SM))
                .bg(p.page.solid())
                .border(px(surface::HAIRLINE))
                .border_color(p.hairline())
                .flex()
                .flex_col()
                .role(gpui::Role::Label)
                .aria_label(text)
                .when(custom_h.is_some(), |d| {
                    d.flex_1().min_h_0().overflow_hidden()
                })
                .children(body_probe)
                .child(
                    div()
                        .w_full()
                        .flex_none()
                        .relative()
                        .px(px(PAPER_PAD_X))
                        .py(px(PAPER_PAD_Y))
                        .when(has_pinwheel, |d| d.pr(px(PAPER_PAD_X + 20.0)))
                        .text_color(if resolved { p.ink(3) } else { p.ink(1) }.solid())
                        .child(words),
                )
        });
        body = body.children(field).children(read);

        let source_card = self.build_source_card_closure(item, done, is_task, entity.clone());
        let hold_open = self.is_holding_hover_card(&item.id, window, cx);
        let force_closed = self.resize_anchor.is_some()
            || (is_editing && self.over_editing_body.as_deref() == Some(item.id.as_str()))
            || self
                .agent_flyout
                .as_ref()
                .is_some_and(|f| f.comment_id == item.id && f.force_closed);

        let click_entity = entity.clone();
        let click_comment = comment;
        let is_marker = item.origin == "marker";
        let can_resize = height_bounds.is_none_or(|(min_h, max_h)| max_h > min_h + 2.0);
        let resize_handle = (!self.is_filled && can_resize && !is_editing)
            .then(|| self.card_resize_handle(&item.id, &theme, cx));
        let card_box = glass::glass_box(
            id("card"),
            Kind::Surface,
            Mode::default(),
            lit,
            Spec::new(Tone::Clear, radius::MD),
            window,
            cx,
        )
        .relative()
        .w_full()
        .when_some(custom_h, |d, h| {
            // What could not be saved is said under the field.
            if is_editing {
                d.min_h(px(h))
            } else {
                d.h(px(h))
            }
        })
        .px(px(rail.card_pad_x))
        .py(px(rail.card_pad_y))
        .cursor_pointer()
        .on_click(move |e: &ClickEvent, window, cx| {
            click_entity.update(cx, |this, cx| {
                this.handle_item_click(&click_comment, is_marker, e, window, cx);
            });
        })
        .child(
            div()
                .w_full()
                .when(custom_h.is_some(), |d| d.h_full().min_h_0())
                .when(resolved && !is_editing, |d| d.opacity(0.58))
                .child(body),
        )
        .children(pinwheel)
        .children(resize_handle);

        let card = self.wrap_card(id("wrap"), &item.id, card_box, cx);
        self.with_source_card(
            id("source"),
            &item.id,
            card,
            source_card,
            hold_open,
            force_closed,
            cx,
        )
    }

    /// Hears whether the pointer is over the field comment `item` is written
    /// in: its card's menu keeps out of the way there.
    pub(crate) fn over_the_field(
        &self,
        item: &CommentInfo,
        cx: &Context<Self>,
    ) -> impl Fn(&bool, &mut Window, &mut gpui::App) + 'static {
        let (view, id) = (cx.entity(), item.id.clone());
        move |on, _, cx| {
            view.update(cx, |this, cx| {
                let over = this.over_editing_body.as_deref() == Some(id.as_str());
                if *on != over {
                    this.over_editing_body = on.then(|| id.clone());
                    cx.notify();
                }
            });
        }
    }

    pub(crate) fn rich_body(
        &self,
        item: &CommentInfo,
        id: ElementId,
        fallback: SharedString,
        theme: &Theme,
        cx: &gpui::App,
    ) -> dr_ui::rich_text::RichTextView {
        let doc = self
            .latest_rich_body(&item.id)
            .filter(|rich| !rich.is_plain_empty())
            .map(|rich| crate::rich_text::to_ui_rich_doc(&rich))
            .unwrap_or_else(|| dr_ui::rich_text::RichDoc::plain(fallback));
        let open = self.v3.as_ref().map(|s| s.open.clone());
        crate::rich_text::comment_rich_text(id, doc, theme, cx).on_open_entity(
            move |entry, window, cx| {
                if let Some(open) = &open {
                    open(
                        crate::v3::Target::Entry {
                            id: entry.to_string(),
                            module: None,
                        },
                        window,
                        cx,
                    );
                }
            },
        )
    }

    fn handle_item_click(
        &mut self,
        id: &str,
        is_marker: bool,
        e: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if e.click_count() >= 2 {
            if is_marker && e.modifiers().alt {
                self.jump(id, window, cx);
            } else if !self.is_filled {
                self.open_out(id, window, cx);
            } else {
                self.open_sheet(id, window, cx);
            }
        } else if self.is_filled {
            self.toggle_sheet(id, window, cx);
            // The clicked card is in sight: the list need not go to it.
            self.auto_scroll_id = None;
            let (view, id) = (cx.entity(), id.to_owned());
            on_second_click(
                move |window, cx| {
                    view.update(cx, |v, cx| {
                        v.open_sheet(&id, window, cx);
                        v.auto_scroll_id = None;
                    });
                },
                cx,
            );
        } else {
            self.selected_id = Some(id.to_owned());
            cx.notify();
        }
    }

    fn task_row(
        &self,
        item: &CommentInfo,
        resolved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(expand) = self.inline_expand_state(&item.id, anim::now()) {
            return self.expanded_card(item, resolved, expand, window, cx);
        }
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let rail = theme.density.rail();
        let lit = self.is_card_lit(&item.id, cx);
        let id =
            |part: &str| ElementId::Name(format!("{}-task-{part}-{}", self.id, item.id).into());
        let entity = cx.entity();
        let comment = item.id.clone();
        let done = item.status == "resolved";
        let v3_item = self.v3.as_ref().and_then(|st| st.snapshot.item(&item.id));
        let can_jump = v3_item
            .map(|i| matches!(i.place, crate::v3::Place::On(_)) && i.target.is_some())
            .unwrap_or(item.target.is_some() && !item.unlocated);

        let text: SharedString = if item.body.text.trim().is_empty() {
            self.i18n.t(keys::comment_rail::card::EMPTY_COMMENT).into()
        } else {
            item.body.text.clone().into()
        };
        let pinwheel = self.pinwheel_corner(item, window, cx);
        let check_sel = format!("{}-card-check-{}", self.id, item.id);

        let mut row_inner = div()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(8.0))
            .w_full()
            .child(
                div()
                    .debug_selector(move || check_sel.clone())
                    .pt(px(1.0))
                    .child(self.check(item, done, true, window, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(if done { p.ink(3) } else { p.ink(1) }.solid())
                    .when(done, |d| d.line_through())
                    .child(self.rich_body(item, id("rich-body"), text, &theme, cx)),
            )
            .children(self.expand_button(&item.id, &theme, cx));
        if can_jump {
            let (entity, comment) = (entity.clone(), comment.clone());
            let jump_label: SharedString = self.i18n.t(keys::v3_review::JUMP_TO_PLACE).into();
            row_inner = row_inner.child(
                div()
                    .id(id("jump"))
                    .role(gpui::Role::Button)
                    .aria_label(jump_label)
                    .size(px(22.0))
                    .flex_none()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(sand::icon(Icon::ArrowForward, 13.0, p.ink(3).solid()))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        entity.update(cx, |this, cx| this.jump(&comment, window, cx));
                    }),
            );
        }

        let source_card = self.build_source_card_closure(item, done, true, entity.clone());
        let hold_open = self.is_holding_hover_card(&item.id, window, cx);
        let force_closed = self
            .agent_flyout
            .as_ref()
            .is_some_and(|f| f.comment_id == item.id && f.force_closed);

        let click_entity = entity;
        let click_comment = comment;
        let row_box = glass::glass_box(
            id("row"),
            Kind::Hidden,
            Mode::default(),
            lit,
            Spec::new(Tone::Clear, radius::SM),
            window,
            cx,
        )
        .relative()
        .w_full()
        .px(px(rail.item_gap))
        .py(px(rail.row_gap + 1.0))
        .cursor_pointer()
        .on_click(move |e: &ClickEvent, window, cx| {
            click_entity.update(cx, |this, cx| {
                this.handle_item_click(&click_comment, false, e, window, cx);
            });
        })
        .child(
            div()
                .w_full()
                .when(resolved, |d| d.opacity(0.62))
                .child(row_inner),
        )
        .children(pinwheel);
        let row = self.wrap_card(id("wrap"), &item.id, row_box, cx);
        self.with_source_card(
            id("source"),
            &item.id,
            row,
            source_card,
            hold_open,
            force_closed,
            cx,
        )
    }

    fn attach_reveal_probe(
        &self,
        card: gpui::Stateful<gpui::Div>,
        request: &Reveal,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let serial = request.serial;
        let book = self.book.clone();
        let view = cx.weak_entity();
        card.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let mask = window.content_mask().bounds;
                    let visible = bounds.intersect(&mask);
                    if !visible.is_empty()
                        && bounds.top() >= mask.top() - px(1.0)
                        && visible.size.width >= bounds.size.width - px(1.0)
                        && visible.size.height >= bounds.size.height.min(mask.size.height) - px(1.0)
                    {
                        window.defer(cx, move |_, cx| {
                            view.update(cx, |view, _| {
                                if view.book == book
                                    && view.reveal.as_ref().is_some_and(|request| {
                                        request.ready
                                            && request.serial == serial
                                            && !request.reply.is_canceled()
                                    })
                                    && let Some(request) = view.reveal.take()
                                {
                                    let _ = request.reply.send(true);
                                }
                            })
                            .ok();
                        });
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }

    fn build_source_card_closure(
        &self,
        item: &CommentInfo,
        done: bool,
        is_task: bool,
        entity: Entity<Self>,
    ) -> impl Fn(&mut Window, &mut gpui::App) -> AnyElement + 'static {
        let card_id = format!("{}-src-{}", self.id, item.id);
        let card_comment = item.id.clone();
        let card_quote = item.quote.clone();
        let is_marker = item.origin == "marker";
        let has_conversation = item.agent_conversation.is_some();
        let has_target = item.target.is_some();
        let has_snapshots = self
            .v3
            .as_ref()
            .and_then(|st| st.snapshot.item(&item.id))
            .is_some_and(|i| !i.comment.snapshots.is_empty());
        let readonly = self.writing.contains(&item.id);
        let keys =
            (self.keyed_card.as_deref() == Some(item.id.as_str())).then(|| self.card_keys.clone());
        move |window: &mut Window, cx: &mut gpui::App| {
            let (view, id) = (entity.clone(), card_comment.clone());
            window.defer(cx, move |_, cx| {
                view.update(cx, |v, cx| {
                    if let Some(f) = &mut v.agent_flyout
                        && f.comment_id == id
                        && f.force_closed
                    {
                        f.force_closed = false;
                    }
                    if !is_marker {
                        v.want_original(&id, cx);
                    }
                    // At hand for when it is opened out.
                    if v.opens_in_list(cx) && v.can_jump(&id) {
                        v.want_passage(&id, cx);
                    }
                });
            });
            let (source, labels, original, opens, review_bounds, sub_state) = {
                let rv = entity.read(cx);
                // Opened out already, or to be; nothing where there is no
                // opening out in the list.
                let opens = rv
                    .opens_in_list(cx)
                    .then(|| rv.expanded_ids.contains(&card_comment));
                let source = rv.source_of_id(&card_comment, card_quote.as_deref());
                let labels = Labels {
                    edit: rv.i18n.t(keys::common::EDIT).to_owned().into(),
                    expand: rv
                        .i18n
                        .t(if opens == Some(true) {
                            keys::v3_review::COLLAPSE
                        } else {
                            keys::v3_review::EXPAND
                        })
                        .to_owned()
                        .into(),
                    status: rv
                        .i18n
                        .t(if done {
                            keys::comment_rail::actions::REOPEN
                        } else {
                            keys::comment_rail::actions::RESOLVE
                        })
                        .to_owned()
                        .into(),
                    hand_to_agent: rv.i18n.t(keys::v3_review::HAND_TO_AGENT).to_owned().into(),
                    open_conversation: rv
                        .i18n
                        .t(keys::v3_review::OPEN_CONVERSATION)
                        .to_owned()
                        .into(),
                    delete: rv.i18n.t(keys::common::DELETE).to_owned().into(),
                    changed: rv
                        .i18n
                        .t(keys::comment_rail::snapshot::CHANGED)
                        .to_owned()
                        .into(),
                    retarget: rv.i18n.t(keys::v3_review::RETARGET).to_owned().into(),
                    unbind_target: rv.i18n.t(keys::v3_review::UNBIND_TARGET).to_owned().into(),
                    view_original: rv.i18n.t(keys::v3_review::VIEW_ORIGINAL).to_owned().into(),
                };
                let original = (!is_marker)
                    .then(|| rv.original_of(&card_comment).cloned())
                    .flatten();
                let review_bounds = rv.card_bounds.borrow().get(&card_comment).copied();
                let sub_state = rv
                    .agent_flyout
                    .as_ref()
                    .filter(|f| f.comment_id == card_comment && !f.force_closed)
                    .map(|f| {
                        (
                            f.field.clone(),
                            f.hop_started,
                            f.card_bounds,
                            f.row_bounds,
                            f.review_bounds.or(review_bounds),
                            true,
                        )
                    });
                (source, labels, original, opens, review_bounds, sub_state)
            };
            source_card(
                &card_id,
                &source,
                original.as_ref(),
                &labels,
                entity.clone(),
                card_comment.clone(),
                is_task,
                is_marker,
                has_target,
                has_snapshots,
                done,
                has_conversation,
                readonly,
                opens,
                review_bounds,
                sub_state,
                keys.clone(),
                window,
                cx,
            )
        }
    }

    /// Round `.ring` completion circle (`20px`): hover shows a faint check;
    /// click animates the stroke left-to-right over `0.38s`.
    fn check(
        &self,
        item: &CommentInfo,
        done: bool,
        interactive: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let now = anim::now();
        let (drawn, animating) = match self.checks.get(&item.id) {
            Some(t) => {
                let moving = !t.settled(now);
                anim::keep_going(moving, window);
                let v = if theme.reduce_motion {
                    if done { 1.0 } else { 0.0 }
                } else {
                    t.value(now)
                };
                (v, moving)
            }
            None => (if done { 1.0 } else { 0.0 }, false),
        };
        let hovered = interactive && self.hovered_check.as_deref() == Some(item.id.as_str());
        let preview_hover = !done && !animating && hovered;
        let clip_ratio = if preview_hover { 1.0 } else { drawn };
        let icon_color = if preview_hover {
            p.ink(2).alpha(0.5)
        } else {
            p.ink(1).solid()
        };
        let size = if theme.touch() { 22.0 } else { 20.0 };
        let entity = cx.entity();
        let hover_entity = entity.clone();
        let comment = item.id.clone();
        let hover_comment = comment.clone();
        let label_key = if done {
            keys::comment_rail::actions::REOPEN
        } else {
            keys::comment_rail::actions::RESOLVE
        };
        let aria: SharedString = self.i18n.t(label_key).into();
        let clickable = interactive && !self.writing.contains(&item.id);
        let wrap_id = if interactive {
            ElementId::Name(format!("{}-check-wrap-{}", self.id, item.id).into())
        } else {
            ElementId::Name(format!("{}-check-wrap-closing-{}", self.id, item.id).into())
        };
        let ring_id = if interactive {
            ElementId::Name(format!("{}-check-{}", self.id, item.id).into())
        } else {
            ElementId::Name(format!("{}-check-closing-{}", self.id, item.id).into())
        };
        // A finger's ring takes the room around it too.
        let around = theme.touch().then_some((phone::HIT - size) / 2.0);
        div()
            .id(wrap_id)
            .flex_none()
            .when_some(around, |d, around| {
                let (entity, comment) = (entity.clone(), item.id.clone());
                d.m(px(-around)).p(px(around)).when(interactive, |d| {
                    d.on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        entity.update(cx, |this, cx| this.set_done(&comment, !done, cx));
                    })
                })
            })
            .when(clickable, |d| d.cursor_pointer())
            .when(interactive, |d| {
                d.on_hover(move |on, _, cx| {
                    hover_entity.update(cx, |this, cx| {
                        if *on {
                            this.hovered_check = Some(hover_comment.clone());
                        } else if this.hovered_check.as_deref() == Some(hover_comment.as_str()) {
                            this.hovered_check = None;
                        }
                        cx.notify();
                    });
                })
            })
            .child(
                glass::glass_box(
                    ring_id,
                    Kind::Rest,
                    Mode {
                        disabled: !interactive,
                        ..Mode::default()
                    },
                    done,
                    Spec::new(Tone::Clear, size / 2.0).ground(glass::Ground::Uneven),
                    window,
                    cx,
                )
                .role(gpui::Role::Button)
                .aria_label(aria)
                .size(px(size))
                .flex_none()
                .rounded_full()
                .when(clickable, |d| d.cursor_pointer())
                .child(
                    div()
                        .absolute()
                        .top(px(3.0))
                        .left(px(3.0))
                        .h(px(size - 6.0))
                        .w(px((size - 6.0) * clip_ratio))
                        .overflow_hidden()
                        .child(sand::icon(Icon::Check, size - 6.0, icon_color)),
                )
                .when(interactive && around.is_none(), |d| {
                    d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            entity.update(cx, |this, cx| this.set_done(&comment, !done, cx));
                        })
                }),
            )
            .into_any_element()
    }
    fn render_review_row(
        &self,
        row: &ReviewRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let rail = theme.density.rail();
        let entity = cx.entity();
        match row {
            ReviewRow::FloatingComposer => {
                let Some(FloatingComposer {
                    field,
                    saving,
                    failed,
                    ..
                }) = &self.floating_composer
                else {
                    return div().into_any_element();
                };
                let f_save = field.clone();
                let e_save = entity.clone();
                let e_cancel = entity.clone();
                let is_empty = field.read(cx).text(cx).trim().is_empty();
                glass::surface(
                    Ground::flat(p.page),
                    div()
                        .debug_selector(|| "review-new-comment".into())
                        .flex_none()
                        .p(px(10.0))
                        .rounded(px(radius::MD))
                        .bg(p.page.solid())
                        .border(px(surface::HAIRLINE))
                        .border_color(p.hairline())
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .font_role(Role::Ui)
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.muted().solid())
                                .child(self.i18n.t(keys::review_panel::NEW_COMMENT).to_owned()),
                        )
                        .child(field.clone())
                        .when(*failed, |el| {
                            el.child(
                                div()
                                    .debug_selector(|| "review-new-comment-failed".into())
                                    .font_role(Role::Ui)
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.danger.solid())
                                    .child(self.i18n.t(keys::common::SAVE_FAILED).to_owned()),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_end()
                                .gap(px(6.0))
                                .child(
                                    Button::new(
                                        ElementId::Name(format!("{}-float-cancel", self.id).into()),
                                        self.i18n.t(keys::common::CANCEL).to_owned(),
                                    )
                                    .text()
                                    .small()
                                    .on_click(
                                        move |_, _, cx| {
                                            e_cancel.update(cx, |this, cx| {
                                                this.floating_composer = None;
                                                cx.notify();
                                            });
                                        },
                                    ),
                                )
                                .child(
                                    Button::new(
                                        ElementId::Name(format!("{}-float-save", self.id).into()),
                                        self.i18n.t(keys::common::SAVE).to_owned(),
                                    )
                                    .primary()
                                    .small()
                                    .disabled(is_empty || *saving)
                                    .on_click(
                                        move |_, _, cx| {
                                            let rich = f_save.read(cx).rich_value(cx);
                                            e_save.update(cx, |this, cx| {
                                                this.submit_floating_rich_comment(rich, cx);
                                            });
                                        },
                                    ),
                                ),
                        ),
                )
                .into_any_element()
            }
            ReviewRow::Empty => EmptyState::new(
                ElementId::Name(format!("{}-empty", self.id).into()),
                self.i18n.t(keys::review_panel::EMPTY).to_owned(),
            )
            .into_any_element(),
            ReviewRow::GroupHeader {
                group_key,
                mark,
                mark_color,
                title,
                jump_target,
                count,
                collapsed,
            } => {
                if theme.touch()
                    && let Some(head) = self.phone_group(row, &theme, cx)
                {
                    return head;
                }
                let fold_entity = entity.clone();
                let fold_gk = group_key.clone();
                let jump_entity = entity.clone();
                let fold_btn = div()
                    .id(ElementId::Name(
                        format!("{}-gfold-{group_key}", self.id).into(),
                    ))
                    .size(px(16.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(sand::icon(
                        if *collapsed {
                            Icon::ChevronRight
                        } else {
                            Icon::ChevronDown
                        },
                        11.0,
                        p.ink(3).solid(),
                    ))
                    .on_click(move |_, _, cx| {
                        fold_entity.update(cx, |this, cx| this.toggle_group_collapse(&fold_gk, cx));
                    });
                let mut header = SectionHeader::new(title.clone())
                    .structure()
                    .count(count.to_string());
                if let Some(kind) = *mark {
                    let km = KindMark::new(
                        ElementId::Name(format!("{}-gmark-{group_key}", self.id).into()),
                        kind,
                    );
                    header = header.leading(match *mark_color {
                        Some(c) => km.color(c),
                        None => km,
                    });
                }
                let mut title_box = div()
                    .id(ElementId::Name(
                        format!("{}-gjump-{group_key}", self.id).into(),
                    ))
                    .flex_1()
                    .min_w_0()
                    .child(header);
                if let Some(target) = jump_target.clone() {
                    title_box = title_box
                        .cursor_pointer()
                        .rounded(px(radius::SM))
                        .hover(move |st| st.bg(p.wash_hover()))
                        .on_click(move |_, window, cx| {
                            jump_entity.update(cx, |this, cx| {
                                this.jump_to_group(target.clone(), window, cx)
                            });
                        });
                }
                div()
                    .flex_none()
                    .pt(px(4.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .child(fold_btn)
                    .child(title_box)
                    .into_any_element()
            }
            ReviewRow::Item {
                item,
                is_resolved,
                indented,
            } => {
                let el = if theme.touch() {
                    self.phone_card(item, *is_resolved, window, cx)
                } else if item.origin == "task" {
                    self.task_row(item, *is_resolved, window, cx)
                } else {
                    self.card(item, *is_resolved, window, cx)
                };
                // The list goes to a caret by itself, a frame later: asked
                // while it lays its rows out it does so twice in that frame,
                // and GPUI 0.3.0 keeps the first round's accessibility
                // nodes. Each control would be there twice, which stops a
                // debug build. A card being opened out it goes along with
                // anyway (`follow_opening`).
                let opening = self.opening.as_ref().is_some_and(|(id, _)| *id == item.id);
                let (list, view) = (self.list.clone(), cx.weak_entity());
                let follows = (!theme.touch()).then(|| {
                    canvas(
                        move |_, window, cx| {
                            let Some(caret) = window.take_autoscroll().filter(|_| !opening) else {
                                return;
                            };
                            window.defer(cx, move |_, cx| {
                                let by = caret_push(list.viewport_bounds(), caret);
                                if by.abs() > px(0.5) {
                                    list.scroll_by(-by);
                                    view.update(cx, |_, cx| cx.notify()).ok();
                                }
                            });
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_0()
                });
                div()
                    .flex_none()
                    .when(*indented, |d| d.pl(px(6.0)))
                    .child(el)
                    .children(follows)
                    .into_any_element()
            }
            ReviewRow::TaskFold {
                group_key,
                count,
                open,
            } => {
                let toggle = entity.clone();
                let gk = group_key.clone();
                let selector = format!("{}-tasks", self.id);
                let fold_label: SharedString = self
                    .i18n
                    .fmt(keys::v3_review::CHECKLIST_FOLD, &[("count", count)])
                    .into();
                div()
                    .id(ElementId::Name(
                        format!("{}-tasks-{group_key}", self.id).into(),
                    ))
                    .debug_selector(move || selector.clone())
                    .role(gpui::Role::Button)
                    .aria_label(fold_label.clone())
                    .aria_expanded(*open)
                    .flex_none()
                    .py(px(2.0))
                    .when(theme.touch(), |d| d.h(px(phone::HIT)).flex().items_center())
                    .cursor_pointer()
                    .child(SectionHeader::new(fold_label).leading(sand::icon(
                        if *open {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        },
                        11.0,
                        p.ink(3).solid(),
                    )))
                    .on_click(move |_, _, cx| {
                        toggle.update(cx, |this, cx| this.toggle_task_fold(&gk, cx));
                    })
                    .into_any_element()
            }
            ReviewRow::TileRow {
                columns,
                keys,
                groups,
            } => {
                let remaining = columns.saturating_sub(groups.len());
                div()
                    .flex()
                    .items_start()
                    .gap(px(rail.pad_x))
                    .children(keys.iter().zip(groups).map(|(key, group_rows)| {
                        let (heights, key) = (self.group_heights.clone(), key.clone());
                        let probe = canvas(
                            move |bounds, _, _| {
                                let height = f32::from(bounds.size.height);
                                heights.borrow_mut().insert(key, height);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full();
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(rail.card_gap))
                            .child(probe)
                            .children(
                                group_rows
                                    .iter()
                                    .map(|r| self.render_review_row(r, window, cx)),
                            )
                    }))
                    .children((0..remaining).map(|_| div().flex_1()))
                    .into_any_element()
            }
        }
    }

    /// Where the list begins now that its groups are dealt into other columns
    /// (its side sheet opened, closed or was dragged), for the comment the
    /// sheet is or was open on to stay at the height it was clicked at.
    /// `None` when that comment was out of sight.
    fn held_in_place(
        &self,
        keys: &[ReviewRowKey],
        rows: &[(ReviewRowKey, ReviewRow)],
        gap: f32,
    ) -> Option<ListOffset> {
        let held = self.sheet_id.as_ref().or(self.list_subject.as_ref())?;
        let is_held = |row: &ReviewRow| match row {
            ReviewRow::Item { item, .. } => &item.id == held,
            _ => false,
        };
        let row = rows.iter().position(|(_, row)| match row {
            ReviewRow::TileRow { groups, .. } => groups.iter().flatten().any(is_held),
            row => is_held(row),
        })?;
        let ReviewRow::TileRow {
            keys: tiles,
            groups,
            ..
        } = &rows[row].1
        else {
            // One column: the comment is a row of its own.
            return Some(ListOffset {
                item_ix: row,
                offset_in_item: px(0.0),
            });
        };
        let group = &tiles[groups.iter().position(|g| g.iter().any(is_held))?];
        let Some(before) = self.list_keys.iter().position(|key| match key {
            ReviewRowKey::TileRow(groups) => groups.contains(group),
            _ => false,
        }) else {
            return Some(ListOffset {
                item_ix: row,
                offset_in_item: px(0.0),
            });
        };
        let view = self.list.viewport_bounds();
        let at = self.list.bounds_for_item(before)?;
        if at.bottom() <= view.top() || at.top() >= view.bottom() {
            return None;
        }
        // The group's top was this far down the list: what comes before it
        // fills that much, as tall as it was last drawn.
        let mut above = f32::from(at.top() - view.top());
        let mut item_ix = row;
        let heights = self.group_heights.borrow();
        while above > 0.0 && item_ix > 0 {
            let ReviewRowKey::TileRow(groups) = &keys[item_ix - 1] else {
                break;
            };
            let tallest = groups
                .iter()
                .map(|g| heights.get(g).copied())
                .try_fold(0.0_f32, |tallest, h| Some(tallest.max(h?)));
            let Some(tallest) = tallest else {
                break;
            };
            item_ix -= 1;
            above -= tallest + gap;
        }
        Some(ListOffset {
            item_ix,
            offset_in_item: px((-above).max(0.0)),
        })
    }

    fn build_list_content(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Vec<String>) {
        let s = theme.scale;
        let rail = theme.density.rail();
        let listing = self.listing();
        let open_count: usize = listing.open.iter().map(|g| g.items.len()).sum();
        let entity = cx.entity();

        let filter_open_label =
            format!("{} {open_count}", self.i18n.t(keys::v3_review::STATUS_OPEN));
        let filter_open = {
            let entity = entity.clone();
            let sel = format!("{}-filter-open", self.id);
            div().debug_selector(move || sel.clone()).child(
                div().debug_selector(|| "review-filter-open".into()).child(
                    ScopeToggle::new(
                        ElementId::Name(format!("{}-filter-open", self.id).into()),
                        filter_open_label,
                        self.status_filter == StatusFilter::Open,
                    )
                    .on_change(move |on, _, cx| {
                        entity.update(cx, |this, cx| {
                            this.set_status_filter(
                                if on {
                                    StatusFilter::Open
                                } else {
                                    StatusFilter::All
                                },
                                cx,
                            );
                        });
                    }),
                ),
            )
        };
        let scope = {
            let entity = entity.clone();
            ScopeToggle::new(
                ElementId::Name(format!("{}-scope", self.id).into()),
                self.i18n.t(keys::review_panel::scopes::CURRENT).to_owned(),
                self.current_only,
            )
            .disabled(match &self.v3 {
                Some(state) => state.scope.is_none(),
                None => true,
            })
            .on_change(move |on, _, cx| {
                entity.update(cx, |this, cx| this.set_current_only(on, cx));
            })
        };
        let origin_options = [
            self.i18n.t(keys::references_panel::filters::ALL).to_owned(),
            self.i18n.t(keys::v3_review::ORIGIN_MANUAL).to_owned(),
            self.i18n.t(keys::v3_review::ORIGIN_MARKER).to_owned(),
            self.i18n.t(keys::v3_review::ORIGIN_TASK).to_owned(),
            self.i18n.t(keys::v3_review::ORIGIN_AGENT).to_owned(),
            self.i18n.t(keys::v3_review::ORIGIN_READER).to_owned(),
        ];
        let origin_seg = {
            let entity = entity.clone();
            Segmented::new(
                ElementId::Name(format!("{}-origin-filter", self.id).into()),
                origin_options,
                self.origin_filter.index(),
            )
            .pad_x(5.5)
            .text_size(s.caption)
            .shorter(2.0)
            .on_change(move |ix, _, cx| {
                entity.update(cx, |this, cx| {
                    this.set_origin_filter(OriginFilter::ALL[ix], cx)
                });
            })
        };
        let sort_label: SharedString = match self.sort_order {
            SortOrder::Position => self.i18n.t(keys::v3_review::SORT_POSITION).into(),
            SortOrder::Newest => self.i18n.t(keys::v3_review::SORT_NEWEST).into(),
            SortOrder::Oldest => self.i18n.t(keys::v3_review::SORT_OLDEST).into(),
            SortOrder::Updated => self.i18n.t(keys::left_sidebar::sort::UPDATED_AT).into(),
        };
        let group_label: SharedString = self.group_label().into();
        let narrow = self.effective_list_width(self.panel_width.get()) < 260.0;
        let sort_btn = {
            let entity = entity.clone();
            Button::new(
                ElementId::Name(format!("{}-sort", self.id).into()),
                sort_label.clone(),
            )
            .text()
            .small()
            .on_click(move |_, _, cx| {
                entity.update(cx, |this, cx| {
                    this.set_sort_order(this.sort_order.next(), cx)
                });
            })
        };
        let group_btn = {
            let entity = entity.clone();
            Button::new(
                ElementId::Name(format!("{}-group-mode", self.id).into()),
                group_label.clone(),
            )
            .text()
            .small()
            .on_click(move |_, _, cx| {
                entity.update(cx, |this, cx| {
                    let next = match this.group_mode {
                        GroupMode::ByTarget => GroupMode::Flat,
                        GroupMode::Flat => GroupMode::ByTarget,
                    };
                    this.set_group_mode(next, cx);
                });
            })
        };
        let toggle_all_btn = (!self.is_filled).then(|| {
            let visible_ids = self.visible_inline_item_ids();
            let any_expanded = visible_ids.iter().any(|id| self.expanded_ids.contains(id));
            let entity = entity.clone();
            let mut btn = PanelIconButton::new(
                ElementId::Name(format!("{}-toggle-all", self.id).into()),
                Icon::ViewList,
            )
            .label(self.i18n.t(if any_expanded {
                keys::v5_files::COLLAPSE_ALL
            } else {
                keys::v5_files::EXPAND_ALL
            }))
            .disabled(visible_ids.is_empty())
            .on_click(move |_, window, cx| {
                entity.update(cx, |this, cx| this.toggle_all_cards(window, cx));
            });
            if any_expanded {
                btn = btn.accent();
            }
            let sel = format!("{}-toggle-all", self.id);
            div().debug_selector(move || sel.clone()).flex_none().child(
                div()
                    .debug_selector(|| "review-toggle-all".into())
                    .child(btn),
            )
        });
        let new_comment_btn = {
            let entity = entity.clone();
            let id = SharedString::from(format!("{}-new-floating", self.id));
            let selector = id.clone();
            div()
                .debug_selector(move || selector.to_string())
                .flex_none()
                .child(
                    PanelIconButton::new(ElementId::Name(id), Icon::Plus)
                        .label(self.i18n.t(keys::review_panel::NEW_COMMENT))
                        .on_click(move |_, window, cx| {
                            entity.update(cx, |this, cx| this.open_floating_composer(window, cx));
                        }),
                )
        };
        let scope_sel = format!("{}-scope", self.id);
        let mut row1_right = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(rail.item_gap))
            .child(div().debug_selector(move || scope_sel.clone()).child(scope))
            .children(toggle_all_btn)
            .child(new_comment_btn);
        if narrow {
            let entity = entity.clone();
            row1_right = row1_right.child(
                PanelIconButton::new(
                    ElementId::Name(format!("{}-more-ctrl", self.id).into()),
                    Icon::More,
                )
                .label(sort_label.clone())
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| {
                        this.toolbar_menu_open = !this.toolbar_menu_open;
                        cx.notify();
                    });
                }),
            );
        }
        let header_h = rail.header_height(s);
        let row1_h = (s.control_height - 6.0).max(24.0);
        let top_pad = ((header_h - row1_h) * 0.5).max(rail.row_gap);
        let mut toolbar = div()
            .flex()
            .flex_col()
            .gap(px(rail.item_gap))
            .px(px(rail.pad_x))
            .pt(px(top_pad))
            .pb(px(rail.card_pad_y))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(rail.item_gap))
                    .child(filter_open)
                    .child(row1_right),
            )
            .child(
                // What there is no room for beside the sources goes on a line
                // of its own.
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(rail.item_gap))
                    .child(
                        scroll_x(
                            ElementId::Name(format!("{}-origin-scroll", self.id).into()),
                            cx,
                        )
                        .max_w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(origin_seg),
                    )
                    .when(!narrow, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .ml_auto()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(rail.item_gap))
                                .child(sort_btn)
                                .child(group_btn),
                        )
                    }),
            );
        if narrow && self.toolbar_menu_open {
            let e_sort = entity.clone();
            let e_grp = entity.clone();
            toolbar = toolbar.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(rail.item_gap))
                    .child(
                        Button::new(
                            ElementId::Name(format!("{}-narrow-sort", self.id).into()),
                            sort_label,
                        )
                        .small()
                        .on_click(move |_, _, cx| {
                            e_sort.update(cx, |this, cx| {
                                this.set_sort_order(this.sort_order.next(), cx);
                            });
                        }),
                    )
                    .child(
                        Button::new(
                            ElementId::Name(format!("{}-narrow-group", self.id).into()),
                            group_label,
                        )
                        .small()
                        .on_click(move |_, _, cx| {
                            e_grp.update(cx, |this, cx| {
                                let next = match this.group_mode {
                                    GroupMode::ByTarget => GroupMode::Flat,
                                    GroupMode::Flat => GroupMode::ByTarget,
                                };
                                this.set_group_mode(next, cx);
                            });
                        }),
                    ),
            );
        }

        let toolbar = if theme.touch() {
            self.phone_toolbar(open_count, theme, cx)
        } else {
            toolbar.into_any_element()
        };

        let mut pinned_ids: Vec<&str> = Vec::new();
        if !theme.reduce_motion {
            pinned_ids.extend(self.checks.keys().map(String::as_str));
        }
        if !self.is_filled {
            if let Some(sid) = self.sheet_id.as_deref() {
                pinned_ids.push(sid);
            }
            pinned_ids.extend(self.collapsing.keys().map(String::as_str));
        }
        let snapshot = self.v3.as_ref().map(|st| &st.snapshot);
        let mut visible_groups: Vec<Group> = match self.status_filter {
            StatusFilter::Open => {
                if pinned_ids.is_empty() {
                    listing.open.clone()
                } else {
                    merge_groups_with_pinned(
                        &listing.open,
                        &listing.resolved,
                        &pinned_ids,
                        self.sort_order,
                        snapshot,
                    )
                }
            }
            StatusFilter::Resolved => {
                if pinned_ids.is_empty() {
                    listing.resolved.clone()
                } else {
                    merge_groups_with_pinned(
                        &listing.resolved,
                        &listing.open,
                        &pinned_ids,
                        self.sort_order,
                        snapshot,
                    )
                }
            }
            StatusFilter::All => merge_all_groups(&listing.open, &listing.resolved),
        };
        if !self.is_filled
            && self.has_sheet_error()
            && let Some(sid) = self.sheet_id.as_deref()
            && !visible_groups
                .iter()
                .flat_map(|g| &g.items)
                .any(|i| i.id == sid)
            && let Some(card) = self.items.iter().find(|i| i.id == sid)
            && let Some(state) = &self.v3
        {
            insert_card_into_groups(
                &mut visible_groups,
                preserved_draft_place(state, card),
                card.clone(),
                self.sort_order,
                Some(&state.snapshot),
            );
        }

        self.unfold_left_at(&visible_groups);

        let mut row_specs: Vec<(ReviewRowKey, ReviewRow)> = Vec::new();
        let mut visible_ids: Vec<String> = Vec::new();
        let mut reveal_index = None;
        let auto_scroll = self.auto_scroll_id.take();
        let mut auto_scroll_index = None;

        if self.floating_composer.is_some() {
            row_specs.push((ReviewRowKey::FloatingComposer, ReviewRow::FloatingComposer));
        }
        if self.loaded && row_specs.is_empty() && visible_groups.is_empty() {
            row_specs.push((ReviewRowKey::Empty, ReviewRow::Empty));
        }

        let fold_tasks = self.origin_filter != OriginFilter::Task;
        let mut tiles: Vec<(String, Vec<ReviewRow>)> = Vec::new();
        let mut reveal_tile = None;
        let mut auto_scroll_tile = None;
        if self.group_mode == GroupMode::Flat && !theme.touch() {
            let mut flat_items: Vec<&CommentInfo> =
                visible_groups.iter().flat_map(|g| g.items.iter()).collect();
            flat_items.sort_by(|a, b| match self.sort_order {
                SortOrder::Position => b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)),
                SortOrder::Newest => b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)),
                SortOrder::Oldest => a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)),
                SortOrder::Updated => modified(b).cmp(&modified(a)).then(b.id.cmp(&a.id)),
            });
            for item in flat_items {
                if self
                    .reveal
                    .as_ref()
                    .is_some_and(|request| request.ready && request.id == item.id)
                {
                    reveal_index = Some(row_specs.len());
                }
                if auto_scroll.as_deref() == Some(item.id.as_str()) {
                    auto_scroll_index = Some(row_specs.len());
                }
                visible_ids.push(item.id.clone());
                let is_resolved = item.status == "resolved";
                row_specs.push((
                    ReviewRowKey::Item(item.id.clone()),
                    ReviewRow::Item {
                        item: Box::new(item.clone()),
                        is_resolved,
                        indented: false,
                    },
                ));
            }
        } else {
            for group in &visible_groups {
                let start = row_specs.len();
                let group_key = group.key();
                let has_errored_sheet = !self.is_filled
                    && self.has_sheet_error()
                    && self
                        .sheet_id
                        .as_deref()
                        .is_some_and(|sid| group.items.iter().any(|i| i.id == sid));
                let group_collapsed = !has_errored_sheet
                    && !theme.touch()
                    && self.is_folded(&group_key, visible_groups.len());
                if !self.is_alone(visible_groups.len()) {
                    let (mark, title, jump_target) = self.group_header(group);
                    let mark_color = self.group_color(group);
                    row_specs.push((
                        ReviewRowKey::GroupHeader(group_key.clone()),
                        ReviewRow::GroupHeader {
                            group_key: group_key.clone(),
                            mark,
                            mark_color,
                            title,
                            jump_target,
                            count: group.items.len(),
                            collapsed: group_collapsed,
                        },
                    ));
                }

                if group_collapsed {
                    if self.columns > 1 {
                        let group_rows: Vec<ReviewRow> =
                            row_specs.drain(start..).map(|(_, r)| r).collect();
                        tiles.push((group_key, group_rows));
                    }
                    continue;
                }

                let mut regular = Vec::new();
                let mut tasks = Vec::new();
                for item in &group.items {
                    if fold_tasks && item.origin == "task" {
                        tasks.push(item);
                    } else {
                        regular.push(item);
                    }
                }

                for item in regular {
                    if self
                        .reveal
                        .as_ref()
                        .is_some_and(|request| request.ready && request.id == item.id)
                    {
                        reveal_index = Some(row_specs.len());
                    }
                    if auto_scroll.as_deref() == Some(item.id.as_str()) {
                        auto_scroll_index = Some(row_specs.len());
                    }
                    visible_ids.push(item.id.clone());
                    let is_resolved = item.status == "resolved";
                    row_specs.push((
                        ReviewRowKey::Item(item.id.clone()),
                        ReviewRow::Item {
                            item: Box::new(item.clone()),
                            is_resolved,
                            indented: false,
                        },
                    ));
                }

                if !tasks.is_empty() {
                    let open = self.expanded_tasks.contains(&group_key);
                    row_specs.push((
                        ReviewRowKey::TaskFold(group_key.clone()),
                        ReviewRow::TaskFold {
                            group_key: group_key.clone(),
                            count: tasks.len(),
                            open,
                        },
                    ));
                    if open {
                        for item in tasks {
                            if self
                                .reveal
                                .as_ref()
                                .is_some_and(|request| request.ready && request.id == item.id)
                            {
                                reveal_index = Some(row_specs.len());
                            }
                            if auto_scroll.as_deref() == Some(item.id.as_str()) {
                                auto_scroll_index = Some(row_specs.len());
                            }
                            visible_ids.push(item.id.clone());
                            let is_resolved = item.status == "resolved";
                            row_specs.push((
                                ReviewRowKey::Item(item.id.clone()),
                                ReviewRow::Item {
                                    item: Box::new(item.clone()),
                                    is_resolved,
                                    indented: true,
                                },
                            ));
                        }
                    }
                }
                if self.columns > 1 {
                    if reveal_index.take().is_some() {
                        reveal_tile = Some(start + tiles.len() / self.columns);
                    }
                    if auto_scroll_index.take().is_some() {
                        auto_scroll_tile = Some(start + tiles.len() / self.columns);
                    }
                    let group_rows: Vec<ReviewRow> =
                        row_specs.drain(start..).map(|(_, r)| r).collect();
                    tiles.push((group_key, group_rows));
                }
            }
        }
        if self.columns > 1 {
            let mut tiles = tiles.into_iter();
            loop {
                let chunk: Vec<(String, Vec<ReviewRow>)> =
                    tiles.by_ref().take(self.columns).collect();
                if chunk.is_empty() {
                    break;
                }
                let (tile_keys, groups): (Vec<String>, Vec<Vec<ReviewRow>>) =
                    chunk.into_iter().unzip();
                row_specs.push((
                    ReviewRowKey::TileRow(tile_keys.clone()),
                    ReviewRow::TileRow {
                        columns: self.columns,
                        keys: tile_keys,
                        groups,
                    },
                ));
            }
        }

        let next_keys: Vec<ReviewRowKey> = row_specs.iter().map(|(k, _)| k.clone()).collect();
        let left_at = self.row_left_at(&next_keys);
        if self.list_keys != next_keys || self.list.item_count() != row_specs.len() {
            let mut top = self.list.logical_scroll_top();
            if let Some(prev_key) = self.list_keys.get(top.item_ix)
                && let Some(ix) = row_of(&next_keys, prev_key)
            {
                top.item_ix = ix;
            }
            top.item_ix = top.item_ix.min(row_specs.len().saturating_sub(1));
            if self.list_columns != self.columns
                && let Some(held) = self.held_in_place(&next_keys, &row_specs, rail.card_gap)
            {
                top = held;
            }
            self.list.reset(row_specs.len());
            self.list.scroll_to(top);
            self.list_keys = next_keys;
            self.phone.rows_moved();
        }
        self.hold_written_row(cx);
        self.list_columns = self.columns;
        self.list_subject = self.sheet_id.clone();
        let composer_due = std::mem::take(&mut self.composer_due);
        if composer_due && self.floating_composer.is_some() {
            self.list.scroll_to(ListOffset::default());
        } else if let Some(index) = reveal_index.or(reveal_tile).or(left_at) {
            self.list.scroll_to(ListOffset {
                item_ix: index,
                offset_in_item: px(0.0),
            });
        } else if let Some(index) = auto_scroll_index.or(auto_scroll_tile) {
            self.list.scroll_to_reveal_item(index);
        }
        self.follow_opening(&row_specs);

        let list_el = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .child({
                let row_specs = Rc::new(row_specs);
                let total_rows = row_specs.len();
                let list_view = cx.weak_entity();
                let pad_x = rail.pad_x;
                let card_gap = rail.card_gap;
                let end_pad = rail.section_gap + 2.0;
                let writing = theme.touch() && self.editing_id().is_some();
                div()
                    .id(ElementId::Name(format!("{}-list", self.id).into()))
                    .debug_selector(|| format!("{}-list", self.id))
                    .flex_1()
                    .min_h_0()
                    .size_full()
                    .when(writing, |el| {
                        el.on_click(|_, window, cx| phone::written(window, cx))
                    })
                    .child(
                        list(self.list.clone(), move |ix, window, cx| {
                            let pb = if ix + 1 == total_rows {
                                end_pad
                            } else {
                                card_gap
                            };
                            let el = list_view
                                .upgrade()
                                .map(|entity| {
                                    entity.update(cx, |this, cx| {
                                        this.render_review_row(&row_specs[ix].1, window, cx)
                                    })
                                })
                                .unwrap_or_else(|| div().into_any_element());
                            div()
                                .w_full()
                                .px(px(pad_x))
                                .pb(px(pb))
                                .child(el)
                                .into_any_element()
                        })
                        .size_full(),
                    )
            })
            .into_any_element();
        (list_el, visible_ids)
    }
}

impl gpui::Focusable for ReviewView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ReviewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self
            .reveal
            .as_ref()
            .is_some_and(|request| request.reply.is_canceled())
        {
            self.reveal = None;
        }
        self.begin_frame(window, cx);
        let theme = Theme::of(window, cx);
        let (content, nav_ids): (AnyElement, Vec<String>) = if self.is_filled {
            let (list_el, nav_ids) = self.build_list_content(&theme, cx);
            let sheet = self.render_side_sheet(window, cx);
            (with_side_sheet(list_el, sheet), nav_ids)
        } else if self.phone.paged {
            self.settle_motion(&theme, window);
            self.phone_pages(window, cx)
        } else {
            self.settle_motion(&theme, window);
            self.build_list_content(&theme, cx)
        };
        let content = self.phone_turned(content, window);
        self.frame(content, nav_ids, window, cx)
            .children(self.phone_filters(window, cx))
    }
}

impl ReviewView {
    /// Comment cards a host lays out itself (2026-12-17: a material page's
    /// column of its comments), with all a card does here: editing in
    /// place, the source card and its actions, the keyboard, the dialogs
    /// they open. `build` draws the cards with [`ReviewView::render_card`]
    /// and gives the ids in the order ↑↓ walk them.
    pub fn host(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> (AnyElement, Vec<String>),
    ) -> AnyElement {
        self.begin_frame(window, cx);
        let theme = Theme::of(window, cx);
        self.settle_motion(&theme, window);
        let (content, nav_ids) = build(self, window, cx);
        self.frame(content, nav_ids, window, cx).into_any_element()
    }

    fn begin_frame(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = anim::now();
        self.checks.retain(|_, t| !t.settled(now));
        let column = f32::from(self.list.viewport_bounds().size.height);
        if column > 0.0 {
            self.column = column;
        }
        self.sync_sheet_editor_chrome(window, cx);
        if !cx.has_active_drag() && self.resize_anchor.as_ref().is_some_and(|a| a.dragging) {
            self.resize_anchor = None;
        }
    }

    /// Cards opening and closing in place: the settled ones stop, the
    /// moving ones ask for the next frame.
    fn settle_motion(&mut self, theme: &Theme, window: &mut Window) {
        let now = anim::now();
        if theme.reduce_motion {
            self.expanding.clear();
            self.collapsing.clear();
        } else {
            self.expanding.retain(|_, tw| !tw.settled(now));
            self.collapsing.retain(|_, c| !c.anim.settled(now));
        }
        if let Some((id, left)) = &mut self.opening
            && !self.expanding.contains_key(id)
        {
            *left -= 1;
            if *left == 0 {
                self.opening = None;
            }
        }
        let moving =
            !self.expanding.is_empty() || !self.collapsing.is_empty() || self.opening.is_some();
        anim::keep_going(moving, window);
    }

    /// Around the cards: the dialogs, resizing a card, and the keys.
    fn frame(
        &mut self,
        content: AnyElement,
        nav_ids: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let entity = cx.entity();

        let retarget_dialog = self.retarget_for.clone().and_then(|cid| {
            let entries = self.v3.as_ref()?.snapshot.live_entries.clone();
            let e_close = entity.clone();
            let e_unbind = entity.clone();
            let cid_unbind = cid.clone();
            let list_id = ElementId::Name(format!("{}-retarget-list", self.id).into());
            let mut list_box = dr_ui::components::scroll_within(list_id, 260.0, window, cx)
                .flex()
                .flex_col()
                .gap(px(4.0));
            for (eid, etitle) in entries {
                let e_pick = entity.clone();
                let cid_pick = cid.clone();
                let label = if etitle.trim().is_empty() {
                    self.i18n.t(keys::k4_book::UNTITLED_ENTRY).to_owned()
                } else {
                    etitle
                };
                list_box = list_box.child(
                    div()
                        .id(ElementId::Name(
                            format!("{}-retarget-{eid}", self.id).into(),
                        ))
                        .px(px(8.0))
                        .py(px(if theme.touch() { 10.0 } else { 5.0 }))
                        .rounded(px(radius::SM))
                        .cursor_pointer()
                        .hover(move |st| st.bg(p.wash_hover()))
                        .font_role(Role::Ui)
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(1).solid())
                        .child(label)
                        .on_click(move |_, _, cx| {
                            e_pick.update(cx, |this, cx| {
                                this.retarget_comment(&cid_pick, Some(eid.clone()), cx);
                            });
                        }),
                );
            }
            Some(
                Dialog::new(
                    ElementId::Name(format!("{}-retarget-dlg", self.id).into()),
                    self.i18n.t(keys::v3_review::RETARGET).to_owned(),
                )
                .width(340.0)
                .body(list_box)
                .action(
                    Button::new(
                        ElementId::Name(format!("{}-retarget-unbind", self.id).into()),
                        self.i18n.t(keys::v3_review::UNBIND_TARGET).to_owned(),
                    )
                    .text()
                    .small()
                    .on_click(move |_, _, cx| {
                        e_unbind.update(cx, |this, cx| {
                            this.retarget_comment(&cid_unbind, None, cx);
                        });
                    }),
                )
                .action(
                    Button::new(
                        ElementId::Name(format!("{}-retarget-close", self.id).into()),
                        self.i18n.t(keys::common::CANCEL).to_owned(),
                    )
                    .small()
                    .on_click(move |_, _, cx| {
                        e_close.update(cx, |this, cx| {
                            this.retarget_for = None;
                            cx.notify();
                        });
                    }),
                )
                .on_close({
                    let e = entity.clone();
                    move |_, cx| {
                        e.update(cx, |this, cx| {
                            this.retarget_for = None;
                            cx.notify();
                        });
                    }
                })
                .into_any_element(),
            )
        });

        let snapshot_dialog = self.snapshot_modal.as_ref().and_then(|modal| {
            let item = self.v3.as_ref()?.snapshot.item(&modal.id)?;
            let snaps = item.comment.snapshots.clone();
            let orig = self.original_of(&modal.id).cloned();
            let count = snaps.len().max(usize::from(orig.is_some()));
            let title = self
                .i18n
                .fmt(keys::comment_rail::snapshot::TITLE, &[("count", &count)]);
            let empty_blk = self
                .i18n
                .t(keys::comment_rail::snapshot::EMPTY_BLOCK)
                .to_owned();
            let snap_id = ElementId::Name(format!("{}-snap-scroll", self.id).into());
            let mut body_col = dr_ui::components::scroll_within(snap_id, 320.0, window, cx)
                .flex()
                .flex_col()
                .gap(px(8.0));
            if snaps.is_empty() {
                if let Some(o) = orig {
                    body_col = body_col.child(
                        div()
                            .font_role(Role::Prose)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.ink(1).solid())
                            .child(dr_ui::text::wrapped(o.text)),
                    );
                }
            } else {
                for snap in snaps {
                    let txt = if snap.text.trim().is_empty() {
                        empty_blk.clone()
                    } else {
                        snap.text
                    };
                    body_col = body_col.child(
                        div()
                            .p(px(8.0))
                            .rounded(px(radius::SM))
                            .bg(p.page.solid())
                            .border(px(surface::HAIRLINE))
                            .border_color(p.hairline())
                            .font_role(Role::Prose)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.ink(1).solid())
                            .child(dr_ui::text::wrapped(txt)),
                    );
                }
            }
            let e_close = entity.clone();
            let e_dismiss = entity.clone();
            let dialog = Dialog::new(
                ElementId::Name(format!("{}-snap-dlg", self.id).into()),
                title,
            )
            .width(440.0)
            .body(body_col)
            .action(
                Button::new(
                    ElementId::Name(format!("{}-snap-close", self.id).into()),
                    self.i18n.t(keys::comment_rail::actions::CLOSE).to_owned(),
                )
                .primary()
                .small()
                .on_click(move |_, window, cx| {
                    e_close.update(cx, |this, cx| this.close_snapshot_modal(window, cx));
                }),
            )
            .on_close(move |window, cx| {
                e_dismiss.update(cx, |this, cx| this.close_snapshot_modal(window, cx));
            });
            Some(
                div()
                    .absolute()
                    .track_focus(&modal.focus)
                    .key_context(hover_card::KEY_CONTEXT)
                    .on_action(cx.listener(|this, _: &hover_card::Close, window, cx| {
                        this.close_snapshot_modal(window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &hover_card::Confirm, window, cx| {
                        this.close_snapshot_modal(window, cx)
                    }))
                    .child(dialog)
                    .into_any_element(),
            )
        });

        let width_probe_view = cx.weak_entity();
        let width_probe = canvas(
            move |bounds, _, cx| {
                let w = f32::from(bounds.size.width);
                if w > 0.0
                    && let Some(v) = width_probe_view.upgrade()
                {
                    let (prev_total, prev_eff, next_eff, is_filled, cols) = {
                        let rv = v.read(cx);
                        let prev = rv.panel_width.get();
                        (
                            prev,
                            rv.effective_list_width(prev),
                            rv.effective_list_width(w),
                            rv.is_filled,
                            rv.columns,
                        )
                    };
                    if (prev_total - w).abs() > 1.0 {
                        v.read(cx).panel_width.set(w);
                        let crossed = (prev_eff < 260.0) != (next_eff < 260.0);
                        let cols_changed = is_filled && fill_columns(Some(next_eff)) != cols;
                        if crossed || cols_changed {
                            cx.defer(move |cx| {
                                v.update(cx, |this, cx| {
                                    if this.is_filled {
                                        let total = this.panel_width.get();
                                        this.columns =
                                            fill_columns(Some(this.effective_list_width(total)));
                                    }
                                    cx.notify();
                                });
                            });
                        }
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full();

        if self.agent_flyout.as_ref().is_some_and(|f| f.force_closed) {
            let e_clear = entity.clone();
            window.defer(cx, move |_, cx| {
                e_clear.update(cx, |this, cx| {
                    if this.agent_flyout.as_ref().is_some_and(|f| f.force_closed) {
                        this.agent_flyout = None;
                        cx.notify();
                    }
                });
            });
        }

        div()
            .relative()
            .track_focus(&self.focus)
            .size_full()
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.resize_anchor.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<CardResizeDrag>, _, cx| {
                    let drag = event.drag(cx);
                    let (next_h, min_h, max_h) = if let Some(anchor) = &mut this.resize_anchor
                        && anchor.id == drag.id
                    {
                        anchor.dragging = true;
                        (
                            anchor.start_h + (f32::from(event.event.position.y) - anchor.start_y),
                            anchor.min_h,
                            anchor.max_h,
                        )
                    } else if let Some(bounds) = this.card_bounds.borrow().get(&drag.id).copied() {
                        let start_h = f32::from(bounds.size.height);
                        let (min_h, max_h) = this
                            .collapsed_height_bounds(&drag.id)
                            .unwrap_or((MIN_COLLAPSED_CARD_H.min(start_h), start_h));
                        (
                            f32::from(event.event.position.y - bounds.top()),
                            min_h,
                            max_h,
                        )
                    } else {
                        return;
                    };
                    let clamped = next_h.clamp(min_h, max_h);
                    if this
                        .custom_card_heights
                        .get(&drag.id)
                        .is_none_or(|prev| (*prev - clamped).abs() > 0.5)
                    {
                        this.custom_card_heights.insert(drag.id.clone(), clamped);
                        cx.notify();
                    }
                }),
            )
            .child(width_probe)
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                match e.keystroke.key.as_str() {
                    // From the list itself, Tab goes onto its cards.
                    "tab" if this.focus.is_focused(window) => {
                        if e.keystroke.modifiers.shift {
                            window.focus_prev(cx);
                        } else {
                            window.focus_next(cx);
                        }
                        this.select_focused_card(window, cx);
                        cx.stop_propagation();
                    }
                    "escape" => {
                        if this.retarget_for.take().is_some()
                            || this.floating_composer.take().is_some()
                            || this.toolbar_menu_open
                        {
                            this.toolbar_menu_open = false;
                            cx.stop_propagation();
                            cx.notify();
                        } else if this.dismiss_sheet(cx) {
                            cx.stop_propagation();
                        } else if this.selected_id.take().is_some() {
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                    "down"
                        if !nav_ids.is_empty() && (this.is_filled || this.sheet_id.is_none()) =>
                    {
                        let next = match this
                            .selected_id
                            .as_deref()
                            .and_then(|cur| nav_ids.iter().position(|id| id == cur))
                        {
                            Some(i) => (i + 1).min(nav_ids.len() - 1),
                            None => 0,
                        };
                        let next_id = nav_ids[next].clone();
                        this.keyboard_follows(&next_id, window, cx);
                        this.selected_id = Some(next_id.clone());
                        this.auto_scroll_id = Some(next_id);
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "up" if !nav_ids.is_empty() && (this.is_filled || this.sheet_id.is_none()) => {
                        let prev = match this
                            .selected_id
                            .as_deref()
                            .and_then(|cur| nav_ids.iter().position(|id| id == cur))
                        {
                            Some(i) => i.saturating_sub(1),
                            None => nav_ids.len() - 1,
                        };
                        let prev_id = nav_ids[prev].clone();
                        this.keyboard_follows(&prev_id, window, cx);
                        this.selected_id = Some(prev_id.clone());
                        this.auto_scroll_id = Some(prev_id);
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "enter" if this.is_filled || this.sheet_id.is_none() => {
                        if let Some(cur) = this.selected_id.clone() {
                            this.jump(&cur, window, cx);
                            cx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }))
            .child(content)
            .children(retarget_dialog)
            .children(snapshot_dialog)
    }
}

fn place_rank(place: &Place) -> u8 {
    match place {
        Place::V3(_) => 0,
        Place::Gone => 1,
        Place::Floating => 2,
    }
}

fn sort_group_items(
    items: &mut [CommentInfo],
    sort: SortOrder,
    snapshot: Option<&crate::v3::Snapshot>,
) {
    items.sort_by(|a, b| match sort {
        SortOrder::Position => {
            let pa = snapshot
                .and_then(|s| s.item(&a.id))
                .and_then(|i| i.prose_order)
                .unwrap_or(usize::MAX);
            let pb = snapshot
                .and_then(|s| s.item(&b.id))
                .and_then(|i| i.prose_order)
                .unwrap_or(usize::MAX);
            pa.cmp(&pb)
                .then_with(|| b.created_at.cmp(&a.created_at))
                .then_with(|| b.id.cmp(&a.id))
        }
        SortOrder::Newest => b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)),
        SortOrder::Oldest => a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)),
        SortOrder::Updated => modified(b).cmp(&modified(a)).then(b.id.cmp(&a.id)),
    });
}

/// When a comment last changed: its `updated_at`, or its creation for one
/// written before comments kept the time (`loro-schema.md`).
fn modified(c: &CommentInfo) -> Option<i64> {
    c.updated_at.or(c.created_at)
}

fn card_matches_scope(card: &CommentInfo, scope: &crate::v3::Target) -> bool {
    let Some(target) = &card.target else {
        return false;
    };
    match scope {
        crate::v3::Target::Entry { id, module } => {
            target.kind == "entry"
                && target.id == *id
                && (module.is_none() || *module == card.module)
        }
        crate::v3::Target::Material(id) => {
            matches!(target.kind.as_str(), "asset" | "material") && target.id == *id
        }
    }
}

fn preserved_draft_place(state: &crate::v3_panel::State, card: &CommentInfo) -> Place {
    if let Some(target) = &card.target {
        if target.kind == "entry"
            && state
                .snapshot
                .live_entries
                .iter()
                .any(|(id, _)| id == &target.id)
        {
            return Place::V3(crate::v3::Target::Entry {
                id: target.id.clone(),
                module: None,
            });
        }
        if matches!(target.kind.as_str(), "asset" | "material") {
            return Place::V3(crate::v3::Target::Material(target.id.clone()));
        }
        return Place::Gone;
    }
    Place::Floating
}

fn insert_card_into_groups(
    groups: &mut Vec<Group>,
    place: Place,
    card: CommentInfo,
    sort: SortOrder,
    snapshot: Option<&crate::v3::Snapshot>,
) {
    if let Some(existing) = groups.iter_mut().find(|g| g.place == place) {
        if !existing.items.iter().any(|x| x.id == card.id) {
            existing.items.push(card);
            sort_group_items(&mut existing.items, sort, snapshot);
        }
    } else {
        groups.push(Group {
            place,
            items: vec![card],
        });
        groups.sort_by_key(|g| place_rank(&g.place));
    }
}

fn merge_all_groups(open: &[Group], resolved: &[Group]) -> Vec<Group> {
    let mut out: Vec<Group> = open.to_vec();
    for g in resolved {
        if let Some(existing) = out.iter_mut().find(|e| e.place == g.place) {
            existing.items.extend(g.items.iter().cloned());
        } else {
            out.push(g.clone());
        }
    }
    out.sort_by_key(|g| place_rank(&g.place));
    out
}

fn merge_groups_with_pinned(
    primary: &[Group],
    other: &[Group],
    pinned: &[&str],
    sort: SortOrder,
    snapshot: Option<&crate::v3::Snapshot>,
) -> Vec<Group> {
    let mut out: Vec<Group> = primary.to_vec();
    for g in other {
        let moving: Vec<CommentInfo> = g
            .items
            .iter()
            .filter(|i| pinned.contains(&i.id.as_str()))
            .cloned()
            .collect();
        if moving.is_empty() {
            continue;
        }
        if let Some(existing) = out.iter_mut().find(|e| e.place == g.place) {
            let mut added = false;
            for item in moving {
                if !existing.items.iter().any(|x| x.id == item.id) {
                    existing.items.push(item);
                    added = true;
                }
            }
            if added {
                sort_group_items(&mut existing.items, sort, snapshot);
            }
        } else {
            out.push(Group {
                place: g.place.clone(),
                items: moving,
            });
        }
    }
    out.sort_by_key(|g| place_rank(&g.place));
    out
}

/// The time a check stroke takes, for tests.
pub const CHECK_DRAW: Duration = motion::sand::DRAW;

#[derive(Clone)]
pub(crate) struct Source {
    pub(crate) title: SharedString,
    pub(crate) where_label: Option<SharedString>,
    pub(crate) mark: Option<sand::Kind>,
    pub(crate) quote: Option<SharedString>,
}

/// The rows of a comment's source card, by id: the keyboard's (Shift+F10).
const ROW_EDIT: &str = "edit";
const ROW_VIEW_ORIGINAL: &str = "view-original";
const ROW_RETARGET: &str = "retarget";
const ROW_UNBIND: &str = "unbind";
const ROW_EXPAND: &str = "expand";
const ROW_STATUS: &str = "status";
const ROW_HAND_TO_AGENT: &str = "hand-to-agent";
const ROW_OPEN_CONVERSATION: &str = "open-conversation";
const ROW_DELETE: &str = "delete";

#[derive(Clone)]
struct Labels {
    edit: SharedString,
    expand: SharedString,
    status: SharedString,
    hand_to_agent: SharedString,
    open_conversation: SharedString,
    delete: SharedString,
    changed: SharedString,
    retarget: SharedString,
    unbind_target: SharedString,
    view_original: SharedString,
}

type SubFlyoutState = (
    Entity<TextArea>,
    Option<Instant>,
    Option<Bounds<Pixels>>,
    Option<Bounds<Pixels>>,
    Option<Bounds<Pixels>>,
    bool,
);

#[allow(clippy::too_many_arguments)]
fn source_card(
    id: &str,
    source: &Source,
    original: Option<&Original>,
    labels: &Labels,
    view: Entity<ReviewView>,
    comment: String,
    is_task: bool,
    is_marker: bool,
    has_target: bool,
    has_snapshots: bool,
    done: bool,
    has_conversation: bool,
    readonly: bool,
    opens: Option<bool>,
    review_bounds: Option<Bounds<Pixels>>,
    sub_state: Option<SubFlyoutState>,
    keys: Option<Entity<CardKeys>>,
    window: &mut Window,
    cx: &mut gpui::App,
) -> AnyElement {
    let rid = |part: &str| ElementId::Name(format!("{id}-{part}").into());
    // The rows the keyboard walks, in order (a card the keyboard opened).
    // A phone's card has the words in it already, and it goes to them by a
    // tap: no row of its own.
    let phone = dr_ui::touch::is_phone(cx);
    let has_original = !phone && !is_marker && (has_snapshots || original.is_some());
    let rows: Vec<&'static str> = if readonly {
        Vec::new()
    } else {
        [
            (ROW_EDIT, !is_task),
            (ROW_VIEW_ORIGINAL, has_original),
            (ROW_RETARGET, !is_task),
            (ROW_UNBIND, !is_task && has_target),
            (ROW_EXPAND, opens.is_some()),
            (ROW_STATUS, true),
            (ROW_HAND_TO_AGENT, true),
            (ROW_OPEN_CONVERSATION, has_conversation),
            (ROW_DELETE, !is_task),
        ]
        .into_iter()
        .filter_map(|(row, shown)| shown.then_some(row))
        .collect()
    };
    if let Some(keys) = &keys {
        let stops = rows
            .iter()
            .map(|r| (SharedString::from(*r), true))
            .collect();
        keys.update(cx, |k, _| k.set_rows(stops));
    }
    let keyed = |action: CardAction, row: &str| match (&keys, rows.iter().position(|r| *r == row)) {
        (Some(keys), Some(index)) => action.keys(keys, index),
        _ => action,
    };
    let hand_keyed = keys
        .as_ref()
        .is_some_and(|k| k.read(cx).at_id().as_deref() == Some(ROW_HAND_TO_AGENT));
    let mut body = CardBody::new(rid("body"), source.title.clone());
    if let Some(mark) = source.mark {
        body = body.mark(mark, None);
    }
    if let Some(where_label) = &source.where_label {
        body = body.meta(div().child(where_label.clone()));
    }
    match (original, &source.quote) {
        (Some(original), _) => {
            let note = (original.changed == Some(true)).then(|| labels.changed.clone());
            body = body.quote(original.text.clone(), note);
        }
        (None, Some(quote)) => body = body.quote(quote.clone(), None),
        _ => {}
    }
    if readonly {
        return body.into_any_element();
    }

    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let s = theme.scale;

    let mut top_actions: Vec<AnyElement> = Vec::new();
    if !is_task {
        let (v1, c1) = (view.clone(), comment.clone());
        top_actions.push(
            keyed(
                CardAction::new(rid("edit"), Icon::Edit, labels.edit.clone()),
                ROW_EDIT,
            )
            .on_click(move |_, window, cx| v1.update(cx, |v, cx| v.open_sheet(&c1, window, cx)))
            .into_any_element(),
        );
    }
    if has_original {
        let (vo, co) = (view.clone(), comment.clone());
        top_actions.push(
            keyed(
                CardAction::new(
                    rid("view-orig"),
                    Icon::OpenBook,
                    labels.view_original.clone(),
                ),
                ROW_VIEW_ORIGINAL,
            )
            .on_click(move |_, window, cx| {
                vo.update(cx, |v, cx| v.open_snapshot_modal(&co, window, cx))
            })
            .into_any_element(),
        );
    }
    if !is_task {
        let (vr, cr) = (view.clone(), comment.clone());
        top_actions.push(
            keyed(
                CardAction::new(rid("retarget"), Icon::KnotLinks, labels.retarget.clone()),
                ROW_RETARGET,
            )
            .on_click(move |_, _, cx| {
                vr.update(cx, |v, cx| {
                    v.retarget_for = Some(cr.clone());
                    cx.notify();
                })
            })
            .into_any_element(),
        );
        if has_target {
            let (vu, cu) = (view.clone(), comment.clone());
            top_actions.push(
                keyed(
                    CardAction::new(rid("unbind"), Icon::Close, labels.unbind_target.clone()),
                    ROW_UNBIND,
                )
                .on_click(move |_, _, cx| vu.update(cx, |v, cx| v.retarget_comment(&cu, None, cx)))
                .into_any_element(),
            );
        }
    }
    if !top_actions.is_empty() {
        body = body.section(top_actions);
    }

    let (v2, c2) = (view.clone(), comment.clone());
    let hop_started = sub_state.as_ref().and_then(|st| st.1);
    let hand_active = sub_state.as_ref().is_some_and(|st| st.5) || hand_keyed;
    let note_field = sub_state.as_ref().map(|st| st.0.clone());

    let (v_hover, c_hover) = (view.clone(), comment.clone());
    let (v_click, c_click, f_click) = (view.clone(), comment.clone(), note_field.clone());
    let row_probe_view = view.downgrade();
    let row_probe_cid = comment.clone();

    let hand_row = div()
        .id(rid("hand-agent-wrap"))
        .debug_selector(|| "review-hover-hand-agent".into())
        .w_full()
        .on_hover(move |on, window, cx| {
            if *on {
                v_hover.update(cx, |rv, cx| {
                    rv.enter_agent_row(&c_hover, review_bounds, window, cx);
                });
            } else {
                v_hover.update(cx, |rv, cx| {
                    rv.leave_agent_part(&c_hover, false, window, cx);
                });
            }
        })
        .child(
            glass::glass_box(
                rid("hand-agent"),
                Kind::Hidden,
                Mode::default(),
                hand_active,
                Spec::new(Tone::Clear, radius::MENU_ROW).rim(3.0),
                window,
                cx,
            )
            .relative()
            .mx(px(menu_tokens::HOVER_CARD_PAD - 8.0))
            .px(px(8.0))
            .py(px(4.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .rounded(px(radius::MENU_ROW))
            .font_role(Role::Ui)
            .type_px(s.secondary, s.line_body)
            .text_color(if hand_active { p.ink(1) } else { p.ink(2) }.solid())
            .cursor_pointer()
            .role(gpui::Role::MenuItem)
            .aria_label(labels.hand_to_agent.clone())
            .child(
                canvas(
                    move |b, _, cx| {
                        if let Some(v) = row_probe_view.upgrade() {
                            let mut notify = false;
                            v.update(cx, |rv, _| {
                                if let Some(f) = &mut rv.agent_flyout
                                    && f.comment_id == row_probe_cid
                                {
                                    notify = f.row_bounds.is_none();
                                    f.row_bounds = Some(b);
                                }
                            });
                            if notify {
                                cx.defer(move |cx| {
                                    v.update(cx, |_, cx| cx.notify());
                                });
                            }
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(sand::shikigami_hop_icon(
                menu_tokens::ICON,
                if hand_active { p.ink(1) } else { p.ink(2) }.solid(),
                hop_started,
                theme.reduce_motion,
                window,
            ))
            .child(div().flex_1().min_w_0().child(labels.hand_to_agent.clone()))
            .child(sand::icon(Icon::ChevronRight, 12.0, p.ink(3).solid()))
            .on_click(move |_, _, cx| {
                let extra = f_click
                    .as_ref()
                    .map(|f| f.read(cx).text())
                    .unwrap_or_default();
                v_click.update(cx, |rv, cx| rv.hand_to_agent(&c_click, extra, cx));
            }),
        )
        .into_any_element();

    // A finger has no pointer to rest on the row: it hands the comment over
    // at once, without the note beside it.
    let hand_row = if phone {
        let (view, comment) = (view.clone(), comment.clone());
        CardAction::new(
            rid("hand-agent"),
            Icon::Shikigami,
            labels.hand_to_agent.clone(),
        )
        .on_click(move |_, _, cx| {
            view.update(cx, |rv, cx| rv.hand_to_agent(&comment, String::new(), cx));
        })
        .into_any_element()
    } else {
        hand_row
    };

    let mut middle_rows: Vec<AnyElement> = Vec::new();
    if let Some(open) = opens {
        let (view, comment) = (view.clone(), comment.clone());
        let icon = if open {
            Icon::ChevronUp
        } else {
            Icon::ChevronDown
        };
        let row = keyed(
            CardAction::new(rid("expand"), icon, labels.expand.clone()),
            ROW_EXPAND,
        )
        .on_click(move |_, window, cx| {
            view.update(cx, |v, cx| v.toggle_card_expand(&comment, window, cx))
        });
        middle_rows.push(
            div()
                .debug_selector(|| "review-hover-expand".into())
                .child(row)
                .into_any_element(),
        );
    }
    middle_rows.extend([
        keyed(
            CardAction::new(
                rid("status"),
                if done { Icon::Rotate } else { Icon::Check },
                labels.status.clone(),
            ),
            ROW_STATUS,
        )
        .on_click(move |_, _, cx| v2.update(cx, |v, cx| v.set_done(&c2, !done, cx)))
        .into_any_element(),
        hand_row,
    ]);
    if has_conversation {
        let (v_open, c_open) = (view.clone(), comment.clone());
        middle_rows.push(
            keyed(
                CardAction::new(
                    rid("open-conversation"),
                    Icon::ArrowOut,
                    labels.open_conversation.clone(),
                ),
                ROW_OPEN_CONVERSATION,
            )
            .on_click(move |_, window, cx| {
                v_open.update(cx, |v, cx| v.open_agent_conversation(&c_open, window, cx))
            })
            .into_any_element(),
        );
    }
    body = body.section(middle_rows);

    if !is_task {
        let (v4, c4) = (view.clone(), comment.clone());
        body = body.section(vec![
            div()
                .debug_selector(|| "review-hover-delete".into())
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .child(
                    keyed(
                        CardAction::new(rid("delete"), Icon::Trash, labels.delete.clone()),
                        ROW_DELETE,
                    )
                    .danger()
                    .on_click(move |_, _, cx| v4.update(cx, |v, cx| v.delete(&c4, cx))),
                )
                .into_any_element(),
        ]);
    }

    let card_probe_view = view.downgrade();
    let card_probe_cid = comment.clone();
    let sub_overlay = sub_state.and_then(|(field, _, card_b, row_b, rev_b, show_box)| {
        if !show_box {
            return None;
        }
        let anchor_card = card_b.or(row_b)?;
        let row_top = row_b
            .map(|r| f32::from(r.top()))
            .unwrap_or(f32::from(anchor_card.top()));
        let sub_w = menu_tokens::HOVER_CARD_WIDTH;
        let gap = menu_tokens::HOVER_CARD_GAP;
        let ww = f32::from(window.viewport_size().width);
        let card_left = f32::from(anchor_card.left());
        let card_right = f32::from(anchor_card.right());
        let opened_left = rev_b
            .map(|rb| card_left < f32::from(rb.left()))
            .unwrap_or(card_right + gap + sub_w > ww - overlay::MARGIN);
        let x = if opened_left {
            if card_left - gap - sub_w >= overlay::MARGIN {
                card_left - gap - sub_w
            } else {
                card_right + gap
            }
        } else if card_right + gap + sub_w <= ww - overlay::MARGIN {
            card_right + gap
        } else {
            card_left - gap - sub_w
        };
        let y = (row_top - 10.0).max(overlay::MARGIN);
        let (v_box, c_box) = (view.clone(), comment.clone());
        Some(
            overlay::float(
                OverlayPlace::Point(point(px(x), px(y))),
                Layer::Popover,
                glass::surface(
                    Ground::flat(p.desk),
                    div()
                        .id(rid("agent-sub-box"))
                        .debug_selector(|| "review-agent-sub-box".into())
                        .relative()
                        .w(px(sub_w))
                        .rounded(px(radius::SHEET))
                        .shadow(float_shadow(p))
                        .occlude()
                        .child(slab_edge(p, radius::SHEET))
                        .on_hover(move |on, window, cx| {
                            v_box.update(cx, |rv, cx| {
                                if *on {
                                    if let Some(f) = &mut rv.agent_flyout
                                        && f.comment_id == c_box
                                    {
                                        f.over_box = true;
                                        f.grace = None;
                                    }
                                    cx.notify();
                                } else {
                                    rv.leave_agent_part(&c_box, true, window, cx);
                                }
                            });
                        })
                        .child({
                            let field_focus = field.clone();
                            div().relative().p(px(12.0)).child(
                                div()
                                    .id(rid("agent-note-box"))
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .min_h(px(64.0))
                                    .rounded(px(radius::MD))
                                    .bg(p.page.solid())
                                    .border(px(surface::HAIRLINE))
                                    .border_color(p.hairline())
                                    .cursor_text()
                                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                        let fh = field_focus.read(cx).focus_handle(cx);
                                        window.focus(&fh, cx);
                                    })
                                    .font_role(Role::Ui)
                                    .type_px(s.secondary, s.line_body)
                                    .text_color(p.ink(1).solid())
                                    .child(field),
                            )
                        }),
                ),
            )
            .into_any_element(),
        )
    });

    div()
        .debug_selector(|| "review-hover-card".into())
        .relative()
        .child(
            canvas(
                move |b, _, cx| {
                    if let Some(v) = card_probe_view.upgrade() {
                        let mut notify = false;
                        v.update(cx, |rv, _| {
                            if let Some(f) = &mut rv.agent_flyout
                                && f.comment_id == card_probe_cid
                            {
                                notify = f.card_bounds.is_none();
                                f.card_bounds = Some(b);
                            }
                        });
                        if notify {
                            cx.defer(move |cx| {
                                v.update(cx, |_, cx| cx.notify());
                            });
                        }
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .child(body)
        .children(sub_overlay)
        .into_any_element()
}

#[cfg(test)]
mod reveal_tests {
    use super::*;
    use dr_testkit::seed::{self, Preset};
    use gpui::{TestAppContext, VisualTestContext, size};
    use serde_json::json;

    fn wait(cx: &mut TestAppContext, view: &Entity<ReviewView>) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.executor().advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
            if view.read_with(cx, |view, _| {
                view.pending.is_none() && view.reveal.is_none()
            }) {
                return;
            }
            assert!(Instant::now() < deadline, "comment reveal did not load");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn visible(view: &ReviewView, id: &str) -> bool {
        let listing = view.listing();
        let groups: Vec<Group> = match view.status_filter {
            StatusFilter::Open => listing.open,
            StatusFilter::Resolved => listing.resolved,
            StatusFilter::All => merge_all_groups(&listing.open, &listing.resolved),
        };
        for g in &groups {
            let gk = g.key();
            for item in &g.items {
                if item.id == id {
                    if item.origin == "task" && view.origin_filter != OriginFilter::Task {
                        return view.expanded_tasks.contains(&gk);
                    }
                    return true;
                }
            }
        }
        false
    }

    struct Frame(Entity<ReviewView>, bool);

    impl Render for Frame {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .when(self.1, |frame| frame.child(self.0.clone()))
        }
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }

    fn painted(cx: &mut VisualTestContext, view: &Entity<ReviewView>) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            draw(cx);
            if view.read_with(cx, |view, _| {
                view.pending.is_none() && view.reveal.is_none()
            }) {
                return;
            }
            assert!(Instant::now() < deadline, "target card was not painted");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn review_fill_fits_310_pixels_per_column_after_the_margins() {
        assert_eq!(super::fill_columns(None), 1);
        for (width, expected) in [
            (0.0, 1),
            (643.0, 1),
            (644.0, 2),
            (953.0, 2),
            (954.0, 3),
            (1264.0, 4),
            (1574.0, 5),
            (1884.0, 6),
            (2700.0, 6),
        ] {
            assert_eq!(super::fill_columns(Some(width)), expected, "width {width}");
        }
    }

    #[gpui::test]
    fn reveal_relaxes_only_filters_hiding_the_target_and_expands_resolved(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().unwrap();
        let ws = Workspace::open_dir(directory.path(), "m31-review-reveal-test").unwrap();
        let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
        let book = seeded.books[0].book_id().to_string();
        let body = seeded.books[0]
            .groups()
            .values()
            .flatten()
            .next()
            .unwrap()
            .clone();
        seeded.write_to(ws.library()).unwrap();
        let chapters = ws
            .call(&Actor::User, "entry.list", json!({"book":book,"all":true}))
            .unwrap();
        let chapter = chapters["output"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["template"] == "tpl-chapter")
            .unwrap()["id"]
            .as_str()
            .unwrap();
        let located = ws
            .call(
                &Actor::User,
                "comment.create",
                json!({
                    "book":book,"body":body,"target":{"kind":"entry","id":chapter}
                }),
            )
            .unwrap()["output"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let floating = ws
            .call(
                &Actor::User,
                "comment.create",
                json!({
                    "book":book,"body":body
                }),
            )
            .unwrap()["output"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let resolved = ws
            .call(
                &Actor::User,
                "comment.create",
                json!({
                    "book":book,"body":body,"target":{"kind":"entry","id":chapter}
                }),
            )
            .unwrap()["output"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        ws.call(
            &Actor::User,
            "comment.update",
            json!({"book":book,"id":resolved,"status":"resolved"}),
        )
        .unwrap();
        cx.update(|cx| crate::init(Some(ws.clone()), cx));
        // The first request arrives before the pane exists in a window.
        let mut first = cx
            .update(|cx| crate::reveal_comment("reveal", &book, &located, cx))
            .unwrap();
        let view = cx.update(|cx| crate::view("reveal", cx)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !view.read_with(cx, |view, _| {
            view.reveal.as_ref().is_some_and(|request| request.ready)
        }) {
            cx.run_until_parked();
            assert!(
                Instant::now() < deadline,
                "reveal did not load before mounting"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            first.try_recv().unwrap(),
            None,
            "loading an unmounted pane must not acknowledge navigation"
        );
        let shown = view.clone();
        let (_, cx) = cx.add_window_view(move |_, _| Frame(shown, true));
        cx.simulate_resize(size(px(360.0), px(280.0)));
        painted(cx, &view);
        assert_eq!(first.try_recv().unwrap(), Some(true));
        for (index, id) in [&located, &floating, &resolved].into_iter().enumerate() {
            view.update(cx, |view, cx| {
                view.v3.as_mut().unwrap().scope = Some(crate::v3::Target::Entry {
                    id: chapter.into(),
                    module: None,
                });
                view.set_origin_filter(
                    if index == 0 {
                        OriginFilter::Agent
                    } else {
                        OriginFilter::Manual
                    },
                    cx,
                );
                view.set_current_only(true, cx);
                view.set_status_filter(StatusFilter::Open, cx);
            });
            assert!(
                !view.read_with(cx, |view, _| visible(view, id)),
                "precondition {index}"
            );
            let mut ack = cx
                .update(|_, cx| crate::reveal_comment("reveal", &book, id, cx))
                .unwrap();
            painted(cx, &view);
            assert_eq!(ack.try_recv().unwrap(), Some(true));
            view.read_with(cx, |view, _| {
                assert!(visible(view, id), "target {index} remains hidden");
                assert_eq!(
                    view.origin_filter,
                    if index == 0 {
                        OriginFilter::All
                    } else {
                        OriginFilter::Manual
                    }
                );
                assert_eq!(view.current_only, index != 1);
                assert_eq!(
                    view.status_filter,
                    if index == 2 {
                        StatusFilter::All
                    } else {
                        StatusFilter::Open
                    }
                );
            });
        }
        let other_book = dr_model::id::BookId::new_v7().to_string();
        let mut switched = cx
            .update(|_, cx| crate::reveal_comment("reveal", &other_book, &floating, cx))
            .unwrap();
        assert!(
            view.read_with(cx, |view, _| view
                .v3
                .as_ref()
                .unwrap()
                .snapshot
                .items
                .is_empty()),
            "reveal book switch clears the old comments immediately"
        );
        painted(cx, &view);
        assert_eq!(switched.try_recv().unwrap(), Some(false));
        cx.update(|_, cx| crate::release(cx));
        ws.close();
    }

    #[gpui::test]
    fn reveal_scrolls_long_floating_and_folded_resolved_cards_before_ack(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().unwrap();
        let ws = Workspace::open_dir(directory.path(), "m31-review-scroll-test").unwrap();
        let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
        let book = seeded.books[0].book_id().to_string();
        let body: String = seeded.books[0]
            .groups()
            .values()
            .flatten()
            .next()
            .unwrap()
            .chars()
            .take(48)
            .collect();
        seeded.write_to(ws.library()).unwrap();
        let chapters = ws
            .call(&Actor::User, "entry.list", json!({"book":book,"all":true}))
            .unwrap();
        let chapter = chapters["output"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["template"] == "tpl-chapter")
            .unwrap()["id"]
            .as_str()
            .unwrap();
        let mut located = String::new();
        for _ in 0..48 {
            located = ws
                .call(
                    &Actor::User,
                    "comment.create",
                    json!({
                        "book":book,"body":body,"target":{"kind":"entry","id":chapter}
                    }),
                )
                .unwrap()["output"]["id"]
                .as_str()
                .unwrap()
                .to_owned();
        }
        let floating = ws
            .call(
                &Actor::User,
                "comment.create",
                json!({"book":book,"body":body}),
            )
            .unwrap()["output"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let resolved = ws
            .call(
                &Actor::User,
                "comment.create",
                json!({"book":book,"body":body}),
            )
            .unwrap()["output"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        ws.call(
            &Actor::User,
            "comment.update",
            json!({"book":book,"id":resolved,"status":"resolved"}),
        )
        .unwrap();
        cx.update(|cx| crate::init(Some(ws.clone()), cx));
        let mut first = cx
            .update(|cx| crate::reveal_comment("long", &book, &located, cx))
            .unwrap();
        let view = cx.update(|cx| crate::view("long", cx)).unwrap();
        let shown = view.clone();
        let (frame, cx) = cx.add_window_view(move |_, _| Frame(shown, true));
        cx.simulate_resize(size(px(360.0), px(320.0)));
        painted(cx, &view);
        assert_eq!(first.try_recv().unwrap(), Some(true));
        for id in [&floating, &resolved] {
            view.update(cx, |view, cx| {
                view.status_filter = StatusFilter::Open;
                view.list.scroll_to(ListOffset::default());
                cx.notify();
            });
            draw(cx);
            let selector = Box::leak(format!("long-comment-{id}").into_boxed_str());
            let viewport = view.read_with(cx, |view, _| view.list.viewport_bounds());
            assert!(view.read_with(cx, |view, _| view.list.item_count()) > 20);
            assert!(
                cx.debug_bounds(selector)
                    .is_none_or(|bounds| bounds.intersect(&viewport).is_empty()),
                "the target must begin outside the painted viewport"
            );
            let mut ack = cx
                .update(|_, cx| crate::reveal_comment("long", &book, id, cx))
                .unwrap();
            assert_eq!(
                ack.try_recv().unwrap(),
                None,
                "queuing a reveal must not complete navigation"
            );
            painted(cx, &view);
            assert_eq!(ack.try_recv().unwrap(), Some(true));
            let bounds = cx.debug_bounds(selector).expect("target card painted");
            let viewport = view.read_with(cx, |view, _| view.list.viewport_bounds());
            assert!(bounds.top() >= viewport.top() - px(1.0));
            assert!(bounds.bottom() <= viewport.bottom() + px(1.0));
            assert!(view.read_with(cx, |view, _| view.list.logical_scroll_top().item_ix) > 0);
        }
        // A retained Review view is hidden while the caller drops its ACK.
        // Cancellation before load must not relax filters.
        view.update(cx, |view, cx| {
            view.status_filter = StatusFilter::Open;
            view.list.scroll_to(ListOffset::default());
            cx.notify();
        });
        draw(cx);
        let before = view.read_with(cx, |view, _| view.list.logical_scroll_top());
        frame.update(cx, |frame, cx| {
            frame.1 = false;
            cx.notify();
        });
        draw(cx);
        cx.update(|_, cx| {
            drop(crate::reveal_comment("long", &book, &resolved, cx));
        });
        painted(cx, &view);
        assert_eq!(
            view.read_with(cx, |view, _| view.status_filter),
            StatusFilter::Open
        );

        // Cancellation after load but before any paint must not replay the
        // old scroll when this retained view is mounted again.
        let canceled = cx
            .update(|_, cx| crate::reveal_comment("long", &book, &floating, cx))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !view.read_with(cx, |view, _| {
            view.reveal.as_ref().is_some_and(|request| request.ready)
        }) {
            draw(cx);
            assert!(Instant::now() < deadline, "hidden reveal did not load");
            std::thread::sleep(Duration::from_millis(2));
        }
        drop(canceled);
        frame.update(cx, |frame, cx| {
            frame.1 = true;
            cx.notify();
        });
        draw(cx);
        assert!(view.read_with(cx, |view, _| view.reveal.is_none()));
        assert_eq!(
            view.read_with(cx, |view, _| view.list.logical_scroll_top()),
            before
        );

        // Dropping an older receiver cannot clear a replacement request.
        let mut fresh = cx.update(|_, cx| {
            let old = crate::reveal_comment("long", &book, &resolved, cx).unwrap();
            let fresh = crate::reveal_comment("long", &book, &floating, cx).unwrap();
            drop(old);
            fresh
        });
        painted(cx, &view);
        assert_eq!(fresh.try_recv().unwrap(), Some(true));
        cx.update(|_, cx| crate::release(cx));
        ws.close();
    }

    #[gpui::test]
    fn reveal_ack_rejects_missing_failed_and_superseded_loads(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().unwrap();
        let ws = Workspace::open_dir(directory.path(), "m31-review-ack-test").unwrap();
        let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
        let book = seeded.books[0].book_id().to_string();
        let body = seeded.books[0]
            .groups()
            .values()
            .flatten()
            .next()
            .unwrap()
            .clone();
        seeded.write_to(ws.library()).unwrap();
        let comment = ws
            .call(
                &Actor::User,
                "comment.create",
                json!({"book":book,"body":body}),
            )
            .unwrap()["output"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        cx.update(|cx| crate::init(Some(ws.clone()), cx));
        let (mut first, mut replaced, view) = cx.update(|cx| {
            let first = crate::reveal_comment("ack", &book, &comment, cx).unwrap();
            let view = crate::view("ack", cx).unwrap();
            let replaced = crate::reveal_comment("ack", &book, &comment, cx).unwrap();
            view.update(cx, |view, cx| {
                view.show_v3(
                    "",
                    None,
                    Locale::En,
                    Platform::current(),
                    Rc::new(|_, _, _| {}),
                    Rc::new(|_| None),
                    cx,
                )
            });
            (first, replaced, view)
        });
        assert!(
            first.try_recv().is_err(),
            "replacement closes the previous ACK"
        );
        assert!(
            replaced.try_recv().is_err(),
            "book change closes the pending ACK"
        );

        ws.call(
            &Actor::User,
            "comment.delete",
            json!({"book":book,"id":comment}),
        )
        .unwrap();
        let mut missing = cx
            .update(|cx| crate::reveal_comment("ack", &book, &comment, cx))
            .unwrap();
        wait(cx, &view);
        assert_eq!(missing.try_recv().unwrap(), Some(false));

        let unavailable = dr_model::id::BookId::new_v7().to_string();
        assert!(
            ws.call(&Actor::User, "comment.list", json!({"book":unavailable}))
                .is_err()
        );
        let mut failed = cx
            .update(|cx| crate::reveal_comment("ack", &unavailable, &comment, cx))
            .unwrap();
        wait(cx, &view);
        assert_eq!(
            failed.try_recv().unwrap(),
            Some(false),
            "failed F3 read is not a reveal"
        );

        let mut dropped = cx.update(|cx| {
            let receiver = crate::reveal_comment("drop", &book, &comment, cx).unwrap();
            crate::release(cx);
            receiver
        });
        cx.run_until_parked();
        assert!(
            dropped.try_recv().is_err(),
            "dropping the view closes its ACK"
        );
        ws.close();
    }
}

#[cfg(test)]
mod v3_write_tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use serde_json::json;
    use std::rc::Rc;

    struct Frame(Entity<ReviewView>);
    impl Render for Frame {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.0.clone())
        }
    }
    fn wait(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.executor().advance_clock(Duration::from_millis(30));
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            if done(cx) {
                return;
            }
            assert!(Instant::now() < deadline, "v3 review write timed out");
            std::thread::sleep(Duration::from_millis(3));
        }
    }
    fn call(lib: &Workspace, name: &str, input: serde_json::Value) -> serde_json::Value {
        lib.call(&Actor::User, name, input).unwrap()["output"].clone()
    }

    #[gpui::test]
    fn partial_writes_preserve_other_fields_hidden_comments_and_failed_drafts(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let lib = Workspace::open_dir(dir.path(), "v3-review").unwrap();
        let seed = dr_testkit::seed::generate_v3(
            dr_testkit::seed::Preset::Tiny,
            dr_testkit::seed::DEFAULT_SEED,
        )
        .unwrap();
        let book = seed.books[0].book_id().to_string();
        let source = seed.books[0]
            .book
            .view()
            .comments()
            .into_iter()
            .find(|c| c.target_module.is_some())
            .unwrap();
        let target = source.target.as_ref().unwrap().id.clone();
        let module = source.target_module.as_ref().unwrap().to_string();
        let body = source.body.text.clone();
        seed.write_to(lib.library()).unwrap();
        let a = call(
            &lib,
            "comment.create",
            json!({"book":book,"target":{"kind":"entry","id":target},"module":module,"body":body}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let b = call(
            &lib,
            "comment.create",
            json!({"book":book,"target":{"kind":"entry","id":target},"module":module,"body":body}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let hidden = call(&lib, "comment.create", json!({"book":book,"body":body}))["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let view = cx.new(|cx| ReviewView::new("v3-writes".into(), Some(lib.clone()), cx));
        let (_, cx) = cx.add_window_view(|_, _| Frame(view.clone()));
        view.update(cx, |v, cx| {
            v.show_v3(
                &book,
                Some(crate::v3::Target::Entry {
                    id: target,
                    module: Some(module),
                }),
                Locale::En,
                Platform::Mac,
                Rc::new(|_, _, _| {}),
                Rc::new(|_| None),
                cx,
            );
            v.set_current_only(true, cx);
        });
        wait(cx, |cx| view.read_with(cx, |v, _| v.loaded));
        assert!(!view.read_with(cx, |v, _| {
            v.listing()
                .open
                .iter()
                .flat_map(|g| &g.items)
                .any(|i| i.id == hidden)
        }));
        cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&a, window, cx)));
        let field = view.read_with(cx, |v, _| v.sheet_editor().unwrap());
        let draft = format!("{body}\n{body}");
        field.update(cx, |f, cx| f.set_text(&draft, cx));
        call(
            &lib,
            "comment.update",
            json!({"book":book,"id":a,"agent_conversation":"conv-elsewhere"}),
        );
        view.update(cx, |v, cx| v.reload(cx));
        wait(cx, |cx| view.read_with(cx, |v, _| v.pending.is_none()));
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), draft);
        view.update(cx, |v, cx| {
            v.flush_sheet_edit(false, cx);
            v.set_done(&b, true, cx);
        });
        wait(cx, |cx| {
            view.read_with(cx, |v, _| {
                v.has_sheet_conflict() && !v.is_writing(&a) && !v.is_writing(&b)
            })
        });
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), draft);
        view.update(cx, |v, cx| v.flush_sheet_edit(true, cx));
        wait(cx, |cx| {
            view.read_with(cx, |v, _| {
                !v.has_in_flight_writes() && !v.has_sheet_conflict() && v.pending.is_none()
            })
        });
        let comments = call(&lib, "comment.list", json!({"book":book}));
        let get = |id: &str| {
            comments
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["id"] == id)
                .unwrap()
        };
        assert_eq!(get(&a)["body"]["text"], draft);
        assert_eq!(get(&a)["agent_conversation"], "conv-elsewhere");
        assert_eq!(get(&b)["status"], "resolved");
        assert_eq!(get(&hidden)["body"]["text"], body);
        let refused = format!("{draft}\n{body}");
        field.update(cx, |f, cx| f.set_text(&refused, cx));
        call(&lib, "comment.delete", json!({"book":book,"id":a}));
        view.update(cx, |v, cx| v.reload(cx));
        wait(cx, |cx| view.read_with(cx, |v, _| v.pending.is_none()));
        assert!(view.read_with(cx, |v, _| v.items.iter().any(|item| item.id == a)));
        view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
        wait(cx, |cx| {
            view.read_with(cx, |v, _| {
                (v.sheet_draft.as_ref())
                    .is_some_and(|d| matches!(d.error, Some(SheetSaveError::Gone(_))))
            })
        });
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), refused);
        assert_eq!(
            view.read_with(cx, |v, _| v.editing_id().map(str::to_owned)),
            Some(a.clone())
        );
        lib.close();
    }

    /// Editing in the detail editor preserves untouched links (`kernel-v5.md` §19),
    /// including a visible manual link and a hidden link to a trashed entry that
    /// returns when the entry is restored.
    #[gpui::test]
    fn an_edit_in_the_composer_keeps_the_links_on_unchanged_words(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let lib = Workspace::open_dir(dir.path(), "v3-review-links").unwrap();
        let seed = dr_testkit::seed::generate_v3(
            dr_testkit::seed::Preset::Tiny,
            dr_testkit::seed::DEFAULT_SEED,
        )
        .unwrap();
        let book = seed.books[0].book_id().to_string();
        let source = seed.books[0]
            .book
            .view()
            .comments()
            .into_iter()
            .find(|c| c.target_module.is_some())
            .unwrap();
        let target = source.target.as_ref().unwrap().id.clone();
        let module = source.target_module.as_ref().unwrap().to_string();
        // Two leaf entries; a link reads under its entry's title.
        let leaves: Vec<(String, String)> = {
            let view = seed.books[0].book.view();
            view.entries()
                .into_iter()
                .filter(|e| {
                    e.parent.is_some()
                        && e.id.as_str() != target
                        && !e.title.is_empty()
                        && view.children_of(Some(&e.id)).is_empty()
                })
                .map(|e| (e.id.to_string(), e.title))
                .take(2)
                .collect()
        };
        let [(picked, p), (trashed, t)] = [leaves[0].clone(), leaves[1].clone()];
        let (pn, tn) = (p.chars().count(), t.chars().count());
        seed.write_to(lib.library()).unwrap();
        // Given with the comment, every link here was picked with @: it is
        // recorded as manual (`kernel-v5.md` §16).
        let link = |start: usize, end: usize, entry: &str| json!({"start":start,"end":end,"entry":entry,"manual":true});
        let text = format!("q{p} z{t}");
        let id = call(
            &lib,
            "comment.create",
            json!({"book":book,"target":{"kind":"entry","id":target},"module":module,
            "body":{"text":text,"links":[
                link(1, 1 + pn, &picked), link(3 + pn, 3 + pn + tn, &trashed),
            ]}}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned();
        call(&lib, "entry.trash", json!({"book":book,"id":trashed}));
        let view = cx.new(|cx| ReviewView::new("v3-links".into(), Some(lib.clone()), cx));
        let (_, cx) = cx.add_window_view(|_, _| Frame(view.clone()));
        view.update(cx, |v, cx| {
            v.show_v3(
                &book,
                Some(crate::v3::Target::Entry {
                    id: target,
                    module: Some(module),
                }),
                Locale::En,
                Platform::Mac,
                Rc::new(|_, _, _| {}),
                Rc::new(|_| None),
                cx,
            );
            v.set_current_only(true, cx);
        });
        wait(cx, |cx| view.read_with(cx, |v, _| v.loaded));
        use gpui::EntityInputHandler as _;
        cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&id, window, cx)));
        let field = view.read_with(cx, |v, _| v.sheet_editor().unwrap());
        assert_eq!(field.read_with(cx, |f, cx| f.text(cx)), text);
        let edited = format!("w {text}");
        let prose = field.read_with(cx, |f, _| f.prose_editor().clone());
        prose.update_in(cx, |e, window, cx| {
            e.select(0, 0..0, window, cx);
            e.replace_text_in_range(None, "w ", window, cx);
        });
        view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
        wait(cx, |cx| {
            view.read_with(cx, |v, _| {
                !v.has_in_flight_writes() && !v.is_writing(&id) && v.pending.is_none()
            })
        });
        let body = |lib: &Workspace| {
            call(lib, "comment.list", json!({"book":book}))
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["id"] == id)
                .unwrap()["body"]
                .clone()
        };
        assert_eq!(
            body(&lib),
            json!({"text":edited,"links":[link(3, 3 + pn, &picked)]})
        );
        call(&lib, "entry.restore", json!({"book":book,"id":trashed}));
        assert_eq!(
            body(&lib)["links"],
            json!([
                link(3, 3 + pn, &picked),
                link(5 + pn, 5 + pn + tn, &trashed)
            ])
        );
        lib.close();
    }
}
