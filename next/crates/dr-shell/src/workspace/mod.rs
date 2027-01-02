//! The workspace window: three columns from the top edge to the bottom
//! (docs/design-system/workspace.md), the tab dock on the paper's top edge,
//! panel fills in the middle column, and Settings over it.
//!
//! [`Workspace`] owns the navigation model, both sidebars and which layers
//! are open. Everything on screen is read from that state each frame; no
//! view keeps a second copy of "what is open".
//!
//! The book comes from F3 (`dr-workspace`): the lists as one [`Book`]
//! snapshot, read off the main thread and read again when F3's bus reports
//! a change. Each open tab's page is an editor ([`editors`]): one prose
//! document's, or the whole book's (M05). Things that go to the trash or are
//! deleted, by anyone, close their tabs.

mod bottom;

mod chrome;
pub mod corner;
mod dock;
pub mod editors;
mod fill;
pub mod find;
mod frozen;
mod gone;
pub mod immersive;
mod left_keys;
mod links;
mod mounted;
pub mod outline;
pub mod over;
pub mod page_actions;
mod page_panels;
mod papers;
pub mod phone;
mod phone_keys;
mod reading;
mod recent;
pub mod review;
mod sea;
mod search;
mod sidebar;
mod stage;
pub mod toast;
mod undo;
mod working_copy;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use dr_model::id::EntryTemplateId;
use dr_workspace::{Workspace as Library, WsEvent, commands::v3::template::EntryTemplateDraft};

use dr_ui::{
    Theme,
    anim::Tween,
    glass::{self, Ground},
    style::DrStyled as _,
    tokens::motion,
};
use gpui::{
    AnyView, App, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, Size, StatefulInteractiveElement as _,
    Styled, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowOptions, div,
    prelude::FluentBuilder as _, px, size,
};
use serde::{Deserialize, Serialize};

use crate::actions::{
    CloseActiveTab, Dismiss, FindInEditor, FocusLeftSidebar, GlobalSearch, GoBack, GoForward,
    NewEntity, NextTab, OpenSettings, PreviousTab, ReplaceInEditor, SendFeedback, ShowProjectHome,
    ToggleBottomTimeline, ToggleImmersiveWriting, ToggleLeftSidebar, ToggleNotifications,
    ToggleRightSidebar,
};
use crate::book::{self, Book};
use crate::dialogs::{self, FollowUpNotice};
use crate::nav::{self, Navigator, Open, Target};
use crate::notifications::{self, Notifications};
use crate::pages::{self, ShelfPage};
use crate::panes::{self, Panes};
use crate::settings::panel::SettingsPanel;
use crate::{Services, Settings, ShellInfo, keymap, menus};

pub use bottom::{BottomLayout, BottomResize};
pub use chrome::{
    CaptionLog, LEADING_INSET, MOON_DIM, MOON_DISABLED_DIM, MoonLook, PROJECTS_H, TITLEBAR_HEIGHT,
    TRAFFIC_LIGHT_POSITION, moon_look, place_traffic_lights,
};
pub use dock::{DOCK_NEW, DOCK_ROW, DockDrag};
pub use editors::PageEditor;
pub use fill::FillPlace;
pub use fill::{FilledModule, MODULE_FILL_INSET, ModuleFill};
pub use sea::{FIRST_RUN_DONE, SeaState};
pub use sidebar::{
    LeftTab, RightTab, Side, page_hover_card, page_hover_card_beside, page_hover_card_keyed,
    sidebar_page_hover_card,
};
pub use stage::{EditorLook, NEW_PAGE, SPLIT_SEAM, SPLIT_SEAM_CONTROLS};

/// The 0.1 client's default and minimum window sizes.
pub const DEFAULT_SIZE: Size<gpui::Pixels> = size(px(1440.), px(900.));
pub const MIN_SIZE: Size<gpui::Pixels> = size(px(1000.), px(700.));
/// A sidebar's width the first time it opens.
pub const DEFAULT_SIDEBAR_WIDTH: f32 = 300.0;

pub(crate) fn init(cx: &mut App) {
    cx.on_action(|_: &OpenSettings, cx| {
        menus::after_dispatch(cx, |cx| {
            // With the window closed the menu bar is still there.
            let shown = crate::open_workspace(cx, |_, _| {});
            cx.spawn(async move |cx| {
                if shown.await.is_ok() {
                    cx.update(|cx| {
                        with_workspace(cx, |ws, window, cx| ws.open_settings(window, cx));
                    });
                }
            })
            .detach();
        })
    });
    listen_for_links(cx);
}

/// Deep links (`<scheme>://open/<book>/entries/…#L3`): F7's queue wakes us
/// from whichever thread delivered them, and the workspace's window takes
/// them, opened first when there is none.
fn listen_for_links(cx: &mut App) {
    let Some(links) = cx
        .try_global::<Services>()
        .and_then(|s| s.deep_links.clone())
    else {
        return;
    };
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
    links.set_waker(move || {
        let _ = tx.unbounded_send(());
    });
    cx.spawn(async move |cx| {
        use futures::StreamExt as _;
        while rx.next().await.is_some() {
            cx.update(|cx| match active_workspace(cx) {
                Some(handle) => update_workspace(handle, cx, |ws, window, cx| {
                    crate::tray::restore_window(window);
                    window.activate_window();
                    ws.open_queued_links(window, cx);
                }),
                // A new window takes what is queued itself.
                None => {
                    let open = crate::open_workspace(cx, |window, _| window.activate_window());
                    gpui::TaskExt::detach_and_log_err(open, cx);
                }
            });
        }
    })
    .detach();
}

/// The workspace window an app-level action was dispatched to: the active
/// window when it is a workspace (GPUI sends menu actions and shortcuts to
/// it, and a click makes its window the active one), else the frontmost
/// workspace window, else any. GPUI does not tell an app-level handler which
/// window it was dispatched in.
pub fn active_workspace(cx: &App) -> Option<gpui::WindowHandle<Workspace>> {
    cx.active_window()
        .and_then(|w| w.downcast::<Workspace>())
        .or_else(|| {
            cx.window_stack()?
                .into_iter()
                .find_map(|w| w.downcast::<Workspace>())
        })
        .or_else(|| {
            cx.windows()
                .into_iter()
                .find_map(|w| w.downcast::<Workspace>())
        })
}

/// Runs `f` on the workspace an action was dispatched to
/// ([`active_workspace`]), if any.
pub fn with_workspace(
    cx: &mut App,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) {
    let Some(handle) = active_workspace(cx) else {
        return;
    };
    update_workspace(handle, cx, f);
}

/// Runs `f` on the workspace in `handle`: now, or, when the call comes from
/// inside that window's own update (a click in it, which has the window
/// checked out, so GPUI cannot hand it out again), once that update is over.
pub fn update_workspace(
    handle: gpui::WindowHandle<Workspace>,
    cx: &mut App,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) {
    let slot = Rc::new(std::cell::Cell::new(Some(f)));
    let now = slot.clone();
    let done = handle.update(cx, move |ws, window, cx| {
        if let Some(f) = now.take() {
            f(ws, window, cx)
        }
    });
    if done.is_ok() {
        return;
    }
    // Still listed: it is busy, not gone.
    let busy = cx
        .windows()
        .iter()
        .any(|w| w.window_id() == handle.window_id());
    if !busy {
        log::warn!("the workspace window is gone");
        return;
    }
    cx.defer(move |cx| {
        let later = handle.update(cx, move |ws, window, cx| {
            if let Some(f) = slot.take() {
                f(ws, window, cx)
            }
        });
        if let Err(error) = later {
            log::error!("could not reach the workspace: {error:#}");
        }
    });
}

/// Runs `f` on the workspace in `window` (one that started something long,
/// such as an import); when that window is gone or is no workspace, on
/// [`with_workspace`]'s.
pub fn with_workspace_in(
    window: gpui::AnyWindowHandle,
    cx: &mut App,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) {
    let handle = window
        .downcast::<Workspace>()
        .filter(|h| cx.windows().iter().any(|w| w.window_id() == h.window_id()));
    match handle {
        Some(handle) => update_workspace(handle, cx, f),
        None => with_workspace(cx, f),
    }
}

/// Every open workspace writes its layout into the settings file now.
pub fn save_all_layouts(cx: &mut App) {
    for handle in cx
        .windows()
        .into_iter()
        .filter_map(|w| w.downcast::<Workspace>())
    {
        let _ = handle.update(cx, |ws, _, cx| ws.store_layout(cx));
    }
}

/// Which display a new workspace window opens on: `DRIFTING_WINDOW_DISPLAY`
/// is `primary` (the default), `secondary` (the first display that is not
/// the primary one) or a display's index. Automated runs (`cargo xtask dev
/// --debug-bridge`, `cargo drifting app` scenarios) set `secondary` so their
/// windows stay off the author's main display; with one display it falls
/// back to the primary.
pub const WINDOW_DISPLAY_ENV: &str = "DRIFTING_WINDOW_DISPLAY";

fn choose_display<T: PartialEq + Copy>(
    preference: Option<&str>,
    all: &[T],
    primary: Option<T>,
) -> Option<T> {
    match preference.map(str::trim) {
        Some("secondary") => all
            .iter()
            .copied()
            .find(|d| Some(*d) != primary)
            .or(primary),
        Some(n) => match n.parse::<usize>() {
            Ok(i) => all.get(i).copied().or(primary),
            Err(_) => primary,
        },
        None => primary,
    }
}

#[cfg(test)]
mod display_choice_tests {
    use super::choose_display;

    #[test]
    fn secondary_skips_the_primary_and_falls_back_with_one_display() {
        assert_eq!(
            choose_display(Some("secondary"), &[1, 2, 3], Some(1)),
            Some(2)
        );
        assert_eq!(choose_display(Some("secondary"), &[2, 1], Some(1)), Some(2));
        assert_eq!(choose_display(Some("secondary"), &[1], Some(1)), Some(1));
    }

    #[test]
    fn primary_index_and_unknown_values() {
        assert_eq!(choose_display(None, &[1, 2], Some(1)), Some(1));
        assert_eq!(choose_display(Some("primary"), &[1, 2], Some(1)), Some(1));
        assert_eq!(choose_display(Some("1"), &[1, 2], Some(1)), Some(2));
        assert_eq!(choose_display(Some("7"), &[1, 2], Some(1)), Some(1));
        assert_eq!(choose_display(Some("left"), &[1, 2], Some(1)), Some(1));
    }
}

pub fn window_options(cx: &App) -> WindowOptions {
    let info = cx.try_global::<ShellInfo>().copied();
    let preference = std::env::var(WINDOW_DISPLAY_ENV).ok();
    let displays = cx.displays();
    let ids: Vec<_> = displays.iter().map(|d| d.id()).collect();
    let display_id = choose_display(
        preference.as_deref(),
        &ids,
        cx.primary_display().map(|d| d.id()),
    );
    let display = display_id
        .and_then(|id| displays.iter().find(|d| d.id() == id).cloned())
        .or_else(|| cx.primary_display());
    let phone = dr_ui::touch::is_phone(cx);
    let (default_size, min_size) = if phone {
        let (w, h) = phone::WINDOW;
        (size(px(w), px(h)), size(px(320.0), px(480.0)))
    } else {
        (DEFAULT_SIZE, MIN_SIZE)
    };
    let mut window_size = default_size;
    if let Some(display) = display {
        let visible = display.bounds().size;
        window_size.width = window_size.width.min(visible.width * 0.9);
        window_size.height = window_size.height.min(visible.height * 0.9);
    }
    window_size.width = window_size.width.max(min_size.width);
    window_size.height = window_size.height.max(min_size.height);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            display_id,
            window_size,
            cx,
        ))),
        display_id,
        titlebar: Some(TitlebarOptions {
            // Still named for the Window menu, Mission Control and the taskbar.
            title: Some(info.map_or("Drifting", |i| i.app_name).into()),
            appears_transparent: true,
            traffic_light_position: Some(TRAFFIC_LIGHT_POSITION),
        }),
        app_owns_titlebar_drag: true,
        window_min_size: Some(min_size),
        app_id: info.map(|i| i.bundle_id.to_owned()),
        ..Default::default()
    }
}

/// One sidebar: open or not (animated), its width and its halves.
pub struct Sidebar<T> {
    pub open: bool,
    pub reveal: Tween,
    /// How wide the author made it; what is kept with the layout.
    pub width: f32,
    /// How wide it is drawn: `width` as far as the window has room for it
    /// ([`Workspace::fit_sidebars`]), so a window made small and large again
    /// has its columns as they were.
    pub drawn: f32,
    pub panes: Panes<T>,
    /// How much of its width the column takes in the row beside the paper,
    /// when that is not how much of it shows ([`Self::room`]): a fill
    /// opened over a closed column lies over the paper and leaves the
    /// paper's room as it was until the fill goes.
    room: Option<Tween>,
    /// The room is held where it was while a fill lies over it.
    room_held: bool,
    /// How far it is put away for immersive writing, 0–1: it slides out
    /// and back on the structural motion as it opens and closes, its own
    /// state untouched (2026-12-06, the author: 「沉浸写作模式的动画没了。应
    /// 该让左右下有正常的退场进场动画。」; the 0.1 client's 420 ms slide).
    away: Tween,
}

impl<T: Copy + PartialEq> Sidebar<T> {
    fn new(saved: Option<SideLayout<T>>, fallback: T, valid: impl Fn(&T) -> bool) -> Self {
        let saved = saved.unwrap_or_default();
        Sidebar {
            open: saved.open,
            reveal: Tween::still(if saved.open { 1.0 } else { 0.0 }),
            width: saved.width,
            drawn: saved.width,
            panes: saved.panes.restored(fallback, valid),
            room: None,
            room_held: false,
            away: Tween::still(0.0),
        }
    }

    /// How much of it is left out for immersive writing now, 0–1.
    fn kept(&self) -> f32 {
        1.0 - self.away.value(dr_ui::anim::now())
    }

    /// Put away for immersive writing, or brought back, on the structural
    /// motion; whether it is open stays as it was.
    fn put_away(&mut self, away: bool, reduce: bool) {
        self.away.retarget_motion(
            if away { 1.0 } else { 0.0 },
            dr_ui::anim::now(),
            motion::STRUCTURAL,
            reduce,
        );
    }

    /// How much of it shows now, 0–1.
    pub fn shown(&self) -> f32 {
        self.reveal.value(dr_ui::anim::now()) * self.kept()
    }

