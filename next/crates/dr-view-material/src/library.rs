//! The right sidebar's 素材库 tab (`LibraryPanel` and `LibraryHead`, desktop):
//! format-5 file library with list & masonry views, automatic
//! `当前` pinning and `其他` deduplication, nested asset folders (`素材夹`),
//! hover cards with `用在` usage jumps, and `最近删除`.

#[cfg(test)]
#[path = "library_v3_tests.rs"]
mod v3_tests;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use dr_i18n::keys;
use dr_shell::book::{Book, MaterialInfo};
use dr_shell::nav::{Open, Target};
use dr_shell::pages::{LibraryPaneGeometry, PageViewHost};
use dr_shell::strings::{tf, tp};
use dr_shell::workspace::FillPlace;
use dr_shell::{Settings, Workspace, t};
use dr_ui::Theme;
use dr_ui::components::{
    DEFAULT_WIDTH_RATIO, Placed, Reflow, ReflowAnchor, SHEET_MIN_WIDTH, SheetResizeDrag,
    on_second_click, resize_ratio_from_drag, side_sheet_width,
};
use dr_ui::fonts::Role;
use dr_ui::input::field::{FieldEvent, TextField};
use dr_ui::style::DrStyled;
use dr_ui::tokens::{radius, surface};
use dr_workspace::Workspace as Library;
use dr_workspace::commands::asset::{AssetFolderInfo, AssetInfo};
use dr_workspace::dto::GroupInfo;
use futures::FutureExt as _;
use gpui::{
    App, AppContext as _, ClickEvent, ClipboardEntry, Context, DragMoveEvent, ElementId, Entity,
    FocusHandle, Focusable, IntoElement, KeyBinding, ParentElement, PathPromptOptions, Render,
    ScrollHandle, SharedString, Styled, Subscription, Task, WeakEntity, Window, actions, div,
    point, px,
};
use serde_json::json;

use crate::folders::{self, Entry, Picker, Selection, Tree};
use crate::import;
use crate::library_data::{self, CurrentItem, LibrarySnapshot, ResolvedUsage, UsageChange};
use crate::page::{MediaKind, MediaPage};

actions!(
    material_library,
    [
        /// Every row of the library.
        SelectAll,
        /// Lets go of the selection.
        ClearSelection,
        /// Imports the images or files on the clipboard.
        PasteFiles,
    ]
);

/// The key context of the library's rows.
pub const KEY_CONTEXT: &str = "MaterialLibrary";

/// Device-memory key persisting list vs. masonry across restarts.
pub const VIEW_MEMORY_KEY: &str = "material-library-view";

/// Device-memory key persisting masonry flattened-leaves mode across restarts.
pub const MASONRY_FLATTEN_FOLDERS_MEMORY_KEY: &str = "material-library-masonry-expanded";

/// What the masonry is laid out from: the width it has, and `full_w`, what
/// it would have without the side sheet, which its cards are sized by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MasonryWidthPlan {
    Settled {
        main_w: f32,
        full_w: f32,
    },
    Animating {
        narrow_w: f32,
        wide_w: f32,
        full_w: f32,
        progress: f32,
    },
}

pub(crate) fn geom_is_settled(geom: LibraryPaneGeometry) -> bool {
    (!geom.filled && geom.fill_progress <= 0.0) || (geom.filled && geom.fill_progress >= 1.0)
}

/// What the side sheet leaves the list of a library `total_w` wide.
pub(crate) fn width_beside_sheet(total_w: f32, ratio: f32) -> f32 {
    (total_w - side_sheet_width(total_w, ratio, SHEET_MIN_WIDTH)).max(40.0)
}

/// Where the masonry's cards stand down the list, for [`ReflowAnchor`]. The
/// grids keep what is between them (headings) from one width to another, so
/// a grid is where it was last drawn, moved by as much as the grids above it
/// grew.
#[derive(Default)]
pub(crate) struct Grids {
    /// This frame's, top to bottom.
    laid: RefCell<Vec<Grid>>,
    drawn: DrawnGrids,
}

/// Each grid's top and height when it was last drawn.
pub(crate) type DrawnGrids = Rc<RefCell<HashMap<String, (f32, f32)>>>;

struct Grid {
    id: String,
    height: f32,
    /// The keys of its cards and where they stand in it.
    cards: Vec<(String, Placed)>,
}

impl Grids {
    pub(crate) fn begin(&self) {
        self.laid.borrow_mut().clear();
    }

    pub(crate) fn lay(&self, id: &str, height: f32, cards: Vec<(String, Placed)>) {
        self.laid.borrow_mut().push(Grid {
            id: id.to_owned(),
            height,
            cards,
        });
    }

    pub(crate) fn drawn(&self) -> DrawnGrids {
        self.drawn.clone()
    }

    /// Every card's place down the list in this frame.
    pub(crate) fn places(&self) -> Vec<(String, Placed)> {
        let drawn = self.drawn.borrow();
        let mut grown = 0.0;
        let mut out = Vec::new();
        for grid in self.laid.borrow().iter() {
            let Some((top, height)) = drawn.get(&grid.id) else {
                continue;
            };
            let top = top + grown;
            grown += grid.height - height;
            out.extend(
                grid.cards
                    .iter()
                    .map(|(key, (a, b))| (key.clone(), (top + a, top + b))),
            );
        }
        out
    }
}

/// List or masonry (`v5-tracks.md` line 393).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    List,
    Masonry,
}

impl ViewMode {
    pub fn from_stored(raw: Option<&str>) -> Self {
        match raw {
            Some("masonry") => Self::Masonry,
            _ => Self::List,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Masonry => "masonry",
        }
    }
}

/// The library's shortcuts: ⌘A, Esc, ⌘V (Ctrl off macOS).
pub fn bindings() -> Vec<KeyBinding> {
    let (all, paste) = if cfg!(target_vendor = "apple") {
        ("cmd-a", "cmd-v")
    } else {
        ("ctrl-a", "ctrl-v")
    };
    vec![
        KeyBinding::new(all, SelectAll, Some(KEY_CONTEXT)),
        KeyBinding::new("escape", ClearSelection, Some(KEY_CONTEXT)),
        KeyBinding::new(paste, PasteFiles, Some(KEY_CONTEXT)),
    ]
}

/// Rows being dragged: a selection of materials and folders. Shared across the
/// library, `MediaModule`, and `dr-editor` prose drop targets.
pub type MaterialDrag = dr_ui::AssetDrag;

pub(crate) fn make_drag(book: String, sel: Selection, label: SharedString) -> MaterialDrag {
    MaterialDrag {
        book,
        assets: sel.materials,
        folders: sel.folders,
        label,
    }
}

pub(crate) fn drag_selection(drag: &MaterialDrag) -> Selection {
    Selection {
        folders: drag.folders.clone(),
        materials: drag.assets.clone(),
    }
}

/// What follows the pointer while rows are dragged.
pub(crate) struct DragGhost {
    pub(crate) label: SharedString,
}

impl Render for DragGhost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        div()
            .px(px(10.0))
            .py(px(4.0))
            .rounded(px(radius::SM))
            .bg(p.page.solid())
            .border(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .shadow_md()
            .font_role(Role::Ui)
            .type_px(s.secondary, s.line_body)
            .text_color(p.ink(1).solid())
            .child(self.label.clone())
    }
}

pub(crate) struct Renaming {
    pub(crate) key: String,
    pub(crate) busy: bool,
    pub(crate) error: bool,
    pub(crate) field: Entity<TextField>,
    pub(crate) _sub: Subscription,
}

