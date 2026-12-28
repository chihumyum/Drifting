//! Shared transitions (motion.md).
//!
//! - [`PageTurn`]: the paper changes to another page by dissolving in, in
//!   place: the next page comes in over the one in front over 180ms; the
//!   one in front stays whole underneath until it is covered, so the ink
//!   never thins. Turned again mid-way, the page that was coming in stays
//!   whole underneath and the next one carries on from the share it had
//!   reached. [`PageTurn::with_level`] tells each page the opacity it is
//!   drawn under, for a page whose content is a cached view
//!   (`ProseEditor::element_at_opacity`).
//!
//! The selection wave lives with the pills (`components::choice`).

use std::{rc::Rc, time::Duration};

use gpui::{
    AnyElement, App, ElementId, Entity, InteractiveElement as _, IntoElement, ParentElement,
    RenderOnce, SharedString, Styled, Window, div, prelude::FluentBuilder as _,
};

use crate::{
    anim::{self, Tween},
    theme::Theme,
    tokens::motion,
};

type RenderAt = Rc<dyn Fn(&SharedString, f32, &mut Window, &mut App) -> AnyElement>;

pub struct TurnState {
    current: SharedString,
    under: Option<SharedString>,
    level: Tween,
}

#[derive(IntoElement)]
pub struct PageTurn {
    id: ElementId,
    page: SharedString,
    render: RenderAt,
}

impl PageTurn {
    /// Shows `page`, drawn by `render`; changing `page` turns to it.
    pub fn new(
        id: impl Into<ElementId>,
        page: impl Into<SharedString>,
        render: impl Fn(&SharedString, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> PageTurn {
        PageTurn::with_level(id, page, move |key, _, window, cx| render(key, window, cx))
    }

    /// [`PageTurn::new`] whose `render` is also told the opacity the page is
    /// drawn under: the share the page coming in has reached while it turns
    /// (from 0 or where an interrupted turn left it, up to 1), and 1 for the
    /// page whole underneath and for a page at rest. Each frame of a turn
    /// draws again with the new level, and once more at 1 when it ends, so a
    /// cached view inside can be drawn afresh while the level moves
    /// (`ProseEditor::element_at_opacity`) instead of replaying the faint
    /// picture of its first frame.
    pub fn with_level(
        id: impl Into<ElementId>,
        page: impl Into<SharedString>,
        render: impl Fn(&SharedString, f32, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> PageTurn {
        PageTurn {
            id: id.into(),
            page: page.into(),
            render: Rc::new(render),
        }
    }
}

impl RenderOnce for PageTurn {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let page = self.page.clone();
        let state: Entity<TurnState> =
            window.use_keyed_state(self.id.clone(), cx, |_, _| TurnState {
                current: page.clone(),
                under: None,
                level: Tween::still(1.0),
            });
        let now = anim::now();
        state.update(cx, |s, _| {
            if s.current != page {
                let reached = s.level.value(now);
                // The page coming in (or in front) stays whole underneath.
                s.under = Some(s.current.clone());
                s.current = page.clone();
                let from = if reached < 1.0 { reached } else { 0.0 };
                let d = if theme.reduce_motion {
                    Duration::ZERO
                } else {
                    motion::PAGE_BLEND.duration
                };
                s.level = Tween {
                    from,
                    to: 1.0,
                    start: now,
                    duration: d,
                    easing: motion::PAGE_BLEND.easing,
                };
            }
            if s.level.settled(now) {
                s.under = None;
            }
        });
        let s = state.read(cx);
        let under = s.under.clone();
        let blending = under.is_some();
        let level = if blending {
            s.level.value(now).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if blending {
            window.request_animation_frame();
        }
        let render = self.render.clone();
        let id = self.id.clone();
        div()
            .relative()
            .size_full()
            .when_some(under, |el, key| {
                el.child(
                    div()
                        .debug_selector(move || format!("{id}-under"))
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .child(render(&key, 1.0, window, cx)),
                )
                // The page being turned away from is a picture: a press is
                // the next page's. On both, it left the keyboard in the one
                // about to go. It stops here instead of the pointer
                // (`occlude`), so what is under both still sees the press.
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .on_any_mouse_down(|_, _, cx| cx.stop_propagation()),
                )
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .when(blending, |el| el.opacity(level))
                    .child((self.render)(&self.page, level, window, cx)),
            )
    }
}
