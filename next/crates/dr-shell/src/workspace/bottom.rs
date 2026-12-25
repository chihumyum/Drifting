//! The Bottom Panel under the paper (the 0.1 client's `TimelineDrawer` and
//! `BottomPanel`): one place in the middle column, between the sidebars,
//! holding the timeline (M14). A chapter's plot grid is a module on its page,
//! not a pane here.
//!
//! - **What shows**: nothing in immersive writing; else the timeline unless
//!   it is hidden.
//! - **Toggles**: ⌘J ([`crate::actions::ToggleBottomTimeline`]) and the
//!   bamboo in the paper's corner (left of the tray), shown only when a
//!   module draws the panel ([`crate::pages::add_v3_bottom_panel`]).
//! - **Height**: 180 at first; the top edge drags it (the grabbed point
//!   stays under the pointer), from 180 or the view's own least height up to
//!   the column less 240 for the paper. A height kept from a taller window is
//!   clamped when drawn, not rewritten.
//! - **Slide**: the panel opens and shuts like the sidebars (STRUCTURAL);
//!   while it shuts it keeps showing what it held.
//! - **Kept**: whether the timeline is hidden and the height, in the book's
//!   local layout ([`super::BookLayout`]).
//!
//! The timeline is made once per window and book (it is made as the panel
//! starts to open, and reads while it slides); it goes with the library
//! ([`super::Workspace::let_go_of_library`]).

use std::cell::RefCell;
use std::rc::Rc;

use dr_ui::{
    Theme, anim,
    tokens::{motion, surface},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, DragMoveEvent, InteractiveElement as _,
    IntoElement as _, MouseButton, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use serde::{Deserialize, Serialize};

use super::Workspace;
use super::fill::FillPlace;
use super::sidebar::NoPreview;
use crate::book::Book;
use crate::pages::{self, BottomHost, BottomPanel};

/// The panel's height the first time it opens.
pub const DEFAULT_HEIGHT: f32 = 180.0;
/// The least the panel can be dragged to.
pub const MIN_HEIGHT: f32 = 180.0;
/// How much of the paper stays above the panel.
pub const MIN_PAPER_HEIGHT: f32 = 240.0;
/// The top edge's grip.
const GRIP: f32 = 4.0;

/// The panel as the book's local layout keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BottomLayout {
    /// The timeline was put away (⌘J, the bamboo).
    pub timeline_hidden: bool,
    pub height: f32,
}

impl Default for BottomLayout {
    fn default() -> Self {
        BottomLayout {
            timeline_hidden: false,
            height: DEFAULT_HEIGHT,
        }
    }
}

/// What the top edge drags.
#[derive(Clone, Copy, Debug)]
pub struct BottomResize;

/// The panel's state in a window.
pub struct Bottom {
    pub layout: BottomLayout,
    reveal: anim::Tween,
    /// The panel as made, with the book it was made for.
    made: RefCell<Option<(String, Option<BottomPanel>)>>,
    /// The book the made panel last heard of.
    seen: Option<Rc<Book>>,
    /// How far below the top edge the pointer took it.
    grab: f32,
    /// Drawn since the book opened: the first draw does not slide.
    drawn: bool,
}

impl Bottom {
    pub fn new(layout: BottomLayout) -> Bottom {
        Bottom {
            layout,
            reveal: anim::Tween::still(0.0),
            made: RefCell::default(),
            seen: None,
            grab: 0.0,
            drawn: false,
        }
    }

    /// Lets go of the panel made (another book, another library).
    pub(super) fn forget(&mut self) {
        *self.made.borrow_mut() = None;
        self.seen = None;
        self.drawn = false;
    }

    /// How much of the panel shows now, 0–1.
    pub fn shown(&self) -> f32 {
        self.reveal.value(anim::now())
    }
}

/// The least and most the panel can be in a column `column_h` tall.
fn bounds(pane_min: f32, column_h: f32) -> (f32, f32) {
    let max = (column_h - MIN_PAPER_HEIGHT).max(MIN_HEIGHT);
    (pane_min.max(MIN_HEIGHT).min(max), max)
}

impl Workspace {
    /// Whether the Bottom Panel shows now. A module filling the
    /// middle column (CM2) puts it away; it slides away and back with the
    /// fill's structural motion. A side panel's fill does not (2026-12-03):
    /// it lies over the paper and the panel alike, which stay where and as
    /// they were under it, so the paper keeps its height and dragging the
    /// fill's edge back shows them as before.
    pub fn bottom_open(&self, cx: &App) -> bool {
        if self.immersive || self.book_id.is_empty() || self.filled_module().is_some() {
            return false;
        }
        !self.bottom.layout.timeline_hidden && pages::has_bottom_panel_for(&self.book, cx)
    }

    /// ⌘J and the bamboo: shows the timeline, or puts it away.
    pub fn toggle_timeline(&mut self, cx: &mut Context<Self>) {
        if self.is_filled(FillPlace::Bottom) {
            self.exit_fill_in_cx(cx);
        }
        let b = &mut self.bottom.layout;
        b.timeline_hidden = !b.timeline_hidden;
        self.changed(cx);
    }

    /// The panel's kept height.
    pub fn bottom_height(&self) -> f32 {
        self.bottom.layout.height
    }

    pub fn set_bottom_height(&mut self, height: f32, cx: &mut Context<Self>) {
        self.bottom.layout.height = height.max(MIN_HEIGHT);
        self.changed(cx);
    }

