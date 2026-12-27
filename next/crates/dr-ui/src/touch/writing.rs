//! The line being written in stays over the keyboard.
//!
//! A phone's keyboard lies over the foot of the window. A page leaves room
//! for it ([`super::edge`]), so what it covers can be scrolled out from under
//! it, but nothing scrolls by itself: [`in_sight`] does, for the page's own
//! scroller. The fields say where their line is as they are laid out
//! ([`here`]); when another line is written in, or the keyboard takes more
//! room, the page glides just far enough. A finger that scrolls it on has it.

use std::cell::Cell;

use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, Global, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, ScrollHandle, Stateful, StatefulInteractiveElement as _, Window,
    point, px,
};

use crate::{
    Theme,
    anim::{self, Tween},
    tokens::motion,
};

/// How far the line stands from the edge it was brought in from: its
/// field's frame, and what of the page is around it.
const CLEAR: f32 = 28.0;

/// The line written in, as far as this frame has been laid out.
#[derive(Default)]
struct Written(Cell<Option<Bounds<Pixels>>>);

impl Global for Written {}

/// The caret's line of the field that has the keys is at `line` (in the
/// window). Said on every frame, while the field is laid out.
pub(crate) fn here(line: Bounds<Pixels>, cx: &mut App) {
    if super::is_phone(cx) {
        cx.default_global::<Written>().0.set(Some(line));
    }
}

/// `scroller` (a phone page's `overflow_y_scroll`, which tracks no handle of
/// its own) keeps the line being written in over the keyboard.
pub fn in_sight(scroller: Stateful<Div>) -> InSight {
    InSight {
        id: Element::id(&scroller).map(|id| crate::style::child_id(&id, "in-sight")),
        scroller: Some(scroller),
        covered: 0.0,
    }
}

pub struct InSight {
    id: Option<ElementId>,
    scroller: Option<Stateful<Div>>,
    covered: f32,
}

impl InSight {
    /// Something of the page's own lies over the scroller's foot as well,
    /// this high (a button there).
    pub fn covered(mut self, by: f32) -> Self {
        self.covered = by;
        self
    }
}

#[derive(Clone, Default)]
pub struct Kept {
    scroll: ScrollHandle,
    /// The line brought in last, in the page, and the keyboard's room then.
    at: Option<(i32, i32)>,
    glide: Option<Glide>,
}

#[derive(Clone, Copy)]
struct Glide {
    y: Tween,
    /// Where it put the page last: anywhere else, a finger did.
    put: Pixels,
}

/// How far to scroll by for `line` to stand between `top` and `foot`, clear
/// of both; its top when it cannot do both.
fn by(line: (f32, f32), top: f32, foot: f32) -> f32 {
    let up = (line.1 + CLEAR - foot).max(0.0);
    let down = (top + CLEAR - (line.0 - up)).max(0.0);
    down - up
}

impl Element for InSight {
    type RequestLayoutState = (AnyElement, Kept);
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        self.id.clone()
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let scroller = self.scroller.take().expect("laid out once");
        let kept = match id {
            Some(id) => window.with_element_state(id, |kept: Option<Kept>, _| {
                let kept = kept.unwrap_or_default();
                (kept.clone(), kept)
            }),
            None => Kept::default(),
        };
        let mut child = scroller.track_scroll(&kept.scroll).into_any_element();
        (child.request_layout(window, cx), (child, kept))
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (child, kept): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let now = anim::now();
        let scroll = kept.scroll.clone();
        if let Some(mut glide) = kept.glide.take()
            && scroll.offset().y == glide.put
        {
            glide.put = px(glide.y.value(now).round());
            scroll.set_offset(point(scroll.offset().x, glide.put));
            kept.glide = (!glide.y.settled(now)).then_some(glide);
        }
        let written = |cx: &mut App| cx.default_global::<Written>().0.take();
        let before = written(cx);
        child.prepaint(window, cx);
        let line = written(cx);
        // A scroller around this one keeps it as well.
        cx.default_global::<Written>().0.set(line.or(before));

        if let Some(line) = line
            && super::is_phone(cx)
        {
            let edge = super::edge(cx);
            let offset = scroll.offset().y;
            let at = (
                f32::from(line.top() - offset - bounds.top()).round() as i32,
                edge.round() as i32,
            );
            let was = kept.at.replace(at);
            if was != Some(at) {
                let foot = f32::from(bounds.bottom())
                    .min(f32::from(window.viewport_size().height) - edge)
                    - self.covered;
                let by = by(
                    (f32::from(line.top()), f32::from(line.bottom())),
                    f32::from(bounds.top()),
                    foot,
                );
                let to = (f32::from(offset) + by)
                    .clamp(-f32::from(scroll.max_offset().y), 0.0)
                    .round();
                if was.is_some_and(|was| was.0 == at.0) {
                    // The same line, and the keyboard on its way: that
                    // carries it up as it comes.
                    if let Some(glide) = kept.glide.as_mut() {
                        glide.y.to = to;
                    } else if px(to) != offset {
                        scroll.set_offset(point(scroll.offset().x, px(to)));
                        window.request_animation_frame();
                    }
                } else {
                    let mut y = Tween::still(f32::from(offset));
                    y.retarget_motion(
                        to,
                        now,
                        motion::KEYBOARD,
                        Theme::of(window, cx).reduce_motion,
                    );
                    kept.glide = (to != f32::from(offset)).then_some(Glide { y, put: offset });
                }
            }
        }
        if let Some(id) = id {
            let kept = kept.clone();
            window.with_element_state(id, |_: Option<Kept>, _| ((), kept));
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (child, kept): &mut Self::RequestLayoutState,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
        anim::keep_going(kept.glide.is_some(), window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_brought_just_far_enough() {
        // In sight already: the page stays where it is.
        assert_eq!(by((300.0, 320.0), 100.0, 500.0), 0.0);
        // Under the keyboard: up, clear of it.
        assert_eq!(by((600.0, 620.0), 100.0, 500.0), -(120.0 + CLEAR));
        // Over the page's head: down.
        assert_eq!(by((40.0, 60.0), 100.0, 500.0), 60.0 + CLEAR);
        // No room for both: its top is read.
        assert_eq!(by((400.0, 420.0), 100.0, 120.0), -(300.0 - CLEAR));
    }
}
