//! The plot planner: one chapter's (or idea's) grid under the paper.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;
use std::time::Duration;

use dr_i18n::keys;
use dr_i18n::keys::plot_grid as k;
use dr_model::id::{PlotColId, PlotRowId};
use dr_shell::strings::{t, tf};
use dr_ui::components::overlay::{self, Align, Layer, Place};
use dr_ui::components::{BarHeader, Button, Menu, MenuItem, PanelIconButton, paper, scroll_x};
use dr_ui::fonts::{Role, weight};
use dr_ui::glass::{self, Kind as GlassKind, Mode, Spec, Tone};
use dr_ui::input::{FieldEvent, TextArea};
use dr_ui::sand::{self, Icon, KindMark};
use dr_ui::style::DrStyled as _;
use dr_ui::tokens::{Density, DockSpace, Rgb, radius, space, surface};
use dr_ui::wheel::SharesWheel as _;
use dr_ui::{Theme, sand::Kind as MarkKind};
use dr_view_page::settlement::{self, Drafts, Drain};
use dr_workspace::commands::v3::plot::{Axis, PlotGridInfo};
use dr_workspace::{Workspace as Library, WsEvent};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, Context, DispatchPhase, Entity,
    FocusHandle, Focusable, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, TextRun,
    Window, canvas, div, prelude::FluentBuilder as _, px,
};

use crate::model::{
    COL_HEADER_H, CellSize, Grid, Line, clamp_size, dragged, fit, row_header_width,
};

/// Typing is stored this long after the last key (the prose editor's
/// cadence in 0.1, `PERSIST_DEBOUNCE_MS`), and at once when the field is
/// left.
pub const STORE_AFTER: Duration = Duration::from_millis(400);
/// Where a grid's hand-set shape is kept on this device (dr-store's
/// `local_state`, never synced, as 0.1 kept it in localStorage per chapter):
/// scope [`RATIO_SCOPE`], key `ratio:<chapter>`, tied to the book so purging
/// it drops the row.
pub const RATIO_SCOPE: &str = "plot";

/// The `local_state` key of `node`'s hand-set shape.
pub fn ratio_key(node: &str) -> String {
    format!("ratio:{node}")
}

/// The space right of and below the table (the grip sits on its corner).
const TABLE_MARGIN: f32 = 12.0;
/// What the page's name keeps of the bar before the tools give up their
/// words.
const BAR_NAME_W: f32 = 120.0;
/// About what the mark before that name takes.
const MARK_W: f32 = 16.0;
/// A header's ⋯ under a finger: always there, so a row's name ends before it.
const TOUCH_MENU: f32 = 28.0;
/// From a row's name to the columns.
const ROW_LABEL_END: f32 = 8.0;
/// Label type: lanes in the structure face, columns in the index face.
const ROW_LABEL_PX: f32 = 12.5;
const ROW_LABEL_LINE: f32 = 17.0;
const COL_LABEL_PX: f32 = 11.0;
const COL_LABEL_LINE: f32 = 15.0;
/// Slip type.
const CELL_PX: f32 = 12.5;
const CELL_LINE: f32 = 19.0;

/// What the planner shows: which grid, and what its header names.
#[derive(Clone)]
pub struct PlannerHost {
    pub library: Library,
    pub book: String,
    /// The chapter or idea.
    pub node: String,
    /// Its title (empty: 「未命名」).
    pub title: String,
    /// Its mark and its storyline's colour.
    pub mark: MarkKind,
    pub color: Option<Rgb>,
}

/// A text field of the grid.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Field {
    Cell(String, String),
    Row(String),
    Col(String),
}

impl Field {
    pub(crate) fn label(axis: Axis, id: &str) -> Field {
        match axis {
            Axis::Row => Field::Row(id.to_owned()),
            Axis::Column => Field::Col(id.to_owned()),
        }
    }
}

/// One change for F3, in the order the author made them.
#[derive(Clone, Debug, PartialEq)]
pub enum Write {
    Cell {
        row: String,
        col: String,
        text: String,
    },
    Label {
        axis: Axis,
        id: String,
        label: String,
    },
    Add {
        axis: Axis,
        id: String,
        after: Option<String>,
    },
    Move {
        axis: Axis,
        id: String,
        after: Option<String>,
    },
    Remove {
        axis: Axis,
        id: String,
    },
    Size(CellSize),
    Clear,
}

impl Write {
    /// The field whose text this is.
    fn field(&self) -> Option<Field> {
        match self {
            Write::Cell { row, col, .. } => Some(Field::Cell(row.clone(), col.clone())),
            Write::Label { axis, id, .. } => Some(Field::label(*axis, id)),
            _ => None,
        }
    }
}

/// The grip being dragged: where it started and the size then.
#[derive(Clone, Copy, Debug)]
struct Drag {
    from: Point<Pixels>,
    start: CellSize,
}

/// A 「适应」 and what it replaced. While the grid still shows what it made
/// (its size, scrolled where it stood once that size was laid out), the
/// next 「适应」 puts back what was before.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fitted {
    before: CellSize,
    before_scroll: Point<Pixels>,
    size: CellSize,
    /// Read after the scroller's next prepaint, which keeps the offset
    /// inside the fitted table.
    scroll: Option<Point<Pixels>>,
}

pub struct PlotPlanner {
    module: String,
    host: PlannerHost,
    grid: Grid,
    field_bases: HashMap<Field, String>,
    pending_bases: BTreeMap<Field, String>,
    retrying: bool,
    loaded: bool,
    focus: FocusHandle,
    fields: HashMap<Field, Entity<TextArea>>,
    subs: HashMap<Field, Subscription>,
    /// Typed and not yet queued (stored [`STORE_AFTER`] after the last key).
    typed: BTreeMap<Field, String>,
    store_timer: Option<Task<()>>,
    queue: VecDeque<Write>,
    writing: Option<Task<()>>,
    /// The last batch could not be stored; it is tried again with the next
    /// typing, or when the author asks.
    save_failed: bool,
    /// Texts not stored because someone else wrote in the same field since
    /// the author began, or its row or column is gone: the author sees them
    /// and decides ([`PlotPlanner::retry_save`]).
    held: Vec<Write>,
    /// The last block pasted at a slip, and what it left there, until
    /// something else is written or the slip is left: the book's last step
    /// may be another one then.
    pasted: Option<(Field, String)>,
    /// ⌘Z took the paste back before it was stored.
    undo_when_written: bool,
    /// F3 said the grid changed while writes were out: read it after them.
    stale: bool,
    reading: Option<Task<()>>,
    /// The header whose ⋯ menu is open.
    menu: Option<(Axis, String)>,
    drag: Option<Drag>,
    /// The size while the grip is dragged.
    live: Option<CellSize>,
    /// The shape a hand-set size fixed (width over height), for 「适应」;
    /// kept on this device ([`RATIO_SCOPE`]).
    ratio: Option<f32>,
    /// The stored shape being read.
    ratio_io: Option<Task<()>>,
    ratio_pending: Option<f32>,
    ratio_writing: bool,
    ratio_failed: bool,
    body: Entity<Option<Bounds<Pixels>>>,
    scroll: ScrollHandle,
    /// The last 「适应」, while the next one goes back ([`Fitted`]); the body
    /// reads where the fitted grid stands once it is laid out.
    fitted: Rc<Cell<Option<Fitted>>>,
    /// A line added at an end: scroll it into view on the next frames.
    reveal: Option<(Axis, u8)>,
    /// The window the planner is drawn in (reads that finish later sync
    /// its fields there).
    window: AnyWindowHandle,
    workspace: Option<gpui::WeakEntity<dr_shell::Workspace>>,
    shell_book: Option<std::rc::Rc<dr_shell::book::Book>>,
    selected_cell: Option<(String, String)>,
    _review_focus: Subscription,
    _theme: Subscription,
    _events: Option<dr_workspace::events::Subscription>,
    _receiver: Option<Task<()>>,
}