/// The rows of the 素材库 tab.
pub struct LibraryPanel {
    pub(crate) shell: WeakEntity<Workspace>,
    pub(crate) lib: Option<Library>,
    pub(crate) book: Rc<Book>,
    pub(crate) book_epoch: u64,
    pub(crate) focus: FocusHandle,
    pub(crate) scroll: ScrollHandle,
    pub(crate) list_width: f32,
    pub(crate) pane_geometry: Option<LibraryPaneGeometry>,
    pub(crate) last_settled_main_w: Option<f32>,
    pub(crate) unfill_start_w: Option<f32>,
    pub(crate) view_mode: ViewMode,
    /// Folder drilled into while in `ViewMode::Masonry`.
    pub(crate) masonry_folder: Option<String>,
    pub(crate) masonry_flatten_folders: bool,
    pub(crate) collapsed: HashSet<String>,
    pub(crate) current_collapsed: bool,
    pub(crate) other_collapsed: bool,
    pub(crate) trash_collapsed: bool,
    pub(crate) picker: Picker,
    /// Where new folders and imports go by default.
    pub(crate) current_folder: Option<String>,
    pub(crate) renaming: Option<Renaming>,
    /// `(key, select_all)` to open inline rename as soon as its row is drawn.
    pub(crate) rename_when_shown: Option<(String, bool)>,
    /// Asset id to expand, scroll to, and sand-flash once drawn.
    pub(crate) pending_reveal: Option<String>,
    /// Key whose hover card has `移到素材夹` unfolded.
    pub(crate) move_open_for: Option<String>,
    /// A row whose hover card is held open (captures).
    pub(crate) card_open: Option<String>,
    pub(crate) sheet_asset: Option<String>,
    pub(crate) sheet_page: Option<Entity<MediaPage>>,
    pub(crate) sheet_width_ratio: f32,
    /// The card kept in place when the masonry gets more or less room.
    pub(crate) anchor: RefCell<ReflowAnchor>,
    pub(crate) grids: Grids,
    pub(crate) importing: usize,
    pub(crate) snapshot: Option<LibrarySnapshot>,
    pub(crate) snapshot_stale: bool,
    /// The book changed since `snapshot` was read: the next draw reads it
    /// again. A panel nobody sees is not drawn, so it reads nothing.
    pub(crate) snapshot_wanted: bool,
    pub(crate) snapshot_gen: u64,
    pub(crate) snapshot_task: Option<Task<()>>,
    pub(crate) bus_sub: Option<dr_workspace::events::Subscription>,
    pub(crate) pending: Vec<Task<()>>,
    pub(crate) _subs: Vec<Subscription>,
}

impl Focusable for LibraryPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Runs `work` on the library off the main thread, then `done` on the panel.
pub(crate) fn spawn_lib<R: Send + 'static>(
    lib: Option<Library>,
    scope: (String, u64),
    cx: &mut Context<LibraryPanel>,
    work: impl FnOnce(&Library) -> R + Send + 'static,
    done: impl FnOnce(&mut LibraryPanel, R, &mut Context<LibraryPanel>) + 'static,
) {
    let Some(lib) = lib else {
        return;
    };
    let task = cx.background_executor().spawn(async move { work(&lib) });
    cx.spawn(async move |this, cx| {
        let out = task.await;
        this.update(cx, |p, cx| {
            if p.book.id == scope.0 && p.book_epoch == scope.1 {
                done(p, out, cx);
            }
        })
        .ok();
    })
    .detach();
}

impl LibraryPanel {
    pub fn new(
        shell: WeakEntity<Workspace>,
        lib: Option<Library>,
        book: Rc<Book>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> LibraryPanel {
        let stored_view = Settings::device_memory(cx, VIEW_MEMORY_KEY);
        let view_mode = ViewMode::from_stored(stored_view.as_ref().and_then(|v| v.as_str()));
        let masonry_flatten_folders =
            Settings::device_memory(cx, MASONRY_FLATTEN_FOLDERS_MEMORY_KEY)
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
        let pending_locate = take_queued_locate(cx);
        let mut subs = Vec::new();
        subs.push(cx.observe_global::<dr_shell::ReviewFocus>(|_, cx| cx.notify()));
        if shell.upgrade().is_some() {
            cx.spawn(async move |this, cx| {
                this.update(cx, |p, cx| {
                    if let Some(ws) = p.shell.upgrade() {
                        let book = ws.read(cx).book.clone();
                        p.set_book(book, cx);
                    }
                })
                .ok()
            })
            .detach();
        }
        if let Some(ws) = shell.upgrade() {
            subs.push(cx.observe(&ws, |panel, ws, cx| {
                if !ws.read(cx).is_filled(FillPlace::Right) && panel.sheet_asset.is_some() {
                    panel.sheet_asset = None;
                    panel.sheet_page = None;
                }
                let book = ws.read(cx).book.clone();
                if !Rc::ptr_eq(&book, &panel.book) {
                    panel.set_book(book, cx);
                } else {
                    cx.notify();
                }
            }));
        }
        follow_releases(cx);
        {
            let weak = cx.entity().downgrade();
            let made = cx.default_global::<Panels>();
            made.open.retain(|p| p.upgrade().is_some());
            made.open.push(weak);
        }
        let mut panel = LibraryPanel {
            shell,
            lib,
            book: Rc::default(),
            book_epoch: 0,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            list_width: 276.0,
            pane_geometry: None,
            last_settled_main_w: None,
            unfill_start_w: None,
            view_mode,
            masonry_folder: None,
            masonry_flatten_folders,
            collapsed: HashSet::new(),
            current_collapsed: false,
            other_collapsed: false,
            trash_collapsed: false,
            picker: Picker::default(),
            current_folder: None,
            renaming: None,
            rename_when_shown: None,
            pending_reveal: pending_locate,
            move_open_for: None,
            card_open: None,
            sheet_asset: None,
            sheet_page: None,
            sheet_width_ratio: DEFAULT_WIDTH_RATIO,
            anchor: RefCell::default(),
            grids: Grids::default(),
            importing: 0,
            snapshot: None,
            snapshot_stale: true,
            snapshot_wanted: false,
            snapshot_gen: 0,
            snapshot_task: None,
            bus_sub: None,
            pending: Vec::new(),
            _subs: subs,
        };
        if !book.id.is_empty() {
            panel.set_book(book, cx);
            // Reset epoch to 0 on initial construction so unit tests start cleanly.
            panel.book_epoch = 0;
            panel.reload_snapshot(cx);
        }
        panel
    }

    pub(crate) fn book_id(&self) -> String {
        self.book.id.clone()
    }

    pub fn book(&self) -> &Rc<Book> {
        &self.book
    }

    pub fn view_mode(&self) -> ViewMode {
        self.view_mode
    }

    /// Whether the side sheet is open beside the filled library.
    pub(crate) fn has_side_sheet(&self, cx: &App) -> bool {
        let filled = self
            .pane_geometry
            .map_or_else(|| self.is_filled(cx), |g| g.filled);
        filled && self.sheet_asset.is_some() && self.sheet_page.is_some()
    }

    fn sync_settled_width(&mut self, cx: &App) {
        let Some(geom) = self.pane_geometry else {
            return;
        };
        if !geom_is_settled(geom) {
            return;
        }
        let target = if self.has_side_sheet(cx) {
            width_beside_sheet(geom.drawn_w, self.sheet_width_ratio)
        } else {
            geom.drawn_w
        };
        self.list_width = target;
        self.last_settled_main_w = Some(target);
    }

    /// Updates pane endpoints and Fill animation progress synchronously from
    /// the shell before `render` runs (no extra `cx.notify()`).
    pub fn set_pane_geometry(&mut self, geom: LibraryPaneGeometry, cx: &App) {
        if geom.drawn_w <= 40.0 || geom.narrow_w <= 40.0 || geom.filled_w <= 40.0 {
            return;
        }
        let was_filled = self.pane_geometry.is_some_and(|g| g.filled);
        if !was_filled && geom.filled {
            self.unfill_start_w = None;
            if !geom_is_settled(geom) {
                self.last_settled_main_w = None;
            }
        } else if was_filled && !geom.filled {
            if geom.fill_progress > 0.0 {
                self.unfill_start_w = self
                    .last_settled_main_w
                    .filter(|w| *w > 40.0)
                    .or(Some(geom.filled_w));
            } else {
                self.unfill_start_w = None;
            }
        } else if geom.filled || geom.fill_progress <= 0.0 {
            self.unfill_start_w = None;
        }
        self.pane_geometry = Some(geom);
        if geom_is_settled(geom) {
            if !self.has_side_sheet(cx) {
                self.list_width = geom.drawn_w;
                self.last_settled_main_w = Some(geom.drawn_w);
            } else if self.last_settled_main_w.is_none() {
                let beside_w = width_beside_sheet(geom.drawn_w, self.sheet_width_ratio);
                self.list_width = beside_w;
                self.last_settled_main_w = Some(beside_w);
            }
        }
    }

    /// The file its sheet is open on stays where it was clicked while the
    /// masonry, wider or narrower, deals its cards into other columns.
    pub(crate) fn hold_in_place(&self, plan: MasonryWidthPlan) {
        let MasonryWidthPlan::Settled { main_w, .. } = plan else {
            self.anchor.borrow_mut().clear();
            return;
        };
        let places = self.grids.places();
        let subject = self.sheet_asset.as_deref().map(folders::material_key);
        let offset = self.scroll.offset();
        let view_top = -f32::from(offset.y);
        let top = self.anchor.borrow_mut().follow(
            Reflow {
                width: main_w,
                view_top,
                view_h: f32::from(self.scroll.bounds().size.height),
                subject: subject.as_deref(),
                settling: false,
            },
            |key| places.iter().find(|(k, _)| k == key).map(|(_, at)| *at),
            |from| {
                places
                    .iter()
                    .filter(|(_, (_, bottom))| *bottom > from)
                    .min_by(|(_, a), (_, b)| a.0.total_cmp(&b.0))
                    .map(|(key, _)| key.clone())
            },
        );
        if (top - view_top).abs() > 0.5 {
            self.scroll.set_offset(point(offset.x, px(-top)));
        }
    }

    pub(crate) fn masonry_width_plan(&self, cx: &App) -> MasonryWidthPlan {
        if let Some(geom) = self.pane_geometry
            && !geom_is_settled(geom)
        {
            let narrow_w = geom.narrow_w;
            let wide_w = if geom.filled {
                if self.has_side_sheet(cx) {
                    width_beside_sheet(geom.filled_w, self.sheet_width_ratio)
                } else {
                    geom.filled_w
                }
            } else {
                self.unfill_start_w.unwrap_or(geom.filled_w)
            };
            if (wide_w - narrow_w).abs() > 1.0 {
                return MasonryWidthPlan::Animating {
                    narrow_w,
                    wide_w,
                    full_w: geom.filled_w,
                    progress: geom.fill_progress.clamp(0.0, 1.0),
                };
            }
        }
        let full_w = match self.pane_geometry {
            Some(geom) if self.has_side_sheet(cx) => geom.drawn_w.max(self.list_width),
            _ => self.list_width,
        };
        MasonryWidthPlan::Settled {
            main_w: self.list_width,
            full_w,
        }
    }

    pub fn set_view_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        if self.view_mode == mode {
            return;
        }
        self.view_mode = mode;
        if mode == ViewMode::List {
            self.masonry_folder = None;
        }
        Settings::set_device_memory(cx, VIEW_MEMORY_KEY, Some(json!(mode.as_str())));
        cx.notify();
    }