    /// How much of its width it takes in the row now, 0–1: the paper has
    /// the rest. As much as shows, except under a fill opened over the
    /// closed column (`k4-panel-fill.md`): the fill lies over the paper and
    /// the room opens only as the fill goes back to the open column.
    pub fn room(&self) -> f32 {
        let now = dr_ui::anim::now();
        match &self.room {
            Some(room) if self.room_held || !room.settled(now) => room.value(now) * self.kept(),
            _ => self.shown(),
        }
    }

    fn set_open(&mut self, open: bool, reduce: bool) {
        self.open = open;
        let now = dr_ui::anim::now();
        let to = if open { 1.0 } else { 0.0 };
        self.reveal
            .retarget_motion(to, now, motion::STRUCTURAL, reduce);
        if !self.room_held
            && let Some(room) = &mut self.room
        {
            room.retarget_motion(to, now, motion::STRUCTURAL, reduce);
        }
    }

    /// A fill is about to open over the column: its room in the row stays
    /// where it is now.
    fn hold_room(&mut self) {
        if !self.room_held {
            self.room = Some(Tween::still(self.room()));
            self.room_held = true;
        }
    }

    /// The fill over the column went: its room heads for the column's
    /// state, open or closed, on the structural motion.
    fn release_room(&mut self, reduce: bool) {
        if !std::mem::take(&mut self.room_held) {
            return;
        }
        if let Some(room) = &mut self.room {
            room.retarget_motion(
                if self.open { 1.0 } else { 0.0 },
                dr_ui::anim::now(),
                motion::STRUCTURAL,
                reduce,
            );
        }
    }

    /// Whether the room is still moving (a frame more is wanted).
    fn room_moving(&self) -> bool {
        let now = dr_ui::anim::now();
        !self.away.settled(now) || self.room.as_ref().is_some_and(|room| !room.settled(now))
    }

    fn saved(&self) -> SideLayout<T> {
        SideLayout {
            open: self.open,
            width: self.width,
            panes: self.panes.clone(),
        }
    }
}

/// A sidebar as the per-book layout stores it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: for<'a> Deserialize<'a>"))]
pub struct SideLayout<T> {
    #[serde(default, deserialize_with = "panes::lenient")]
    pub open: bool,
    #[serde(default = "default_width", deserialize_with = "lenient_width")]
    pub width: f32,
    #[serde(default, deserialize_with = "panes::lenient")]
    pub panes: Panes<T>,
}

fn default_width() -> f32 {
    DEFAULT_SIDEBAR_WIDTH
}

fn lenient_width<'de, D: serde::Deserializer<'de>>(de: D) -> Result<f32, D::Error> {
    let raw = serde_json::Value::deserialize(de)?;
    Ok(raw.as_f64().map_or(DEFAULT_SIDEBAR_WIDTH, |w| w as f32))
}

/// Nothing kept: closed, at the width it first has.
impl<T> Default for SideLayout<T> {
    fn default() -> SideLayout<T> {
        SideLayout {
            open: false,
            width: DEFAULT_SIDEBAR_WIDTH,
            panes: Panes::default(),
        }
    }
}

/// A book's local layout (loro-schema.md, 「不进书目文档的：本机布局」):
/// the tab tree, the sidebars. Kept in the settings file
/// under the book's id; never in the book document. Read part by part
/// ([`panes::lenient`]): what does not read is dropped alone, and is not written
/// back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BookLayout {
    #[serde(default, deserialize_with = "panes::lenient")]
    pub nav: Navigator,
    #[serde(default, deserialize_with = "panes::lenient")]
    pub left: SideLayout<LeftTab>,
    #[serde(default, deserialize_with = "panes::lenient")]
    pub right: SideLayout<RightTab>,
    /// The outline rail in the page's left margin is hidden.
    #[serde(default, deserialize_with = "panes::lenient")]
    pub outline_hidden: bool,
    /// Where each level's flattened book view was being read, keyed by entry id (M05).
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "panes::lenient"
    )]
    pub book_positions: BTreeMap<String, editors::SavedPosition>,
    /// The Bottom Panel: which pane, its height.
    #[serde(default, deserialize_with = "panes::lenient")]
    pub bottom: BottomLayout,
    /// How each left Tab fills (`crate::v3::tab_fill`). A list or grid kept
    /// here before 2026-12-04 reads as never chosen.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "crate::v3::tab_fill::lenient_choices"
    )]
    pub tab_fill_layouts: BTreeMap<String, crate::v3::tab_fill::FillLayout>,
    /// How each left Tab shows its entries while the column is not filled.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "crate::v3::tab_fill::lenient_choices"
    )]
    pub tab_unfilled_layouts: BTreeMap<String, crate::v3::tab_fill::UnfilledLayout>,
    /// The left Tabs a phone shows as their board or islands, however wide
    /// the column stands; the others show their list or compact index.
    #[serde(
        default,
        skip_serializing_if = "BTreeSet::is_empty",
        deserialize_with = "panes::lenient"
    )]
    pub tab_canvases: BTreeSet<String>,
    /// How many tabs stand before Project Home in the row of what is open;
    /// null while it is closed. The first of them unless the author moved on.
    #[serde(
        default = "home_first",
        skip_serializing_if = "is_home_first",
        deserialize_with = "lenient_home"
    )]
    pub home: Option<usize>,
}

fn lenient_home<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<usize>, D::Error> {
    let raw = serde_json::Value::deserialize(de)?;
    Ok(serde_json::from_value(raw).unwrap_or_else(|_| home_first()))
}

fn home_first() -> Option<usize> {
    Some(0)
}

fn is_home_first(home: &Option<usize>) -> bool {
    *home == home_first()
}

/// Where [`Workspace::book_memory`] lives: F2's `local_state` (scope
/// `shell`, key `memory:<book>:<module key>`, the row tied to the book), so
/// it goes when the book is purged, travels with its library and is one
/// copy for every window. Never synced.
pub const BOOK_MEMORY_SCOPE: &str = "shell";

fn memory_prefix(book: &str) -> String {
    format!("memory:{book}:")
}

/// What the Escape key closes, topmost first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    AccountMenu,
    CornerMenu,
    Notifications,
    /// 全部项目's row of projects, dropped from the top.
    Projects,
    /// M06's search panel.
    Search,
    Settings,
    Fill,
}

pub struct Workspace {
    focus: FocusHandle,
    /// F3's workspace over the library; `None` without one (tests,
    /// captures, a library that could not be opened).
    pub library: Option<Library>,
    /// The book shown (its id is known before its lists arrive).
    pub book_id: String,
    pub book: Rc<Book>,
    pub v3_sidebar: Option<Entity<crate::v3::sidebar::Sidebar>>,
    /// Second pane of the left sidebar when split (independent selected Tab).
    pub v3_sidebar_secondary: Option<Entity<crate::v3::sidebar::Sidebar>>,
    book_task: Option<Task<()>>,
    /// The book changed while it was being read: read it again after.
    book_stale: bool,
    /// How many times the book's lists were read (for tests).
    pub book_reads: usize,
    /// Every open tab's editor (by target key), once its page was shown.
    pub editors: HashMap<String, PageEditor>,
    turning_editors: HashMap<String, PageEditor>,
    turning_cleanup: Option<Task<()>>,
    /// What new editors are opened with; kept in step by
    /// [`Workspace::style_editors`].
    editor_settings: dr_editor::EditorSettings,
    editor_base: gpui_prose::ProseStyle,
    /// The page last recorded with F3's `recent.touch`.
    touched: Option<String>,
    recent_recorder: Option<recent::Recorder>,
    /// The page (its target key) opened with [`Open::at_title`]: its
    /// editor does not get the keyboard when it opens.
    title_first: Option<String>,
    /// The page (its target key) opened with [`Open::stay`]: it comes to the
    /// front without the keyboard (a preview from the left column's tree).
    stay_keyboard: Option<String>,
    /// The phone's own: where its paper is, the pan under the finger
    /// (`phone/mod.rs`).
    phone: phone::Phone,
    /// What is open beside the tabs: where Project Home is among them.
    papers: papers::Papers,
    /// A phone's pages over the workspace ([`over`]).
    overs: over::Overs,
    /// ⌘⇧L asked for the keyboard in the left column: the column takes it
    /// once it is drawn (KB).
    want_left_keyboard: bool,
    /// A press on the paper began with the keyboard in the left column or
    /// in the page's text.
    paper_press_keeps_keyboard: bool,
    /// The left tabs modules draw, made the first time a pane shows them
    /// (pane slug and tab; `None`: no module draws it).
    /// The 帮手 tab a module draws, per pane slug (as the left panels).
    companion: std::cell::RefCell<HashMap<&'static str, Option<pages::LeftPanel>>>,
    /// The 素材库 tab a module draws, per pane slug (as the 帮手 tab).
    library_panel: std::cell::RefCell<HashMap<&'static str, Option<pages::LeftPanel>>>,
    /// The 「关系」 tab a module draws, per pane slug (as the 素材库 tab).
    relations_panel: std::cell::RefCell<HashMap<&'static str, Option<pages::LeftPanel>>>,
    /// What each open page brings into the side columns (by target key;
    /// `None`: nothing), made the first time it is in front
    /// ([`pages::add_page_panels`], `page_panels.rs`).
    page_panels: HashMap<String, Option<pages::PagePanels>>,
    /// The right-column tab each such page shows (its slug, or
    /// [`pages::AGENT_TAB`]), by target key.
    page_tabs: HashMap<String, gpui::SharedString>,
    /// The notice at the bottom of the window, and the timer that ends it.
    pub toast: Option<toast::Toast>,
    toast_timer: Option<Task<()>>,
    /// ⌘Z / ⇧⌘Z and the notice's 「撤销」 on the book's commands (`undo.rs`).
    structure_undo: undo::StructureUndo,
    /// Each page's outline rail's own scroll, by page.
    outline_rails: HashMap<String, outline::RailScroll>,
    /// Node documents edited since their patches' sources were last
    /// checked (`patch.check_sources`).
    unchecked: BTreeSet<String>,
    /// The paragraph the caret was last in: its editor, chapter and line.
    caret_paragraph: Option<(gpui::EntityId, usize, usize)>,
    /// The prose editor last given the keyboard, and its handle.
    focused_editor: Option<gpui::EntityId>,
    gave_focus: Option<FocusHandle>,
    /// What had the keyboard when the notifications, the account menu or the
    /// row of projects opened (`None` in it: nothing had).
    keyboard_lent: Option<Option<FocusHandle>>,
    /// The row of projects, which Tab walks (`dr_ui::walk`): its view takes
    /// the keyboard from the workspace once it is drawn.
    projects_focus: FocusHandle,
    /// Where the author was in the pages of the books left since the window
    /// opened, by book, page and module.
    places: HashMap<(String, String), Vec<editors::Place>>,
    /// The Tabs the right column shows in this frame and showed in the one
    /// before ([`Workspace::right_tabs`]); nothing while it is not drawn.
    right_drawn: Vec<gpui::SharedString>,
    right_drawn_before: Vec<gpui::SharedString>,
    /// The pages on screen, and until when they are turning.
    shown_pages: Vec<String>,
    /// Reduced motion as the open editors have it.
    editor_reduce: bool,
    /// The prose editor whose other paragraphs fade (immersive writing).
    dimmed: Option<gpui::EntityId>,
    /// Documents whose live word count M07 has from an editor.
    live_docs: HashSet<String>,
    /// Each open or closed level book view's reading position (kept with the layout).
    book_positions: BTreeMap<String, editors::SavedPosition>,
    /// The find bar over the focused page, while open.
    pub find: Option<Entity<find::FindBar>>,
    /// The Bottom Panel under the paper ([`bottom`]).
    pub bottom: bottom::Bottom,
    /// The sea under the window, the first run, the tour (M24, [`sea`]).
    pub sea: sea::SeaState,
    /// The sea ebbs under the workspace this frame.
    ebbing: bool,
    /// What modules keep for the book shown ([`BOOK_MEMORY_SCOPE`]), as
    /// read when it opened and kept since.
    modules: std::collections::BTreeMap<String, serde_json::Value>,
    /// The book whose memory has been read (it is read off the main thread
    /// when a book opens).
    modules_for: Option<String>,
    modules_read: Option<Task<()>>,
    turning_until: Option<Instant>,
    pending_v3_links: Vec<links::PendingLink>,
    pub nav: Navigator,
    pub left: Sidebar<LeftTab>,
    pub right: Sidebar<RightTab>,
    /// The page in front as it is read, for the row of open documents.
    reading: reading::Reading,
    /// The row of open documents, brought by the pointer over this fill, and
    /// how far that has been read on since.
    row_over: Option<(fill::FillPlace, f32)>,
    /// The outline rail is hidden (the corner's outline button).
    pub outline_hidden: bool,
    /// Immersive writing: only the paper (the incense stick, ⌘⇧↩).
    pub immersive: bool,
    /// How it was entered, the reveal, the words since ([`immersive`]).
    pub immersion: immersive::Immersion,
    /// The chapter panel's view: the whole book, not by storyline.
    /// The chapter panel's folded groups (storyline ids, `unaffiliated`)
    /// per book and sidebar half, for this run (workspace.md: folds,
    /// selection and scroll are kept while the app runs, not stored).
    pub folded: HashMap<(String, crate::panes::PaneId), HashSet<String>>,
    /// Where each sidebar list was scrolled, per book, side, half and tab,
    /// for this run: a list closed with its sidebar comes back where it was.
    list_scroll: std::cell::RefCell<HashMap<String, gpui::UniformListScrollHandle>>,
    /// The chapter panel whose sort menu is open (its pane's slug).
    /// The page whose corner's ⋯ menu is open (its target key).
    pub corner_menu: Option<String>,
    fill: fill::FillState,
    /// A module of an entry page filling the middle column (CM2).
    module_fill: Option<fill::ModuleFill>,
    tab_fill_layouts: BTreeMap<String, crate::v3::tab_fill::FillLayout>,
    tab_unfilled_layouts: BTreeMap<String, crate::v3::tab_fill::UnfilledLayout>,
    tab_canvases: BTreeSet<String>,
    want_template_structure: bool,
    /// 「新建模板」 while the left column fills and its sidebar is not made
    /// yet: the structure opens a new template in its floating panel.
    want_new_template: bool,
    /// New full-editor pills in this library, until they close.
    created_templates: BTreeMap<EntryTemplateId, CreatedTemplate>,
    hovered_moon: Option<fill::MoonHalf>,
    /// What a cover can keep as it was (r1206 P, `frozen.rs`): everything
    /// under Settings, and the row of the paper under a column's fill.
    frozen: Option<(frozen::Layer, frozen::Layer)>,
    pub settings: Option<Entity<SettingsPanel>>,
    /// Whether the press on the search's button found the search open.
    search_pressed_away: bool,
    /// M06's search panel, while open.
    pub search: Option<Entity<dr_view_search::SearchPanel>>,
    /// M18: the comment composer beside the selection (`review.rs`).
    pub composer: Option<review::Composer>,
    /// M09's snapshot history of a page, while open (`corner::open_history`).
    pub history: Option<Entity<dr_view_history::HistoryDialog>>,
    pub notifications_open: bool,
    /// `notifications_open` as it was when the workspace last changed: on
    /// either side of a change the center's rows are read.
    notifications_were_open: bool,
    /// The account menu, dropped from its button right of the traffic
    /// lights, is open.
    pub account_open: bool,
    /// A dialog another crate draws ([`dialogs`]: feedback, M39), while open.
    pub dialog: Option<AnyView>,
    /// The control of settings or of the projects' row the dialog was opened
    /// from: it gets the keyboard back ([`Self::lend_to_dialog`]).
    dialog_from: Option<FocusHandle>,
    /// The bookshelf (M01), when one is registered ([`pages::set_shelf`]):
    /// made the first time it shows, kept while the window lives.
    pub shelf: Option<ShelfPage>,
    /// The bookshelf (全部项目) covers the window (at launch without a
    /// book to reopen, or from its button) until a book opens.
    pub shelf_open: bool,
    /// 全部项目's row of projects ([`pages::set_projects`]): made the first
    /// time it drops, kept while the window lives.
    pub projects: Option<AnyView>,
    /// The row of projects lies over the top of the workspace.
    pub projects_open: bool,
    /// Smooth open/close reveal for the row of projects (Smoke #19).
    projects_reveal: Tween,
    /// A finger on the row of projects, on a phone.
    projects_push: phone::ProjectsPush,
    /// How many times the row of projects has dropped (it starts afresh
    /// each time).
    pub projects_dropped: u64,
    /// The book reopened at launch has not been read yet: if it cannot be
    /// (it went to Recently Deleted meanwhile), 全部项目 shows instead.
    shelf_if_unread: bool,
    /// 全部项目 is to show at the next render (the window is needed).
    shelf_wanted: bool,
    /// Project Home (M02), when one is registered ([`pages::set_home`]):
    /// made with the workspace, kept while the window lives.
    /// Versioned Project Home; never rendered for a legacy book.
    pub v3_home: Option<AnyView>,
    /// The 「新建」 page the dock's `+` and ⌘N open (r1204), when one is
    /// registered ([`pages::set_v3_create`]): made with the workspace, kept
    /// while the window lives, like [`Self::v3_home`].
    pub v3_create: Option<AnyView>,
    /// A left press on a drag region that has not moved yet (macOS).
    drag_armed: bool,
    /// What the caption strips took (macOS; tests read it).
    caption: chrome::CaptionLog,
    /// Last author keystroke timestamp (`WritingTyped`) for fading `Syncing` mark.
    pub(crate) last_typing_ms: Option<u64>,
    pub(crate) typing_settle_task: Option<Task<()>>,
    /// The layout changed since it was last stored.
    layout_dirty: bool,
    layout_save: Option<Task<()>>,
    _library_events: Option<dr_workspace::Subscription>,
    /// While what the author wrote waits for another program.
    _waits_to_save: Option<gpui::Task<()>>,
    _observers: Vec<Subscription>,
}