    /// The panel's view, once made (tests, the debug bridge).
    pub fn bottom_view(&self) -> Option<gpui::AnyView> {
        let made = self.bottom.made.borrow();
        Some(made.as_ref()?.1.as_ref()?.view.clone())
    }

    fn bottom_host(&self, cx: &Context<Self>) -> BottomHost {
        BottomHost {
            workspace: cx.weak_entity(),
            library: self.library.clone(),
            book_id: self.book_id.clone(),
            book: self.book.clone(),
        }
    }

    /// The panel for this book, made when it is not yet.
    fn bottom_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<BottomPanel> {
        if let Some((made_for, made)) = self.bottom.made.borrow().as_ref()
            && *made_for == self.book_id
        {
            return made.clone();
        }
        let host = self.bottom_host(cx);
        let made = pages::bottom_panel_for(&host, window, cx);
        *self.bottom.made.borrow_mut() = Some((self.book_id.clone(), made.clone()));
        made
    }

    /// The book's lists changed: the panel kept hears of it.
    fn refresh_bottom(&mut self, cx: &mut Context<Self>) {
        if self
            .bottom
            .seen
            .as_ref()
            .is_some_and(|seen| Rc::ptr_eq(seen, &self.book))
        {
            return;
        }
        self.bottom.seen = Some(self.book.clone());
        let refresh = self
            .bottom
            .made
            .borrow()
            .as_ref()
            .and_then(|(_, made)| made.as_ref()?.refresh.clone());
        let Some(refresh) = refresh else {
            return;
        };
        let host = self.bottom_host(cx);
        cx.defer(move |cx| refresh(&host, cx));
    }
}

/// The top edge dragged.
pub(super) fn on_resize(
    ws: &mut Workspace,
    e: &DragMoveEvent<BottomResize>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    if ws.is_filled(FillPlace::Bottom) {
        return;
    }
    let column_h = f32::from(window.viewport_size().height);
    let pane_min = ws.bottom_min(cx);
    let (min, max) = bounds(pane_min, column_h);
    let top = f32::from(e.event.position.y) - ws.bottom.grab;
    let height = (column_h - top).clamp(min, max).round();
    if height != ws.bottom.layout.height {
        ws.bottom.layout.height = height;
        ws.changed(cx);
    }
}

impl Workspace {
    /// The least height of the panel shown.
    fn bottom_min(&self, cx: &App) -> f32 {
        self.bottom
            .made
            .borrow()
            .as_ref()
            .and_then(|(_, made)| made.as_ref()?.min_height.clone())
            .map_or(MIN_HEIGHT, |min| min(cx))
    }
}

/// The panel under the paper and how tall it is drawn (as much of it as
/// shows); `None` while shut.
pub(super) fn panel(
    ws: &mut Workspace,
    column_h: f32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<(AnyElement, f32)> {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let want = ws.bottom_open(cx);
    let now = anim::now();
    let to = if want { 1.0 } else { 0.0 };
    if std::mem::replace(&mut ws.bottom.drawn, true) {
        ws.bottom
            .reveal
            .retarget_motion(to, now, motion::STRUCTURAL, theme.reduce_motion);
    } else {
        ws.bottom.reveal.set(to);
    }
    let shown = ws.bottom.reveal.value(now);
    anim::keep_going(
        !ws.bottom.reveal.settled(now) || ws.fill.animating(),
        window,
    );
    ws.refresh_bottom(cx);
    // About to open: made now, so it reads while it slides in.
    if shown <= 0.0 && !want {
        return None;
    }
    let made = ws.bottom_panel(window, cx)?;
    // The view's own least height counts while the edge is dragged (as in
    // the 0.1 client), not on every frame.
    let (min, max) = bounds(MIN_HEIGHT, column_h);
    let normal_h = ws.bottom.layout.height.clamp(min, max);
    let fill_h = (column_h - super::chrome::TITLEBAR_HEIGHT).max(normal_h);
    let fill_t = ws.fill.progress(FillPlace::Bottom);
    let height = (normal_h + (fill_h - normal_h) * fill_t).round();
    let visible = (height * shown).round();
    let bottom_filled = ws.is_filled(FillPlace::Bottom);
    let grip = (!bottom_filled).then(|| {
        div()
            .id("bottom-panel-grip")
            .debug_selector(|| "bottom-panel-grip".into())
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(GRIP))
            // It lies over the top of the view's own header (the timeline's
            // minimap): a press on the edge is the edge's alone, or the
            // minimap would take the drag and the lanes jump.
            .occlude()
            .cursor_row_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |ws, e: &gpui::MouseDownEvent, window, _| {
                    let top = f32::from(window.viewport_size().height) - visible;
                    ws.bottom.grab = f32::from(e.position.y) - top;
                }),
            )
            .on_drag(BottomResize, |_, _, _, cx| cx.new(|_| NoPreview))
    });
    Some((
        div()
            .id("bottom-panel")
            .relative()
            .flex_none()
            .w_full()
            .h(px(visible))
            .overflow_hidden()
            .when(!ws.ebbing(), |el| el.bg(p.desk.solid()))
            .border_t(px(surface::HAIRLINE))
            .border_color(p.local_hairline())
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(height))
                    .flex()
                    .flex_col()
                    .child(div().flex_1().min_h_0().size_full().child(made.view)),
            )
            .children(grip)
            .into_any_element(),
        visible,
    ))
}

/// The timeline's view for a phone, which draws its own edge and grip round
/// it (`phone/foot.rs`).
pub(super) fn phone_view(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<gpui::AnyView> {
    ws.refresh_bottom(cx);
    Some(ws.bottom_panel(window, cx)?.view)
}
