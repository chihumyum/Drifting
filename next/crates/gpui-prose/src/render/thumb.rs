//! The scrollbar's thumb as a thing to hold: dragged, the text goes with it;
//! a press beside it takes it there. Like the thumb's place, all of it is
//! read from the editor's own height index, so a book goes from end to end
//! without being laid out.

use gpui::{
    AnyElement, App, Context, CursorStyle, DispatchPhase, HitboxBehavior, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Styled, canvas, px,
};

use super::ticks::STRIP;
use crate::ProseEditor;

/// The thumb's top and height in a view `view` tall over `total` of text,
/// scrolled to `y`; `None` when all of it is in sight.
pub(crate) fn place(y: f64, total: f64, view: f64) -> Option<(f64, f64)> {
    if total <= 0. || view >= total {
        return None;
    }
    let height = (view / total * view).max(24.).min(view);
    let top = (y / (total - view) * (view - height)).clamp(0., view - height);
    Some((top, height))
}

impl ProseEditor {
    /// The strip along the right edge that takes the pointer for the thumb.
    /// The ticks are over it and go first.
    pub(crate) fn thumb_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let editor = cx.weak_entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                window.set_cursor_style(CursorStyle::Arrow, &hitbox);
                let press = editor.clone();
                window.on_mouse_event(
                    move |event: &MouseDownEvent, phase, window, cx: &mut App| {
                        if phase != DispatchPhase::Bubble
                            || event.button != MouseButton::Left
                            || !hitbox.is_hovered(window)
                        {
                            return;
                        }
                        cx.stop_propagation();
                        let at = event.position.y - bounds.top();
                        let _ = press.update(cx, |editor, cx| editor.hold_thumb(at, cx));
                    },
                );
                // Held, it follows the pointer wherever that goes.
                let pull = editor.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx: &mut App| {
                    if phase != DispatchPhase::Capture
                        || !pull.upgrade().is_some_and(|e| e.read(cx).thumb.is_some())
                    {
                        return;
                    }
                    let at = event.position.y - bounds.top();
                    let held = event.pressed_button == Some(MouseButton::Left);
                    let _ = pull.update(cx, |editor, cx| {
                        if held {
                            editor.pull_thumb(at, cx);
                        } else {
                            editor.thumb = None;
                        }
                    });
                });
                let release = editor.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx: &mut App| {
                    if phase == DispatchPhase::Capture {
                        let _ = release.update(cx, |editor, _| editor.thumb = None);
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .right_0()
        .w(px(STRIP))
        .h_full()
        .into_any_element()
    }

    /// A press at `at` down the strip: on the thumb it is held there; beside
    /// it, its middle comes to the pointer first.
    fn hold_thumb(&mut self, at: Pixels, cx: &mut Context<Self>) {
        let at = f64::from(f32::from(at));
        let (y, total) = self.scroll_y();
        let Some((top, height)) = place(y, total, self.view_height()) else {
            return;
        };
        let on_it = (top..top + height).contains(&at);
        self.thumb = Some(if on_it { at - top } else { height / 2. });
        if !on_it {
            self.pull_thumb(px(at as f32), cx);
        }
    }

    /// The held thumb goes to the pointer, the text with it.
    fn pull_thumb(&mut self, at: Pixels, cx: &mut Context<Self>) {
        let Some(held) = self.thumb else {
            return;
        };
        let view = self.view_height();
        let (y, total) = self.scroll_y();
        let Some((_, height)) = place(y, total, view) else {
            return;
        };
        let room = (view - height).max(1.);
        let top = (f64::from(f32::from(at)) - held).clamp(0., room);
        self.scroll_by_estimate(top / room * (total - view) - y, cx);
    }

    pub(crate) fn view_height(&self) -> f64 {
        f64::from(f32::from(self.list.viewport_bounds().size.height))
    }
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn the_thumb_goes_from_end_to_end() {
        assert_eq!(place(0., 500., 600.), None);
        assert_eq!(place(0., 1200., 600.), Some((0., 300.)));
        assert_eq!(place(600., 1200., 600.), Some((300., 300.)));
        // A long book: the thumb stays large enough to hold and still
        // reaches the end.
        assert_eq!(place(599_400., 600_000., 600.), Some((576., 24.)));
    }
}