    pub fn masonry_flatten_folders(&self) -> bool {
        self.masonry_flatten_folders
    }

    pub fn set_masonry_flatten_folders(&mut self, flatten: bool, cx: &mut Context<Self>) {
        if self.masonry_flatten_folders == flatten {
            return;
        }
        self.masonry_flatten_folders = flatten;
        if flatten {
            self.current_collapsed = false;
            self.other_collapsed = false;
        }
        Settings::set_device_memory(cx, MASONRY_FLATTEN_FOLDERS_MEMORY_KEY, Some(json!(flatten)));
        cx.notify();
    }

    pub fn toggle_masonry_flatten_folders(&mut self, cx: &mut Context<Self>) {
        let next = !self.masonry_flatten_folders;
        self.set_masonry_flatten_folders(next, cx);
    }

    pub fn masonry_folder(&self) -> Option<&str> {
        self.masonry_folder.as_deref()
    }

    pub fn set_masonry_folder(&mut self, folder: Option<String>, cx: &mut Context<Self>) {
        self.current_folder = folder.clone();
        self.masonry_folder = folder;
        cx.notify();
    }

    /// Shows another book's lists (the shell's, or a test's).
    pub fn set_book(&mut self, book: Rc<Book>, cx: &mut Context<Self>) {
        let changed_book = self.book.id != book.id;
        if changed_book {
            self.book_epoch += 1;
            self.renaming = None;
            self.rename_when_shown = None;
            self.current_folder = None;
            self.collapsed.clear();
            self.masonry_folder = None;
            self.move_open_for = None;
            self.sheet_asset = None;
            self.sheet_page = None;
            self.importing = 0;
            self.picker.clear();
            self.snapshot = None;
            if let Some(ws) = self.shell.upgrade() {
                let ws_ref = ws.read(cx);
                if ws_ref.book_id == book.id {
                    if let Some(arr) = ws_ref
                        .book_memory("material.collapsed")
                        .and_then(|v| v.as_array())
                    {
                        self.collapsed = arr
                            .iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect();
                    }
                    self.current_folder = ws_ref
                        .book_memory("material.current_folder")
                        .and_then(|v| v.as_str().map(str::to_owned));
                }
            }
            self.watch_book(&book.id, cx);
        }
        self.book = book;
        self.snapshot_stale = true;
        if let Some(mf) = &self.masonry_folder
            && !self.live_folders().iter().any(|f| &f.id == mf)
        {
            self.masonry_folder = None;
        }
        if let Some(sa) = &self.sheet_asset
            && !self.live_materials().iter().any(|m| &m.id == sa)
        {
            self.sheet_asset = None;
            self.sheet_page = None;
        }
        let order = self.order();
        self.picker.keep(&order);
        self.want_snapshot(cx);
    }

    /// Has the snapshot read again when the panel is next drawn: now, when
    /// it shows.
    fn want_snapshot(&mut self, cx: &mut Context<Self>) {
        self.snapshot_wanted = true;
        cx.notify();
    }