impl Focusable for PlotPlanner {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PlotPlanner {
    pub fn for_module(
        host: PlannerHost,
        module: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PlotPlanner {
        Self::new_at(host, module, window, cx)
    }

    pub fn set_shell(
        &mut self,
        workspace: gpui::WeakEntity<dr_shell::Workspace>,
        book: std::rc::Rc<dr_shell::book::Book>,
        cx: &mut Context<Self>,
    ) {
        self.workspace = Some(workspace);
        self.shell_book = Some(book);
        cx.notify();
    }

    pub fn refresh_book(
        &mut self,
        book: std::rc::Rc<dr_shell::book::Book>,
        cx: &mut Context<Self>,
    ) {
        if let Some(e) = book.v3().and_then(|b| b.entry(&self.host.node)) {
            self.host.title = e.title.clone();
        }
        self.shell_book = Some(book);
        cx.notify();
    }

    fn resolved_selected_cell(&self, window: &Window, cx: &App) -> Option<(String, String)> {
        let focused = self.fields.iter().find_map(|(f, a)| match f {
            Field::Cell(r, c) if a.focus_handle(cx).is_focused(window) => {
                Some((r.clone(), c.clone()))
            }
            _ => None,
        });
        let (r, c) = focused.or_else(|| self.selected_cell.clone())?;
        if PlotRowId::parse(&r).is_err() || PlotColId::parse(&c).is_err() {
            return None;
        }
        if !self.grid.rows.iter().any(|l| l.id == r) || !self.grid.cols.iter().any(|l| l.id == c) {
            return None;
        }
        Some((r, c))
    }

    pub fn comment_selected_cell(
        &mut self,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((row, col)) = self.resolved_selected_cell(window, cx) else {
            return;
        };
        let Some(ws) = self.workspace.as_ref().and_then(|w| w.upgrade()) else {
            return;
        };
        let ret = self
            .fields
            .get(&Field::Cell(row.clone(), col.clone()))
            .map(|a| a.focus_handle(cx));
        let entry = self.host.node.clone();
        let module = self.module.clone();
        ws.update(cx, |ws, cx| {
            ws.open_part_composer(
                &entry,
                &module,
                dr_workspace::dto::CommentPartDto::PlotCell { row, col },
                at,
                ret,
                window,
                cx,
            );
        });
    }

    fn new_at(
        host: PlannerHost,
        module: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PlotPlanner {
        settlement::register(&host.library, window.window_handle(), cx);
        let review_focus = cx.observe_global::<dr_shell::ReviewFocus>(|_, cx| cx.notify());
        let theme_sub = cx.observe_global::<dr_ui::theme::ThemeSettings>(|_, cx| cx.notify());

        let body = cx.new(|_| None);
        let mut planner = PlotPlanner {
            module,
            host,
            grid: Grid::unstored(),
            field_bases: HashMap::new(),
            pending_bases: BTreeMap::new(),
            retrying: false,
            loaded: false,
            focus: cx.focus_handle(),
            fields: HashMap::new(),
            subs: HashMap::new(),
            typed: BTreeMap::new(),
            store_timer: None,
            queue: VecDeque::new(),
            writing: None,
            save_failed: false,
            held: Vec::new(),
            pasted: None,
            undo_when_written: false,
            stale: false,
            reading: None,
            menu: None,
            drag: None,
            live: None,
            ratio: None,
            ratio_io: None,
            ratio_pending: None,
            ratio_writing: false,
            ratio_failed: false,
            body,
            scroll: ScrollHandle::new(),
            fitted: Rc::default(),
            reveal: None,
            window: window.window_handle(),
            workspace: None,
            shell_book: None,
            selected_cell: None,
            _review_focus: review_focus,
            _theme: theme_sub,
            _events: None,
            _receiver: None,
        };
        planner.listen(window, cx);
        planner.reload(window, cx);
        planner.read_ratio(cx);
        planner
    }

    /// The hand-set shape kept on this device for this grid; a size set by
    /// hand before it arrives wins.
    fn read_ratio(&mut self, cx: &mut Context<Self>) {
        let lib = self.host.library.clone();
        let key = ratio_key(&format!("{}/{}", self.host.node, self.module));
        let read = cx.background_spawn(async move {
            lib.library()
                .local_get(RATIO_SCOPE, &key)
                .map_err(|e| e.to_string())
        });
        self.ratio_io = Some(cx.spawn(async move |this, cx| {
            let stored = read.await;
            this.update(cx, |p, _| {
                p.ratio_io = None;
                match stored {
                    Ok(Some(raw)) if p.ratio.is_none() => {
                        p.ratio = raw
                            .parse::<f32>()
                            .ok()
                            .filter(|r| r.is_finite() && *r > 0.0);
                    }
                    Ok(_) => {}
                    Err(error) => log::warn!("the plot grid's shape could not be read: {error}"),
                }
            })
            .ok();
        }));
    }

    /// Keep `ratio` as this grid's hand-set shape on this device (detached:
    /// the planner may be gone, another chapter in front, before it lands).
    fn store_ratio(&mut self, ratio: f32, cx: &mut Context<Self>) {
        if !self.accepts(cx) {
            return;
        }
        self.ratio_pending = Some(ratio);
        self.pump_ratio(cx);
    }

    fn accepts(&self, cx: &App) -> bool {
        settlement::accepts(cx)
    }
    fn pump_ratio(&mut self, cx: &mut Context<Self>) {
        if self.ratio_writing || self.ratio_failed {
            return;
        }
        let Some(ratio) = self.ratio_pending else {
            return;
        };
        self.ratio_writing = true;
        let lib = self.host.library.clone();
        let worker = lib.clone();
        let book = self.host.book.clone();
        let key = ratio_key(&format!("{}/{}", self.host.node, self.module));
        let (job, ticket) = settlement::write(&lib, cx, async move {
            worker
                .library()
                .local_set(RATIO_SCOPE, &key, &ratio.to_string(), Some(&book))
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            if this
                .update(cx, |p, cx| {
                    p.ratio_writing = false;
                    match result {
                        Ok(()) => {
                            if p.ratio_pending == Some(ratio) {
                                p.ratio_pending = None;
                            } else {
                                p.pump_ratio(cx);
                            }
                        }
                        Err(e) => {
                            log::warn!("plot ratio: {e}");
                            p.ratio_failed = true;
                        }
                    }
                    cx.notify();
                })
                .is_ok()
            {
                ticket.acknowledge();
            }
        })
        .detach();
    }

    /// The hand-set shape 「适应」 keeps (width over height), if any.
    pub fn ratio(&self) -> Option<f32> {
        self.ratio
    }

    /// Whether the kept shape is still being read.
    pub fn is_ratio_settled(&self) -> bool {
        self.ratio_io.is_none() && !self.ratio_writing && self.ratio_pending.is_none()
    }

    pub fn host(&self) -> &PlannerHost {
        &self.host
    }

    /// The grid as drawn (edits included before F3 has them).
    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    /// Whether the grid was read from F3 at least once.
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Whether everything typed and done has reached F3.
    pub fn is_settled(&self) -> bool {
        self.typed.is_empty()
            && self.queue.is_empty()
            && self.held.is_empty()
            && self.writing.is_none()
            && self.reading.is_none()
    }

    /// A v3 write failed; local edits remain queued and visible.
    pub fn save_failed(&self) -> bool {
        self.save_failed || !self.held.is_empty() || self.ratio_failed
    }

    fn holds(&self, field: &Field) -> bool {
        self.held.iter().any(|w| w.field().as_ref() == Some(field))
    }

    /// Explicitly re-read and apply the retained edits to the latest grid.
    pub fn retry_save(&mut self, cx: &mut Context<Self>) {
        if !self.accepts(cx) {
            return;
        }
        if self.save_failed() {
            self.retrying = self.save_failed || !self.held.is_empty();
            self.ratio_failed = false;
            self.pump_ratio(cx);
            self.save_failed = false;
            self.store_typed(cx);
            cx.notify();
        }
    }

    /// The text field of `field` (tests type into it).
    pub fn field(&self, field: &Field) -> Option<Entity<TextArea>> {
        self.fields.get(field).cloned()
    }

    /// The header whose menu is open.
    pub fn menu(&self) -> Option<(Axis, &str)> {
        self.menu.as_ref().map(|(a, id)| (*a, id.as_str()))
    }

    /// The title the header names (the chapter was renamed).
    pub fn set_title(&mut self, title: String, cx: &mut Context<Self>) {
        self.host.title = title;
        cx.notify();
    }

    // ── reading ─────────────────────────────────────────────────────────

    /// F3's events for this grid read it again.
    fn listen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        let book = self.host.book.clone();
        self._events = Some(self.host.library.subscribe(move |event| {
            // The grid is the book's content; a writing day or a saved
            // checkpoint is not.
            if matches!(event, WsEvent::Book(b) if b.book.as_str() == book) {
                let _ = tx.unbounded_send(());
            }
        }));
        self._receiver = Some(cx.spawn_in(window, async move |this, cx| {
            use futures::StreamExt as _;
            while rx.next().await.is_some() {
                while rx.try_recv().is_ok() {}
                if this
                    .update_in(cx, |p, window, cx| p.reload(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    /// Reads the grid from F3, once nothing of the author's is on its way.
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts(cx) {
            self.stale = true;
            return;
        }
        if self.writing.is_some() || !self.queue.is_empty() || !self.typed.is_empty() {
            self.stale = true;
            return;
        }
        self.stale = false;
        let lib = self.host.library.clone();
        let (book, node) = (self.host.book.clone(), self.host.node.clone());
        let module = self.module.clone();
        let read = cx.background_spawn(async move { crate::v3::read(&lib, &book, &node, &module) });
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let info = read.await;
            this.update_in(cx, |p, window, cx| {
                p.reading = None;
                match info {
                    Ok(info) => p.read(&info, window, cx),
                    Err(error) => log::warn!("the plot grid could not be read: {error}"),
                }
            })
            .ok();
        }));
    }

    fn read(&mut self, info: &PlotGridInfo, window: &mut Window, cx: &mut Context<Self>) {
        // Edits made while it was read go first; their events read again.
        if self.writing.is_some() || !self.queue.is_empty() || !self.typed.is_empty() {
            self.stale = true;
            return;
        }
        let grid = Grid::from_info(info);
        // What could not be stored stays in view, in the row and column it
        // was written in: until they are back, the grid is not read again.
        let gone = |w: &Write| match w {
            Write::Cell { row, col, .. } => {
                grid.index(Axis::Row, row).is_none() || grid.index(Axis::Column, col).is_none()
            }
            _ => false,
        };
        if self.held.iter().any(gone) {
            self.stale = true;
            return;
        }
        // A stored grid is never unstored again (it is only cleared).
        if grid.exists || !self.grid.exists {
            self.grid = grid;
            for write in &self.held {
                match write {
                    Write::Cell { row, col, text } => self.grid.set_cell(row, col, text),
                    Write::Label { axis, id, label } => self.grid.set_label(*axis, id, label),
                    _ => {}
                }
            }
        }
        self.loaded = true;
        self.sync_fields(window, cx);
        cx.notify();
    }

    // ── fields ──────────────────────────────────────────────────────────

    /// A text field for every label and cell; each shows the grid's text
    /// unless it holds the caret or has typing not yet stored.
    fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut wanted: Vec<(Field, String)> = Vec::new();
        for l in &self.grid.rows {
            wanted.push((Field::Row(l.id.clone()), l.label.clone()));
        }
        for l in &self.grid.cols {
            wanted.push((Field::Col(l.id.clone()), l.label.clone()));
        }
        for r in &self.grid.rows {
            for c in &self.grid.cols {
                let text = self.grid.cell(&r.id, &c.id).to_owned();
                wanted.push((Field::Cell(r.id.clone(), c.id.clone()), text));
            }
        }
        let keep: std::collections::HashSet<&Field> = wanted.iter().map(|(f, _)| f).collect();
        // The keyboard was in a row or a column that went (removed, undone,
        // another device's): left there no shortcut would work.
        let lost = |(f, a): (&Field, &Entity<TextArea>)| {
            !keep.contains(f) && a.focus_handle(cx).is_focused(window)
        };
        if self.fields.iter().any(lost) {
            window.focus(&self.focus, cx);
        }
        self.fields.retain(|f, _| keep.contains(f));
        self.subs.retain(|f, _| keep.contains(f));
        for (field, text) in wanted {
            match self.fields.get(&field) {
                Some(area) => {
                    let typing = self.typed.contains_key(&field) || self.holds(&field);
                    let mut displayed = false;
                    area.update(cx, |a, cx| {
                        let focused = a.focus_handle(cx).is_focused(window);
                        if !typing && !focused && a.text() != text {
                            a.set_text(text.clone(), cx);
                        }
                        displayed = !typing && !focused;
                    });
                    if displayed {
                        self.field_bases.insert(field.clone(), text);
                    }
                }
                None => {
                    self.field_bases.insert(field.clone(), text.clone());
                    let area = self.make_field(&field, text, window, cx);
                    self.fields.insert(field, area);
                }
            }
        }
    }

    fn make_field(
        &mut self,
        field: &Field,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextArea> {
        let id = SharedString::from(match field {
            Field::Cell(r, c) => format!("plot-cell-{r}-{c}"),
            Field::Row(r) => format!("plot-row-{r}"),
            Field::Col(c) => format!("plot-col-{c}"),
        });
        let label = !matches!(field, Field::Cell(..));
        let placeholder = match field {
            Field::Row(_) => Some(dr_shell::hint(k::ROW_PLACEHOLDER)),
            Field::Col(_) => Some(dr_shell::hint(k::COLUMN_PLACEHOLDER)),
            Field::Cell(..) => None,
        };
        let area = cx.new(|cx| {
            let a = TextArea::new(id, window, cx).with_text(text);
            match placeholder {
                // A label is one paragraph that wraps; Enter leaves it.
                Some(placeholder) if label => a.placeholder(placeholder).submit_on_enter(),
                _ => a.wrap_punctuation(),
            }
        });
        let key = field.clone();
        let sub = cx.subscribe_in(&area, window, move |p, _, event, window, cx| {
            p.field_event(&key, event, window, cx)
        });
        self.subs.insert(field.clone(), sub);
        area
    }

    fn field_event(
        &mut self,
        field: &Field,
        event: &FieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts(cx) {
            if matches!(event, FieldEvent::Changed(_))
                && let Some(area) = self.fields.get(field)
            {
                let text = match field {
                    Field::Cell(r, c) => self.grid.cell(r, c).to_owned(),
                    Field::Row(id) => self
                        .grid
                        .rows
                        .iter()
                        .find(|l| &l.id == id)
                        .map(|l| l.label.clone())
                        .unwrap_or_default(),
                    Field::Col(id) => self
                        .grid
                        .cols
                        .iter()
                        .find(|l| &l.id == id)
                        .map(|l| l.label.clone())
                        .unwrap_or_default(),
                };
                area.update(cx, |a, cx| a.set_text(text, cx));
            }
            return;
        }
        match event {
            FieldEvent::Changed(text) => {
                self.pasted = None;
                self.pending_bases
                    .entry(field.clone())
                    .or_insert_with(|| self.field_bases.get(field).cloned().unwrap_or_default());

                match field {
                    Field::Cell(r, c) => self.grid.set_cell(r, c, text),
                    Field::Row(id) => self.grid.set_label(Axis::Row, id, text),
                    Field::Col(id) => self.grid.set_label(Axis::Column, id, text),
                }
                self.typed.insert(field.clone(), text.clone());
                self.store_timer = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(STORE_AFTER).await;
                    this.update(cx, |p, cx| p.store_typed(cx)).ok();
                }));
                cx.notify();
            }
            FieldEvent::Blurred => {
                self.pasted = None;
                self.store_typed(cx);
            }
            FieldEvent::Submitted(_) | FieldEvent::Cancelled => {
                self.store_typed(cx);
                window.focus(&self.focus, cx);
            }
        }
    }

    /// Queues what was typed, in the order of the fields (each holds its
    /// latest text).
    pub fn store_typed(&mut self, cx: &mut Context<Self>) {
        if !self.accepts(cx) {
            return;
        }
        self.store_timer = None;
        if !self.typed.is_empty() {
            self.save_failed = false;
        }
        for (field, text) in std::mem::take(&mut self.typed) {
            self.queue.push_back(match field {
                Field::Cell(row, col) => Write::Cell { row, col, text },
                Field::Row(id) => Write::Label {
                    axis: Axis::Row,
                    id,
                    label: text,
                },
                Field::Col(id) => Write::Label {
                    axis: Axis::Column,
                    id,
                    label: text,
                },
            });
        }
        self.pump(cx);
    }

    /// Paste a spreadsheet block at a slip, as 0.1's `PlotGrid` did:
    /// tabs divide columns, newlines divide rows, and one final newline
    /// is ignored. Text without a tab, paragraphs of it too, belongs to the
    /// field's ordinary paste (inserting at the caret, not replacing the
    /// slip and the ones below it).
    pub fn paste_block(
        &mut self,
        field: &Field,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.accepts(cx) {
            return false;
        }
        if !text.contains('\t') {
            return false;
        }
        let Field::Cell(row, col) = field else {
            return false;
        };
        let (Some(row), Some(col)) = (
            self.grid.index(Axis::Row, row),
            self.grid.index(Axis::Column, col),
        ) else {
            return false;
        };
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut rows: Vec<&str> = text.split('\n').collect();
        if rows.len() > 1 && rows.last() == Some(&"") {
            rows.pop();
        }
        let cells: Vec<Vec<&str>> = rows.iter().map(|r| r.split('\t').collect()).collect();
        let width = cells.iter().map(Vec::len).max().unwrap_or(0);

        // Earlier typing must reach F3 before the block overwrites it.
        // Queue all new lines before their cells, including the first
        // edit of a still-unstored grid (whose ids `pump` will adopt).
        self.store_typed(cx);
        for (axis, count) in [(Axis::Row, row + cells.len()), (Axis::Column, col + width)] {
            while self.grid.lines(axis).len() < count {
                let at = self.grid.lines(axis).len();
                let after = self.grid.after_for(axis, at);
                let id = new_id(axis);
                self.grid.insert(
                    axis,
                    at,
                    Line {
                        id: id.clone(),
                        label: String::new(),
                    },
                );
                self.queue.push_back(Write::Add { axis, id, after });
            }
        }
        let mut pasted = Vec::new();
        for (dr, cells) in cells.iter().enumerate() {
            for (dc, text) in cells.iter().enumerate() {
                let row = self.grid.rows[row + dr].id.clone();
                let col = self.grid.cols[col + dc].id.clone();
                self.grid.set_cell(&row, &col, text);
                pasted.push((Field::Cell(row.clone(), col.clone()), (*text).to_owned()));
                self.queue.push_back(Write::Cell {
                    row,
                    col,
                    text: (*text).to_owned(),
                });
            }
        }
        self.sync_fields(window, cx);
        // `sync_fields` protects the focused field from outside writes;
        // this is the author's own paste, so it replaces that field too.
        self.pasted = pasted.first().cloned();
        for (field, text) in pasted {
            if let Some(area) = self.fields.get(&field) {
                area.update(cx, |a, cx| a.set_text(text, cx));
            }
        }
        self.pump(cx);
        cx.notify();
        true
    }

    /// ⌘Z with the caret where a block was just pasted takes the block back.
    /// That is a step of the book's, not of the field's: the keyboard goes
    /// to the grid, where ⌘Z is the book's ([`dr_shell::actions::Undo`]).
    fn undo_paste(&mut self, field: &Field, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let untouched = self.pasted.as_ref().is_some_and(|(at, text)| {
            at == field
                && self
                    .fields
                    .get(at)
                    .is_some_and(|area| area.read(cx).text() == *text)
        });
        if !untouched {
            return false;
        }
        self.pasted = None;
        window.focus(&self.focus, cx);
        if self.writing.is_some() || !self.queue.is_empty() {
            self.undo_when_written = true;
        } else {
            window.dispatch_action(Box::new(dr_shell::actions::Undo), cx);
        }
        true
    }

    // ── writing ─────────────────────────────────────────────────────────

    fn push(&mut self, write: Write, window: &mut Window, cx: &mut Context<Self>) {
        self.pasted = None;
        // What was typed goes first.
        self.store_typed(cx);
        self.queue.push_back(write);
        self.pump(cx);
        self.sync_fields(window, cx);
        cx.notify();
    }

    /// Sends the queued writes to F3 on a background thread, one batch at a
    /// time, in order. An unstored grid is stored first
    /// (`plot_grid.create`) and its `~` lines take the ids it was given.
    fn pump(&mut self, cx: &mut Context<Self>) {
        if self.writing.is_some() || self.save_failed {
            return;
        }
        if self.retrying {
            for write in std::mem::take(&mut self.held).into_iter().rev() {
                self.queue.push_front(write);
            }
        }
        if self.queue.is_empty() {
            return;
        }
        let batch: Vec<Write> = self.queue.drain(..).collect();
        let lib = self.host.library.clone();
        let (book, node) = (self.host.book.clone(), self.host.node.clone());
        let module = self.module.clone();

        let bases = self.pending_bases.clone();
        let retry = std::mem::take(&mut self.retrying);
        let worker = lib.clone();
        let sent = batch.clone();
        let (job, ticket) = settlement::write(&lib, cx, async move {
            crate::v3::write_from(
                &worker,
                &book,
                &node,
                &module,
                batch,
                (!retry).then_some(&bases),
            )
        });
        // The foreground acknowledgement is detached, so leaving this page
        // cannot cancel delivery of an already accepted durable job.
        let ack = cx.spawn(async move |this, cx| {
            let result = job.await;
            if this.update(cx, |p, cx| p.written(sent, result, cx)).is_ok() {
                ticket.acknowledge();
            }
        });
        // Keep the existing busy marker without making it own the ACK.
        ack.detach();
        self.writing = Some(Task::ready(()));
    }

    /// The batch `sent` is stored, but for the writes `result` gives back;
    /// or nothing of it is.
    fn written(
        &mut self,
        sent: Vec<Write>,
        result: Result<Vec<Write>, String>,
        cx: &mut Context<Self>,
    ) {
        self.writing = None;
        let refused = match result {
            Ok(refused) => refused,
            Err(error) => {
                log::warn!("the plot grid could not be stored: {error}");
                // Earlier edits go before anything typed while the call was
                // out. The nonempty queue prevents a refresh from discarding
                // either.
                for write in sent.into_iter().rev() {
                    self.queue.push_front(write);
                }
                self.save_failed = true;
                self.stale = true;
                cx.notify();
                return;
            }
        };
        for write in sent {
            let Some(field) = write.field() else {
                continue;
            };
            self.held.retain(|w| w.field().as_ref() != Some(&field));
            if refused.contains(&write) {
                self.held.push(write);
                continue;
            }
            let (Write::Cell { text, .. } | Write::Label { label: text, .. }) = write else {
                continue;
            };
            if self.pending_bases.contains_key(&field) {
                self.pending_bases.insert(field.clone(), text.clone());
            }
            self.field_bases.insert(field, text);
        }
        if !self.held.is_empty() {
            log::warn!("the plot grid changed where the author was writing");
            self.stale = true;
        }
        if self.queue.is_empty() && self.typed.is_empty() {
            let held = std::mem::take(&mut self.pending_bases);
            self.pending_bases = held
                .into_iter()
                .filter(|(field, _)| self.holds(field))
                .collect();
        }
        self.pump(cx);
        if self.writing.is_none() && self.queue.is_empty() && self.typed.is_empty() && self.stale {
            // Read again, in the window the planner is drawn in.
            let (handle, this) = (self.window, cx.entity().downgrade());
            App::defer(cx, move |cx| {
                handle
                    .update(cx, |_, window, cx| {
                        this.update(cx, |p, cx| p.reload(window, cx)).ok();
                    })
                    .ok();
            });
        }
        if self.undo_when_written && self.writing.is_none() && self.queue.is_empty() {
            self.undo_when_written = false;
            let handle = self.window;
            App::defer(cx, move |cx| {
                handle
                    .update(cx, |_, window, cx| {
                        window.dispatch_action(Box::new(dr_shell::actions::Undo), cx);
                    })
                    .ok();
            });
        }
        cx.notify();
    }
}

fn new_id(axis: Axis) -> String {
    match axis {
        Axis::Row => PlotRowId::new_v7().to_string(),
        Axis::Column => PlotColId::new_v7().to_string(),
    }
}

impl PlotPlanner {
    // ── what the author does ────────────────────────────────────────────