/// How long after a layout change it is written to the settings file.
pub const LAYOUT_SAVE_DELAY: Duration = Duration::from_millis(500);

struct CreatedTemplate {
    initial: EntryTemplateDraft,
    opened: bool,
    pending_saves: usize,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let services = cx.try_global::<Services>();
        let library = services.and_then(|s| s.library.clone());
        let named = services.and_then(|s| s.book.clone());
        let preferred = named
            .clone()
            .or_else(|| Settings::read(cx).last_book().map(str::to_owned));
        // The window opens on the book that was open when it last closed (or
        // the one named for this run). With 全部项目 (the bookshelf) and no
        // such book it opens there; without a bookshelf, on the library's
        // first book.
        let has_shelf = pages::has_shelf(cx);
        let book_id = library
            .as_ref()
            .and_then(|lib| {
                if has_shelf && named.is_none() {
                    preferred
                        .clone()
                        .filter(|id| crate::book::canonical(lib, id) && !is_working_copy(lib, id))
                } else {
                    first_choice(lib, preferred.as_deref())
                }
            })
            .unwrap_or_default();
        // The library could not be opened at start-up: the window shows the
        // page that says so (`library_failure`), and nothing of the
        // bookshelf, its first run or the import's offer.
        let failed = library.is_none() && services.is_some_and(|s| s.library_failure.is_some());
        let shelf_first = has_shelf && book_id.is_empty() && !failed;
        let observers = vec![
            cx.observe_window_appearance(window, |ws, window, cx| {
                ws.style_editors(window, cx);
                cx.notify()
            }),
            cx.observe_global_in::<Settings>(window, |ws, window, cx| {
                ws.style_editors(window, cx);
                cx.notify()
            }),
            cx.observe_global_in::<dr_ui::theme::ThemeSettings>(window, |ws, window, cx| {
                ws.style_editors(window, cx);
                cx.notify()
            }),
            cx.observe_global::<Notifications>(|_, cx| cx.notify()),
            dr_ui::agent::observe_in(window, cx, |ws, window, cx| {
                ws.leave_the_agent(window, cx);
                cx.notify();
            }),
            cx.observe_window_activation(window, |_, window, cx| {
                if window.is_window_active() {
                    crate::settings::follow_system_language(cx);
                }
            }),
            // Opening the notification center reads what it lists; closing
            // it reads what arrived while it was open (0.1's
            // `setCenterOpen`). Every way it opens or closes notifies.
            cx.observe_self(|ws, cx| {
                if ws.notifications_open != ws.notifications_were_open {
                    ws.notifications_were_open = ws.notifications_open;
                    Notifications::mark_read(cx);
                }
            }),
            // With no focus anywhere an action stops at the window's root:
            // its buttons and shortcuts are dead. On a phone the keyboard
            // goes away by letting the text's focus go, so the workspace
            // takes it. In a window what had it may be gone for good (a
            // comment's field, once sent), or the right column closed or
            // changed its Tab over it; the page takes it from a column that
            // closed, as from the left one. A field that only scrolled out
            // of sight keeps it.
            cx.on_focus_lost(window, |ws, window, cx| {
                if ws.is_phone() {
                    ws.focus.focus(window, cx);
                } else if let Some(panel) = &ws.settings {
                    // What had it there is gone (a font taken away): Tab goes
                    // on from the section it stood in.
                    let near = window
                        .focus_lost_restore_target(cx)
                        .unwrap_or_else(|| panel.focus_handle(cx));
                    window.focus(&near, cx);
                } else if ws.right_drawn == ws.right_drawn_before {
                    // Known once the frame before has let go of its handles.
                    cx.defer_in(window, |ws, window, cx| {
                        if window.focused(cx).is_none() {
                            ws.focus.focus(window, cx);
                        }
                    });
                } else if ws.right_drawn.is_empty() {
                    ws.keyboard_to_page(window, cx);
                } else {
                    ws.focus.focus(window, cx);
                }
            }),
        ];
        let editor_settings = editors::editor_settings(cx);
        dr_editor::set_prose_settings(editor_settings.clone(), cx);
        let editor_base = editors::base_style(&Theme::of(window, cx));
        // F3 links the names its text commands write when the author's
        // setting says so (自动要素链接).
        if let Some(lib) = &library {
            lib.set_auto_links(editor_settings.auto_entity_links);
        }
        let mut ws = Workspace {
            focus,
            library,
            book_id,
            book: Rc::new(Book::default()),
            v3_sidebar: None,
            v3_sidebar_secondary: None,
            book_task: None,
            book_stale: false,
            book_reads: 0,
            editors: HashMap::new(),
            turning_editors: HashMap::new(),
            turning_cleanup: None,
            editor_settings,
            editor_base,
            touched: None,
            recent_recorder: None,
            title_first: None,
            stay_keyboard: None,
            want_left_keyboard: false,
            paper_press_keeps_keyboard: false,
            toast: None,
            toast_timer: None,
            structure_undo: undo::StructureUndo::default(),
            companion: Default::default(),
            library_panel: Default::default(),
            relations_panel: Default::default(),
            page_panels: HashMap::new(),
            page_tabs: HashMap::new(),
            outline_rails: Default::default(),
            unchecked: Default::default(),
            caret_paragraph: None,
            focused_editor: None,
            gave_focus: None,
            keyboard_lent: None,
            projects_focus: cx.focus_handle(),
            places: HashMap::new(),
            right_drawn: Vec::new(),
            right_drawn_before: Vec::new(),
            shown_pages: Vec::new(),
            editor_reduce: Theme::of(window, cx).reduce_motion,
            dimmed: None,
            live_docs: HashSet::new(),
            book_positions: BTreeMap::new(),
            find: None,
            bottom: bottom::Bottom::new(BottomLayout::default()),
            sea: Default::default(),
            ebbing: false,
            modules: Default::default(),
            modules_for: None,
            modules_read: None,
            turning_until: None,
            nav: Navigator::default(),
            pending_v3_links: Vec::new(),
            left: Sidebar::new(None, LeftTab::Structure, |_| true),
            right: Sidebar::new(None, RightTab::Review, |_| true),
            reading: Default::default(),
            row_over: None,
            outline_hidden: false,
            immersive: false,
            immersion: Default::default(),
            folded: Default::default(),
            list_scroll: Default::default(),
            corner_menu: None,
            fill: Default::default(),
            phone: phone::Phone::new(dr_ui::touch::is_phone(cx)),
            papers: papers::Papers::default(),
            overs: Default::default(),
            module_fill: None,
            tab_fill_layouts: BTreeMap::new(),
            tab_unfilled_layouts: BTreeMap::new(),
            tab_canvases: BTreeSet::new(),
            want_template_structure: false,
            want_new_template: false,
            created_templates: BTreeMap::new(),
            hovered_moon: None,
            frozen: None,
            settings: None,
            search_pressed_away: false,
            search: None,
            composer: None,
            history: None,
            notifications_open: false,
            notifications_were_open: false,
            account_open: false,
            dialog: None,
            dialog_from: None,
            shelf: None,
            shelf_open: false,
            projects: None,
            projects_open: false,
            projects_reveal: Tween::still(0.0),
            projects_push: phone::ProjectsPush::default(),
            projects_dropped: 0,
            shelf_if_unread: has_shelf && !shelf_first && named.is_none() && !failed,
            shelf_wanted: false,
            v3_home: None,
            v3_create: None,
            drag_armed: false,
            caption: chrome::CaptionLog::default(),
            last_typing_ms: None,
            typing_settle_task: None,
            layout_dirty: false,
            layout_save: None,
            _library_events: None,
            _waits_to_save: None,
            _observers: observers,
        };
        ws.restore_layout(cx);
        ws.listen_to_library(cx);
        ws.v3_home = pages::make_v3_home(cx.weak_entity(), window, cx);
        ws.v3_create = pages::make_v3_create(cx.weak_entity(), window, cx);
        let link_ws = cx.weak_entity();
        dr_editor::link_card::set_entry_actions(cx, move |entry_id, _, cx| {
            let Some(ws) = link_ws.upgrade() else {
                return (Vec::new(), Vec::new());
            };
            crate::v3::card::link_card_actions(entry_id, &ws, cx)
        });
        if shelf_first {
            ws.show_shelf(window, cx);
            ws.sea_first_run(window, cx);
        } else if !failed {
            ws.load_book(preferred, cx);
        }
        ws.listen_on_close(window, cx);
        // Links that arrived before the window existed.
        ws.open_queued_links(window, cx);
        // The crash follow-up waits until the window has settled.
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor()
                .timer(notifications::FOLLOW_UP_DELAY)
                .await;
            cx.update(|_, cx| notifications::check_crash_follow_up(cx))
                .ok();
        })
        .detach();
        ws
    }

    /// The saved layout of the book shown: its tabs (checked against the
    /// book once its lists arrive), the sidebars.
    fn restore_layout(&mut self, cx: &mut Context<Self>) {
        let saved: Option<BookLayout> = Settings::read(cx)
            .layout(&self.book_id)
            .and_then(|v| serde_json::from_value(v.clone()).ok());
        let (nav, left, right, outline_hidden, positions) = match &saved {
            Some(l) => (
                Navigator::restored(l.nav.clone(), |_| true),
                Some(l.left.clone()),
                Some(l.right.clone()),
                l.outline_hidden,
                l.book_positions.clone(),
            ),
            // A book this device has no layout for: the outline as the
            // 0.1 switch left it, when an import took that over.
            None => (
                Navigator::default(),
                None,
                None,
                Settings::device_memory(cx, crate::settings::v1::OUTLINE_HIDDEN)
                    == Some(serde_json::Value::Bool(true)),
                BTreeMap::new(),
            ),
        };
        self.fill.reset();
        self.want_new_template = false;
        self.hovered_moon = None;
        self.want_template_structure = false;
        self.tab_fill_layouts = saved
            .as_ref()
            .map(|layout| layout.tab_fill_layouts.clone())
            .unwrap_or_default();
        self.tab_unfilled_layouts = saved
            .as_ref()
            .map(|layout| layout.tab_unfilled_layouts.clone())
            .unwrap_or_default();
        self.tab_canvases = saved
            .as_ref()
            .map(|layout| layout.tab_canvases.clone())
            .unwrap_or_default();
        let home = saved.as_ref().map_or_else(home_first, |l| l.home);
        self.bottom.layout = saved.map(|l| l.bottom).unwrap_or_default();
        self.bottom.forget();
        self.read_book_memory(cx);
        self.nav = nav;
        self.left = Sidebar::new(left, LeftTab::Structure, |_| true);
        let tabs = RightTab::shown(cx);
        self.right = Sidebar::new(right, RightTab::Review, |tab| tabs.contains(tab));
        self.outline_hidden = outline_hidden;
        self.book_positions = positions;
        self.let_go_of_pages(cx);
        self.page_panels.clear();
        self.page_tabs.clear();
        self.v3_sidebar = None;
        self.v3_sidebar_secondary = None;
        self.focused_editor = None;
        self.touched = None;
        self.title_first = None;
        self.papers_restored(home);
        self.phone_restored();
    }

    // The book, from F3.

    /// Reads the book's lists off the main thread (again, if it changed).
    fn load_book(&mut self, preferred: Option<String>, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else {
            return;
        };
        if self.book_task.is_some() {
            self.book_stale = true;
            return;
        }
        let want = if self.book_id.is_empty() {
            preferred
        } else {
            Some(self.book_id.clone())
        };
        let explicit = !self.book_id.is_empty();
        let open: Vec<Target> = if explicit && self.book.id == self.book_id {
            let leaves = self.nav.tabs().iter().flat_map(|tab| tab.leaves());
            leaves.map(|leaf| leaf.target.clone()).collect()
        } else {
            Vec::new()
        };
        self.book_reads += 1;
        self.book_task = Some(cx.spawn(async move |this, cx| {
            let started = Instant::now();
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    if explicit {
                        let id = want.as_deref().expect("explicit book");
                        let book = Book::load(&lib, id)?;
                        if open.iter().all(|page| book.exists(page)) {
                            return Ok(Some(book));
                        }
                        // Between a merge and its repair, an entry whose level
                        // another device deleted for good is nowhere: the page
                        // written in there stays if the repair finds it a place.
                        lib.repair_after_sync(&format!("book:{id}"));
                        Book::load(&lib, id).map(Some)
                    } else {
                        Book::load_any(&lib, want.as_deref())
                    }
                })
                .await;
            let ms = started.elapsed().as_secs_f64() * 1e3;
            this.update(cx, |ws, cx| ws.book_loaded(loaded, ms, cx))
                .ok();
        }));
    }

    fn book_loaded(
        &mut self,
        loaded: dr_workspace::Result<Option<Book>>,
        ms: f64,
        cx: &mut Context<Self>,
    ) {
        self.book_task = None;
        match loaded {
            Ok(Some(book)) => {
                log::debug!("book {} read in {ms:.1} ms", book.id);
                self.shelf_if_unread = false;
                let same_book = book.id == self.book_id && self.book.id == book.id;
                let cur_rev = same_book
                    .then(|| self.book.v3().map(|v| v.revision.as_str()))
                    .flatten();
                let new_rev = book.v3().map(|v| v.revision.as_str());
                let (strictly_older, behind_live) = match (&self.library, new_rev) {
                    (Some(lib), Some(candidate)) => lib
                        .check_book_revision_freshness(&book.id, candidate, cur_rev)
                        .unwrap_or((false, false)),
                    _ => (false, false),
                };
                if behind_live {
                    self.book_stale = true;
                }
                if strictly_older {
                    log::debug!(
                        "skipping superseded book {} snapshot ({:?} < {:?})",
                        book.id,
                        new_rev,
                        cur_rev
                    );
                } else {
                    // The entries' words come from the derived index, not
                    // the book document: a background catch-up moves them
                    // at the same revision (r1206 IX).
                    let same_revision = same_book
                        && cur_rev.is_some()
                        && cur_rev == new_rev
                        && self.book.v3().map(|v| &v.layouts) == book.v3().map(|v| &v.layouts)
                        && match (self.book.v3(), book.v3()) {
                            (Some(shown), Some(read)) => shown.same_words(read),
                            (shown, read) => shown.is_none() && read.is_none(),
                        };
                    if book.id != self.book_id {
                        self.book_id = book.id.clone();
                        self.restore_layout(cx);
                    }
                    // Tabs whose things are gone close (they went while the
                    // app was closed, or since the last read).
                    let gone: Vec<Target> = self
                        .nav
                        .tabs()
                        .iter()
                        .flat_map(|t| t.leaves())
                        .map(|l| l.target.clone())
                        .filter(|t| !book.exists(t))
                        .collect();
                    if !gone.is_empty() && self.keep_reading_position(cx) {
                        self.layout_dirty = true;
                    }
                    for target in &gone {
                        self.nav.forget(target);
                        let key = target.key();
                        if let Some(page) = self.editors.remove(&key) {
                            crate::release::store_drafts_of(page, cx);
                        }
                        self.page_panels.remove(&key);
                        self.page_tabs.remove(&key);
                    }
                    let id = book.id.clone();
                    if !same_revision {
                        self.book = Rc::new(book);
                    }
                    self.show_created_template(cx);
                    self.sync_active_book();
                    self.retitle_editors(cx);
                    // A template's working copy is never the project the
                    // App opens on next (`WORKING-COPY-LOCAL`).
                    let copy = self
                        .library
                        .as_ref()
                        .is_some_and(|lib| is_working_copy(lib, &id));
                    if !copy {
                        Settings::update(cx, |file| file.set_last_book(&id));
                    }
                    if !gone.is_empty() {
                        self.changed(cx);
                        crate::sync::notify_holder_released(cx);
                    }
                    if !same_revision || !gone.is_empty() {
                        cx.notify();
                    }
                }
            }
            Ok(None) => {
                log::info!("the library has no book");
                self.book_id.clear();
                self.book = Rc::new(Book::default());
                self.sync_active_book();
                crate::sync::notify_holder_released(cx);
                self.shelf_wanted |= std::mem::take(&mut self.shelf_if_unread);
                cx.notify();
            }
            Err(error) => {
                log::warn!("the book could not be read: {error}");
                if std::mem::take(&mut self.shelf_if_unread) {
                    // All Projects opens in its place, with nothing to go
                    // back to.
                    self.book_id.clear();
                    self.book = Rc::new(Book::default());
                    self.sync_active_book();
                    crate::sync::notify_holder_released(cx);
                    self.book_stale = false;
                    self.shelf_wanted = true;
                    cx.notify();
                }
            }
        }
        if std::mem::take(&mut self.book_stale) {
            self.load_book(None, cx);
        }
    }

    /// F3's bus: changes to the book, removals, prose. Events arrive on
    /// document holder threads; they are queued and handled here in batches.
    fn listen_to_library(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else {
            return;
        };
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<WsEvent>();
        self._library_events = Some(lib.subscribe(move |event| {
            if matches!(
                event,
                WsEvent::SaveFailed(_)
                    | WsEvent::SaveWaits(_)
                    | WsEvent::Book(_)
                    | WsEvent::Removed(_)
                    | WsEvent::Prose(_)
                    | WsEvent::Layout(_)
            ) || matches!(
                event,
                WsEvent::Local(c)
                    if undo::is_journal_row(c)
                        || c.table == dr_store::asset::FILE_TABLE
                        || dr_workspace::caught_up_book(c).is_some()
                        || indexed_body(c).is_some()
            ) {
                let _ = tx.unbounded_send(event.clone());
            }
        }));
        cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while let Some(first) = rx.next().await {
                let mut batch = vec![first];
                while let Ok(more) = rx.try_recv() {
                    batch.push(more);
                }
                if this
                    .update(cx, |ws, cx| ws.on_library_events(batch, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// A file of `asset` went or came back: what GPUI keeps of it was drawn
    /// from the bytes that were there before.
    fn forget_pictures(&self, asset: &str, cx: &mut Context<Self>) {
        use dr_store::asset::Variant;
        let Some(lib) = &self.library else {
            return;
        };
        for variant in [Variant::Source, Variant::Display, Variant::Thumbnail] {
            if let Ok(Some(record)) = lib.library().asset(asset, variant) {
                gpui::ImageSource::from(record.path).remove_asset(cx);
            }
        }
        cx.refresh_windows();
    }

    /// Says that another program has the library, when what the author wrote
    /// still waits for it after a moment, and for as long as it does.
    fn watch_what_waits(&mut self, cx: &mut Context<Self>) {
        const MOMENT: Duration = Duration::from_secs(1);
        if self._waits_to_save.is_some() {
            return;
        }
        self._waits_to_save = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(MOMENT).await;
                let waits = this.update(cx, |ws, cx| {
                    let lib = ws.library.as_ref();
                    let waits = lib.is_some_and(|lib| lib.waits_to_save(&ws.book_id));
                    let text = crate::t(cx, dr_i18n::keys::k4_pages::LIBRARY_IN_USE);
                    if waits {
                        ws.toast_error(text, cx);
                    } else {
                        ws._waits_to_save = None;
                        if ws.toast.take_if(|toast| toast.text == text).is_some() {
                            ws.toast_timer = None;
                            cx.notify();
                        }
                    }
                    waits
                });
                if !matches!(waits, Ok(true)) {
                    return;
                }
            }
        }));
    }

    /// What a batch of F3 events means for the window.
    pub fn on_library_events(&mut self, events: Vec<WsEvent>, cx: &mut Context<Self>) {
        let mut reload_book = false;
        let mut reload_layouts = false;
        let mut reload_tab = false;
        let mut book_gone = None;
        let mut taken = Vec::new();
        let mut gone = Vec::new();
        let mut journal = Vec::new();
        let mut written = BTreeSet::new();
        for event in events {
            match event {
                WsEvent::SaveFailed(book) if book.as_str() == self.book_id => {
                    let text = crate::t(cx, dr_i18n::keys::common::SAVE_FAILED);
                    self.toast_error(text, cx);
                }
                WsEvent::Local(c) if c.table == dr_store::asset::FILE_TABLE => {
                    self.forget_pictures(&c.key, cx);
                }
                WsEvent::SaveWaits(book) if book.as_str() == self.book_id => {
                    self.watch_what_waits(cx);
                }
                WsEvent::Local(c) if undo::is_journal_row(&c) => {
                    journal.extend(c.key.parse::<i64>().ok());
                }
                // dr-store's background catch-up indexed documents of the
                // book that nobody held open (the samples, an imported
                // project, a restore, a Markdown file written back): the
                // words the snapshot read from the index are read again,
                // once a run (r1206 IX). A keystroke's own index is not this.
                WsEvent::Local(c)
                    if dr_workspace::caught_up_book(&c) == Some(self.book_id.as_str()) =>
                {
                    reload_book = true;
                }
                // One body's words, once its writing paused: the lists and
                // the hover cards count it, the book is not read again.
                WsEvent::Local(c) if indexed_body(&c).is_some() => {
                    written.insert(c.key);
                }
                // The lists are the book's content. Writing days and saved
                // checkpoints live in their own documents (`Stats`,
                // `Checkpoints`) and change none of them: nothing is read
                // again for those.
                WsEvent::Book(b) if b.book.as_str() == self.book_id => {
                    if !is_comment_body_only_change(&b) {
                        reload_book = true;
                    }
                }
                WsEvent::Layout(l) if l.book.as_str() == self.book_id => {
                    reload_layouts = true;
                    reload_tab |= l.tab;
                }
                WsEvent::Removed(r) if r.book.as_str() == self.book_id => {
                    let by = gone::TakenBy::of(&r.origin);
                    let pages = self.taken_elsewhere(&r);
                    if !pages.is_empty() {
                        self.tell_taken(&pages, r.entities.iter().all(|e| e.purged), by, cx);
                        taken.extend(pages.iter().cloned());
                        gone.extend(pages);
                    }
                    for entity in r.entities {
                        if entity.target == dr_workspace::NavTarget::Book {
                            book_gone = Some((entity.purged, by));
                        }
                        if let dr_workspace::NavTarget::Entry { id, module: None } = &entity.target
                        {
                            gone.push(Target::Book(id.clone()));
                            for tab in self.nav.tabs() {
                                for leaf in tab.leaves() {
                                    if matches!(
                                        &leaf.target,
                                        Target::BookLane { entry, .. } if entry == id
                                    ) {
                                        gone.push(leaf.target.clone());
                                    }
                                }
                            }
                        }
                        if let Some(target) = book::target(entity.target) {
                            gone.push(target);
                        }
                    }
                }
                _ => {}
            }
        }
        if !journal.is_empty() {
            self.journal_recorded(journal, cx);
        }
        if !reload_book && let (Some(lib), Some(v3)) = (&self.library, self.book.v3()) {
            let mut changed = false;
            for doc in written {
                if let Ok(Some(stats)) = lib.library().doc_stats(&doc) {
                    changed |= v3.set_body_words(&doc, stats.words);
                }
            }
            if changed {
                cx.notify();
            }
        }
        if let Some((purged, by)) = book_gone {
            self.leave_gone_book(purged, by, cx);
            return;
        }
        if !gone.is_empty() {
            if self.keep_reading_position(cx) {
                self.layout_dirty = true;
            }
            let prev_editors = self.editors.len();
            let front = |nav: &Navigator| nav.active_tab().map(|t| t.focused().target.clone());
            let was_in_front = front(&self.nav);
            for target in &gone {
                self.nav.forget(target);
                let key = target.key();
                if let Some(page) = self.editors.remove(&key) {
                    crate::release::store_drafts_of(page, cx);
                }
                self.turning_editors.remove(&key);
                self.page_panels.remove(&key);
                self.page_tabs.remove(&key);
            }
            // The page that comes to the front takes no typing by itself:
            // the author may be in the middle of a sentence.
            if was_in_front.is_some_and(|page| taken.contains(&page)) {
                self.stay_keyboard = front(&self.nav).map(|page| page.key());
                self.focused_editor = None;
            }
            self.changed(cx);
            if self.editors.len() < prev_editors {
                cx.defer(crate::sync::notify_holder_released);
            }
        }
        // The editors fold their documents' changes in themselves.
        if reload_book {
            self.load_book(None, cx);
        } else if reload_layouts
            && !self.book_id.is_empty()
            && let Some(lib) = self.library.clone()
        {
            let book_id = self.book_id.clone();
            cx.spawn(async move |this, cx| {
                let id_for_read = book_id.clone();
                // The Tab the project is on is in the same document: read
                // again when the change may have chosen another.
                let loaded = cx
                    .background_executor()
                    .spawn(async move {
                        let raw = lib.layout_positions(&id_for_read)?;
                        let tab = match reload_tab {
                            true => Some(lib.stored_tab(&id_for_read)?),
                            false => None,
                        };
                        Ok::<_, dr_workspace::WsError>((raw, tab))
                    })
                    .await;
                if let Ok((raw, tab)) = loaded {
                    let _ = this.update(cx, |ws, cx| {
                        if ws.book_id == book_id && ws.book.id == book_id {
                            let mut book = ws.book.with_layouts(raw);
                            if let Some(stored) = tab {
                                book = book.with_selected_tab(stored);
                            }
                            ws.book = Rc::new(book);
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
        }
    }

    // Pages.

    /// Every page goes, for another book or none: what is typed in their
    /// fields is stored first.
    fn let_go_of_pages(&mut self, cx: &mut Context<Self>) {
        self.turning_cleanup = None;
        let pages = (
            std::mem::take(&mut self.editors),
            std::mem::take(&mut self.turning_editors),
        );
        if pages.0.is_empty() && pages.1.is_empty() {
            return;
        }
        crate::release::store_drafts_of(pages, cx);
        cx.defer(crate::sync::notify_holder_released);
    }

    fn clear_turning_editors(&mut self) -> bool {
        self.turning_cleanup = None;
        if self.turning_editors.is_empty() {
            return false;
        }
        self.turning_editors.clear();
        true
    }

    /// Opens the editors of the pages on screen and lets go of those whose
    /// tabs closed.
    fn ensure_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open: HashSet<String> = self
            .nav
            .tabs()
            .iter()
            .flat_map(|t| t.leaves())
            .map(|l| l.target.key())
            .collect();
        let shown: Vec<Target> = match self.nav.active_tab() {
            Some(tab) => tab.leaves().map(|l| l.target.clone()).collect(),
            None => Vec::new(),
        };
        let reduce = Theme::of(window, cx).reduce_motion;
        if self.editors.keys().any(|k| !open.contains(k)) && self.keep_reading_position(cx) {
            self.layout_dirty = true;
        }
        let now = dr_ui::anim::now();
        let mut released =
            (reduce || shown.is_empty() || self.turning_until.is_none_or(|until| now > until))
                && self.clear_turning_editors();
        let closing: Vec<String> = self
            .editors
            .keys()
            .filter(|k| !open.contains(*k))
            .cloned()
            .collect();
        let mut kept_for_turn = false;
        for key in closing {
            let Some(editor) = self.editors.remove(&key) else {
                continue;
            };
            let keep = !reduce
                && !shown.is_empty()
                && self.shown_pages.iter().any(|s| s == &key)
                && Target::from_key(&key).is_some_and(|t| self.book.exists(&t));
            if keep {
                self.turning_editors.insert(key, editor);
                crate::release::store_drafts_of((), cx);
                kept_for_turn = true;
            } else {
                crate::release::store_drafts_of(editor, cx);
                released = true;
            }
        }
        if kept_for_turn {
            let wait = motion::PAGE_BLEND.duration + Duration::from_millis(40);
            self.turning_cleanup = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |ws, cx| {
                    if ws.clear_turning_editors() {
                        crate::sync::notify_holder_released(cx);
                        cx.notify();
                    }
                });
            }));
        }
        self.release_words(cx);
        if released {
            // After the pages closed above are let go of.
            cx.defer(crate::sync::notify_holder_released);
        }
        if self.book.is_empty() {
            return;
        }
        self.open_pending_v3_links(window, cx);
        self.touch_front(cx);
        self.ensure_editors(&shown, window, cx);
    }

    /// Takes the links that came ([`listen_for_links`]).
    fn open_queued_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(links) = cx
            .try_global::<Services>()
            .and_then(|s| s.deep_links.clone())
        else {
            return;
        };
        for link in links.drain_matching("auth/") {
            crate::account::handle_auth_link(&link, window, cx);
        }
        // Library opening is asynchronous at cold start. Keep location URLs
        // in F7's queue until adopt_library can bind them to that library.
        if self.library.is_none() {
            return;
        }
        for link in links.drain_matching("open/") {
            if !self.open_link(&link, window, cx) {
                self.toast_error(crate::t(cx, dr_i18n::keys::shell_ui::LINK_NOT_FOUND), cx);
            }
        }
    }

    /// The page in front changed: F3's recent pages remember it (Project
    /// Home's 「继续写」 reads them). The whole book is not a page of its own
    /// there.
    fn touch_front(&mut self, cx: &mut Context<Self>) {
        let front = self.nav.active_tab().map(|t| t.focused().target.clone());
        let key = front.as_ref().map(Target::key);
        if key == self.touched {
            return;
        }
        self.touched = key;
        self.record_recent(front.as_ref(), cx);
    }

    /// Opens a location link (either form). Returns whether it named
    /// something in this book.
    pub fn open_link(&mut self, href: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let scheme = cx
            .try_global::<ShellInfo>()
            .map_or("drifting", |i| i.url_scheme);
        if let Some(address) = dr_editor::v3_link::parse(href, scheme) {
            return self.open_v3_link(address, window, cx);
        }
        false
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    // The bookshelf (M01) and the book it opens.

    /// Shows the bookshelf over the window. Returns `false` when none is
    /// registered or it is up already.
    pub fn show_shelf(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.shelf_open {
            return false;
        }
        if self.shelf.is_none() {
            self.shelf = pages::make_shelf(cx.weak_entity(), window, cx);
        }
        if self.shelf.is_none() {
            return false;
        }
        self.store_layout(cx);
        self.keep_places(cx);
        self.let_go_of_pages(cx);
        self.page_panels.clear();
        self.page_tabs.clear();
        self.release_words(cx);
        self.focused_editor = None;
        self.set_immersive(false, cx);
        self.clear_overs(cx);
        self.set_projects_open(false, window, cx);
        self.shelf_open = true;
        self.guide_layer(true, window, cx);
        self.exit_fill(window, cx);
        self.notifications_open = false;
        self.sync_active_book();
        crate::sync::notify_holder_released(cx);
        self.sea_shelf(window, cx);
        cx.notify();
        true
    }

    /// Returns from All Projects to the active project without re-picking it.
    pub fn close_shelf(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.shelf_open || self.book_id.is_empty() {
            return false;
        }
        let id = self.book_id.clone();
        self.open_book(&id, window, cx);
        true
    }

    /// What the row of projects holds the keyboard with.
    pub fn projects_focus(&self) -> FocusHandle {
        self.projects_focus.clone()
    }

    pub fn set_projects_open(&mut self, open: bool, window: &Window, cx: &mut Context<Self>) {
        if self.projects_open == open {
            return;
        }
        let reduce = self.reduce_motion(window, cx);
        self.projects_open = open;
        self.projects_reveal.retarget_motion(
            if open { 1.0 } else { 0.0 },
            dr_ui::anim::now(),
            motion::STRUCTURAL,
            reduce,
        );
        cx.notify();
    }

    /// Drops 全部项目's row of projects from the top of the workspace, or puts
    /// it away. Without one registered, 全部项目 itself shows.
    pub fn toggle_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // On a phone the row drops over whatever is there and leaves it.
        if !self.phone.on {
            self.exit_fill(window, cx);
        }
        if self.projects_open {
            self.set_projects_open(false, window, cx);
            return;
        }
        if self.projects.is_none() {
            self.projects = pages::make_projects(cx.weak_entity(), window, cx);
        }
        if self.projects.is_none() {
            self.show_shelf(window, cx);
            return;
        }
        self.projects_dropped += 1;
        self.notifications_open = false;
        self.account_open = false;
        self.set_projects_open(true, window, cx);
    }

    /// Opens `book` from the bookshelf: its saved tabs and sidebars come
    /// back (or Home, the first time), and the bookshelf goes.
    pub fn open_book(&mut self, book: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .library
            .as_ref()
            .is_none_or(|lib| !crate::book::canonical(lib, book))
        {
            log::warn!("only books of the current format can be opened; source retained");
            return;
        }
        if book != self.book_id || self.book.is_empty() {
            // M24: a full-window wait on the sea until the page is ready.
            self.sea_opening(window, cx);
        }
        let changed_book = book != self.book_id;
        self.sea_guide_opening(window, cx);
        self.shelf_open = false;
        self.set_projects_open(false, window, cx);
        self.notifications_open = false;
        self.exit_fill(window, cx);
        self.focus.focus(window, cx);
        if book != self.book_id || self.book.is_empty() {
            self.clear_overs(cx);
            self.store_layout(cx);
            self.keep_places(cx);
            self.keyboard_lent = None;
            // A read of the book shown before is dropped, not applied.
            self.book_task = None;
            self.book_stale = false;
            // Search results belong to the book that opened the panel.
            self.search = None;
            self.pending_v3_links.clear();
            self.clear_turning_editors();
            self.book_id = book.to_owned();
            self.book = Rc::new(Book::default());
            self.restore_layout(cx);
            self.load_book(None, cx);
        }
        self.sync_active_book();
        if changed_book {
            crate::sync::notify_holder_released(cx);
        }
        cx.notify();
    }

    /// Open the prose module named by a Markdown folder notice.
    pub(crate) fn open_noticed(
        &mut self,
        book: &str,
        doc: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notifications_open = false;
        if book != self.book_id {
            self.open_book(book, window, cx);
        }
        if self.book_id == book
            && let Ok(dr_model::DocId::Body(body)) = dr_model::DocId::parse(doc)
            && let Ok(id) = dr_model::id::BookId::parse(book)
        {
            self.open_v3_link(
                dr_editor::v3_link::Address {
                    book: Some(id),
                    endpoint: dr_editor::v3_link::Endpoint::Entry {
                        id: body.entry().clone(),
                        module: Some(body.module().clone()),
                    },
                    lines: None,
                },
                window,
                cx,
            );
        }
        cx.notify();
    }

    /// The library is about to be swapped ([`crate::library::replace`]):
    /// everything here that holds it goes (the open pages' editors, the
    /// bookshelf, Project Home, search, snapshot history, the comment
    /// composer, the subscription). The window's layout is stored first; a
    /// dialog over it stays.
    pub(crate) fn let_go_of_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.store_layout(cx);
        self.recent_recorder = None;
        self.pending_v3_links.clear();
        self.touched = None;
        self.editors.clear();
        self.clear_turning_editors();
        self.page_panels.clear();
        self.page_tabs.clear();
        self.v3_sidebar = None;
        self.v3_sidebar_secondary = None;
        self.release_words(cx);
        self.focused_editor = None;
        self.gave_focus = None;
        self.dimmed = None;
        self.find = None;
        self.search = None;
        self.history = None;
        self.composer = None;
        self.corner_menu = None;
        self.book_task = None;
        self.book_stale = false;
        self._library_events = None;
        self.shelf = None;
        self.shelf_open = false;
        self.v3_home = None;
        self.v3_create = None;
        self.companion.borrow_mut().clear();
        self.library_panel.borrow_mut().clear();
        self.relations_panel.borrow_mut().clear();
        self.overs = Default::default();
        self.fill.reset();
        self.left.release_room(true);
        self.right.release_room(true);
        self.want_new_template = false;
        self.created_templates.clear();
        self.hovered_moon = None;
        self.tab_fill_layouts.clear();
        self.tab_unfilled_layouts.clear();
        self.tab_canvases.clear();
        self.want_template_structure = false;
        self.bottom.forget();
        self.modules.clear();
        self.modules_for = None;
        self.modules_read = None;
        self.sea_swapping(window, cx);
        if let Some(lib) = &self.library {
            lib.set_active_book(None);
        }
        self.library = None;
        self.book_id = String::new();
        self.book = Rc::new(Book::default());
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn sync_active_book(&self) {
        if let Some(lib) = &self.library {
            let active = (!self.shelf_open && !self.book_id.is_empty())
                .then(|| self.book_id.parse::<dr_model::id::BookId>().ok())
                .flatten();
            lib.set_active_book(active);
        }
    }

    /// The swapped library ([`crate::library::replace`]): the window
    /// follows its changes again and shows the bookshelf (without one, the
    /// book opened last, or the library's first).
    pub(crate) fn adopt_library(
        &mut self,
        lib: Library,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.library = Some(lib.clone());
        self.sea_swapped();
        self.listen_to_library(cx);
        self.v3_home = pages::make_v3_home(cx.weak_entity(), window, cx);
        self.v3_create = pages::make_v3_create(cx.weak_entity(), window, cx);
        if !self.show_shelf(window, cx) {
            let last = Settings::read(cx).last_book().map(str::to_owned);
            if let Some(book) = first_choice(&lib, last.as_deref()) {
                self.open_book(&book, window, cx);
            }
        }
        self.open_queued_links(window, cx);
        cx.notify();
    }

    /// The red light closes the window, in an ordinary book as on 全部项目:
    /// the book's layout is stored first, so the next launch opens it as it
    /// was. In a project template's working copy (`project-templates.md` §12,
    /// PT3), it returns to 全部项目 instead of closing the window
    /// ([`working_copy`]). On Windows (`crate::tray::manages_window_close`),
    /// closing hides the window to the notification area as it is, when an
    /// icon is registered there, and runs a flushed quit when there is none.
    fn listen_on_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            Self::should_close_window(&this, window, cx)
        });
    }

    /// Evaluates a main-window close request for [`Self::listen_on_close`] and
    /// tests.
    pub fn should_close_window(
        this: &gpui::WeakEntity<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let keyboard = window.focused(cx);
        let leaving = this
            .update(cx, |ws, cx| {
                let leaving = ws.in_working_copy();
                if leaving {
                    ws.close_over_working_copy(window, cx);
                } else {
                    ws.focus.focus(window, cx);
                }
                leaving
            })
            .unwrap_or(false);
        // The field that had the keyboard is left, and what is typed in the
        // fields stored, while their views (and a working copy's book) are
        // still there.
        window.refresh();
        window.draw(cx).clear(cx);
        crate::release::store_drafts(cx);
        let decision = this
            .update(cx, |ws, cx| {
                if leaving && ws.show_shelf(window, cx) {
                    ws.save_left_working_copy(cx);
                    return Some(false);
                }
                ws.store_layout(cx);
                match crate::tray::handle_window_close(cx) {
                    None => Some(true),
                    Some(dr_platform::tray::WindowCloseDecision::HideToTray) => {
                        dr_view_stats::flush(cx);
                        Settings::flush(cx);
                        crate::tray::hide_window(window);
                        // The window comes back as it was.
                        if let Some(keyboard) = &keyboard {
                            keyboard.focus(window, cx);
                        }
                        Some(false)
                    }
                    Some(dr_platform::tray::WindowCloseDecision::QuitProcess) => None,
                }
            })
            .unwrap_or(Some(true));
        match decision {
            Some(should_close) => should_close,
            None => {
                crate::quit::request(cx);
                false
            }
        }
    }

    /// Something in the layout changed: repaint, and store it soon.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.discard_closed_template_drafts(cx);
        self.prune_module_fill(cx);
        self.settle_papers();
        self.layout_dirty = true;
        cx.notify();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LAYOUT_SAVE_DELAY).await;
            this.update(cx, |ws, cx| ws.store_layout(cx)).ok();
        });
        self.layout_save = Some(task);
    }

    pub fn layout(&self) -> BookLayout {
        BookLayout {
            nav: self.nav.clone(),
            left: self.left.saved(),
            right: self.right.saved(),
            outline_hidden: self.outline_hidden,
            book_positions: self.book_positions.clone(),
            bottom: self.bottom.layout.clone(),
            tab_fill_layouts: self.tab_fill_layouts.clone(),
            tab_unfilled_layouts: self.tab_unfilled_layouts.clone(),
            tab_canvases: self.tab_canvases.clone(),
            home: self.papers.home,
        }
    }

    /// What a module keeps for the book shown under `key` on this device
    /// (never in the book; [`BOOK_MEMORY_SCOPE`]). Read once
    /// [`Workspace::book_memory_ready`].
    pub fn book_memory(&self, key: &str) -> Option<&serde_json::Value> {
        self.modules.get(key)
    }

    /// Whether the book shown has had its memory read (a module applies
    /// what it kept from then on; the workspace notifies when it is).
    pub fn book_memory_ready(&self) -> bool {
        self.library.is_none() || self.modules_for.as_deref() == Some(self.book_id.as_str())
    }

    /// Keeps `value` for the book shown under `key`: at once here, in F2's
    /// `local_state` off the main thread.
    pub fn set_book_memory(&mut self, key: &str, value: serde_json::Value, cx: &mut Context<Self>) {
        if self.book_id.is_empty() || self.modules.get(key) == Some(&value) {
            return;
        }
        self.modules.insert(key.to_owned(), value.clone());
        let Some(lib) = self.library.clone() else {
            return;
        };
        let (book, row) = (
            self.book_id.clone(),
            format!("{}{key}", memory_prefix(&self.book_id)),
        );
        cx.background_spawn(async move {
            if let Err(error) =
                lib.library()
                    .local_set(BOOK_MEMORY_SCOPE, &row, &value.to_string(), Some(&book))
            {
                log::warn!("a module's memory could not be kept: {error}");
            }
        })
        .detach();
    }

    /// Reads the book shown's memory off the main thread. What a module
    /// kept while it was read wins over what was stored.
    fn read_book_memory(&mut self, cx: &mut Context<Self>) {
        self.modules.clear();
        self.modules_for = None;
        let Some(lib) = self.library.clone().filter(|_| !self.book_id.is_empty()) else {
            self.modules_read = None;
            return;
        };
        let book = self.book_id.clone();
        self.modules_read = Some(cx.spawn(async move |this, cx| {
            let prefix = memory_prefix(&book);
            let read = {
                let book = book.clone();
                cx.background_spawn(async move {
                    lib.library().local_entries(BOOK_MEMORY_SCOPE, Some(&book))
                })
                .await
            };
            let entries = read.unwrap_or_else(|error| {
                log::warn!("the book's module memory could not be read: {error}");
                Vec::new()
            });
            this.update(cx, |ws, cx| {
                if ws.book_id != book {
                    return;
                }
                for e in entries {
                    let (Some(key), Ok(value)) = (
                        e.key.strip_prefix(&prefix),
                        serde_json::from_str::<serde_json::Value>(&e.value),
                    ) else {
                        continue;
                    };
                    ws.modules.entry(key.to_owned()).or_insert(value);
                }
                ws.modules_for = Some(book);
                ws.modules_read = None;
                cx.notify();
            })
            .ok();
        }));
    }

    /// Writes the layout into the settings file now, if it changed.
    pub fn store_layout(&mut self, cx: &mut Context<Self>) {
        // The whole book's reading position moves without a layout change.
        if self.keep_reading_position(cx) {
            self.layout_dirty = true;
        }
        if !self.layout_dirty {
            return;
        }
        self.layout_dirty = false;
        self.layout_save = None;
        if self.book_id.is_empty() {
            return;
        }
        let Ok(value) = serde_json::to_value(self.layout()) else {
            return;
        };
        let book = self.book_id.clone();
        Settings::update(cx, |file| file.set_layout(&book, value));
    }

    fn reduce_motion(&self, window: &Window, cx: &App) -> bool {
        Theme::of(window, cx).reduce_motion
    }

    // Navigation.

    pub fn open(&mut self, target: Target, how: Open, cx: &mut Context<Self>) {
        if self.open_over(&target, cx) {
            return;
        }
        self.exit_fill_in_cx(cx);
        self.show_paper();
        self.open_page(target, how, cx);
    }

    /// A draft from the foot of the left column opens once the read snapshot
    /// holds it. Its initial definition remains available for the close check.
    pub fn template_created(&mut self, initial: EntryTemplateDraft, cx: &mut Context<Self>) {
        self.created_templates.insert(
            initial.id().clone(),
            CreatedTemplate {
                initial,
                opened: false,
                pending_saves: 0,
            },
        );
        self.show_created_template(cx);
    }

    fn show_created_template(&mut self, cx: &mut Context<Self>) {
        let ready: Vec<_> = self
            .created_templates
            .iter()
            .filter_map(|(id, draft)| {
                let target = Target::Template(id.clone());
                if draft.opened
                    || draft.initial.book() != self.book_id
                    || !self.book.exists(&target)
                {
                    return None;
                }
                Some(id.clone())
            })
            .collect();
        for id in ready {
            self.created_templates
                .get_mut(&id)
                .expect("known draft")
                .opened = true;
            if !self.shelf_open && !self.projects_open {
                self.open(Target::Template(id), Open::KEEP, cx);
            }
        }
        self.discard_closed_template_drafts(cx);
    }

    /// A save can finish after its editor goes away. Let it settle before
    /// deciding that a just-closed draft is unchanged.
    pub fn template_saving(&mut self, id: &EntryTemplateId, saving: bool, cx: &mut Context<Self>) {
        if let Some(draft) = self.created_templates.get_mut(id) {
            if saving {
                draft.pending_saves += 1;
            } else {
                draft.pending_saves = draft.pending_saves.saturating_sub(1);
                self.discard_closed_template_drafts(cx);
            }
        }
    }

    fn discard_closed_template_drafts(&mut self, cx: &mut Context<Self>) {
        let Some(library) = self.library.clone() else {
            return;
        };
        let closed: Vec<_> = self
            .created_templates
            .iter()
            .filter(|(id, draft)| {
                draft.initial.book() == self.book_id
                    && draft.opened
                    && draft.pending_saves == 0
                    && !self.nav.is_open(&Target::Template((*id).clone()))
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in closed {
            let draft = self.created_templates.remove(&id).expect("known draft");
            let library = library.clone();
            cx.background_spawn(async move {
                if let Err(error) = library.discard_entry_template_draft(draft.initial) {
                    log::warn!("could not discard an unused template draft: {error}");
                }
            })
            .detach();
        }
    }

    fn open_page(&mut self, target: Target, how: Open, cx: &mut Context<Self>) {
        if how.title {
            self.title_first = Some(target.key());
        }
        // Already in front, the page does not change: nothing to keep.
        let in_front = self
            .nav
            .current()
            .is_some_and(|current| current.same_page(&target));
        self.stay_keyboard = (how.stay && !in_front).then(|| target.key());
        self.nav.open(target.clone(), how);
        self.visited_on_open_page(&target, cx);
        self.changed(cx);
    }

    /// An entry asked for (with a module or without) whose page is already
    /// in front under another of its targets (one page per entry): the page
    /// only scrolls, so the visit is noted here (F3's recent pages remember
    /// the exact target, as when it opened a page of its own).
    pub(super) fn visited_on_open_page(&mut self, target: &Target, cx: &mut Context<Self>) {
        if self
            .nav
            .current()
            .is_some_and(|current| current != target && current.same_page(target))
        {
            self.record_recent(Some(target), cx);
            // That is the visit: the page in front is not noted again.
            self.touched = self.nav.current().map(Target::key);
        }
    }

    pub fn promote(&mut self, target: &Target, cx: &mut Context<Self>) {
        if self.nav.promote(target) {
            self.changed(cx);
        }
    }

    // Sidebars.

    pub fn toggle_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.click_crescent(sidebar::Side::Left, window, cx);
    }

    pub fn toggle_right(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.click_crescent(sidebar::Side::Right, window, cx);
    }

    /// The split toggle by `side`'s moons (2026-12-03): two halves, or back
    /// to one. A Tab no longer closes a half. Going back to one keeps the
    /// half the author was in (the left column's half by the window's edge,
    /// which the left's closing ✕ used to keep; the right's focused half,
    /// as when the column gets too narrow), and the split comes back on the
    /// side it went from (`panes::Panes::close_pane`).
    pub fn toggle_split(
        &mut self,
        side: sidebar::Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match side {
            sidebar::Side::Left => {
                if self.left.panes.is_split() {
                    // The keyboard in the half that goes back to the page.
                    let stranded = self
                        .v3_sidebar_secondary
                        .as_ref()
                        .is_some_and(|half| half.read(cx).has_keyboard(window, cx));
                    self.left.panes.close_pane(panes::PaneId::Secondary);
                    if stranded {
                        self.keyboard_to_page(window, cx);
                    }
                } else {
                    self.left.panes.split(&LeftTab::ORDER);
                }
            }
            sidebar::Side::Right => {
                if self.right.panes.is_split() {
                    let focused = self.right.panes.focused;
                    if let Some(other) = self
                        .right
                        .panes
                        .panes
                        .iter()
                        .find(|pane| pane.id != focused)
                        .map(|pane| pane.id)
                    {
                        self.right.panes.close_pane(other);
                    }
                } else {
                    self.right.panes.split(RightTab::shown(cx));
                }
            }
        }
        self.changed(cx);
    }

    // Layers.

    /// Settings, the shelf or a dialog covers the workspace: nothing
    /// under it answers the keyboard (the 0.1 client made it `inert`).
    pub fn covered(&self) -> bool {
        self.settings.is_some() || self.shelf_open || self.modal() || self.has_over()
    }

    /// The shortcuts that turn, open or put away what is on the desk do
    /// nothing: something covers it, or the row of projects lies over it.
    fn stilled(&self) -> bool {
        self.covered() || self.projects_open
    }

    /// A modal dialog is open (another crate's, or M09's snapshot history):
    /// the workspace answers none of its own shortcuts until it closes.
    pub fn modal(&self) -> bool {
        self.dialog.is_some() || self.history.is_some()
    }

    /// The feedback dialog ([`dialogs::set_feedback`]), as a crash
    /// follow-up when `follow_up` names one. Without a registered dialog
    /// nothing opens.
    pub fn open_feedback(
        &mut self,
        follow_up: Option<FollowUpNotice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opening = dialogs::FeedbackOpening {
            follow_up,
            message: None,
        };
        self.open_feedback_with(opening, window, cx);
    }

    /// The feedback dialog as `opening` says: a crash's follow-up, or with
    /// a message already written (the page shown when the library cannot
    /// be opened).
    pub fn open_feedback_with(
        &mut self,
        opening: dialogs::FeedbackOpening,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notifications_open = false;
        let ws = cx.entity().downgrade();
        let close: dialogs::Close = std::rc::Rc::new(move |window, cx| {
            ws.update(cx, |ws, cx| {
                ws.dialog = None;
                ws.refocus(window, cx);
            })
            .ok();
        });
        self.lend_to_dialog(window, cx);
        self.dialog = dialogs::make_feedback(opening, close, window, cx);
        cx.notify();
    }

    /// The keyboard walks what lies under a dialog (XPL-002): the dialog too.
    fn walked(&self) -> bool {
        !self.is_phone() && (self.settings.is_some() || self.projects_open)
    }

    /// Before a dialog opens: remembers the control it was opened from.
    pub(crate) fn lend_to_dialog(&mut self, window: &Window, cx: &App) {
        if self.dialog.is_none() {
            self.dialog_from = window.focused(cx).filter(|_| self.walked());
        }
    }

    fn dialog_layer(&self) -> Option<gpui::AnyElement> {
        let dialog = self.dialog.clone()?;
        Some(if self.walked() {
            dr_ui::walk::over(dialog).into_any_element()
        } else {
            dialog.into_any_element()
        })
    }

    /// The topmost open layer.
    pub fn top_layer(&self) -> Option<Layer> {
        if self.account_open {
            Some(Layer::AccountMenu)
        } else if self.corner_menu.is_some() {
            Some(Layer::CornerMenu)
        } else if self.notifications_open {
            Some(Layer::Notifications)
        } else if self.projects_open {
            Some(Layer::Projects)
        } else if self.search.is_some() {
            Some(Layer::Search)
        } else if self.settings.is_some() {
            Some(Layer::Settings)
        } else if self.filled().is_some() || self.filled_module().is_some() {
            Some(Layer::Fill)
        } else {
            None
        }
    }

    /// Esc: closes the topmost layer, else leaves immersive writing.
    /// Returns whether there was something to close.
    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.top_layer().is_none() && self.immersive {
            self.set_immersive(false, cx);
            self.go_on_writing(window, cx);
            return true;
        }
        if self.over_back(window, cx) {
            return true;
        }
        match self.top_layer() {
            Some(Layer::AccountMenu) => self.account_open = false,
            Some(Layer::CornerMenu) => self.corner_menu = None,
            Some(Layer::Notifications) => {
                self.notifications_open = false;
                self.refocus(window, cx);
            }
            Some(Layer::Projects) => self.set_projects_open(false, window, cx),
            Some(Layer::Search) => {
                self.search = None;
                self.refocus(window, cx);
            }
            Some(Layer::Settings) => {
                self.settings = None;
                crate::settings::panel_closed(window.window_handle().window_id(), cx);
                self.refocus(window, cx);
            }
            // The structure's floating panel is a layer of its own over
            // the fill: the first Esc closes only the panel (W12Template).
            Some(Layer::Fill) => self.dismiss_fill(window, cx),
            None => return false,
        }
        cx.notify();
        true
    }

    /// What moves the window while Settings is open. A phone has no window to
    /// move, and its Settings has its own bar there.
    fn settings_strip(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<gpui::Div>> {
        (self.settings.is_some() && !dr_ui::touch::is_phone(cx))
            .then(|| chrome::settings_drag_strip(cx))
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Nothing of the workspace over the page that says the library
        // could not be opened.
        if self.modal() || crate::release::is_releasing(cx) || self.library_failure(cx).is_some() {
            return;
        }
        self.notifications_open = false;
        // Settings leaves immersive writing so the window controls stay visible.
        self.set_immersive(false, cx);
        chrome::place_traffic_lights(window);
        if self.settings.is_none() {
            let panel = cx.new(|cx| SettingsPanel::new(window, cx));
            cx.subscribe_in(&panel, window, |ws, _, event, window, cx| match event {
                crate::settings::panel::PanelEvent::Close => {
                    ws.settings = None;
                    crate::settings::panel_closed(window.window_handle().window_id(), cx);
                    ws.refocus(window, cx);
                }
            })
            .detach();
            panel.update(cx, |panel, cx| panel.focus(window, cx));
            self.settings = Some(panel);
        }
        cx.notify();
    }

    fn on_actions(
        &self,
        el: gpui::Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let el = editors::menu_edits(el);
        // A modal dialog is open: none of the workspace's own shortcuts
        // until it closes (Esc and its buttons are the dialog's).
        if self.modal() {
            return el;
        }
        el.on_action(
            cx.listener(|ws, _: &ToggleLeftSidebar, window, cx| ws.toggle_left(window, cx)),
        )
        .on_action(
            cx.listener(|ws, _: &ToggleRightSidebar, window, cx| ws.toggle_right(window, cx)),
        )
        // ⌘⇧L: the keyboard into the left column and back (KB, `left_keys.rs`).
        .on_action(
            cx.listener(|ws, _: &FocusLeftSidebar, window, cx| ws.toggle_left_keyboard(window, cx)),
        )
        .on_action(cx.listener(|ws, _: &GoBack, window, cx| {
            if ws.stilled() {
                return;
            }
            if ws.exit_fill(window, cx) {
                ws.refocus(window, cx);
            } else if ws.nav.back() {
                ws.changed(cx);
            }
        }))
        .on_action(cx.listener(|ws, _: &GoForward, _, cx| {
            if !ws.stilled() && ws.nav.forward() {
                ws.changed(cx);
            }
        }))
        .on_action(cx.listener(|ws, _: &PreviousTab, _, cx| {
            if ws.stilled() || ws.fill_covers_paper() {
                return;
            }
            ws.cycle_papers(-1, cx);
        }))
        .on_action(cx.listener(|ws, _: &NextTab, _, cx| {
            if ws.stilled() || ws.fill_covers_paper() {
                return;
            }
            ws.cycle_papers(1, cx);
        }))
        .on_action(cx.listener(|ws, _: &CloseActiveTab, _, cx| {
            if ws.stilled() || ws.fill_covers_paper() {
                return;
            }
            if let Some(front) = ws.front_paper() {
                ws.close_paper(front, cx);
            }
        }))
        .on_action(cx.listener(|ws, _: &crate::actions::ToggleSplit, _, cx| {
            if !ws.stilled() && !ws.fill_covers_paper() && ws.nav.toggle_split() {
                ws.changed(cx);
            }
        }))
        .on_action(
            cx.listener(|ws, _: &crate::actions::FocusOtherHalf, _, cx| {
                if !ws.stilled() && !ws.fill_covers_paper() && ws.nav.focus_other_side() {
                    ws.changed(cx);
                }
            }),
        )
        // The dock's `+` and ⌘N: the 「新建」 page (r1204, the author's
        // prototype 甲). It no longer goes home: the torii does.
        .on_action(cx.listener(|ws, _: &NewEntity, window, cx| {
            if ws.stilled() {
                return;
            }
            let exited = ws.exit_fill(window, cx);
            if ws.nav.go_new() || exited {
                ws.changed(cx);
            }
        }))
        .on_action(cx.listener(|ws, _: &ShowProjectHome, window, cx| {
            if ws.stilled() {
                return;
            }
            ws.exit_fill(window, cx);
            ws.show_paper();
            ws.nav.go_home();
            ws.changed(cx);
        }))
        .on_action(cx.listener(|ws, _: &ToggleNotifications, _, cx| {
            ws.notifications_open = !ws.notifications_open;
            if ws.notifications_open {
                Notifications::mark_read(cx);
            }
            cx.notify();
        }))
        .on_action(
            cx.listener(|ws, _: &SendFeedback, window, cx| ws.open_feedback(None, window, cx)),
        )
        .on_action(cx.listener(|ws, _: &Dismiss, window, cx| {
            // On a phone a card or a page over the screen knows the system's
            // Back. It is asked once this is done: closing may need the
            // workspace.
            if ws.is_phone() {
                let ws = cx.entity();
                window.defer(cx, move |window, cx| {
                    if !dr_ui::touch::back(window, cx) {
                        ws.update(cx, |ws, cx| ws.dismiss(window, cx));
                    }
                });
                return;
            }
            if !ws.dismiss(window, cx) {
                cx.propagate();
            }
        }))
        // ⌘J: the timeline in the Bottom Panel (`bottom.rs`).
        .on_action(cx.listener(|ws, _: &ToggleBottomTimeline, _, cx| {
            if !ws.stilled() {
                ws.toggle_timeline(cx)
            }
        }))
        .on_action(cx.listener(|ws, _: &ToggleImmersiveWriting, window, cx| {
            if ws.stilled() {
                return;
            }
            ws.set_immersive(!ws.immersive, cx);
            ws.go_on_writing(window, cx);
        }))
        .on_action(cx.listener(|ws, _: &FindInEditor, window, cx| {
            if let Some(settings) = ws.settings.clone() {
                settings.update(cx, |panel, cx| panel.focus(window, cx));
            } else {
                ws.open_find(window, cx);
            }
        }))
        .on_action(cx.listener(|ws, _: &ReplaceInEditor, window, cx| ws.open_replace(window, cx)))
        .on_action(cx.listener(Self::on_new_comment))
        .on_action(cx.listener(|ws, _: &GlobalSearch, window, cx| ws.toggle_search(window, cx)))
        .on_action(
            cx.listener(|ws, _: &crate::actions::ToggleProjects, window, cx| {
                ws.toggle_projects(window, cx)
            }),
        )
        // RL: a relation made in place in the prose shows its row in 「关系」.
        .on_action(
            cx.listener(|ws, a: &crate::actions::RevealRelationRow, window, cx| {
                ws.reveal_relation_row(&a.row, window, cx)
            }),
        )
        // ⌘Z / ⇧⌘Z outside the prose: the book's commands (`undo.rs`).
        .on_action(cx.listener(|ws, _: &crate::actions::Undo, window, cx| {
            ws.on_edit_undo(false, window, cx)
        }))
        .on_action(
            cx.listener(|ws, _: &crate::actions::Redo, window, cx| {
                ws.on_edit_undo(true, window, cx)
            }),
        )
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(search) = &self.search {
            let strings = crate::Strings::get(cx);
            let (locale, platform) = (strings.locale(), strings.platform());
            search.update(cx, |s, cx| s.set_locale(locale, platform, cx));
        }
        self.right_drawn_before = std::mem::take(&mut self.right_drawn);
        if let Some(failure) = self.library_failure(cx) {
            return self.render_library_failure(failure, window, cx);
        }
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        if std::mem::take(&mut self.shelf_wanted) {
            self.show_shelf(window, cx);
        }
        if self.shelf_open
            && let Some(shelf) = self.shelf.clone()
        {
            if self.phone.on {
                phone::whole_window(self, window, cx);
            }
            return self.render_shelf(shelf, window, cx);
        }
        let viewport = window.viewport_size();
        let window_w = f32::from(viewport.width);
        if self.phone.on {
            self.fit_phone(window_w);
        } else {
            self.fit_sidebars(window_w, window, cx);
        }
        if self.is_filled(FillPlace::Right) && !self.right_can_fill() {
            self.exit_fill(window, cx);
        }
        self.ensure_pages(window, cx);
        self.ensure_page_panels(window, cx);
        self.ensure_overs(window, cx);
        if self.library.is_some() && !self.book.is_empty() {
            sidebar::warm_stats(self, window, cx);
        }
        // M24: while a full-window wait holds the sea, only the sea shows
        // (the page in front gets ready under it).
        if self.sea_settle(window, cx) {
            let root = div()
                .id("workspace")
                .key_context(keymap::WORKSPACE)
                .track_focus(&self.focus)
                .relative()
                .size_full()
                .ui_root()
                .children(Self::backdrop(window, cx))
                .child(chrome::windows_caption(window, cx))
                .children(crate::release::curtain(window, cx));
            let root = self.on_actions(root, cx);
            return glass::surface(Ground::flat(p.desk), root).into_any_element();
        }
        self.ebbing = Self::sea_ebbs(window, cx);
        self.sync_traffic_lights(window, cx);
        let ebbing = self.ebbing;
        self.sea_guide(window, cx);

        self.settle_papers();
        let desk = if self.phone.on {
            phone::desk(self, window, cx)
        } else {
            self.desktop(ebbing, window, cx)
        };
        let overs = self.over_views();
        let settings_strip = self.settings_strip(cx);
        let root = div()
            .id("workspace")
            .key_context(keymap::WORKSPACE)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            // The sea can finish ebbing during prepaint, after this render
            // saw Ebb. Keep an opaque ground under it in that last frame.
            .bg(p.desk.solid())
            .text_color(p.ink(1).solid())
            .ui_root()
            .on_drag_move::<sidebar::ResizeDrag>(cx.listener(sidebar::on_resize))
            .on_drag_move::<sidebar::SidebarSplitDrag>(cx.listener(sidebar::on_split_drag))
            .on_drag_move::<stage::SplitResizeDrag>(cx.listener(stage::on_split_resize))
            .on_drag_move::<BottomResize>(cx.listener(bottom::on_resize))
            // M26: a press off the paper leaves what typing began; the top
            // band brings the traffic lights and tab dots back.
            .capture_any_mouse_down(cx.listener(|ws, e: &gpui::MouseDownEvent, window, cx| {
                ws.pressed_while_immersed(e.position, window, cx)
            }))
            .on_mouse_move(cx.listener(|ws, e: &gpui::MouseMoveEvent, _, cx| {
                ws.pointer_while_immersed(f32::from(e.position.y), cx)
            }))
            .capture_key_down(cx.listener(|ws, e: &gpui::KeyDownEvent, _, cx| {
                if !e.keystroke.modifiers.modified() {
                    ws.conceal(cx)
                }
            }))
            .on_hover(cx.listener(|ws, hovered: &bool, _, cx| {
                if !hovered {
                    ws.conceal(cx)
                }
            }))
            .child(dr_ui::scroll_activity::tracker())
            .child(dr_ui::touch::lifts())
            .child(desk)
            .children(self.projects_layer(window, cx))
            .children(self.toggles_while_immersing(window, cx))
            .when_some(self.settings.clone(), |el, panel| el.child(panel))
            .children(settings_strip)
            // A phone has it in the left panel.
            .children(self.search.clone().filter(|_| !self.phone.on))
            .children(overs)
            .children(self.composer_overlay(window, cx))
            .children(self.dialog_layer())
            .children(self.toast_overlay(cx))
            .when_some(self.history.clone(), |el, dialog| el.child(dialog))
            .child(chrome::windows_caption(window, cx))
            .when(self.notifications_open, |el| {
                el.child(sidebar::notification_center(self, window, cx))
            })
            .children(sidebar::arrival_flash(self, window, cx))
            .when(self.account_open && !self.immersive, |el| {
                el.child(sidebar::account_menu(self, window, cx))
            })
            .children(self.guide_layer(self.filled().is_some() || self.covered(), window, cx))
            .children(crate::release::curtain(window, cx));
        let root = self.on_actions(root, cx);
        let root = root.on_drag_move(Self::wake_for_files);
        glass::surface(Ground::flat(p.desk), root).into_any_element()
    }
}

