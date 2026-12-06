//! Layers of the workspace that a cover can keep as they were (r1206 P).
//!
//! Every frame the window draws, the workspace (the window's root view)
//! renders again, and with it every view under it that is not cached:
//! scrolling Settings or a filled left column drew the paper, Project Home,
//! the bottom panel's timeline and the columns under them once a frame,
//! though none of it could be seen. A [`Layer`] is such a part of the
//! workspace's own drawing, handed to a view of its own: while something
//! lies over it whole, that view is cached, and GPUI replays its last frame
//! (its pixels, its hit areas, its element state) instead of laying out,
//! prepainting and painting it again or rendering the views in it.
//!
//! - Nothing in a kept layer changes on screen: what changes under the
//!   cover shows the frame the cover goes (the layer is drawn afresh the
//!   first frame it is not covered). A view in it that notifies itself is
//!   drawn again then too, as GPUI does for any cached view.
//! - Never while a screen reader is connected (`f5-ui.md`, G7: a cached
//!   view replayed from another frame drops out of the reader's tree).
//! - The workspace still builds the layer's elements each frame and hands
//!   them over; the views in it render only when the layer is drawn.
//! - The frame the cover goes the layer is still kept, and the frame after
//!   it the whole window is drawn afresh (`Window::refresh`). A cached view
//!   inside it (the chapter's editor, the paper's row under Settings) kept
//!   from the frames the layer was replayed what it drew where those frames
//!   had it; drawn without the layer cached around it, it would replay that
//!   from the last frame's lists, where it no longer is (a panic in
//!   `LineLayoutCache::reuse_layouts`, or the wrong pixels).
//! - The layer's view is what is painting for everything in it, so an
//!   element there asking for the next frame (`request_animation_frame`,
//!   `anim::keep_going_within`) notifies it. Each of those is passed on to
//!   the workspace, which they notified before there were layers: what
//!   observes the workspace (the Agent bodies' visibility) still hears.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, Render, StyleRefinement,
    Subscription, Window, div,
};

type Slot = Rc<RefCell<Option<AnyElement>>>;

/// The view a [`Layer`] is drawn through: the element the workspace handed
/// over this frame.
pub(super) struct Held {
    slot: Slot,
}

impl Render for Held {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.slot
            .borrow_mut()
            .take()
            .unwrap_or_else(|| div().into_any_element())
    }
}

/// One part of the workspace a cover can keep as it was.
pub(super) struct Layer {
    view: Entity<Held>,
    slot: Slot,
    /// Whether it was kept the last frame it was drawn.
    kept: Cell<bool>,
    _passed_on: Subscription,
}

impl Layer {
    /// A layer of `owner`'s drawing: what notifies the layer's view
    /// notifies `owner` too.
    pub(super) fn new<V: 'static>(owner: &mut Context<V>) -> Self {
        let slot = Slot::default();
        let view = owner.new(|_| Held { slot: slot.clone() });
        let passed_on = owner.observe(&view, |_, _, cx| cx.notify());
        Self {
            view,
            slot,
            kept: Cell::new(false),
            _passed_on: passed_on,
        }
    }

    /// `el`, this frame's drawing of the layer, as the element to put in
    /// its place: kept as last drawn while `covered` (laid out as `style`
    /// says, which must give it the room `el` takes), drawn afresh
    /// otherwise; the frame the cover goes it is kept once more and the
    /// window drawn afresh after it (see the module notes).
    pub(super) fn hold(
        &self,
        el: AnyElement,
        covered: bool,
        style: StyleRefinement,
        window: &Window,
        cx: &mut App,
    ) -> AnyElement {
        *self.slot.borrow_mut() = Some(el);
        let keep = covered && !window.is_a11y_active();
        let was_kept = self.kept.replace(keep);
        if was_kept && !keep {
            let handle = window.window_handle();
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.refresh());
            });
        }
        if keep || was_kept {
            self.view.clone().cached(style).into_any_element()
        } else {
            self.view.clone().into_any_element()
        }
    }
}