    /// 「＋ 行」 / 「＋ 列」: a new row or column at the end, scrolled into
    /// view.
    pub fn add_line(&mut self, axis: Axis, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts(cx) {
            return;
        }
        let id = new_id(axis);
        let lines = self.grid.lines(axis);
        let after = lines.last().map(|l| l.id.clone());
        let at = lines.len();
        self.grid.insert(
            axis,
            at,
            Line {
                id: id.clone(),
                label: String::new(),
            },
        );
        self.reveal = Some((axis, 2));
        self.push(Write::Add { axis, id, after }, window, cx);
    }

    /// The header menu's 在上方插入 / 在下方插入 (左侧 / 右侧).
    pub fn insert_line(
        &mut self,
        axis: Axis,
        beside: &str,
        before: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts(cx) {
            return;
        }
        self.menu = None;
        let Some(i) = self.grid.index(axis, beside) else {
            return;
        };
        let at = if before { i } else { i + 1 };
        let after = self.grid.after_for(axis, at);
        let id = new_id(axis);
        self.grid.insert(
            axis,
            at,
            Line {
                id: id.clone(),
                label: String::new(),
            },
        );
        self.push(Write::Add { axis, id, after }, window, cx);
    }

    /// 上移 / 下移 (左移 / 右移): one place back (`-1`) or forward (`1`).
    pub fn move_line(
        &mut self,
        axis: Axis,
        id: &str,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts(cx) {
            return;
        }
        let Some(i) = self.grid.index(axis, id) else {
            return;
        };
        let to = i as isize + delta;
        if to < 0 || to as usize >= self.grid.lines(axis).len() {
            return;
        }
        let to = to as usize;
        self.grid.move_to(axis, id, to);
        let after = self.grid.after_for(axis, to);
        self.push(
            Write::Move {
                axis,
                id: id.to_owned(),
                after,
            },
            window,
            cx,
        );
    }