/// The body (`body:<entry>/<module>`) an index change is about.
fn indexed_body(change: &dr_store::LocalChange) -> Option<&str> {
    (dr_workspace::is_text_index(change) && change.key.starts_with("body:"))
        .then_some(change.key.as_str())
}

impl Workspace {
    /// The desktop's three columns, the pills over them.
    fn desktop(
        &mut self,
        ebbing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let immersive = self.immersive;
        // The columns lie over the row (a fill reaches over the paper,
        // `k4-panel-fill.md`); in the row each keeps only its room, so a
        // fill coming or going never moves or rewraps the paper.
        // Immersed, the columns slide out and their room closes as they
        // would shut (2026-12-06); drawn until they are gone.
        let left = (!immersive || self.left.shown() > 0.0)
            .then(|| sidebar::left(self, window, cx))
            .map(|el| Self::on_sea("sea-left", el, ebbing, cx));
        let right = (!immersive || self.right.shown() > 0.0)
            .then(|| sidebar::right(self, window, cx))
            .map(|el| Self::on_sea("sea-right", el, ebbing, cx));
        let mid = stage::mid(self, window, cx);
        dr_ui::anim::keep_going(self.left.room_moving() || self.right.room_moving(), window);
        let room = |w: f32| div().flex_none().h_full().w(px(w));
        let left_room = room(self.sidebar_room(sidebar::Side::Left));
        let right_room = room(self.sidebar_room(sidebar::Side::Right));
        let row = div()
            .size_full()
            .flex()
            .flex_row()
            .child(left_room)
            .child(mid)
            .child(right_room);

        let dock = (!immersive || self.immersion.top).then(|| dock::dock(self, window, cx));
        // r1206 P: Settings lies over all of this, a side column's fill (at
        // its full width, done moving) over the row of the paper; what lies
        // under a cover is kept as last drawn (`frozen.rs`).
        let (desk_layer, paper_layer) = self
            .frozen
            .get_or_insert_with(|| (frozen::Layer::new(cx), frozen::Layer::new(cx)));
        let desk_covered = self.settings.is_some();
        let paper_covered = desk_covered
            || (matches!(self.fill.active(), Some(FillPlace::Left | FillPlace::Right))
                && self.fill.custom_width().is_none()
                && !self.fill.animating());
        let row = paper_layer.hold(
            row.into_any_element(),
            paper_covered,
            gpui::StyleRefinement::default().size_full(),
            window,
            cx,
        );
        desk_layer.hold(
            div()
                .absolute()
                .inset_0()
                .children(Self::backdrop(window, cx))
                .child(row)
                .children(left)
                .children(right)
                .children(dock)
                .into_any_element(),
            desk_covered,
            gpui::StyleRefinement::default().absolute().inset_0(),
            window,
            cx,
        )
    }