    fn watch_book(&mut self, book_id: &str, cx: &mut Context<Self>) {
        self.bus_sub = None;
        let Some(lib) = &self.lib else {
            return;
        };
        if book_id.is_empty() {
            return;
        }
        let target_book = book_id.to_owned();
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let sub = lib.subscribe(move |e| {
            if let Some(change) = UsageChange::of(e, &target_book) {
                let _ = tx.unbounded_send(change);
            }
        });
        let epoch = self.book_epoch;
        let watched_book = book_id.to_owned();
        self.pending.push(cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            while library_data::next_usage_change(&mut rx, &executor).await {
                let ok = this
                    .update(cx, |p, cx| {
                        if p.book.id == watched_book && p.book_epoch == epoch {
                            p.want_snapshot(cx);
                        }
                    })
                    .is_ok();
                if !ok {
                    break;
                }
            }
        }));
        self.bus_sub = Some(sub);
    }

    pub(crate) fn reload_snapshot(&mut self, cx: &mut Context<Self>) {
        self.snapshot_wanted = false;
        let Some(lib) = self.lib.clone() else {
            self.snapshot_task = None;
            return;
        };
        let book = self.book_id();
        if book.is_empty() {
            self.snapshot_task = None;
            return;
        }
        self.snapshot_gen += 1;
        let generation = self.snapshot_gen;
        let epoch = self.book_epoch;
        let untitled_label = t(cx, keys::common::UNTITLED).to_string();
        let requested_book = book.clone();
        let task = cx.background_executor().spawn(async move {
            library_data::load_snapshot(&lib, &requested_book, &untitled_label)
        });
        self.snapshot_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |p, cx| {
                if p.book.id != book || p.book_epoch != epoch || p.snapshot_gen != generation {
                    return;
                }
                match result {
                    Ok(snap) => {
                        p.snapshot = Some(snap);
                        p.snapshot_stale = false;
                        if let Some(mf) = &p.masonry_folder
                            && !p.live_folders().iter().any(|f| &f.id == mf)
                        {
                            p.masonry_folder = None;
                        }
                        if let Some(sa) = &p.sheet_asset
                            && !p.live_materials().iter().any(|m| &m.id == sa)
                        {
                            p.sheet_asset = None;
                            p.sheet_page = None;
                        }
                        let order = p.order();
                        p.picker.keep(&order);
                    }
                    Err(e) => log::warn!("material library: snapshot: {e}"),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn live_folders(&self) -> &[GroupInfo] {
        if !self.snapshot_stale
            && let Some(snap) = &self.snapshot
        {
            return &snap.live_folders;
        }
        self.book.material_folders()
    }

    pub fn live_materials(&self) -> &[MaterialInfo] {
        if !self.snapshot_stale
            && let Some(snap) = &self.snapshot
        {
            return &snap.live_materials;
        }
        self.book.material_items()
    }

    pub fn trashed_assets(&self) -> &[AssetInfo] {
        self.snapshot
            .as_ref()
            .map_or(&[], |s| s.trashed_assets.as_slice())
    }

    pub fn trashed_folders(&self) -> &[AssetFolderInfo] {
        self.snapshot
            .as_ref()
            .map_or(&[], |s| s.trashed_folders.as_slice())
    }

    pub fn asset_info(&self, id: &str) -> Option<&AssetInfo> {
        self.snapshot.as_ref()?.by_id.get(id)
    }

    pub fn usages_of(&self, id: &str) -> &[ResolvedUsage] {
        self.snapshot
            .as_ref()
            .and_then(|s| s.usages.get(id))
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn usage_count(&self, id: &str) -> usize {
        self.usages_of(id).len()
    }

    pub(crate) fn live_count(&self) -> usize {
        self.live_materials().len()
    }

    /// The page in front on the paper.
    pub(crate) fn front(&self, cx: &App) -> Option<Target> {
        let ws = self.shell.upgrade()?;
        ws.read(cx).nav.current().cloned()
    }

    /// The material open in front, if one is.
    pub(crate) fn active(&self, cx: &App) -> Option<String> {
        match self.front(cx)? {
            Target::Material(id) => {
                let raw = id.to_string();
                Some(
                    self.book
                        .material_info(&raw)
                        .and_then(|m| m.asset.clone())
                        .unwrap_or(raw),
                )
            }
            _ => None,
        }
    }

    /// `当前` items for the entry currently open on the paper (`Empty` when a
    /// file or nothing is open, or when drilled into a masonry folder).
    pub fn current_section(&self, cx: &App) -> Vec<CurrentItem> {
        if self.view_mode == ViewMode::Masonry && self.masonry_folder.is_some() {
            return Vec::new();
        }
        let Some(Target::Entry { id, .. }) = self.front(cx) else {
            return Vec::new();
        };
        self.current_for_entry(id.as_str(), cx)
    }

    /// Computes `当前` items for an explicit `entry_id`.
    pub fn current_for_entry(&self, entry_id: &str, _cx: &App) -> Vec<CurrentItem> {
        let Some(snap) = &self.snapshot else {
            return Vec::new();
        };
        let live: HashSet<&str> = self
            .live_materials()
            .iter()
            .map(|m| m.id.as_str())
            .collect();
        snap.current_for_entry(entry_id)
            .into_iter()
            .filter(|c| live.contains(c.asset_id.as_str()))
            .collect()
    }

    /// Rows in `其他` after deduplicating `current` (`0`-count folders kept).
    pub fn other_entries_for(&self, current: &[CurrentItem]) -> Vec<Entry> {
        if current.is_empty() {
            return self.entries();
        }
        let pinned: HashSet<&str> = current.iter().map(|c| c.asset_id.as_str()).collect();
        let rest: HashSet<String> = self
            .live_materials()
            .iter()
            .filter(|m| !pinned.contains(m.id.as_str()))
            .map(|m| m.id.clone())
            .collect();
        Tree::new_ordered(self.live_folders(), self.live_materials(), Some(&rest))
            .entries(&self.collapsed, false)
    }

    /// All live rows without `当前` suppression.
    pub fn entries(&self) -> Vec<Entry> {
        Tree::new_ordered(self.live_folders(), self.live_materials(), None)
            .entries(&self.collapsed, false)
    }

    pub(crate) fn order(&self) -> Vec<String> {
        if self.view_mode == ViewMode::Masonry && self.masonry_flatten_folders {
            return Tree::new_ordered(self.live_folders(), self.live_materials(), None)
                .all_materials_under(self.masonry_folder.as_deref())
                .into_iter()
                .map(|m| folders::material_key(&m.id))
                .collect();
        }
        self.entries().iter().map(Entry::key).collect()
    }

    pub fn picker(&self) -> &Picker {
        &self.picker
    }

    pub fn current_folder(&self) -> Option<&str> {
        self.current_folder.as_deref()
    }

    pub(crate) fn target_folder(&self) -> Option<String> {
        self.masonry_folder
            .clone()
            .or_else(|| self.current_folder.clone())
            .filter(|fid| self.live_folders().iter().any(|f| &f.id == fid))
    }

    pub fn importing(&self) -> bool {
        self.importing > 0
    }

    pub fn is_open(&self, folder: &str) -> bool {
        !self.collapsed.contains(folder)
    }

    fn save_folder_memory(&self, cx: &mut Context<Self>) {
        let Some(ws) = self.shell.upgrade() else {
            return;
        };
        let mut sorted: Vec<String> = self.collapsed.iter().cloned().collect();
        sorted.sort();
        let current = self.current_folder.clone();
        ws.update(cx, |ws, cx| {
            ws.set_book_memory("material.collapsed", json!(sorted), cx);
            ws.set_book_memory(
                "material.current_folder",
                current.map_or(serde_json::Value::Null, |f| json!(f)),
                cx,
            );
        });
    }

    pub fn set_open(&mut self, folder: &str, open: bool, cx: &mut Context<Self>) {
        if open {
            self.collapsed.remove(folder);
        } else {
            self.collapsed.insert(folder.to_owned());
        }
        self.save_folder_memory(cx);
        cx.notify();
    }

    /// Everything inside `folder` open or closed.
    pub fn set_open_all(&mut self, folder: &str, open: bool, cx: &mut Context<Self>) {
        let ids =
            Tree::new_ordered(self.live_folders(), self.live_materials(), None).subtree(folder);
        for id in ids {
            if open {
                self.collapsed.remove(&id);
            } else {
                self.collapsed.insert(id);
            }
        }
        self.save_folder_memory(cx);
        cx.notify();
    }

    /// Whether the library has any live folders.
    pub fn has_live_folders(&self) -> bool {
        !self.live_folders().is_empty()
    }

    /// Whether any live folder is currently expanded in list mode.
    pub fn any_folder_open(&self) -> bool {
        self.live_folders()
            .iter()
            .any(|f| !self.collapsed.contains(&f.id))
    }

    /// `(can_toggle, active_accent)` for the header Toggle-All button in the
    /// current view mode: List mode tracks whether any folder is expanded;
    /// Masonry mode tracks whether folders are flattened.
    pub fn toggle_all_state(&self) -> (bool, bool) {
        let has_folders = self.has_live_folders();
        match self.view_mode {
            ViewMode::List => {
                let any_open = self.any_folder_open();
                let can_toggle = has_folders || self.current_collapsed || self.other_collapsed;
                (can_toggle, any_open)
            }
            ViewMode::Masonry => {
                let flattened = self.masonry_flatten_folders;
                (has_folders || flattened, flattened)
            }
        }
    }

    /// Toggles every folder at once (matching the left sidebar): if any live
    /// folder is open, collapses all of them; otherwise expands all folders
    /// and uncollapses `当前` / `其他`.
    pub fn collapse_or_expand_all(&mut self, cx: &mut Context<Self>) {
        let folder_ids: Vec<String> = self.live_folders().iter().map(|f| f.id.clone()).collect();
        let any_open = folder_ids.iter().any(|id| !self.collapsed.contains(id));
        if any_open {
            self.collapsed.extend(folder_ids);
        } else {
            self.collapsed.clear();
            self.current_collapsed = false;
            self.other_collapsed = false;
        }
        self.save_folder_memory(cx);
        cx.notify();
    }

    /// A click on row `key` (⌘ / ⇧ / ⌥ as the event says).
    pub fn click(
        &mut self,
        key: &str,
        e: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let m = e.modifiers();
        let command = m.platform || m.control;
        if let Some(id) = key.strip_prefix("f:")
            && m.alt
        {
            let open = !self.is_open(id);
            self.set_open_all(id, open, cx);
            return;
        }
        let order = self.order();
        if !self.picker.click(key, command, m.shift, &order) {
            cx.notify();
            return;
        }
        if let Some(id) = key.strip_prefix("f:") {
            self.current_folder = Some(id.to_owned());
            if self.view_mode == ViewMode::Masonry {
                self.masonry_folder = Some(id.to_owned());
                self.save_folder_memory(cx);
            } else {
                let open = !self.is_open(id);
                self.set_open(id, open, cx);
            }
        } else if let Some(id) = key.strip_prefix("i:") {
            self.current_folder = self
                .live_materials()
                .iter()
                .find(|m| m.id == id)
                .and_then(|m| m.folder.clone())
                .filter(|f| self.live_folders().iter().any(|x| &x.id == f));
            self.save_folder_memory(cx);
            if self.is_filled(cx) && e.click_count() <= 1 {
                self.toggle_sheet(id, window, cx);
                let (view, id) = (cx.entity(), id.to_owned());
                on_second_click(
                    move |_, cx| {
                        view.update(cx, |p, cx| {
                            p.close_sheet(cx);
                            p.open(&id, Open::KEEP, cx);
                            cx.notify();
                        });
                    },
                    cx,
                );
            } else {
                let how = if e.click_count() > 1 {
                    Open::KEEP
                } else {
                    Open::PREVIEW
                };
                if self.is_filled(cx) {
                    self.sheet_asset = None;
                    self.sheet_page = None;
                }
                self.open(id, how, cx);
            }
        }
        cx.notify();
    }

    /// Whether a file opens beside the library here. A phone's has one
    /// column filled too: a file opens on the paper.
    pub(crate) fn is_filled(&self, cx: &App) -> bool {
        !dr_ui::touch::is_phone(cx)
            && self
                .shell
                .upgrade()
                .is_some_and(|ws| ws.read(cx).is_filled(FillPlace::Right))
    }

    pub fn sheet_asset(&self) -> Option<&str> {
        self.sheet_asset.as_deref()
    }

    pub fn sheet_width_ratio(&self) -> f32 {
        self.sheet_width_ratio
    }

    pub fn open_sheet(&mut self, asset_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if dr_shell::release::is_releasing(cx) {
            return;
        }
        let kind = self
            .live_materials()
            .iter()
            .find(|m| m.id == asset_id)
            .or_else(|| self.book.material_info(asset_id))
            .and_then(|m| MediaKind::parse(&m.kind));
        let Some(kind) = kind else {
            self.open(asset_id, Open::KEEP, cx);
            return;
        };
        let Some(lib) = self.lib.clone() else {
            return;
        };
        let host = PageViewHost {
            workspace: self.shell.clone(),
            library: lib,
            book_id: self.book_id(),
            book: self.book.clone(),
        };
        let page =
            cx.new(|cx| MediaPage::new(asset_id.to_owned(), kind, host, window, cx).in_sheet(true));
        self.sheet_asset = Some(asset_id.to_owned());
        self.sheet_page = Some(page);
        self.card_open = None;
        // As the cards stand now, before the sheet takes its room.
        self.hold_in_place(self.masonry_width_plan(cx));
        self.sync_settled_width(cx);
        cx.notify();
    }

    pub fn toggle_sheet(&mut self, asset_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet_asset.as_deref() == Some(asset_id) {
            self.close_sheet(cx);
        } else {
            self.open_sheet(asset_id, window, cx);
        }
    }

    /// Closes the temporary editor sheet. Returns whether one was open.
    pub fn close_sheet(&mut self, cx: &mut Context<Self>) -> bool {
        if self.sheet_asset.is_none() && self.sheet_page.is_none() {
            return false;
        }
        self.sheet_asset = None;
        self.sheet_page = None;
        self.sync_settled_width(cx);
        cx.notify();
        true
    }

    /// Opens the sheet's asset in a full workspace tab and dismisses the sheet.
    pub fn open_sheet_in_tab(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.sheet_asset.clone() else {
            return;
        };
        self.sheet_asset = None;
        self.sheet_page = None;
        self.sync_settled_width(cx);
        self.open(&id, Open::KEEP, cx);
        cx.notify();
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
            self.sync_settled_width(cx);
            cx.notify();
        }
    }

    pub(crate) fn release(&mut self, cx: &mut Context<Self>) {
        self.sheet_asset = None;
        self.sheet_page = None;
        self.bus_sub = None;
        self.snapshot_task = None;
        self.pending.clear();
        self.lib = None;
        cx.notify();
    }

    pub(crate) fn open(&mut self, material: &str, how: Open, cx: &mut Context<Self>) {
        let Ok(id) = material.parse() else {
            return;
        };
        if let Some(ws) = self.shell.upgrade() {
            ws.update(cx, |ws, cx| ws.open(Target::Material(id), how, cx));
        }
    }

    pub(crate) fn jump_to_usage(&mut self, usage: &ResolvedUsage, cx: &mut Context<Self>) {
        let Ok(entry_id) = usage.entry_id.parse() else {
            return;
        };
        let module = usage.module_id.as_deref().and_then(|m| m.parse().ok());
        dr_shell::pages::UsageFlash::trigger(usage.flash_keys.clone(), cx);
        if let Some(ws) = self.shell.upgrade() {
            ws.update(cx, |ws, cx| {
                ws.open(
                    Target::Entry {
                        id: entry_id,
                        module,
                    },
                    Open::KEEP,
                    cx,
                );
            });
        }
    }

    /// Expands ancestor folders, clears conflicting masonry drill-down, and
    /// triggers a sand-frame flash on `asset_id`.
    pub fn reveal_and_flash_asset(&mut self, asset_id: &str, cx: &mut Context<Self>) {
        let folders = self.live_folders().to_vec();
        let folder_of = self
            .live_materials()
            .iter()
            .find(|m| m.id == asset_id)
            .and_then(|m| m.folder.clone());
        if let Some(mf) = &self.masonry_folder
            && folder_of.as_deref() != Some(mf.as_str())
        {
            self.masonry_folder = None;
        }
        let mut at = folder_of;
        let mut seen = HashSet::new();
        while let Some(fid) = at {
            if !seen.insert(fid.clone()) {
                break;
            }
            self.collapsed.remove(&fid);
            at = folders
                .iter()
                .find(|f| f.id == fid)
                .and_then(|f| f.parent.clone());
        }
        self.current_collapsed = false;
        self.other_collapsed = false;
        let key = folders::material_key(asset_id);
        self.picker.selected = vec![key.clone()];
        self.picker.anchor = Some(key);
        dr_shell::pages::UsageFlash::trigger([format!("library-asset:{asset_id}")], cx);
        self.pending_reveal = None;
        cx.notify();
    }

    /// Holds row `key`'s hover card open whatever the pointer does (captures);
    /// `None` holds none.
    pub fn show_card(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        self.card_open = key;
        cx.notify();
    }

    /// Selects rows `keys` (`f:` folders, `i:` materials).
    pub fn select(&mut self, keys: Vec<String>, cx: &mut Context<Self>) {
        self.picker.anchor = keys.last().cloned();
        self.picker.selected = keys;
        cx.notify();
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        let order = self.order();
        self.picker.all(&order);
        cx.notify();
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.picker.clear();
        cx.notify();
    }

    /// Moves `sel` into `folder` (`None`: the root) and opens the folder.
    pub fn move_to(&mut self, sel: Selection, folder: Option<String>, cx: &mut Context<Self>) {
        if sel.is_empty() {
            return;
        }
        if let Some(f) = &folder {
            self.collapsed.remove(f);
        }
        self.move_open_for = None;
        let book = self.book_id();
        spawn_lib(
            self.lib.clone(),
            (self.book_id(), self.book_epoch),
            cx,
            move |lib| folders::move_to(lib, &book, &sel, folder.as_deref()),
            |p, done, cx| {
                if let Err(e) = done {
                    log::warn!("material: move: {e}");
                }
                p.picker.clear();
                p.reload_snapshot(cx);
                cx.notify();
            },
        );
    }

    /// Reorders a single dragged file onto sibling `before_material_id`.
    pub fn reorder_material_before(
        &mut self,
        dragged_id: &str,
        before_material_id: &str,
        cx: &mut Context<Self>,
    ) {
        if dragged_id == before_material_id {
            return;
        }
        let Some(target) = self
            .live_materials()
            .iter()
            .find(|m| m.id == before_material_id)
        else {
            return;
        };
        let folder = target
            .folder
            .clone()
            .filter(|fid| self.live_folders().iter().any(|f| &f.id == fid));
        let siblings: Vec<&str> = self
            .live_materials()
            .iter()
            .filter(|m| {
                let mf = m
                    .folder
                    .as_deref()
                    .filter(|fid| self.live_folders().iter().any(|f| f.id == *fid));
                mf == folder.as_deref() && m.id != dragged_id
            })
            .map(|m| m.id.as_str())
            .collect();
        let idx = siblings
            .iter()
            .position(|id| *id == before_material_id)
            .unwrap_or(siblings.len());
        let book = self.book_id();
        let id = dragged_id.to_owned();
        spawn_lib(
            self.lib.clone(),
            (self.book_id(), self.book_epoch),
            cx,
            move |lib| folders::move_asset_at(lib, &book, &id, folder.as_deref(), Some(idx)),
            |p, done, cx| {
                if let Err(e) = done {
                    log::warn!("material: reorder: {e}");
                }
                p.picker.clear();
                p.reload_snapshot(cx);
                cx.notify();
            },
        );
    }

    /// A new folder in `parent`, then its name to type.
    pub fn new_folder(&mut self, parent: Option<String>, cx: &mut Context<Self>) {
        let name = t(cx, keys::material_folders::UNTITLED).to_string();
        let book = self.book_id();
        if let Some(p) = &parent {
            self.collapsed.remove(p);
        }
        if self.view_mode == ViewMode::Masonry && self.masonry_flatten_folders {
            self.set_masonry_flatten_folders(false, cx);
        }
        spawn_lib(
            self.lib.clone(),
            (self.book_id(), self.book_epoch),
            cx,
            move |lib| folders::create_folder(lib, &book, &name, parent.as_deref()),
            |p, made, cx| match made {
                Ok(id) => {
                    p.current_folder = Some(id.clone());
                    p.rename_when_shown = Some((folders::folder_key(&id), true));
                    p.reload_snapshot(cx);
                    cx.notify();
                }
                Err(e) => log::warn!("material: new folder: {e}"),
            },
        );
    }

    pub(crate) fn name_of(&self, key: &str) -> String {
        if let Some(id) = key.strip_prefix("f:") {
            return self
                .live_folders()
                .iter()
                .find(|f| f.id == id)
                .map(|f| f.name.clone())
                .unwrap_or_default();
        }
        if let Some(id) = key.strip_prefix("tf:") {
            return self
                .trashed_folders()
                .iter()
                .find(|f| f.id == id)
                .map(|f| f.name.clone())
                .unwrap_or_default();
        }
        if let Some(id) = key.strip_prefix("ti:") {
            return self
                .trashed_assets()
                .iter()
                .find(|a| a.id == id)
                .map(|a| a.name.clone())
                .unwrap_or_default();
        }
        let id = key.strip_prefix("i:").unwrap_or(key);
        self.live_materials()
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.title.clone())
            .unwrap_or_default()
    }

    /// Row `key`'s name in a field, the caret in it.
    pub fn start_rename(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.start_rename_mode(key, false, window, cx);
    }

    pub(crate) fn start_rename_mode(
        &mut self,
        key: &str,
        select_all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.renaming.is_some() {
            return;
        }
        let name = self.name_of(key);
        let field = cx.new(|cx| {
            let mut f = TextField::new(
                ElementId::Name(format!("library-rename-{key}").into()),
                window,
                cx,
            )
            .small()
            .with_text(name);
            if select_all {
                f.select_all_text(cx);
            }
            f
        });
        let k = key.to_owned();
        let sub = cx.subscribe_in(
            &field,
            window,
            move |p, field, e: &FieldEvent, window, cx| match e {
                FieldEvent::Submitted(_) | FieldEvent::Blurred => {
                    let text = field.read(cx).text();
                    p.finish_rename(&k, Some(text), window, cx);
                }
                FieldEvent::Cancelled => p.finish_rename(&k, None, window, cx),
                FieldEvent::Changed(_) => {}
            },
        );
        let handle = field.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        self.renaming = Some(Renaming {
            key: key.to_owned(),
            busy: false,
            error: false,
            field,
            _sub: sub,
        });
        cx.notify();
    }

    pub(crate) fn finish_rename(
        &mut self,
        key: &str,
        text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.renaming.as_ref().is_none_or(|r| r.key != key) {
            return;
        }
        if self.renaming.as_ref().is_some_and(|r| r.busy) {
            return;
        }
        if let Some(name) = text
            .as_ref()
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            && name != self.name_of(key)
        {
            let rename = self.renaming.as_mut().expect("matched rename");
            rename.busy = true;
            rename.error = false;
            rename.field.update(cx, |f, cx| f.set_disabled(true, cx));
            window.focus(&self.focus, cx);
            let book = self.book_id();
            let key = key.to_owned();
            let writing = key.clone();
            spawn_lib(
                self.lib.clone(),
                (book.clone(), self.book_epoch),
                cx,
                move |lib| match writing.strip_prefix("f:") {
                    Some(id) => folders::rename_folder(lib, &book, id, &name),
                    None => folders::rename_material(
                        lib,
                        &book,
                        writing.trim_start_matches("i:"),
                        &name,
                    ),
                },
                move |p, done, cx| {
                    if let Some(r) = p.renaming.as_mut().filter(|r| r.key == key) {
                        r.busy = false;
                        r.field.update(cx, |f, cx| f.set_disabled(false, cx));
                        if done.is_ok() {
                            p.renaming = None;
                            p.reload_snapshot(cx);
                        } else {
                            r.error = true;
                        }
                        cx.notify();
                    }
                },
            );
            cx.notify();
            return;
        }
        self.renaming = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn renaming(&self) -> Option<&str> {
        self.renaming.as_ref().map(|r| r.key.as_str())
    }

    /// The field a row's name is being typed in.
    pub fn renaming_field(&self) -> Option<&Entity<TextField>> {
        self.renaming.as_ref().map(|r| &r.field)
    }

    /// Moves `sel` to Recently Deleted immediately without a confirmation
    /// dialog (`v5-tracks.md` line 399).
    pub fn delete(&mut self, sel: Selection, cx: &mut Context<Self>) {
        if sel.is_empty() {
            return;
        }
        let book = self.book_id();
        if sel
            .folders
            .iter()
            .any(|f| self.current_folder.as_deref() == Some(f.as_str()))
        {
            self.current_folder = None;
        }
        if sel
            .folders
            .iter()
            .any(|f| self.masonry_folder.as_deref() == Some(f.as_str()))
        {
            self.masonry_folder = None;
        }
        if sel
            .materials
            .iter()
            .any(|m| self.sheet_asset.as_deref() == Some(m.as_str()))
        {
            self.sheet_asset = None;
            self.sheet_page = None;
        }
        spawn_lib(
            self.lib.clone(),
            (self.book_id(), self.book_epoch),
            cx,
            move |lib| folders::delete(lib, &book, &sel),
            |p, done, cx| {
                if let Err(e) = done {
                    log::warn!("material: delete: {e}");
                }
                p.picker.clear();
                p.reload_snapshot(cx);
                cx.notify();
            },
        );
    }

    pub fn restore_trashed_asset(&mut self, id: String, cx: &mut Context<Self>) {
        let book = self.book_id();
        spawn_lib(
            self.lib.clone(),
            (self.book_id(), self.book_epoch),
            cx,
            move |lib| folders::restore_asset(lib, &book, &id),
            |p, done, cx| {
                if let Err(e) = done {
                    log::warn!("material: restore asset: {e}");
                }
                p.reload_snapshot(cx);
                cx.notify();
            },
        );
    }

    /// 「永久删除」 on a file in Recently Deleted: asks first.
    pub fn ask_purge_asset(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name_of(&format!("ti:{id}"));
        self.ask_purge(
            name,
            1,
            move |p, cx| p.purge_trashed_asset(id, cx),
            window,
            cx,
        );
    }

    /// 「永久删除」 on a folder in Recently Deleted: asks first, and says how
    /// many files in it go too.
    pub fn ask_purge_folder(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name_of(&format!("tf:{id}"));
        let folders = self.trashed_folders();
        let inside = |folder: &Option<String>| {
            let mut at = folder.as_deref();
            // As deep as there are folders: a loop two devices made ends.
            for _ in 0..=folders.len() {
                match at {
                    Some(here) if here == id => return true,
                    Some(here) => {
                        at = folders
                            .iter()
                            .find(|f| f.id == here)
                            .and_then(|f| f.parent.as_deref())
                    }
                    None => return false,
                }
            }
            false
        };
        let files = self
            .trashed_assets()
            .iter()
            .filter(|a| inside(&a.folder))
            .count();
        self.ask_purge(
            name,
            files,
            move |p, cx| p.purge_trashed_folder(id, cx),
            window,
            cx,
        );
    }

    fn ask_purge(
        &mut self,
        name: String,
        files: usize,
        run: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = if name.trim().is_empty() {
            t(cx, keys::top_timeline::untitled::LIBRARY_ITEM)
        } else {
            name.into()
        };
        let title = tf(cx, keys::v5_files::PURGE_TITLE, &[("name", &name)]);
        // A folder can be empty.
        let body = match files {
            0 => t(cx, keys::v5_files::PURGE_FINAL),
            n => tp(cx, keys::v5_files::PURGE_FILES, n as u64, &[]),
        };
        let panel = cx.entity().downgrade();
        dr_shell::v3::purge::ask(
            title,
            body,
            move |_, cx| {
                let _ = panel.update(cx, run);
            },
            window,
            cx,
        );
    }

    pub fn purge_trashed_asset(&mut self, id: String, cx: &mut Context<Self>) {
        let book = self.book_id();
        spawn_lib(
            self.lib.clone(),
            (self.book_id(), self.book_epoch),
            cx,
            move |lib| folders::purge_asset(lib, &book, &id),
            |p, done, cx| {
                if let Err(e) = done {
                    log::warn!("material: purge asset: {e}");
                }
                p.reload_snapshot(cx);
                cx.notify();
            },
        );
    }

    pub fn restore_trashed_folder(&mut self, id: String, cx: &mut Context<Self>) {
        let book = self.book_id();
        spawn_lib(
            self.lib.clone(),
            (self.book_id(), self.book_epoch),
            cx,
            move |lib| folders::restore_folder(lib, &book, &id),
            |p, done, cx| {
                if let Err(e) = done {
                    log::warn!("material: restore folder: {e}");
                }
                p.reload_snapshot(cx);
                cx.notify();
            },
        );
    }

    pub fn purge_trashed_folder(&mut self, id: String, cx: &mut Context<Self>) {
        let book = self.book_id();
        spawn_lib(
            self.lib.clone(),
            (self.book_id(), self.book_epoch),
            cx,
            move |lib| folders::purge_folder(lib, &book, &id),
            |p, done, cx| {
                if let Err(e) = done {
                    log::warn!("material: purge folder: {e}");
                }
                p.reload_snapshot(cx);
                cx.notify();
            },
        );
    }

    /// Imports `paths` into `folder`; says what was skipped, and reveals +
    /// sand-flashes duplicate-byte hits (`v5-tracks.md` lines 398, 416).
    pub fn import_paths(
        &mut self,
        paths: impl Into<dr_ui::files::Chosen>,
        folder: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let paths = paths.into();
        if paths.is_empty() {
            return;
        }
        self.importing += 1;
        if let Some(f) = &folder {
            self.collapsed.remove(f);
        }
        cx.notify();
        let book = self.book_id();
        spawn_lib(
            self.lib.clone(),
            (self.book_id(), self.book_epoch),
            cx,
            move |lib| import::import_paths(lib, &book, folder.as_deref(), &paths),
            |p, report, cx| {
                p.importing -= 1;
                p.report(&report.skipped, cx);
                if let Some(reused) = report.imported.iter().find(|i| i.reused) {
                    p.pending_reveal = Some(reused.material.clone());
                }
                p.reload_snapshot(cx);
                cx.notify();
            },
        );
    }

    fn report(&mut self, skipped: &[(PathBuf, String)], cx: &mut Context<Self>) {
        if let Some(text) = skipped_words(skipped, cx)
            && let Some(ws) = self.shell.upgrade()
        {
            ws.update(cx, |ws, cx| ws.toast_error(text, cx));
        }
    }

    /// ⌘V: a copied image placed at the very top with its default timestamped
    /// name selected for inline rename and a sand-frame flash (`v5-tracks.md`
    /// line 398), or copied files imported into the current folder.
    pub fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let folder = self.target_folder();
        for entry in item.entries() {
            match entry {
                ClipboardEntry::ExternalPaths(paths) => {
                    self.import_paths(paths.paths().to_vec(), folder.clone(), cx)
                }
                ClipboardEntry::Image(image) => {
                    let bytes = image.bytes().to_vec();
                    let prefix = t(cx, keys::v5_files::PASTED_IMAGE).to_string();
                    let title = import::pasted_image_title(&prefix);
                    self.importing += 1;
                    let (book, folder) = (self.book_id(), folder.clone());
                    spawn_lib(
                        self.lib.clone(),
                        (self.book_id(), self.book_epoch),
                        cx,
                        move |lib| {
                            let out =
                                import::import_bytes(lib, &book, folder.as_deref(), bytes, &title)?;
                            if !out.reused {
                                let _ = folders::move_asset_at(
                                    lib,
                                    &book,
                                    &out.material,
                                    folder.as_deref(),
                                    Some(0),
                                );
                            }
                            Ok::<_, String>(out)
                        },
                        |p, done, cx| {
                            p.importing -= 1;
                            match done {
                                Ok(imported) => {
                                    let id = imported.material;
                                    p.pending_reveal = Some(id.clone());
                                    if !imported.reused {
                                        p.rename_when_shown =
                                            Some((folders::material_key(&id), true));
                                    }
                                    p.reload_snapshot(cx);
                                }
                                // What Hosted's quota turned away was told already.
                                Err(e) if e == import::QUOTA_REFUSED => {}
                                Err(e) => {
                                    log::warn!("material: paste: {e}");
                                    p.report(&[(PathBuf::from(e), String::new())], cx);
                                }
                            }
                            cx.notify();
                        },
                    );
                }
                _ => {}
            }
        }
        cx.notify();
    }

    /// The header `+` button: picks images and PDFs directly (`v5-tracks.md`
    /// line 393 — no intermediate menu).
    pub fn pick_files(&mut self, cx: &mut Context<Self>) {
        let picked = dr_ui::files::choose(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: true,
                prompt: None,
            },
            dr_ui::files::PICTURES_AND_PDFS,
            cx,
        );
        let folder = self.target_folder();
        self.pending.push(cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            this.update(cx, |p, cx| p.import_paths(paths, folder, cx))
                .ok();
        }));
    }

    pub(crate) fn open_in_system(&self, material: &str, cx: &mut App) {
        let Some(lib) = &self.lib else {
            return;
        };
        let asset = self
            .live_materials()
            .iter()
            .find(|m| m.id == material)
            .and_then(|m| m.asset.clone())
            .unwrap_or_else(|| material.to_owned());
        match lib
            .library()
            .asset(&asset, dr_store::asset::Variant::Source)
        {
            Ok(Some(record)) if record.path.exists() => {
                dr_ui::files::open(&record.path, &self.name_of(material), cx);
            }
            Ok(_) => {
                let text = tf(
                    cx,
                    keys::memo_material::error::OPEN_FILE,
                    &[("error", &t(cx, keys::v5_files::GONE))],
                );
                if let Some(ws) = self.shell.upgrade() {
                    ws.update(cx, |ws, cx| ws.toast_error(text, cx));
                }
            }
            Err(err) => {
                let err_str = err.to_string();
                let text = tf(
                    cx,
                    keys::memo_material::error::OPEN_FILE,
                    &[("error", &err_str)],
                );
                if let Some(ws) = self.shell.upgrade() {
                    ws.update(cx, |ws, cx| ws.toast_error(text, cx));
                }
            }
        }
    }
}