    /// 删除此行 / 此列, with its cells; the last one stays.
    pub fn remove_line(
        &mut self,
        axis: Axis,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts(cx) {
            return;
        }
        self.menu = None;
        if !self.grid.remove(axis, id) {
            return;
        }
        self.typed.retain(|f, _| match (f, axis) {
            (Field::Cell(r, _), Axis::Row) | (Field::Row(r), Axis::Row) => r != id,
            (Field::Cell(_, c), Axis::Column) | (Field::Col(c), Axis::Column) => c != id,
            _ => true,
        });
        self.push(
            Write::Remove {
                axis,
                id: id.to_owned(),
            },
            window,
            cx,
        );
    }

    /// 重命名: the label takes the caret, its text selected.
    pub fn rename_line(
        &mut self,
        axis: Axis,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts(cx) {
            return;
        }
        self.menu = None;
        if let Some(area) = self.fields.get(&Field::label(axis, id)).cloned() {
            let handle = area.focus_handle(cx);
            window.focus(&handle, cx);
            area.update(cx, |a, cx| a.select_all_text(cx));
        }
        cx.notify();
    }

    /// 清空 pressed: asks first (`plotGrid.clearConfirm`), as a dialog over
    /// the window.
    pub fn ask_clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts(cx) {
            return;
        }
        let planner = cx.entity().downgrade();
        let dialog = cx.new(|cx| ClearDialog::new(planner, cx));
        let handle = window.window_handle();
        let focus = dialog.read(cx).focus.clone();
        // The window is busy with this click; show it once it is over.
        App::defer(cx, move |cx| {
            dr_shell::dialogs::show_in(handle, cx, dialog.into());
            handle
                .update(cx, |_, window, cx| window.focus(&focus, cx))
                .ok();
        });
    }