    /// 全部项目's row of projects: one sheet down from the window's top edge
    /// over the workspace (the title row too), under the traffic lights and
    /// the buttons beside them; a press anywhere below it puts it away.
    fn projects_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let now = dr_ui::anim::now();
        let reveal = self.projects_reveal.value(now);
        dr_ui::anim::keep_going(!self.projects_reveal.settled(now), window);
        if (!self.projects_open && reveal <= 0.001) || self.immersive {
            return None;
        }
        let view = self.projects.clone()?;
        let open = self.projects_open;
        let away = cx.listener(|ws, _: &gpui::MouseDownEvent, window, cx| {
            ws.set_projects_open(false, window, cx);
        });
        let sheet_h = (PROJECTS_H * reveal).round();
        // On a phone the sheet goes up as it came down, under a finger too;
        // on the desktop its view brings it down and the layer cuts it off.
        let up = dr_ui::touch::is_phone(cx).then_some(sheet_h - PROJECTS_H);
        Some(
            div()
                .absolute()
                .inset_0()
                .when(open, |el| {
                    el.child(
                        div()
                            .id("projects-away")
                            .absolute()
                            .inset_0()
                            .occlude()
                            .on_mouse_down(gpui::MouseButton::Left, away),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(sheet_h))
                        .overflow_hidden()
                        .map(|el| match up {
                            Some(up) => el.child(
                                div()
                                    .absolute()
                                    .top(px(up))
                                    .left_0()
                                    .right_0()
                                    .h(px(PROJECTS_H))
                                    .child(view),
                            ),
                            None => el.child(view),
                        }),
                )
                .children(up.filter(|_| open).map(|_| phone::pushes_projects(cx)))
                .into_any_element(),
        )
    }