/// The 素材库 panels the shell has made (one per pane showing the tab).
#[derive(Default)]
struct Panels {
    open: Vec<WeakEntity<LibraryPanel>>,
    pending_locate: Option<String>,
    release_hooked: bool,
}

impl gpui::Global for Panels {}

/// Lets every open Library panel drop its sheet page and library handle before
/// the workspace library is replaced or closed. Idempotent.
pub fn follow_releases(cx: &mut App) {
    if cx.try_global::<Panels>().is_some_and(|p| p.release_hooked) {
        return;
    }
    cx.default_global::<Panels>().release_hooked = true;
    dr_shell::release::before_release(cx, |cx| {
        let open = {
            let state = cx.default_global::<Panels>();
            state.open.retain(|p| p.upgrade().is_some());
            state.open.clone()
        };
        let app = cx.to_async();
        async move {
            app.update(|cx| {
                for panel in &open {
                    if let Some(panel) = panel.upgrade() {
                        panel.update(cx, |p, cx| p.release(cx));
                    }
                }
            });
            Ok(())
        }
        .boxed_local()
    });
}

fn take_queued_locate(cx: &mut App) -> Option<String> {
    let from_panels = cx
        .try_global::<Panels>()
        .and_then(|p| p.pending_locate.clone());
    if from_panels.is_some() {
        cx.default_global::<Panels>().pending_locate = None;
        return from_panels;
    }
    dr_shell::pages::take_pending_locate_asset(cx)
}