    /// 清空: every label and every cell; rows, columns and size stay.
    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts(cx) {
            return;
        }
        self.menu = None;
        self.typed.clear();
        self.store_timer = None;
        self.grid.clear();
        for area in self.fields.values() {
            area.update(cx, |a, cx| a.set_text("", cx));
        }
        self.push(Write::Clear, window, cx);
    }

    /// 适应: the cells sized so the table fills the panel (keeping a
    /// hand-set shape), stored. Pressed again before the author sized the
    /// cells or scrolled the grid, it puts back the size and the scroll it
    /// replaced (stored too); after that, it fits afresh.
    pub fn fit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts(cx) {
            return;
        }
        if let Some(back) = self.fitted.take()
            && self.still_fitted(&back)
        {
            self.set_size(back.before, false, window, cx);
            self.scroll.set_offset(back.before_scroll);
            cx.notify();
            return;
        }
        let Some(bounds) = *self.body.read(cx) else {
            return;
        };
        let head = self.row_header_w(window, cx);
        let size = fit(
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
            self.grid.rows.len(),
            self.grid.cols.len(),
            head,
            self.ratio,
        );
        let (before, before_scroll) = (self.grid.size, self.scroll.offset());
        self.set_size(size, false, window, cx);
        self.fitted.set(Some(Fitted {
            before,
            before_scroll,
            size: self.grid.size,
            scroll: None,
        }));
    }

    /// Whether the grid still shows what `fitted` made: its size, and the
    /// scroll it stood at once laid out (not read yet: not moved).
    fn still_fitted(&self, fitted: &Fitted) -> bool {
        self.live.is_none()
            && self.grid.size == fitted.size
            && fitted.scroll.is_none_or(|at| at == self.scroll.offset())
    }

    /// Whether 「适应」 now goes back to what the last one replaced.
    pub fn fit_goes_back(&self) -> bool {
        self.fitted.get().is_some_and(|f| self.still_fitted(&f))
    }

    /// Where the grid is scrolled to (negative: moved up and left).
    pub fn scroll_offset(&self) -> Point<Pixels> {
        self.scroll.offset()
    }

    /// Stores a cell size (within F3's bounds); `by_hand` also fixes the
    /// shape 「适应」 keeps.
    pub fn set_size(
        &mut self,
        size: CellSize,
        by_hand: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts(cx) {
            return;
        }
        let size = clamp_size(size);
        if by_hand {
            // Sized by hand: the next 「适应」 fits afresh.
            self.fitted.set(None);
            let ratio = size.w / size.h;
            if self.ratio != Some(ratio) {
                self.ratio = Some(ratio);
                self.store_ratio(ratio, cx);
            }
        }
        if size == self.grid.size {
            cx.notify();
            return;
        }
        self.grid.size = size;
        self.push(Write::Size(size), window, cx);
    }

    /// The size while the grip is dragged (tests: a drag without a mouse).
    pub fn live_size(&self) -> Option<CellSize> {
        self.live
    }

    pub fn start_drag(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.accepts(cx) {
            return;
        }
        self.drag = Some(Drag {
            from: at,
            start: self.grid.size,
        });
        self.live = Some(self.grid.size);
        cx.notify();
    }

    pub fn drag_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.accepts(cx) {
            return;
        }
        let Some(drag) = self.drag else {
            return;
        };
        let d = at - drag.from;
        self.live = Some(dragged(
            drag.start,
            f32::from(d.x),
            f32::from(d.y),
            self.grid.rows.len(),
            self.grid.cols.len(),
        ));
        cx.notify();
    }

    pub fn end_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts(cx) {
            return;
        }
        self.drag = None;
        if let Some(size) = self.live.take() {
            self.set_size(size, true, window, cx);
        }
        cx.notify();
    }

    /// The ⋯ of a header: opens its menu, or closes it when open. Open, the
    /// grid has the keyboard, not the header the press put the caret in: Esc
    /// closes the menu, and ⌘Z takes back what it did.
    pub fn toggle_menu(
        &mut self,
        axis: Axis,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts(cx) {
            return;
        }
        let same = self
            .menu
            .as_ref()
            .is_some_and(|(a, i)| *a == axis && i == id);
        self.menu = (!same).then(|| (axis, id.to_owned()));
        if self.menu.is_some() {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    // ── geometry ────────────────────────────────────────────────────────

    /// The row header hugs its widest label (placeholders count).
    pub fn row_header_w(&self, window: &Window, cx: &App) -> f32 {
        let placeholder = t(cx, k::ROW_PLACEHOLDER);
        let font = Role::Structure.font(weight::MEDIUM);
        let mut widest = 0.0_f32;
        for l in &self.grid.rows {
            let text: SharedString = if l.label.is_empty() {
                placeholder.clone()
            } else {
                l.label.clone().into()
            };
            for line in text.split('\n').filter(|l| !l.is_empty()) {
                let run = TextRun {
                    len: line.len(),
                    font: font.clone(),
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_line(
                    SharedString::from(line.to_owned()),
                    px(ROW_LABEL_PX),
                    &[run],
                    None,
                );
                widest = widest.max(f32::from(shaped.width));
            }
        }
        row_header_width(widest + self.row_label_end(window, cx) - ROW_LABEL_END)
    }

    fn row_label_end(&self, window: &Window, cx: &App) -> f32 {
        if Theme::of(window, cx).touch() {
            TOUCH_MENU
        } else {
            ROW_LABEL_END
        }
    }
}

impl Render for PlotPlanner {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let size = self.live.unwrap_or(self.grid.size);
        let head_w = self.row_header_w(window, cx);
        // A line added at an end: once it is laid out, scroll to it.
        if let Some((axis, frames)) = self.reveal {
            if frames > 0 {
                self.reveal = Some((axis, frames - 1));
                window.request_animation_frame();
            } else {
                self.reveal = None;
                let max = self.scroll.max_offset();
                let mut at = self.scroll.offset();
                match axis {
                    Axis::Row => at.y = -max.y,
                    Axis::Column => at.x = -max.x,
                }
                self.scroll.set_offset(at);
            }
        }
        if let Some((r, c)) = self.fields.iter().find_map(|(f, a)| match f {
            Field::Cell(r, c) if a.focus_handle(cx).is_focused(window) => {
                Some((r.clone(), c.clone()))
            }
            _ => None,
        }) {
            self.selected_cell = Some((r, c));
        }
        let menu = self.menu_float(window, cx);
        let dragging = self.drag.is_some();
        let phone = theme.touch();
        paper::flat_surface(
            p.desk,
            div()
                .id("plot-planner")
                .key_context("PlotPlanner")
                .track_focus(&self.focus)
                .on_action(cx.listener(|p, _: &dr_shell::NewComment, window, cx| {
                    cx.stop_propagation();
                    p.comment_selected_cell(None, window, cx);
                }))
                .on_action(cx.listener(|p, _: &dr_shell::actions::Dismiss, _, cx| {
                    if p.menu.take().is_some() {
                        cx.notify();
                    } else {
                        cx.propagate();
                    }
                }))
                .relative()
                .map(|el| if phone { el.w_full() } else { el.size_full() })
                .flex()
                .flex_col()
                .overflow_hidden()
                .font_role(Role::Ui)
                .child(if phone {
                    self.phone_bar(window, cx).into_any_element()
                } else {
                    self.bar(window, cx).into_any_element()
                })
                .when(self.save_failed(), |el| {
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(14.0))
                            .child(t(cx, keys::k4_pages::SAVE_FAILED))
                            .child(
                                Button::new("retry-plot", t(cx, keys::markdown_share::RETRY))
                                    .on_click(cx.listener(|p, _, _, cx| p.retry_save(cx))),
                            ),
                    )
                })
                // The column heads sit on the header's colour: a hairline parts
                // them.
                .child(
                    div()
                        .h(px(surface::HAIRLINE))
                        .w_full()
                        .flex_none()
                        .bg(p.hairline()),
                )
                .child(self.body(size, head_w, window, cx))
                .children(menu)
                .when(dragging, |el| el.child(self.drag_capture(cx))),
        )
    }
}