    /// The sea ebbs under the workspace (M24): the paper's desk and the
    /// Bottom Panel leave their colour to it.
    pub fn ebbing(&self) -> bool {
        self.ebbing
    }
}

impl Workspace {
    /// The library could not be opened at start-up and none has been taken
    /// up since: the window shows [`crate::library_failure`]'s page.
    pub fn library_failure(&self, cx: &App) -> Option<crate::library_failure::LibraryFailure> {
        if self.library.is_some() {
            return None;
        }
        crate::library_failure::current(cx)
    }

    /// The page instead of the bookshelf when the library could not be
    /// opened: its lines and buttons, the feedback dialog over it, the
    /// window's own controls. Nothing else of the workspace, and of its
    /// shortcuts only 提交反馈 (with the page's message written in).
    fn render_library_failure(
        &mut self,
        failure: crate::library_failure::LibraryFailure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let p = Theme::of(window, cx).palette;
        self.sync_traffic_lights(window, cx);
        // A phone's lies on the sea, as the bookshelf it stands for.
        let phone = dr_ui::touch::is_phone(cx);
        if phone {
            phone::whole_window(self, window, cx);
            self.sea_shelf(window, cx);
        }
        let strip = chrome::drag_region(
            div()
                .id("library-failure-drag-strip")
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(chrome::TITLEBAR_HEIGHT)),
            cx,
        );
        let message = crate::library_failure::feedback_message(&failure, cx);
        let this = cx.weak_entity();
        let on_feedback: crate::library_failure::OpenFeedback = Rc::new(move |window, cx| {
            let opening = dialogs::FeedbackOpening {
                follow_up: None,
                message: Some(message.clone()),
            };
            this.update(cx, |ws, cx| ws.open_feedback_with(opening, window, cx))
                .ok();
        });
        let page = crate::library_failure::page(&failure, on_feedback.clone(), window, cx);
        let root = div()
            .id("workspace")
            .key_context(keymap::WORKSPACE)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .bg(p.desk.solid())
            .text_color(p.ink(1).solid())
            .ui_root()
            .when(phone, |el| {
                el.children(Self::backdrop(window, cx))
                    .child(dr_ui::touch::lifts())
            })
            .child(page)
            .child(strip)
            .children(self.dialog_layer())
            .child(chrome::windows_caption(window, cx))
            .children(crate::release::curtain(window, cx));
        // A dialog over it answers its own keys.
        let root = if self.modal() {
            root
        } else {
            root.on_action(move |_: &SendFeedback, window, cx| on_feedback(window, cx))
        };
        glass::surface(Ground::flat(p.desk), root).into_any_element()
    }

    /// The bookshelf over the whole window, with Settings and the
    /// notification center (opening from the bookshelf's bell) above it.
    fn render_shelf(
        &mut self,
        shelf: ShelfPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let p = Theme::of(window, cx).palette;
        self.sync_traffic_lights(window, cx);
        if let Some(bell) = shelf.bell.as_ref().and_then(|b| *b.read(cx)) {
            dr_ui::components::overlay::use_bounds("bell-bounds", window, cx)
                .update(cx, |b, _| *b = Some(bell));
        }
        let strip = chrome::drag_region(
            div()
                .id("shelf-drag-strip")
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(chrome::TITLEBAR_HEIGHT)),
            cx,
        );
        self.sea_shelf(window, cx);
        // M24: the first run lies over the bookshelf, which shows under it
        // once it says so.
        let first_run = sea::first_run_layer(self, cx);
        let shelf_shows = first_run.as_ref().is_none_or(|(_, shows)| *shows);
        let arrival = first_run
            .is_none()
            .then(|| sidebar::arrival_flash(self, window, cx))
            .flatten();
        let settings_strip = self.settings_strip(cx);
        let root = div()
            .id("workspace")
            .key_context(keymap::WORKSPACE)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .bg(p.desk.solid())
            .text_color(p.ink(1).solid())
            .ui_root()
            .children(Self::backdrop(window, cx))
            .child(dr_ui::touch::lifts())
            .when(shelf_shows, |el| el.child(shelf.view))
            .children(first_run.map(|(view, _)| view))
            .child(strip)
            .when_some(self.settings.clone(), |el, panel| el.child(panel))
            .children(settings_strip)
            .children(self.dialog_layer())
            .children(self.toast_overlay(cx))
            .child(chrome::windows_caption(window, cx))
            .when(self.notifications_open, |el| {
                el.child(sidebar::notification_center(self, window, cx))
            })
            .children(arrival)
            .children(crate::release::curtain(window, cx));
        let root = self.on_actions(root, cx);
        let root = self.on_file_drop(root);
        glass::surface(Ground::flat(p.desk), root).into_any_element()
    }

    /// Files dragged in after typing. GPUI hovers nothing while a key was the
    /// last input, and does not count these moves as the mouse's: no area
    /// would show that it takes them, or take them. One move of its own says
    /// that the mouse is back.
    fn wake_for_files(
        drag: &gpui::DragMoveEvent<gpui::ExternalPaths>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if window.last_input_was_keyboard() {
            let event = gpui::PlatformInput::MouseMove(drag.event.clone());
            window.defer(cx, move |window, cx| {
                window.dispatch_event(event, cx);
            });
        }
    }

    /// 全部项目 takes files dropped onto it ([`pages::set_all_projects_file_drop`]);
    /// with a project open nothing dropped is taken.
    fn on_file_drop(&self, el: gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> {
        let el = el.on_drag_move(Self::wake_for_files);
        if self.modal() {
            return el;
        }
        el.can_drop(|value, _, cx| {
            value
                .downcast_ref::<gpui::ExternalPaths>()
                .is_some_and(|paths| crate::pages::can_drop_on_all_projects(paths.paths(), cx))
        })
        .on_drop(|paths: &gpui::ExternalPaths, window, cx| {
            crate::pages::drop_on_all_projects(paths.paths(), window, cx);
        })
    }
}