/// The 素材库 panels open now.
pub fn panels(cx: &App) -> Vec<Entity<LibraryPanel>> {
    cx.try_global::<Panels>()
        .map(|p| p.open.iter().filter_map(WeakEntity::upgrade).collect())
        .unwrap_or_default()
}

/// Reveals the right sidebar's 素材库 tab and flashes `asset_id` (`在素材库里找到`).
pub fn locate_asset(
    _ws: &WeakEntity<Workspace>,
    asset_id: &str,
    _window: &mut Window,
    cx: &mut App,
) {
    let mounted = panels(cx);
    if mounted.is_empty() {
        cx.default_global::<Panels>().pending_locate = Some(asset_id.to_owned());
    } else {
        for panel in mounted {
            panel.update(cx, |p, cx| p.reveal_and_flash_asset(asset_id, cx));
        }
    }
}

/// The panel and its head for the shell (`dr_shell::pages::set_library`).
pub fn make(
    shell: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut App,
) -> dr_shell::pages::LeftPanel {
    let lib = cx
        .try_global::<dr_shell::Services>()
        .and_then(|s| s.library.clone());
    let panel = cx.new(|cx| LibraryPanel::new(shell, lib, Rc::default(), window, cx));
    let head = cx.new(|cx| crate::library_render::LibraryHead::new(panel.clone(), cx));
    dr_shell::pages::LeftPanel {
        head: head.into(),
        body: panel.into(),
    }
}