impl PlotPlanner {
    /// The panel's header row: the chapter's mark and title, 「情节」, and
    /// the text buttons.
    fn bar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let dock = theme.density.dock();
        let title: SharedString = if self.host.title.trim().is_empty() {
            t(cx, keys::common::UNTITLED)
        } else {
            self.host.title.clone().into()
        };
        // The grid under the bar is as wide.
        let room = (*self.body.read(cx))
            .map(|body| f32::from(body.size.width) - 2.0 * dock.pad_x - 2.0 * dock.gap - MARK_W);
        let mut mark = KindMark::new("plot-mark", self.host.mark);
        if let Some(color) = self.host.color {
            mark = mark.color(color);
        }
        BarHeader::new("plot-bar")
            .debug_selector("plot-bar")
            .pad_x(dock.pad_x)
            .leading(mark)
            .title(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(dock.gap))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.muted().solid())
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_color(p.ink(2).solid())
                            .font_weight(weight::MEDIUM)
                            .child(title),
                    )
                    // Cut before the page's own name is.
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .map(|mut el| {
                                el.style().flex_shrink = Some(20.0);
                                el
                            })
                            .child(t(cx, k::TITLE)),
                    ),
            )
            .trailing(self.tools(room, window, cx))
    }

    /// On a phone the page's own head names the grid: its tools alone, in a
    /// row that goes on sideways.
    fn phone_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .w_full()
            .h(px(44.0))
            .flex_none()
            .child(
                scroll_x("plot-bar", cx)
                    .debug_selector(|| "plot-bar".into())
                    .restrict_scroll_to_axis()
                    .size_full()
                    .px(px(space::S1))
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(self.tools(None, window, cx)),
            )
            .child(dr_ui::touch::pans_sideways())
    }

    /// What is done to the grid.
    /// 批注, ＋行, ＋列, 适应, 清空: their words, or where `room` (the bar's
    /// own width) leaves the page's name nothing, only their icons.
    fn tools(
        &self,
        room: Option<f32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        type Act = fn(&mut PlotPlanner, &gpui::ClickEvent, &mut Window, &mut Context<PlotPlanner>);
        // Two 「＋」 without their words would be the same.
        let tools: [(&'static str, SharedString, Icon, Icon, Act); 5] = [
            (
                "plot-comment",
                t(cx, keys::v3_review::COMMENT_BUTTON),
                Icon::CommentPlus,
                Icon::CommentPlus,
                |p, e, window, cx| p.comment_selected_cell(Some(e.position()), window, cx),
            ),
            (
                "plot-add-row",
                t(cx, k::ADD_ROW_SHORT),
                Icon::Plus,
                Icon::InsertRow,
                |p, _, window, cx| p.add_line(Axis::Row, window, cx),
            ),
            (
                "plot-add-column",
                t(cx, k::ADD_COLUMN_SHORT),
                Icon::Plus,
                Icon::InsertCol,
                |p, _, window, cx| p.add_line(Axis::Column, window, cx),
            ),
            (
                "plot-fit",
                t(cx, k::FIT),
                Icon::Fullscreen,
                Icon::Fullscreen,
                |p, _, window, cx| p.fit(window, cx),
            ),
            (
                "plot-clear",
                t(cx, k::CLEAR),
                Icon::Eraser,
                Icon::Eraser,
                |p, _, window, cx| p.ask_clear(window, cx),
            ),
        ];
        let words = room.is_none_or(|room| {
            let all: f32 = tools
                .iter()
                .map(|(_, label, ..)| Button::text_width(label, window, cx) + space::S0)
                .sum();
            room - all >= BAR_NAME_W
        });
        let no_cell = self.resolved_selected_cell(window, cx).is_none();
        div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(space::S0))
            .children(tools.map(|(id, label, icon, alone, act)| {
                let disabled = id == "plot-comment" && no_cell;
                let act = cx.listener(move |p, e: &gpui::ClickEvent, window, cx| {
                    act(p, e, window, cx);
                });
                if words {
                    Button::new(id, label)
                        .text()
                        .small()
                        .icon(icon)
                        .disabled(disabled)
                        .on_click(act)
                        .into_any_element()
                } else {
                    div()
                        .debug_selector(move || id.into())
                        .child(
                            PanelIconButton::new(id, alone)
                                .label(label)
                                .disabled(disabled)
                                .on_click(act),
                        )
                        .into_any_element()
                }
            }))
    }

    /// The grid: column heads along the top, lanes down the left, the slips;
    /// both axes scroll; the grip on the table's corner.
    fn body(
        &self,
        size: CellSize,
        head_w: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let display = CellSize {
            w: size.w,
            h: display_cell_height(size.h, theme.density),
        };
        let col_head_h = display_col_header_height(theme.density);
        let cols = self.grid.cols.clone();
        let rows = self.grid.rows.clone();
        let table_w = head_w + display.w * cols.len() as f32;
        let mut header = div()
            .flex()
            .flex_row()
            .h(px(col_head_h))
            .child(div().w(px(head_w)).h_full().flex_none());
        for c in &cols {
            header = header.child(self.col_head(c, display.w, window, cx));
        }
        let mut table = div()
            .relative()
            .w(px(table_w))
            .flex_none()
            .flex()
            .flex_col()
            .mr(px(TABLE_MARGIN))
            .mb(px(TABLE_MARGIN))
            .child(header);
        for (ri, r) in rows.iter().enumerate() {
            let mut row = div()
                .flex()
                .flex_row()
                .h(px(display.h))
                .child(self.row_head(r, head_w, display.h, window, cx));
            for c in &cols {
                row = row.child(self.cell(r, c, ri, display, window, cx));
            }
            table = table.child(row);
        }
        let phone = theme.touch();
        if !phone {
            table = table.child(self.grip(window, cx));
        }
        // The live size, in the table's empty corner.
        let badge = self.live.map(|live| {
            div()
                .absolute()
                .top(px(4.0))
                .left(px(2.0))
                .h(px(22.0))
                .flex()
                .items_center()
                .px(px(4.0))
                .rounded(px(radius::XS))
                .bg(p.desk.solid())
                .font_role(Role::Index)
                .type_px(s.micro, s.line_micro)
                .text_color(p.muted().solid())
                .child(format!("{} × {}", live.w, live.h))
        });
        // After the scroller's prepaint has kept its offset inside the
        // table: where a fitted grid stands once laid out.
        let (fitted, scroll) = (self.fitted.clone(), self.scroll.clone());
        let fitted_at = canvas(
            move |_, _, _| {
                if let Some(f) = fitted.get()
                    && f.scroll.is_none()
                {
                    fitted.set(Some(Fitted {
                        scroll: Some(scroll.offset()),
                        ..f
                    }));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0();
        if phone {
            // The page carries it up and down; it goes sideways itself.
            return div()
                .id("plot-body")
                .relative()
                .w_full()
                .flex_none()
                .child(self.measured(cx))
                .child(
                    scroll_x("plot-scroll", cx)
                        .debug_selector(|| "plot-scroll".into())
                        .restrict_scroll_to_axis()
                        .w_full()
                        .track_scroll(&self.scroll)
                        .child(table),
                )
                .child(dr_ui::touch::pans_sideways())
                .child(fitted_at)
                .into_any_element();
        }
        div()
            .id("plot-body")
            .group("plot-body")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(self.measured(cx))
            .child(
                div()
                    .id("plot-scroll")
                    .debug_selector(|| "plot-scroll".into())
                    .overflow_scroll()
                    .shares_wheel(&self.scroll)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .track_scroll(&self.scroll)
                    .child(table),
            )
            .child(fitted_at)
            .children(badge)
            .into_any_element()
    }

    fn col_head(
        &self,
        line: &Line,
        w: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let group = SharedString::from(format!("plot-col-head-{}", line.id));
        let area = self.fields.get(&Field::Col(line.id.clone())).cloned();
        div()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .w(px(w))
            .h_full()
            .flex_none()
            .pl(px(10.0))
            .pr(px(6.0))
            .flex()
            .items_center()
            .font_role(Role::Index)
            .type_px(COL_LABEL_PX, COL_LABEL_LINE)
            .text_color(p.muted().solid())
            .hover(|s| s.text_color(p.ink(1).solid()))
            .child(
                div()
                    .w_full()
                    .pr(px(18.0))
                    .max_h(px(2.0 * COL_LABEL_LINE + 2.0))
                    .overflow_hidden()
                    .children(area),
            )
            .child(self.menu_button(Axis::Column, &line.id, group, window, cx))
            .into_any_element()
    }

    fn row_head(
        &self,
        line: &Line,
        w: f32,
        h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let group = SharedString::from(format!("plot-row-head-{}", line.id));
        let area = self.fields.get(&Field::Row(line.id.clone())).cloned();
        div()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .w(px(w))
            .h(px(h))
            .flex_none()
            .pl(px(14.0))
            .pr(px(self.row_label_end(window, cx)))
            .flex()
            .items_center()
            .font_role(Role::Structure)
            .font_weight(weight::MEDIUM)
            .type_px(ROW_LABEL_PX, ROW_LABEL_LINE)
            .text_color(p.ink(2).solid())
            .hover(|s| s.text_color(p.ink(1).solid()))
            .child(
                div()
                    .debug_selector(|| format!("plot-row-label-{}", line.id))
                    .w_full()
                    .max_h(px(3.0 * ROW_LABEL_LINE + 2.0))
                    .overflow_hidden()
                    .children(area),
            )
            .child(self.menu_button(Axis::Row, &line.id, group, window, cx))
            .into_any_element()
    }

    /// The header's ⋯: shows under the pointer (and while its menu is open)
    /// over the label's end, on the header's own colour.
    fn menu_button(
        &self,
        axis: Axis,
        id: &str,
        group: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let anchor = overlay::use_bounds(menu_anchor_id(id), window, cx);
        let open = self
            .menu
            .as_ref()
            .is_some_and(|(a, i)| *a == axis && i == id);
        let line = id.to_owned();
        div()
            .absolute()
            .right(px(0.0))
            .top_0()
            .bottom_0()
            .flex()
            .items_center()
            .when(!open && !theme.touch(), |el| {
                el.invisible().group_hover(group, |s| s.visible())
            })
            .child(
                div()
                    .id(SharedString::from(format!("plot-menu-{id}")))
                    .debug_selector(|| format!("plot-menu-{id}"))
                    .relative()
                    .size(px(if theme.touch() { TOUCH_MENU } else { 18.0 }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(radius::XS))
                    .bg(p.desk.solid())
                    .cursor_pointer()
                    .child(overlay::probe(anchor))
                    .child(sand::icon(
                        Icon::More,
                        14.0,
                        if open { p.ink(1) } else { p.ink(4) }.solid(),
                    ))
                    .on_click(
                        cx.listener(move |p, _, window, cx| p.toggle_menu(axis, &line, window, cx)),
                    ),
            )
    }

    /// One slip: the page's white parted by half-pixel lines of the desk
    /// colour; the slip holds a resting line of clear glass (an empty one
    /// only under the pointer or the caret).
    fn cell(
        &self,
        row: &Line,
        col: &Line,
        row_index: usize,
        size: CellSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let dense = theme.density == Density::Dense;
        let (cell_px, cell_py) = if dense {
            (space::S1, space::S0)
        } else {
            (5.0, 3.0)
        };
        let (slip_px, slip_py) = if dense {
            (space::S3, space::S1)
        } else {
            (9.0, 6.0)
        };
        let field = Field::Cell(row.id.clone(), col.id.clone());
        let area = self.fields.get(&field).cloned();
        let empty = self.grid.cell(&row.id, &col.id).is_empty();
        let focused = area
            .as_ref()
            .is_some_and(|a| a.focus_handle(cx).is_focused(window));
        let id = SharedString::from(format!("plot-slip-{}-{}", row.id, col.id));
        let kind = if empty {
            GlassKind::Hidden
        } else {
            GlassKind::Rest
        };
        let slip = glass::glass_box(
            id.clone(),
            kind,
            Mode::default(),
            focused,
            Spec::new(Tone::Clear, radius::SM).filled(p.page),
            window,
            cx,
        );
        let pressed_area = area.clone();
        let placeholder = (empty && area.is_some()).then(|| {
            div()
                .absolute()
                .top(px(slip_py))
                .left(px(slip_px))
                .text_color(p.ink(5).solid())
                .when(!focused, |el| {
                    el.invisible().group_hover(id.clone(), |s| s.visible())
                })
                .child(t(cx, k::EMPTY_CELL))
        });
        let cell_ul = self
            .workspace
            .as_ref()
            .zip(self.shell_book.as_ref())
            .and_then(|(ws, book)| {
                let ids = book
                    .v3()
                    .map(|b| b.plot_cell_comments(&self.host.node, &self.module, &row.id, &col.id))
                    .unwrap_or_default();
                dr_shell::comment_underline(
                    SharedString::from(format!("plot-cell-ul-{}-{}", row.id, col.id)),
                    ids,
                    ws.clone(),
                    cx,
                )
            })
            .map(|ul| {
                div()
                    .absolute()
                    .left(px(slip_px))
                    .right(px(slip_px))
                    .bottom(px(space::S0))
                    .child(ul)
            });
        let select_r = row.id.clone();
        let undo_field = field.clone();
        let select_c = col.id.clone();
        paper::flat_surface(
            p.page,
            div()
                .w(px(size.w))
                .h(px(size.h))
                .flex_none()
                .px(px(cell_px))
                .py(px(cell_py))
                .border_l(px(surface::HAIRLINE))
                .when(row_index > 0, |el| el.border_t(px(surface::HAIRLINE)))
                .border_color(p.desk.solid())
                .child(
                    slip.group(id.clone())
                        .debug_selector(move || id.to_string())
                        .role(gpui::Role::Group)
                        .aria_label(if empty {
                            t(cx, k::EMPTY_CELL)
                        } else {
                            self.grid.cell(&row.id, &col.id).to_owned().into()
                        })
                        .relative()
                        .size_full()
                        .px(px(slip_px))
                        .py(px(slip_py))
                        .rounded(px(radius::SM))
                        // Long text is cut at the bottom. Closing punctuation
                        // wraps inside the slip, as in the old contenteditable.
                        .overflow_y_hidden()
                        .cursor_text()
                        .font_role(Role::Ui)
                        .type_px(CELL_PX, CELL_LINE)
                        .text_color(p.ink(2).solid())
                        .capture_action(cx.listener(
                            move |p, _: &dr_ui::input::field::Undo, window, cx| {
                                if p.undo_paste(&undo_field, window, cx) {
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        .capture_action(cx.listener(
                            move |p, _: &dr_ui::input::field::Paste, window, cx| {
                                if let Some(text) =
                                    cx.read_from_clipboard().and_then(|item| item.text())
                                    && p.paste_block(&field, &text, window, cx)
                                {
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        // A press anywhere on the slip types into it: off the
                        // text (its padding, the space below the last row) the
                        // caret lands nearest the point. The field itself takes
                        // presses on its text and stops the planner taking
                        // focus back; a press beside it must stop that too.
                        .when_some(pressed_area, |el, area| {
                            el.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |p, event: &MouseDownEvent, window, cx| {
                                    p.selected_cell = Some((select_r.clone(), select_c.clone()));
                                    if !window.default_prevented() {
                                        area.update(cx, |a, cx| a.press_beside(event, window, cx));
                                        window.prevent_default();
                                    }
                                    cx.notify();
                                }),
                            )
                        })
                        .children(placeholder)
                        .children(area)
                        .children(cell_ul),
                ),
        )
        .into_any_element()
    }

    /// The grip on the table's corner: drag to size the cells by hand.
    fn grip(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let dragging = self.drag.is_some();
        div()
            .id("plot-grip")
            .absolute()
            .right(px(-9.0))
            .bottom(px(-9.0))
            .size(px(18.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor(gpui::CursorStyle::ResizeUpLeftDownRight)
            .when(!dragging, |el| {
                el.opacity(0.0)
                    .group_hover("plot-body", |s| s.opacity(0.75))
                    .hover(|s| s.opacity(1.0))
            })
            .child(sand::icon(
                Icon::Grip,
                12.0,
                if dragging { p.ink(1) } else { p.ink(4) }.solid(),
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|p, e: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    p.start_drag(e.position, cx);
                }),
            )
    }

    /// Records where the grid was laid out, and draws once more when it is
    /// another width than the bar above it was drawn for.
    fn measured(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let body = self.body.clone();
        let this = cx.entity().downgrade();
        canvas(
            move |bounds, _, cx| {
                let width = |b: &Option<gpui::Bounds<gpui::Pixels>>| b.map(|b| b.size.width);
                let before = width(body.read(cx));
                body.update(cx, |b, _| *b = Some(bounds));
                if before != Some(bounds.size.width) {
                    cx.defer(move |cx| {
                        this.update(cx, |_, cx| cx.notify()).ok();
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// While the grip is dragged: the pointer anywhere in the window moves
    /// it, letting go stores the size.
    fn drag_capture(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let moving = this.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        moving.update(cx, |p, cx| p.drag_to(e.position, cx)).ok();
                    }
                });
                let up = this.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                        up.update(cx, |p, cx| p.end_drag(window, cx)).ok();
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    /// The header menu: rename; move back and forward; insert before and
    /// after; delete (with how many slips it clears).
    fn menu_float(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (axis, id) = self.menu.clone()?;
        let anchor = *overlay::use_bounds(menu_anchor_id(&id), window, cx).read(cx);
        let anchor = anchor?;
        let theme = Theme::of(window, cx);
        let i = self.grid.index(axis, &id)?;
        let n = self.grid.lines(axis).len();
        let filled = self.grid.filled(axis, &id);
        let row = axis == Axis::Row;
        let pick = |r: SharedString, c: SharedString| if row { r } else { c };
        let on = |f: fn(&mut PlotPlanner, Axis, &str, &mut Window, &mut Context<PlotPlanner>)| {
            let id = id.clone();
            cx.listener(move |p, _: &gpui::ClickEvent, window, cx| f(p, axis, &id, window, cx))
        };
        let mut delete = MenuItem::new(
            "plot-head-delete",
            Icon::Trash,
            pick(t(cx, k::DELETE_ROW), t(cx, k::DELETE_COLUMN)),
        )
        .danger()
        .disabled(n <= 1)
        .on_click(on(|p, a, id, w, cx| p.remove_line(a, id, w, cx)));
        if filled > 0 {
            delete = delete.trailing(tf(cx, k::DELETE_CLEARS, &[("count", &filled)]));
        }
        let menu = Menu::new("plot-head-menu")
            .item(
                MenuItem::new("plot-head-rename", Icon::Edit, t(cx, k::RENAME))
                    .on_click(on(|p, a, id, w, cx| p.rename_line(a, id, w, cx))),
            )
            .separator(&theme)
            .item(
                MenuItem::new(
                    "plot-head-back",
                    if row {
                        Icon::ChevronUp
                    } else {
                        Icon::ChevronLeft
                    },
                    pick(t(cx, k::MOVE_UP), t(cx, k::MOVE_LEFT)),
                )
                .disabled(i == 0)
                .on_click(on(|p, a, id, w, cx| p.move_line(a, id, -1, w, cx))),
            )
            .item(
                MenuItem::new(
                    "plot-head-forward",
                    if row {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    },
                    pick(t(cx, k::MOVE_DOWN), t(cx, k::MOVE_RIGHT)),
                )
                .disabled(i + 1 >= n)
                .on_click(on(|p, a, id, w, cx| p.move_line(a, id, 1, w, cx))),
            )
            .separator(&theme)
            .item(
                MenuItem::new(
                    "plot-head-before",
                    if row {
                        Icon::InsertRow
                    } else {
                        Icon::InsertCol
                    },
                    pick(t(cx, k::INSERT_ROW_ABOVE), t(cx, k::INSERT_COLUMN_LEFT)),
                )
                .on_click(on(|p, a, id, w, cx| p.insert_line(a, id, true, w, cx))),
            )
            .item(
                MenuItem::new(
                    "plot-head-after",
                    if row {
                        Icon::InsertRow
                    } else {
                        Icon::InsertCol
                    },
                    pick(t(cx, k::INSERT_ROW_BELOW), t(cx, k::INSERT_COLUMN_RIGHT)),
                )
                .on_click(on(|p, a, id, w, cx| p.insert_line(a, id, false, w, cx))),
            )
            .separator(&theme)
            .item(delete);
        let close = cx.listener(move |p, e: &gpui::MouseDownEvent, _, cx| {
            // The ⋯ toggles it itself.
            if anchor.contains(&e.position) {
                return;
            }
            p.menu = None;
            cx.notify();
        });
        Some(
            overlay::float(
                Place::Rect {
                    rect: anchor,
                    align: Align::Start,
                    gap: 4.0,
                },
                Layer::Popover,
                div()
                    .id("plot-head-menu-float")
                    .occlude()
                    .on_mouse_down_out(close)
                    .child(menu),
            )
            .into_any_element(),
        )
    }
}

fn display_cell_height(cell_h: f32, density: Density) -> f32 {
    if density != Density::Dense {
        cell_h
    } else {
        let dock = density.dock();
        (cell_h * (dock.cell_height / DockSpace::STANDARD.cell_height))
            .round()
            .max(dock.cell_height)
    }
}

fn display_col_header_height(density: Density) -> f32 {
    if density != Density::Dense {
        COL_HEADER_H
    } else {
        let dock = density.dock();
        (COL_HEADER_H - (DockSpace::STANDARD.head_height - dock.head_height)).max(24.0)
    }
}

fn menu_anchor_id(line: &str) -> SharedString {
    SharedString::from(format!("plot-menu-anchor-{line}"))
}

/// 清空's question: everything typed in the grid goes; rows, columns and
/// size stay.
pub struct ClearDialog {
    planner: gpui::WeakEntity<PlotPlanner>,
    focus: FocusHandle,
}

impl ClearDialog {
    /// The question for `planner`'s 清空 (shown by [`PlotPlanner::ask_clear`]).
    pub fn new(planner: gpui::WeakEntity<PlotPlanner>, cx: &mut Context<Self>) -> ClearDialog {
        ClearDialog {
            planner,
            focus: cx.focus_handle(),
        }
    }
}

impl Focusable for ClearDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ClearDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity().entity_id();
        // The window is busy with the click or key; close once it is over.
        let close = move |_: &mut Window, cx: &mut App| {
            cx.defer(move |cx| dr_shell::dialogs::hide(cx, me));
        };
        let cancel = close;
        let planner = self.planner.clone();
        div()
            .track_focus(&self.focus)
            .key_context("PlotClearDialog")
            .on_action(move |_: &dr_shell::actions::Dismiss, window, cx| close(window, cx))
            .child(
                dr_ui::components::Dialog::new("plot-clear-dialog", t(cx, k::CLEAR_TITLE))
                    .body(
                        div()
                            .text_color(Theme::of(window, cx).palette.ink(2).solid())
                            .child(t(cx, dr_i18n::keys::k4_pages::CLEAR_GRID_CONFIRM)),
                    )
                    .on_close(close)
                    .action(
                        Button::new("plot-clear-cancel", t(cx, keys::common::CANCEL))
                            .on_click(move |_, window, cx| cancel(window, cx)),
                    )
                    .action(
                        Button::new("plot-clear-confirm", t(cx, k::CLEAR))
                            .danger()
                            .on_click(move |_, window, cx| {
                                planner.update(cx, |p, cx| p.clear(window, cx)).ok();
                                close(window, cx);
                            }),
                    ),
            )
    }
}

impl Drafts for PlotPlanner {
    fn rest(&mut self, cx: &mut Context<Self>) {
        self.store_typed(cx);
    }

    fn drain(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Drain {
        self.store_typed(cx);
        self.pump_ratio(cx);
        if self.writing.is_some()
            || self.reading.is_some()
            || self.ratio_writing
            || self.ratio_io.is_some()
        {
            return Drain::Pending;
        }
        if self.save_failed()
            || !self.queue.is_empty()
            || !self.typed.is_empty()
            || self.ratio_pending.is_some()
        {
            let label = t(cx, keys::k4_pages::SAVE_FAILED);
            let said = dr_shell::workspace::toast::offer_text(label, &self.host.title);
            return Drain::Failed(said.into());
        }
        Drain::Ready
    }
}