impl Workspace {
    /// Keeps both sidebars inside the window and splits or joins their halves.
    fn fit_sidebars(&mut self, window_w: f32, window: &mut Window, cx: &mut Context<Self>) {
        let previous_right_panes = self.right.panes.panes.clone();
        let left_min = sidebar::min_width(sidebar::Side::Left, false, window, cx);
        let right_min = sidebar::min_width(sidebar::Side::Right, false, window, cx);
        let other = |s: f32, w: f32| if s > 0.0 { w } else { 0.0 };
        let (l_open, r_open) = (self.left.open as u8 as f32, self.right.open as u8 as f32);
        self.left.drawn = panes::clamp_width(
            self.left.width,
            left_min,
            window_w,
            other(r_open, self.right.width),
        );
        self.right.drawn = panes::clamp_width(
            self.right.width,
            right_min,
            window_w,
            other(l_open, self.left.drawn),
        );
        let left_split = sidebar::min_width(sidebar::Side::Left, true, window, cx);
        let right_split = sidebar::min_width(sidebar::Side::Right, true, window, cx);
        self.left
            .panes
            .resize(self.left.drawn >= left_split, &LeftTab::ORDER);
        self.right
            .panes
            .resize(self.right.drawn >= right_split, RightTab::shown(cx));
        if self.right.panes.panes != previous_right_panes {
            // Cached module bodies observe visibility through Workspace.
            // Resizing can hide a pane without a tab or toggle action.
            cx.notify();
        }
    }
}

