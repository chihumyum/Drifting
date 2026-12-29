//! The keyboard walks a place's controls (XPL-002: with only a keyboard
//! nothing in settings could be changed and no other project opened).
//!
//! Tab belongs to the text in most of the App (a paragraph's indent, a list's
//! pick), so a control is no stop of it by itself. A place that is all
//! controls says so with [`walk`]: inside it, Tab and Shift-Tab go from one
//! control to the next in the order they are drawn, round and round, and
//! never out into what lies under the place. Enter and Space press what they
//! are on (GPUI's own click from the keyboard), ← and → choose among
//! [`Segmented`](crate::components::Segmented)'s options.
//!
//! What has the keyboard looks as under a pointer: the glass that drifts
//! ([`ring`]). Where a ring stands still already, round what is selected or a
//! primary button, it is as deep as while pressed, to be told from it. Both
//! only while the keyboard is what was used last, as the slider's halo. A
//! scroller with a [`keeps_caret`](crate::components::keeps_caret) after it
//! brings it into sight.
//!
//! The components here ask [`walked`] as they are drawn and are stops by
//! themselves; a row of a view's own is one with [`stop`].

use std::cell::Cell;

use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, FocusHandle, GlobalElementId,
    InspectorElementId, InteractiveElement, IntoElement, KeyDownEvent, LayoutId, ParentElement,
    Pixels, Stateful, Styled, Window, canvas, div, px,
};

use crate::{
    glass::{self, GlassState, Ground, Kind, Mode, Spec, Tone},
    style::child_id,
    theme::Theme,
    tokens::space,
};

thread_local! {
    /// How many [`walk`]s what is being drawn stands in.
    static WALKED: Cell<u32> = const { Cell::new(0) };
}

/// Whether what is being drawn stands in a [`walk`].
pub fn walked() -> bool {
    WALKED.get() > 0
}

/// `place` holds `focus`, and Tab goes through the controls in it.
pub fn walk(place: Stateful<Div>, focus: &FocusHandle) -> Walk {
    let on_tab = focus.clone();
    Walk {
        place: Some(
            place
                .track_focus(focus)
                .on_key_down(move |e: &KeyDownEvent, window, cx| {
                    let m = &e.keystroke.modifiers;
                    if e.keystroke.key != "tab" || m.control || m.alt || m.platform || m.function {
                        return;
                    }
                    cx.stop_propagation();
                    step(&on_tab, m.shift, window, cx);
                })
                .into_any_element(),
        ),
    }
}

/// `content` lies over a place Tab walks and is one itself: a
/// [`Dialog`](crate::components::Dialog) in it holds the keyboard.
pub fn over(content: impl IntoElement) -> Walk {
    Walk {
        place: Some(content.into_any_element()),
    }
}

/// The keyboard to the next control in the place that holds `place`, or to
/// the one before. What else of the window can hold it is passed over; with
/// nothing in the place to hold it, it stays where it is.
pub fn step(place: &FocusHandle, back: bool, window: &mut Window, cx: &mut App) {
    let was = window.focused(cx);
    let mut first = None;
    loop {
        if back {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        let now = window.focused(cx);
        if now.is_none() || now == was || now == first {
            break;
        }
        if now.as_ref().is_some_and(|now| place.contains(now, window)) {
            return;
        }
        first = first.or(now);
    }
    match was {
        Some(was) => window.focus(&was, cx),
        None => window.focus(place, cx),
    }
}

/// `el`, a control of a view's own with the id `id` and corners of `round`,
/// is a stop of the [`walk`] it stands in; anywhere else it is as it was.
/// `lit` says that a still ring of its own is round it (it is selected).
pub fn stop(
    el: Stateful<Div>,
    id: &ElementId,
    round: f32,
    lit: bool,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    if !walked() {
        return el;
    }
    let focus = window.use_keyed_state(child_id(id, "stop"), cx, |_, cx| cx.focus_handle());
    let focus = focus.read(cx).clone();
    stop_as(el, &focus, id, round, lit, window, cx)
}

/// As [`stop`], for a control that keeps its `focus` itself.
pub fn stop_as(
    el: Stateful<Div>,
    focus: &FocusHandle,
    id: &ElementId,
    round: f32,
    lit: bool,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    if !walked() {
        return el;
    }
    el.relative()
        .track_focus(&held(focus))
        .children(ring(focus, id, round, lit, window, cx))
}

/// `focus` for the element that tracks it: a stop inside a [`walk`], and as
/// its owner has it anywhere else.
pub(crate) fn held(focus: &FocusHandle) -> FocusHandle {
    if walked() {
        focus.clone().tab_index(0).tab_stop(true)
    } else {
        focus.clone()
    }
}

/// Whether the keyboard is on `focus` and is what was used last.
pub fn keyboard_on(focus: &FocusHandle, window: &Window) -> bool {
    focus.is_focused(window) && window.last_input_was_keyboard()
}

/// Where the keyboard is, said to the scroller round it
/// ([`keeps_caret`](crate::components::keeps_caret)): nothing is drawn. For
/// a control that shows by itself that it has the keyboard.
pub fn here(focus: &FocusHandle, window: &Window) -> Option<impl IntoElement + use<>> {
    (walked() && keyboard_on(focus, window)).then(|| {
        canvas(
            |bounds, window, _| window.request_autoscroll(bounds.dilate(px(space::S6))),
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    })
}

/// The glass round what has the keyboard, the control `id` with corners of
/// `round`; `None` while it has not. A child of the control's own box, over
/// what it paints and covering nothing of it. `lit` as for [`stop`].
pub fn ring(
    focus: &FocusHandle,
    id: &ElementId,
    round: f32,
    lit: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    let here = here(focus, window)?;
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .debug_selector(|| "keyboard-here".into())
            .child(here)
            .child(mark(id, round, lit, window, cx)),
    )
}

/// The glass of [`ring`] alone, for a control that knows where the keyboard
/// is in it. It is there at once: keys are pressed faster than glass bleeds.
pub(crate) fn mark(
    id: &ElementId,
    round: f32,
    lit: bool,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let theme = Theme::of(window, cx);
    let woken = move || {
        let mut state = GlassState::new(Kind::Hidden, Mode::default(), false);
        state.set_reduce_motion(theme.reduce_motion);
        (state.hover, state.pressed) = (true, lit);
        state.jump();
        state
    };
    let state = window.use_keyed_state(child_id(id, "keyboard"), cx, |_, _| woken());
    if state.read(cx).pressed != lit {
        state.update(cx, |state, _| *state = woken());
    }
    let spec = Spec::new(Tone::Clear, round).ground(Ground::Uneven);
    glass::layer(state, spec, theme)
}

/// A place the keyboard walks, made by [`walk`] or [`over`].
pub struct Walk {
    place: Option<AnyElement>,
}

/// Everything drawn while this lives stands in a [`walk`]
/// ([`walking`]).
pub struct Walking(());

/// Held by a view while it puts together what stands in its own [`walk`]:
/// what is made there and then, before the place itself is laid out, stands
/// in it too.
pub fn walking() -> Walking {
    WALKED.set(WALKED.get() + 1);
    Walking(())
}

impl Drop for Walking {
    fn drop(&mut self) {
        WALKED.set(WALKED.get() - 1);
    }
}

impl Element for Walk {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let _walking = walking();
        let mut place = self.place.take().expect("laid out once");
        (place.request_layout(window, cx), place)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        place: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        // A list and a kept view draw what is in them only here.
        let _walking = walking();
        place.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        place: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        place.paint(window, cx);
    }
}