/// How many files are told by name when more are left out.
const NAMED: usize = 3;

/// What the author is told of the files an import left out: a few by their
/// names, each with why; of more, how many and the first names. `None` when
/// there is nothing to tell (what Hosted's quota turned away was told).
pub fn skipped_words(skipped: &[(PathBuf, String)], cx: &gpui::App) -> Option<SharedString> {
    use keys::{memo_material::error, v5_files};
    let skipped: Vec<(String, &str)> = skipped
        .iter()
        .filter(|(_, reason)| reason != import::QUOTA_REFUSED)
        .map(|(path, reason)| {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            (name.unwrap_or_default(), reason.as_str())
        })
        .collect();
    if skipped.is_empty() {
        return None;
    }
    if skipped.len() > NAMED {
        let names: Vec<&str> = skipped[..NAMED].iter().map(|(n, _)| n.as_str()).collect();
        let names = format!("{}…", dr_shell::Strings::get(cx).list(&names));
        let count = skipped.len();
        return Some(tf(
            cx,
            v5_files::SOME_SKIPPED,
            &[("count", &count), ("names", &names)],
        ));
    }
    let max_mib = dr_store::asset::MAX_COPY_BYTES / (1024 * 1024);
    let details: Vec<String> = skipped
        .into_iter()
        .map(|(name, reason)| {
            let lower = reason.to_ascii_lowercase();
            let why: SharedString = if let Some(format) = reason.strip_prefix("codec:") {
                let what = tf(cx, error::CODEC_UNAVAILABLE, &[("format", &format)]);
                format!("{what} ({})", t(cx, error::CODEC_STORE)).into()
            } else if ["too large", "exceeds", "limit"]
                .iter()
                .any(|w| lower.contains(w))
            {
                tf(cx, error::FILE_TOO_LARGE, &[("maxSizeMiB", &max_mib)])
            } else if reason == import::NOT_A_MATERIAL {
                t(cx, v5_files::NOT_PICTURE_OR_PDF)
            } else if reason == import::UNREADABLE {
                t(cx, v5_files::UNREADABLE)
            } else {
                // The rest is the log's.
                return name;
            };
            if name.is_empty() {
                why.to_string()
            } else {
                format!("{name}: {why}")
            }
        })
        .collect();
    Some(tf(
        cx,
        error::PICK_FAILED,
        &[("error", &details.join("；"))],
    ))
}