pub(crate) use nav::Side as PageSide;

/// The name a pill, a page or a link shows for `target`: its title, the
/// whole book's tab name, or 「未命名…」 for its kind.
pub fn title_of(book: &Book, target: &Target, cx: &App) -> gpui::SharedString {
    use dr_i18n::keys::top_timeline::untitled;
    let untitled = match target {
        Target::Book(_) | Target::BookView(_) => {
            let base = match book.title(target).filter(|t| !t.trim().is_empty()) {
                Some(title) => title.to_owned(),
                None => crate::t(cx, dr_i18n::keys::v3_shell::UNTITLED_ENTRY).to_string(),
            };
            return format!(
                "{base} · {}",
                crate::t(cx, dr_i18n::keys::v3_shell::BOOK_VIEW)
            )
            .into();
        }
        Target::BookLane { view, .. } => {
            let lane_base = match book.title(target).filter(|t| !t.trim().is_empty()) {
                Some(title) => title.to_owned(),
                None => crate::t(cx, dr_i18n::keys::v3_shell::UNTITLED_ENTRY).to_string(),
            };
            let view_name = book
                .v3()
                .and_then(|b| {
                    b.timeline_views
                        .iter()
                        .find(|v| v.deleted_at.is_none() && v.id == view.as_str())
                        .map(|v| v.name.trim())
                })
                .filter(|n| !n.is_empty());
            return match view_name {
                Some(v) => format!(
                    "{v} · {lane_base} · {}",
                    crate::t(cx, dr_i18n::keys::v3_shell::BOOK_VIEW)
                )
                .into(),
                None => format!(
                    "{lane_base} · {}",
                    crate::t(cx, dr_i18n::keys::v3_shell::BOOK_VIEW)
                )
                .into(),
            };
        }

        Target::Material(_) => untitled::LIBRARY_ITEM,
        Target::Entry { .. } | Target::Template(_) => {
            return book.title(target).unwrap_or_default().to_owned().into();
        }
        // The workbench's own name for it (`pages::add_page_title`).
        Target::Module(_) => {
            return crate::pages::page_title(target, cx).unwrap_or_default();
        }
    };
    match book.title(target).filter(|t| !t.trim().is_empty()) {
        Some(title) => title.to_owned().into(),
        None => crate::t(cx, untitled),
    }
}

/// Whether a `BookChanged` event only mutated existing comments' body text
/// (and timestamp). `BookV3` caches `open_comments` spots (status/target/part)
/// and never reads comment bodies, while `dr-view-review` subscribes to the
/// bus directly, so body-only edits need no full `BookV3` reload.
fn is_comment_body_only_change(b: &dr_workspace::BookChanged) -> bool {
    !b.changes.is_empty()
        && b.changes.iter().all(|c| {
            c.collection == dr_doc::v3::CollectionV3::Comments
                && c.id.is_some()
                && c.fields.as_deref().is_some_and(|f| {
                    !f.is_empty() && f.iter().all(|k| k == "body" || k == "updated_at")
                })
        })
}

/// Whether `book` is a template's working copy (it is opened only by
/// editing its template, never as the project to start on).
fn is_working_copy(lib: &Library, book: &str) -> bool {
    lib.is_working_copy(book).unwrap_or(false)
}

/// The book to try first without reading any: the one asked for or opened
/// last, if the library has it, else the first the library lists (an id
/// only; whether it is in the trash shows once it is read).
fn first_choice(lib: &Library, preferred: Option<&str>) -> Option<String> {
    let copies = lib.working_copy_books().unwrap_or_default();
    let ids: Vec<String> = match lib.library().docs(None, Some("book")) {
        Ok(docs) => docs
            .into_iter()
            .filter_map(|d| d.doc_id.strip_prefix("book:").map(str::to_owned))
            .filter(|id| !copies.contains(id))
            .collect(),
        Err(error) => {
            log::warn!("the library's books could not be listed: {error}");
            return None;
        }
    };
    preferred
        .and_then(|p| ids.iter().find(|id| id.as_str() == p).cloned())
        .or_else(|| ids.into_iter().next())
}

#[cfg(test)]
mod tests {
    use super::{BookLayout, is_comment_body_only_change};
    use crate::nav::{Navigator, Open, Target};
    use dr_doc::v3::CollectionV3;
    use dr_model::id::BookId;
    use dr_store::Origin;
    use dr_workspace::{BookChanged, EntityChange};

    fn event(changes: Vec<EntityChange>) -> BookChanged {
        BookChanged {
            book: BookId::new_v7(),
            seq: 1,
            origin: Origin::Command,
            changes,
        }
    }

    fn change(collection: CollectionV3, id: Option<&str>, fields: Option<&[&str]>) -> EntityChange {
        EntityChange {
            collection,
            id: id.map(str::to_owned),
            fields: fields.map(|fs| fs.iter().map(|s| (*s).to_owned()).collect()),
        }
    }

    /// WIN-028: one value that did not read took the tabs and both columns
    /// with it.
    #[test]
    fn a_kept_layout_loses_only_what_does_not_read() {
        let mut nav = Navigator::default();
        nav.open(Target::Template("tpl-chapter".parse().unwrap()), Open::KEEP);
        let kept: BookLayout = serde_json::from_value(serde_json::json!({
            "nav": nav,
            "left": { "open": true, "width": "wide" },
            "right": { "open": true, "width": 430.0 },
            "outline_hidden": "yes",
            "book_positions": [],
            "home": "first",
        }))
        .unwrap();
        assert_eq!(kept.nav.tabs(), nav.tabs());
        assert_eq!((kept.right.open, kept.right.width), (true, 430.0));
        assert_eq!(kept.left.width, super::DEFAULT_SIDEBAR_WIDTH);
        assert!(!kept.outline_hidden);
        assert_eq!(kept.home, Some(0));
    }

    #[test]
    fn comment_body_only_predicate_skips_only_narrowed_body_and_timestamp_edits() {
        assert!(is_comment_body_only_change(&event(vec![change(
            CollectionV3::Comments,
            Some("c1"),
            Some(&["body"]),
        )])));
        assert!(is_comment_body_only_change(&event(vec![change(
            CollectionV3::Comments,
            Some("c1"),
            Some(&["body", "updated_at"]),
        )])));

        assert!(!is_comment_body_only_change(&event(vec![])));
        assert!(!is_comment_body_only_change(&event(vec![change(
            CollectionV3::Comments,
            None,
            Some(&["body"]),
        )])));
        assert!(!is_comment_body_only_change(&event(vec![change(
            CollectionV3::Comments,
            Some("c1"),
            None,
        )])));
        assert!(!is_comment_body_only_change(&event(vec![change(
            CollectionV3::Comments,
            Some("c1"),
            Some(&[]),
        )])));
        for field in ["status", "target", "target_missing", "agent_conversation"] {
            assert!(
                !is_comment_body_only_change(&event(vec![change(
                    CollectionV3::Comments,
                    Some("c1"),
                    Some(&["body", field, "updated_at"]),
                )])),
                "field {field} must trigger reload"
            );
        }
        assert!(!is_comment_body_only_change(&event(vec![
            change(
                CollectionV3::Comments,
                Some("c1"),
                Some(&["body", "updated_at"]),
            ),
            change(CollectionV3::Entries, Some("e1"), Some(&["title"])),
        ])));
    }
}
