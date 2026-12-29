//! What a finger needs that a pointer does not (the phone shell).
//!
//! [`set_phone`] turns the phone's drawing on for the whole app: every view
//! then reads [`Density::Touch`] from its theme ([`Theme::touch`]) and draws
//! rows and buttons a finger can hit. What of the phone's belongs to no one
//! view lives here:
//!
//! - **The card at the foot** ([`sheet`]): where a pointer opens a hover card
//!   or a menu beside a thing, a finger opens one card across the window's
//!   foot, over a clear veil that closes it.
//! - **What a sideways finger moves** ([`pans_sideways`]): the shell pushes
//!   the paper with a sideways pan anywhere but over a thing that itself
//!   moves sideways (a timeline, a row of Tabs). Such a thing says so.
//! - **A held finger** ([`on_hold`]): what the pointer's resting hover is to
//!   a card.
//! - **A held thing carried off** ([`carried`]): the finger that held it
//!   moves on, and the thing goes with it as under a pointer's drag.
//! - **A chart under a finger** ([`reads`]): tapped or held it says what is
//!   there, and goes on saying it as the finger goes along it.
//! - **Two fingers on a canvas** ([`pinches`]): it is drawn larger or
//!   smaller, what is between them staying there.
//! - **A page over the window** ([`Page`]), which a finger takes off again.
//! - **The line being written in** ([`in_sight`]): it stays over the keyboard.
//! - **A small control** ([`reach`]): a finger beside it hits it too.

mod moving;
mod pinch;
mod reach;
mod reading;
mod writing;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    Along as _, AnyElement, App, Axis, BackGestureEvent, BackGesturePhase, Bounds, BoxShadow,
    DispatchPhase, Element, ElementId, Empty, FocusHandle, Global, GlobalElementId, HitboxBehavior,
    InspectorElementId, InteractiveElement, IntoElement, LayoutId, LongPressEvent, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    PlatformInput, Point, RenderOnce, ScrollDelta, ScrollEvent, ScrollSource, SharedString,
    StatefulInteractiveElement as _, Styled, TouchDragEvent, TouchEvent, TouchId, TouchPhase,
    Window, canvas, div, point, prelude::FluentBuilder as _, px,
};
use moving::{Lift, Moving, leave, taken_along};
pub use pinch::{Fingers, Pinch, pinches};
pub use reach::{LEAST, reach};
pub use reading::reads;
pub(crate) use writing::here as writes_here;
pub use writing::{InSight, in_sight};

use crate::{
    Theme, anim,
    components::{
        IconButton,
        menu::{float_shadow, slab_edge},
        overlay::{self, Layer, Place},
        paper,
    },
    fonts::{Role, weight},
    glass::{self, Ground},
    sand::Icon,
    style::DrStyled as _,
    theme::ThemeSettings,
    tokens::surface,
};

/// How far below a head that lies over its page's body the ground fades out.
const PAGE_HEAD_FADE: f32 = 12.0;

/// How far a card at the foot stands from the window's sides.
pub const SHEET_INSET: f32 = 8.0;
/// Its corners.
pub const SHEET_RADIUS: f32 = 18.0;
/// The room kept between a card and the window's top.
const SHEET_TOP: f32 = 64.0;
/// How far a page's head stands from the window's sides.
const PAGE_HEAD_INSET: f32 = 12.0;
/// The shade a page throws on what is under it, along its edge.
const PAGE_SHADE: f32 = 0.13;
/// How far a finger may stray and still have tapped.
const TAP_SLOP: f32 = 10.0;

/// Draws the app for a phone (or stops): the whole window at a finger's
/// sizes. A setting of the author's does not turn it off.
pub fn set_phone(on: bool, cx: &mut App) {
    let mut settings = cx
        .try_global::<ThemeSettings>()
        .copied()
        .unwrap_or_default();
    if settings.phone == on {
        return;
    }
    settings.phone = on;
    cx.set_global(settings);
    cx.refresh_windows();
}

/// A pill on a phone, the open papers' at the foot and the conversations' at
/// the head of the Agent alike: its height, its room before the mark, the
/// mark, the room between it and the name, and the room after the name; at
/// most how wide it is; and how far two are apart.
pub mod pill {
    use gpui::{SharedString, TextRun, TruncateFrom, Window, black, px};

    use crate::fonts::{Role, weight};

    pub const HEIGHT: f32 = 40.0;
    /// From its edges to what is in it: to what its mark shows, not the
    /// mark's slot.
    pub const SIDE: f32 = 14.0;
    /// The slot of its mark.
    pub const MARK: f32 = 18.0;
    /// From what the mark shows to the name.
    pub const GAP: f32 = 10.0;
    pub const MAX: f32 = 148.0;
    pub const APART: f32 = 6.0;

    /// How wide `name` shows at `size` in at most `most`: cut, it ends with
    /// its 「…」, not with the room for a character that did not fit, so the
    /// pill has as much after it as before its mark.
    pub fn name_width(name: &SharedString, size: f32, most: f32, window: &Window) -> f32 {
        // One line, whatever was typed.
        let name: SharedString = match name.find('\n') {
            Some(end) => name[..end].to_owned().into(),
            None => name.clone(),
        };
        let run = TextRun {
            len: name.len(),
            font: Role::Structure.font(weight::REGULAR),
            color: black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let text = window.text_system();
        let shaped = |name: SharedString, runs: &[TextRun]| {
            f32::from(text.shape_line(name, px(size), runs, None).width())
        };
        let runs = [run];
        let whole = shaped(name.clone(), &runs);
        if whole <= most {
            return whole;
        }
        let mut wrapper = text.line_wrapper(runs[0].font.clone(), px(size));
        let (cut, runs) = wrapper.truncate_line(name, px(most), "…", &runs, TruncateFrom::End);
        shaped(cut, &runs).min(most)
    }
}

/// Whether the app is drawn for a phone.
pub fn is_phone(cx: &App) -> bool {
    cx.try_global::<ThemeSettings>().is_some_and(|s| s.phone)
}

/// What of the window the page keeps clear of: the status bar at its head,
/// the shell's foot row (or the keyboard) at its foot. Written by the shell
/// as it draws.
#[derive(Default)]
struct Room {
    head: f32,
    foot: f32,
    edge: f32,
    lies: Lies,
}

/// What covers what, as far as this frame has been drawn: a [`Page`] lies
/// over the shell's foot row, which the workspace under it still keeps clear
/// of. Read in the order things are laid out.
#[derive(Default)]
struct Lies {
    /// The workspace is being built or laid out ([`in_workspace`]).
    workspace: Cell<bool>,
    /// A page has been laid out in this frame.
    page: Cell<bool>,
    /// One was in the last: a page's body may be built before the page is.
    page_before: Cell<bool>,
}

impl Global for Room {}

impl Room {
    /// Whether what is drawn now lies over the foot row: on a page.
    fn over_the_row(&self) -> bool {
        !self.lies.workspace.get() && (self.lies.page.get() || self.lies.page_before.get())
    }
}

/// `foot` is what lies over the page's foot, `edge` what of it is the
/// system's own: the home indicator's room, or the keyboard. The shell says
/// so before it builds the workspace, each frame.
pub fn set_room(head: f32, foot: f32, edge: f32, cx: &mut App) {
    if cx
        .try_global::<Room>()
        .is_none_or(|r| (r.head, r.foot, r.edge) != (head, foot, edge))
    {
        let lies = cx
            .try_global::<Room>()
            .map(|r| Lies {
                workspace: Cell::new(false),
                page: r.lies.page.clone(),
                page_before: r.lies.page_before.clone(),
            })
            .unwrap_or_default();
        cx.set_global(Room {
            head,
            foot,
            edge,
            lies,
        });
    }
    let room = cx.global::<Room>();
    room.lies.workspace.set(true);
}

#[derive(Default)]
struct WritingAtHead(bool);

impl Global for WritingAtHead {}

/// What is written in now stands at a panel's head, clear of the keyboard:
/// what stands at the panel's foot stays there, under the keyboard, and does
/// not come up to it. Whoever puts the caret in such a field says so; that it
/// is over is said by what the caret goes to at the foot, or by the shell
/// once the keyboard is gone.
pub fn write_at_head(at_head: bool, cx: &mut App) {
    if writes_at_head(cx) != at_head {
        cx.set_global(WritingAtHead(at_head));
        cx.refresh_windows();
    }
}

pub fn writes_at_head(cx: &App) -> bool {
    cx.try_global::<WritingAtHead>().is_some_and(|w| w.0)
}

/// The room at the window's head (0 off a phone).
pub fn head(cx: &App) -> f32 {
    cx.try_global::<Room>().map_or(0.0, |r| r.head)
}

/// The room at the window's foot (0 off a phone): the shell's foot row, or,
/// for what is on a [`Page`], [`edge`], since the page covers the row.
pub fn foot(cx: &App) -> f32 {
    match cx.try_global::<Room>() {
        Some(r) if !r.over_the_row() => r.foot - behind(cx).foot,
        _ => edge(cx),
    }
}

/// The system's own room at the window's foot, for what covers the shell's
/// foot row as well (a dialog): what stands on it comes up with the keyboard
/// and goes down with it ([`set_behind`]).
pub fn edge(cx: &App) -> f32 {
    edge_to_be(cx) - behind(cx).edge
}

/// What [`edge`] is once the keyboard is where it goes.
fn edge_to_be(cx: &App) -> f32 {
    cx.try_global::<Room>().map_or(0.0, |r| r.edge)
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Behind {
    foot: f32,
    edge: f32,
}

impl Global for Behind {}

fn behind(cx: &App) -> Behind {
    cx.try_global::<Behind>().copied().unwrap_or_default()
}

/// How far [`set_room`]'s `foot` and `edge` are still over the keyboard on
/// its way up (under it, on its way down). The system says at once where the
/// keyboard will be, and takes a moment to bring it there: a card already
/// there hung over nothing. Said by the shell with the room, each frame.
pub fn set_behind(foot: f32, edge: f32, cx: &mut App) {
    let by = Behind { foot, edge };
    if behind(cx) != by {
        cx.set_global(by);
    }
}

/// Whether the on-screen keyboard is up: nothing else the system has at the
/// window's foot is as high.
pub fn keyboard_up(cx: &App) -> bool {
    const LEAST: f32 = 120.0;
    edge_to_be(cx) >= LEAST
}

/// The workspace, from its ground to its foot row: what keeps clear of the
/// row whatever lies over them both.
pub fn in_workspace(child: impl IntoElement) -> impl IntoElement {
    InWorkspace(Some(child.into_any_element()))
}

struct InWorkspace(Option<AnyElement>);

impl InWorkspace {
    fn during<R>(cx: &mut App, f: impl FnOnce(&mut App) -> R) -> R {
        let set = |on: bool, cx: &App| {
            if let Some(room) = cx.try_global::<Room>() {
                room.lies.workspace.set(on);
            }
        };
        set(true, cx);
        let out = f(cx);
        set(false, cx);
        out
    }
}

impl Element for InWorkspace {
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
        let mut child = self.0.take().expect("laid out once");
        let id = Self::during(cx, |cx| child.request_layout(window, cx));
        (id, child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        // A list lays its rows out here.
        Self::during(cx, |cx| child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
    }
}

/// Notes in [`Lies`] how far the frame has come, when its turn to be laid
/// out comes.
#[derive(IntoElement)]
struct Come(fn(&Lies));

impl RenderOnce for Come {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some(room) = cx.try_global::<Room>() {
            (self.0)(&room.lies);
        }
        Empty
    }
}

/// A sideways pan that began over a thing which moves sideways itself.
#[derive(Clone, Default)]
struct Sideways(Rc<Cell<bool>>);

impl Global for Sideways {}

/// Laid in a thing that moves sideways itself (`relative`): a pan begun on
/// it is its own, not the paper's.
pub fn pans_sideways() -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        |_, hitbox, window, cx| {
            if !is_phone(cx) {
                return;
            }
            let flag = cx.default_global::<Sideways>().0.clone();
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, _| {
                if phase == DispatchPhase::Capture
                    && e.touch_phase == TouchPhase::Started
                    && hitbox.should_handle_scroll(window)
                {
                    flag.set(true);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// Whether the pan being dispatched began over [`pans_sideways`]; asks once.
pub fn take_sideways(cx: &mut App) -> bool {
    cx.default_global::<Sideways>().0.take()
}

/// Ends the coasting GPUI gives a pan let go at speed. What a pan moved by
/// steps (the shell's paper, a page of one comment) has none, but while GPUI
/// counts it as coasting the next touch only stops it: a tap on the panel
/// just pushed out would do nothing. Call it when such a pan ends.
pub fn stop_coasting(window: &mut Window, cx: &mut App) {
    window.defer(cx, |window, cx| {
        // A finger that comes down and is taken away, off the window.
        for phase in [TouchPhase::Started, TouchPhase::Cancelled] {
            let touch = TouchEvent {
                id: TouchId(u64::MAX),
                phase,
                position: gpui::point(px(-1.0), px(-1.0)),
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::Touch(touch), cx);
        }
    });
}

/// What coasts is at rest when it stayed where it is through this many steps
/// in a row, and they would have taken it this far: a slow end moves less
/// than a pixel at a time.
const RESTS_AFTER: (u8, Pixels) = (3, px(2.0));

/// What coasts slower than this (px a second) is as good as at rest: the
/// finger that comes down on it taps the row it meant. GPUI goes on for more
/// than a second after. ([`tapped_below`] says otherwise for one scroller.)
const AS_AT_REST: f32 = 120.0;

/// A pan let go at speed, as [`settles`] watches it.
#[derive(Clone, Default)]
struct Coasting(Rc<RefCell<Coast>>);

impl Global for Coasting {}

#[derive(Default)]
struct Coast {
    /// The finger is off: what moves now moves by itself.
    on: bool,
    /// Where each thing that [`settles`] stood at the last step.
    stood: HashMap<SharedString, Pixels>,
    /// Whether the last step moved any of them; none may have heard it.
    moved: Option<bool>,
    /// How far the last step was to go.
    step: Pixels,
    /// The steps that moved nothing, and how far they were to go.
    still: (u8, Pixels),
    /// When the last step came, and how fast they go, in px a second.
    at: Option<Instant>,
    speed: Option<f32>,
    /// How fast it went as it ended. The finger that catches it ends it and
    /// starts its own pan at once.
    ended: Option<f32>,
}

impl Coast {
    /// A step of `far` px came at `now`.
    fn hear(&mut self, far: f32, now: Instant) {
        if let Some(at) = self.at.replace(now) {
            // Steps come unevenly, two to a frame at times: over some 50 ms.
            let dt = now.saturating_duration_since(at).as_secs_f32().max(1e-4);
            let speed = far / dt;
            let weight = 1.0 - (-dt / 0.05).exp();
            self.speed = Some(self.speed.map_or(speed, |was| was + (speed - was) * weight));
        }
    }

    /// A pan starts or ends: what is kept of the coasting before it.
    fn turn(&mut self, phase: TouchPhase) {
        *self = Self {
            // Let go. (While it coasts, the end is the coasting's own.)
            on: phase == TouchPhase::Ended && !self.on,
            ended: match phase {
                TouchPhase::Ended if self.on => self.speed,
                TouchPhase::Started => self.ended,
                _ => None,
            },
            ..Self::default()
        };
    }

    /// Whether the finger that comes down now caught it slower than `speed`.
    fn was_below(&self, speed: f32) -> bool {
        self.ended.is_some_and(|ended| ended < speed)
    }
}

/// Laid first in what a page scrolls. GPUI's coasting goes by time alone: a
/// flick to a list's end goes on for seconds after the list has stood still,
/// and the next touch only stops it, so that a tap there does nothing. Once
/// the page has stood through a few steps the coasting ends ([`lifts`]).
pub fn settles(name: impl Into<SharedString>) -> impl IntoElement {
    settles_along(name.into(), Axis::Vertical)
}

/// [`settles`] in a row that scrolls sideways (`scroll_x` has it).
pub(crate) fn settles_sideways(name: impl Into<SharedString>) -> impl IntoElement {
    settles_along(name.into(), Axis::Horizontal)
}

fn settles_along(name: SharedString, axis: Axis) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let seen = window.content_mask().bounds;
            is_phone(cx).then(|| {
                let under = window.insert_hitbox(seen, HitboxBehavior::Normal);
                (bounds.origin.along(axis), under)
            })
        },
        move |_, laid, window, cx| {
            let Some((stands, hitbox)) = laid else {
                return;
            };
            let coast = cx.default_global::<Coasting>().0.clone();
            // Bubbling: a step that something inside took is not the page's.
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, _| {
                let d = pan_delta(e);
                if phase != DispatchPhase::Bubble
                    || e.touch_phase != TouchPhase::Moved
                    || d.along(axis).abs() < d.along(axis.invert()).abs()
                    || !hitbox.should_handle_scroll(window)
                {
                    return;
                }
                let mut coast = coast.borrow_mut();
                if coast.on {
                    let moved = coast.stood.insert(name.clone(), stands) != Some(stands);
                    coast.moved = Some(moved || coast.moved == Some(true));
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_0()
}

/// Where a touch came down, and how far it has moved since.
type Down = (gpui::Point<Pixels>, Pixels);

/// The touch that caught a coasting scroll on something [`fixed`].
#[derive(Clone, Default)]
struct Caught(Rc<Cell<Option<Down>>>);

impl Global for Caught {}

/// Laid in what does not move with the page (`relative`): the foot row, a
/// page's head. While a flick still coasts GPUI takes the next touch,
/// wherever it lands, for the finger that stops it, and not for a tap; one
/// that lands here is a tap all the same ([`lifts`] sends it on).
pub fn fixed() -> impl IntoElement {
    catches(None)
}

/// Laid over a scroller (`relative`, not in what it scrolls) whose items are
/// large enough to be hit while they still slide: a finger that comes down
/// on one going slower than `speed`, in px a second, taps it. Faster, the
/// first touch only stops it.
pub fn tapped_below(speed: f32) -> impl IntoElement {
    catches(Some(speed))
}

fn catches(below: Option<f32>) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, cx| {
            if !is_phone(cx) {
                return;
            }
            let caught = cx.default_global::<Caught>().0.clone();
            let coast = cx.default_global::<Coasting>().0.clone();
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, _| {
                // The catching touch starts its pan at once, unmoved.
                if phase == DispatchPhase::Capture
                    && e.touch_phase == TouchPhase::Started
                    && e.source == ScrollSource::Touch
                    && pan_delta(e) == gpui::Point::default()
                    && below.is_none_or(|speed| coast.borrow().was_below(speed))
                    && hitbox.should_handle_scroll(window)
                {
                    caught.set(Some((e.position, px(0.0))));
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// A finger that comes down and goes up again at `at`.
fn tap(at: gpui::Point<Pixels>, window: &mut Window, cx: &mut App) {
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        let touch = TouchEvent {
            id: TouchId(u64::MAX),
            phase,
            position: at,
            ..Default::default()
        };
        window.dispatch_event(PlatformInput::Touch(touch), cx);
    }
}

/// Laid once in the window's root on a phone, before everything else: a
/// lifted finger is nowhere, and a tap on something [`fixed`] is one.
/// GPUI leaves its pointer where the last tap was, and what comes to lie
/// there (a row of the card that tap opened) would look hovered.
pub fn lifts() -> impl IntoElement {
    let listens = canvas(
        |_, _, _| (),
        |_, _, window, cx| {
            if crate::text_menu::has(cx) {
                // Every touch is first offered as a drag.
                window.on_mouse_event(|e: &TouchDragEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && e.phase == TouchPhase::Started {
                        crate::text_menu::touched(cx);
                    }
                });
            }
            if !is_phone(cx) {
                return;
            }
            // Everything has been laid out: what was built before it could
            // know of the page over it, or of the page gone, is built again.
            if let Some(Room { lies, .. }) = cx.try_global::<Room>()
                && lies.page_before.replace(lies.page.get()) != lies.page.get()
            {
                window.request_animation_frame();
            }
            tell_the_keyboard_of_the_focus(window, cx);
            let caught = cx.default_global::<Caught>().0.clone();
            let sideways = cx.default_global::<Sideways>().0.clone();
            let coast = cx.default_global::<Coasting>().0.clone();
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let mut coasts = coast.borrow_mut();
                let d = pan_delta(e);
                // The touch that catches what coasts starts its pan at once,
                // unmoved ([`fixed`]).
                let taps = e.touch_phase == TouchPhase::Started
                    && e.source == ScrollSource::Touch
                    && d == gpui::Point::default()
                    && coasts.was_below(AS_AT_REST);
                match e.touch_phase {
                    TouchPhase::Moved if coasts.on => {
                        let (steps, far) = coasts.still;
                        coasts.still = match coasts.moved.take() {
                            Some(false) => (steps.saturating_add(1), far + coasts.step),
                            _ => (0, px(0.0)),
                        };
                        let step = d.x.abs().max(d.y.abs());
                        coasts.step = step;
                        coasts.hear(f32::from(step), Instant::now());
                        if coasts.still.0 >= RESTS_AFTER.0 && coasts.still.1 >= RESTS_AFTER.1 {
                            *coasts = Coast::default();
                            stop_coasting(window, cx);
                        }
                    }
                    TouchPhase::Moved => {}
                    phase => coasts.turn(phase),
                }
                drop(coasts);
                // Nothing said of the last pan is taken for this one's.
                if e.touch_phase == TouchPhase::Started {
                    sideways.set(false);
                }
                if taps {
                    caught.set(Some((e.position, px(0.0))));
                    return;
                }
                let Some((at, moved)) = caught.get() else {
                    return;
                };
                let moved = moved + d.x.abs() + d.y.abs();
                match e.touch_phase {
                    _ if moved > px(TAP_SLOP) => caught.set(None),
                    TouchPhase::Ended => {
                        caught.set(None);
                        window.defer(cx, move |window, cx| tap(at, window, cx));
                    }
                    TouchPhase::Started | TouchPhase::Cancelled => caught.set(None),
                    _ => caught.set(Some((at, moved))),
                }
            });
            window.on_mouse_event(|e: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture
                    && e.button == MouseButton::Left
                    && reach::down(e.position, window, cx)
                {
                    cx.stop_propagation();
                }
            });
            window.on_mouse_event(|_: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                if let Some(at) = reach::up(cx) {
                    cx.stop_propagation();
                    window.defer(cx, move |window, cx| tap(at, window, cx));
                    return;
                }
                if window.last_input_was_touch() {
                    hand_on(nowhere(), window, cx);
                }
            });
        },
    )
    .absolute();
    div()
        .absolute()
        .child(Come(|lies| {
            lies.workspace.set(false);
            lies.page.set(false);
        }))
        .child(canvas(|_, _, cx| reach::begin(cx), |_, _, _, _| {}).absolute())
        .child(listens)
}

/// The input the system's keyboard types into.
#[derive(Default)]
struct TypedInto(Option<FocusHandle>);

impl Global for TypedInto {}

/// The keyboard hears of a first input that gains the focus, and of the last
/// one that loses it, but not of the focus going from one straight to
/// another. It would go on with what it was composing: half-typed pinyin
/// came along into the next field, and that field's own was what it lost.
fn tell_the_keyboard_of_the_focus(window: &mut Window, cx: &mut App) {
    if !gpui_ime::keys::arrive_as_text() {
        return;
    }
    let now = window.focused(cx);
    let before = std::mem::replace(&mut cx.default_global::<TypedInto>().0, now.clone());
    if let Some(now) = now
        && before.is_some_and(|before| before != now)
    {
        // GPUI takes it for the one typed into once this frame is drawn.
        window.on_next_frame(move |window, _| window.notify_text_input_changed(&now));
    }
}

/// The pan's own movement, in px.
pub fn pan_delta(e: &ScrollEvent) -> gpui::Point<Pixels> {
    match e.delta {
        ScrollDelta::Pixels(d) => d,
        ScrollDelta::Lines(l) => gpui::point(px(l.x * 20.0), px(l.y * 20.0)),
    }
}

/// Laid in a thing (`relative`): a finger held on it runs `f`, and the tap,
/// scroll or drag it might have been does not happen.
pub fn on_hold(f: impl Fn(&LongPressEvent, &mut Window, &mut App) + 'static) -> impl IntoElement {
    let f = Rc::new(f);
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |e: &LongPressEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && e.phase == TouchPhase::Started
                    && hitbox.is_hovered(window)
                {
                    window.prevent_default();
                    cx.stop_propagation();
                    f(e, window, cx);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// How far a held finger moves before what it holds comes along.
const CARRY_SLOP: f32 = 10.0;
/// How near the edge of [`scrolls_under_carry`] a carried thing scrolls it.
const CARRY_EDGE: f32 = 56.0;
/// How far that scrolls at most at a time, and how often.
const CARRY_STEP: f32 = 9.0;
pub const CARRY_TICK: Duration = Duration::from_millis(16);
/// How far above the finger the copy it carries floats: clear of the finger.
pub const CARRY_LIFT: f32 = 40.0;

/// The held thing a finger may carry off, and whether it has.
#[derive(Clone, Copy)]
struct Carry {
    from: Point<Pixels>,
    at: Point<Pixels>,
    away: bool,
    /// What scrolls under it ([`scrolls_under_carry`]).
    scrolls: Option<Bounds<Pixels>>,
}

#[derive(Default)]
struct Carrying(Option<Carry>);

impl Global for Carrying {}

/// Laid in a thing with GPUI's `on_drag` (`relative`): a finger held on it
/// that then moves drags it, as a pointer does, over the same drop targets.
/// The finger's hold is handed on as the pointer's press, its moves as the
/// pointer's, so nothing of the drag is written twice. Its card, open while
/// the finger only held it, closes as it goes
/// ([`crate::components::HoverCard`]).
pub fn carried() -> impl IntoElement {
    carried_if(|_, _| true)
}

/// [`carried`], laid in a canvas whose things are painted, each no element of
/// its own: `holds` says whether one is under the finger. Where none is, the
/// hold is no one's.
pub fn carried_if(holds: impl Fn(Point<Pixels>, &App) -> bool + 'static) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, cx| {
            if !is_phone(cx) {
                return;
            }
            window.on_mouse_event(move |e: &LongPressEvent, phase, window, cx| {
                match (phase, e.phase) {
                    (DispatchPhase::Bubble, TouchPhase::Started) => {
                        if !hitbox.is_hovered(window) || !holds(e.start_position, cx) {
                            return;
                        }
                        window.prevent_default();
                        cx.default_global::<Carrying>().0 = Some(Carry {
                            from: e.start_position,
                            at: e.start_position,
                            away: false,
                            scrolls: None,
                        });
                        hand_on(pressed(e.start_position), window, cx);
                    }
                    (DispatchPhase::Capture, TouchPhase::Started) | (DispatchPhase::Bubble, _) => {}
                    // Whichever thing hears it first: the one held may have
                    // been scrolled out from under the finger.
                    (DispatchPhase::Capture, _) => carry_on(e, window, cx),
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

fn pressed(at: Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseDown(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    })
}

fn moved(at: Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseMove(MouseMoveEvent {
        position: at,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::default(),
    })
}

/// A lifted finger's place: off the window, over nothing.
const NOWHERE: Point<Pixels> = Point {
    x: px(-1.0),
    y: px(-1.0),
};

fn nowhere() -> PlatformInput {
    PlatformInput::MouseMove(MouseMoveEvent {
        position: NOWHERE,
        ..Default::default()
    })
}

fn released(at: Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseUp(MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count: 1,
    })
}

/// Dispatches `event` once the one being dispatched is done: until then the
/// window's listeners are out.
fn hand_on(event: PlatformInput, window: &mut Window, cx: &mut App) {
    window.defer(cx, move |window, cx| {
        window.dispatch_event(event, cx);
    });
}

/// The held finger moved, or was lifted.
fn carry_on(e: &LongPressEvent, window: &mut Window, cx: &mut App) {
    let Some(mut carry) = cx.default_global::<Carrying>().0 else {
        return;
    };
    match e.phase {
        TouchPhase::Started => {}
        TouchPhase::Moved => {
            let gone = e.position - carry.from;
            if !carry.away && gone.magnitude() < f64::from(CARRY_SLOP) {
                return;
            }
            if !carry.away {
                scroll_under(window, cx);
            }
            carry.away = true;
            carry.at = e.position;
            cx.default_global::<Carrying>().0 = Some(carry);
            cx.stop_propagation();
            hand_on(moved(e.position), window, cx);
        }
        TouchPhase::Ended => {
            cx.default_global::<Carrying>().0 = None;
            if carry.away {
                cx.stop_propagation();
                hand_on(released(e.position), window, cx);
                hand_on(nowhere(), window, cx);
            } else {
                // Off the window: the press ends without a click.
                hand_on(released(NOWHERE), window, cx);
            }
        }
        TouchPhase::Cancelled => {
            cx.default_global::<Carrying>().0 = None;
            cx.stop_active_drag(window);
            hand_on(released(NOWHERE), window, cx);
        }
    }
}

/// Laid in what scrolls (`relative`, its own size): a thing carried off in
/// it and held near its top or foot scrolls it that way.
pub fn scrolls_under_carry() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |bounds, _, _, cx| {
            if !is_phone(cx) {
                return;
            }
            if let Some(carry) = &mut cx.default_global::<Carrying>().0
                && bounds.contains(&carry.from)
            {
                carry.scrolls = Some(bounds);
            }
        },
    )
    .absolute()
    .inset_0()
}

/// Scrolls what a thing is carried over, as long as it is carried.
fn scroll_under(window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| {
            loop {
                cx.background_executor().timer(CARRY_TICK).await;
                let more = cx.update(|window, cx| {
                    let Some(carry) = cx.default_global::<Carrying>().0 else {
                        return false;
                    };
                    let step = carry.scrolls.map_or(0.0, |b| carry_step(b, carry.at));
                    if step != 0.0 && cx.has_active_drag() {
                        // Notches, not a pan's pixels: a pan is the shell's to
                        // hear of first, and its beginning says whose it is.
                        window.dispatch_event(
                            PlatformInput::Scroll(ScrollEvent {
                                position: carry.at,
                                delta: ScrollDelta::Lines(point(
                                    0.0,
                                    step / f32::from(window.line_height()),
                                )),
                                touch_phase: TouchPhase::Moved,
                                ..Default::default()
                            }),
                            cx,
                        );
                        window.refresh();
                    }
                    true
                });
                if !more.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
}

/// How far a thing carried at `at` scrolls `bounds` at a time, one every
/// [`CARRY_TICK`]: the nearer the edge the further, nothing away from it.
pub fn carry_step(bounds: Bounds<Pixels>, at: Point<Pixels>) -> f32 {
    if !bounds.contains(&at) {
        return 0.0;
    }
    let from_top = f32::from(at.y - bounds.top());
    let from_foot = f32::from(bounds.bottom() - at.y);
    let near = |d: f32| (1.0 - d / CARRY_EDGE).clamp(0.0, 1.0) * CARRY_STEP;
    if from_top <= from_foot {
        near(from_top)
    } else {
        -near(from_foot)
    }
}

/// How long a finger rests on what it moves freely before it is held.
const HOLD: Duration = Duration::from_millis(420);
/// How far it goes before it moves the thing.
const FREE_SLOP: f32 = 6.0;

/// The finger on a [`moves_freely`].
#[derive(Clone, Copy, PartialEq)]
enum Free {
    /// Down, and neither moved nor held yet.
    Down,
    Moving,
    /// Held on something that answers to it: its hold goes on.
    Held,
}

#[derive(Default)]
struct FreePan(Option<(u64, Free, Point<Pixels>)>, u64);

impl Global for FreePan {}

/// Laid in a canvas one moves about, under what lies on it (`relative`): one
/// finger moves it every way at once, `by` told how far and whether it was
/// let go. GPUI's own pan keeps to the one axis it began along. A tap and a
/// hold on what lies on it are what they are elsewhere.
pub fn moves_freely(
    by: impl Fn(Point<Pixels>, bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, cx| {
            if !is_phone(cx) {
                return;
            }
            window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                if e.phase == TouchPhase::Started {
                    if hitbox.is_hovered(window) {
                        window.prevent_default();
                        cx.stop_propagation();
                        free_down(e.start_position, window, cx);
                    }
                    return;
                }
                let Some((id, free, last)) = cx.default_global::<FreePan>().0 else {
                    return;
                };
                cx.stop_propagation();
                free_goes_on(e, (id, free, last), &by, window, cx);
            });
        },
    )
    .absolute()
    .inset_0()
}

fn free_down(at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let state = cx.default_global::<FreePan>();
    state.1 += 1;
    let id = state.1;
    state.0 = Some((id, Free::Down, at));
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(HOLD).await;
            let _ = cx.update(|window, cx| {
                if cx.default_global::<FreePan>().0 != Some((id, Free::Down, at)) {
                    return;
                }
                let held = window.dispatch_event(long_press(TouchPhase::Started, at, at), cx);
                if held.default_prevented
                    && let Some(state) = &mut cx.default_global::<FreePan>().0
                {
                    state.1 = Free::Held;
                }
            });
        })
        .detach();
}

fn free_goes_on(
    e: &TouchDragEvent,
    (id, free, last): (u64, Free, Point<Pixels>),
    by: &impl Fn(Point<Pixels>, bool, &mut Window, &mut App),
    window: &mut Window,
    cx: &mut App,
) {
    let over = matches!(e.phase, TouchPhase::Ended | TouchPhase::Cancelled);
    let mut now = free;
    match free {
        Free::Held => hand_on(
            long_press(e.phase, e.start_position, e.position),
            window,
            cx,
        ),
        Free::Down if e.phase == TouchPhase::Ended => {
            hand_on(pressed(e.position), window, cx);
            hand_on(released(e.position), window, cx);
            hand_on(nowhere(), window, cx);
        }
        Free::Down if (e.position - last).magnitude() < f64::from(FREE_SLOP) => {}
        Free::Down | Free::Moving => {
            now = Free::Moving;
            by(e.position - last, over, window, cx);
        }
    }
    let last = if now == Free::Down { last } else { e.position };
    cx.default_global::<FreePan>().0 = (!over).then_some((id, now, last));
}

fn long_press(phase: TouchPhase, from: Point<Pixels>, at: Point<Pixels>) -> PlatformInput {
    PlatformInput::LongPress(LongPressEvent {
        phase,
        start_position: from,
        position: at,
    })
}

/// How a card closes.
pub type Close = Rc<dyn Fn(&mut Window, &mut App)>;

/// The system's Back (Android's key, or its swipe from an edge), which is at
/// no place in the window: the card or page drawn last over the others
/// closes. False when there is none.
pub fn back(window: &mut Window, cx: &mut App) -> bool {
    let middle = window.viewport_size() / 2.0;
    let asked = window.dispatch_event(
        PlatformInput::BackGesture(BackGestureEvent {
            phase: BackGesturePhase::Committed,
            start_position: point(middle.width, middle.height),
            progress: 1.0,
        }),
        cx,
    );
    !asked.propagate
}

/// Laid in what [`back`] closes.
pub fn closes_on_back(close: impl Fn(&mut Window, &mut App) + 'static) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, (), window, _| {
            window.on_mouse_event(move |e: &BackGestureEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && e.phase == BackGesturePhase::Committed {
                    cx.stop_propagation();
                    close(window, cx);
                }
            });
        },
    )
    .absolute()
}

/// One card across the window's foot, above the foot row (or, over a
/// [`Page`], at the window's own foot), over a clear veil: a press off the
/// card runs `close`. A card taller than the window scrolls. The second of
/// two quick taps whose first brought the card up is not for it: it does
/// nothing, on the card or off it.
pub fn sheet(
    id: impl Into<ElementId>,
    content: impl IntoElement,
    close: Close,
    _: &mut Window,
    _: &mut App,
) -> AnyElement {
    Sheet {
        id: id.into(),
        content: content.into_any_element(),
        close,
    }
    .into_any_element()
}

/// Built when its turn to be laid out comes: only then is it known whether a
/// page lies under it.
#[derive(IntoElement)]
struct Sheet {
    id: ElementId,
    content: AnyElement,
    close: Close,
}

impl RenderOnce for Sheet {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let foot = match cx.try_global::<Room>() {
            Some(r) if !r.lies.page.get() || r.lies.workspace.get() => r.foot - behind(cx).foot,
            _ => edge(cx),
        };
        let ours = window
            .use_keyed_state(crate::style::child_id(&self.id, "tapped"), cx, |_, _| {
                Rc::new(Cell::new(false))
            })
            .read(cx)
            .clone();
        sheet_at(foot, ours, self, window, cx)
    }
}

/// Laid over a card and its veil, last: a press that goes on from a tap
/// elsewhere (`click_count` past 1, and the first was not `ours`) goes no
/// further. What lies over the card (a page opened from it) keeps its own.
fn begun_elsewhere(ours: Rc<Cell<bool>>) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let (tapped, here) = (ours.clone(), hitbox.clone());
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let on_card = here.is_hovered(window);
                if e.click_count <= 1 {
                    tapped.set(on_card);
                } else if on_card && !tapped.get() {
                    cx.stop_propagation();
                }
            });
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture
                    && e.click_count > 1
                    && !ours.get()
                    && hitbox.is_hovered(window)
                {
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

fn sheet_at(
    foot: f32,
    ours: Rc<Cell<bool>>,
    sheet: Sheet,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let Sheet { id, content, close } = sheet;
    let on_back = close.clone();
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let viewport = window.viewport_size();
    let foot = foot + 4.0;
    let most = (f32::from(viewport.height) - foot - SHEET_TOP).max(120.0);
    let (veil, card) = (
        crate::style::child_id(&id, "veil"),
        crate::style::child_id(&id, "card"),
    );
    let selector = card.to_string();
    let surface = glass::surface(
        Ground::flat(p.desk),
        div()
            .id(card)
            .debug_selector(move || selector)
            .absolute()
            .left(px(SHEET_INSET))
            .right(px(SHEET_INSET))
            .bottom(px(foot))
            .rounded(px(SHEET_RADIUS))
            .shadow(float_shadow(p))
            .occlude()
            .text_color(p.ink(2).solid())
            .child(slab_edge(p, SHEET_RADIUS))
            .child(
                div()
                    .id(crate::style::child_id(&id, "scroll"))
                    .relative()
                    .max_h(px(most))
                    .overflow_y_scroll()
                    .child(settles("sheet"))
                    .child(content),
            ),
    );
    overlay::float(
        Place::Window,
        Layer::Popover,
        div()
            .relative()
            .w(viewport.width)
            .h(viewport.height)
            .child(
                div()
                    .id(veil)
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| close(window, cx))
                    .child(fixed()),
            )
            .child(surface)
            .child(begun_elsewhere(ours))
            .child(closes_on_back(move |window, cx| on_back(window, cx))),
    )
    .into_any_element()
}

/// A page over the whole window: a round way back and its name at the head,
/// one thing to do at the right, its body under them. Everything a phone
/// shows outside the workspace that is not a card at the foot is one of
/// these; one opened from another is drawn after it, over it, and the one
/// under it goes on being drawn: it shows as a finger moves the upper one
/// aside. A page comes in when it is first drawn, so its `id` and its place
/// among the elements stay the same while it is open.
///
/// The body fills what is left and scrolls itself; it leaves [`edge`] free
/// at its foot.
pub struct Page {
    id: ElementId,
    name: SharedString,
    label: SharedString,
    back: Close,
    act: Option<AnyElement>,
    paper: bool,
    lift: Lift,
    over: Option<f32>,
}

impl Page {
    /// `label` is what the way back is called, `back` what it does: it takes
    /// the page away, once the page is out of the window. A page that is
    /// still there after it comes back in.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        label: impl Into<SharedString>,
        back: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Page {
        Page {
            id: id.into(),
            name: name.into(),
            label: label.into(),
            back: Rc::new(back),
            act: None,
            paper: false,
            lift: Lift::Anywhere,
            over: None,
        }
    }

    /// The page is the paper itself, not the desk: what it shows is written
    /// on it (an old version of a page).
    pub fn paper(mut self) -> Page {
        self.paper = true;
        self
    }

    /// What stands at the head's right: a word that saves, a round button.
    pub fn act(mut self, act: impl IntoElement) -> Page {
        self.act = Some(act.into_any_element());
        self
    }

    /// Only a pan begun within `edge` px of the left side lifts it: a page
    /// whose body goes sideways under the finger all over (a picture).
    pub fn from_edge(mut self, edge: f32) -> Page {
        self.lift = Lift::Edge(edge);
        self
    }

    /// There is nowhere to go back to: no finger lifts it, it has no way
    /// back, and it comes up in its place.
    pub fn stays(mut self) -> Page {
        self.lift = Lift::Never;
        self
    }

    /// The head lies over the body, which has the whole page (a picture):
    /// `shown` is how much of the head is there, from 1 to 0, where it takes
    /// no finger either.
    pub fn over(mut self, shown: f32) -> Page {
        self.over = Some(shown);
        self
    }

    pub fn render(self, body: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let Page {
            id,
            name,
            label,
            back,
            act,
            paper,
            lift,
            over,
        } = self;
        let width = f32::from(window.viewport_size().width);
        let state = window.use_keyed_state(crate::style::child_id(&id, "moving"), cx, |_, _| {
            Moving::coming(width, theme.reduce_motion)
        });
        let now = anim::now();
        let (x, moves) = {
            let s = state.read(cx);
            (s.x.value(now), !s.x.settled(now))
        };
        anim::keep_going(moves, window);
        let stays = lift == Lift::Never;
        let (x, shown) = if stays {
            (0.0, 1.0 - x / width.max(1.0))
        } else {
            (x.round(), 1.0)
        };
        let page = id.to_string();
        let way_back = (!stays).then(|| {
            let id = crate::style::child_id(&id, "back");
            let button = id.to_string();
            let (state, back) = (state.downgrade(), back.clone());
            div().debug_selector(move || button).flex_none().child(
                IconButton::new(id, Icon::ArrowBack)
                    .label(label)
                    .on_click(move |_, window, cx| leave(&state, &back, window, cx)),
            )
        });
        let ground = if paper { p.page } else { p.desk };
        let head = div()
            .relative()
            .flex_none()
            .pt(px(head(cx)))
            .px(px(PAGE_HEAD_INSET))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .children(way_back)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_role(Role::Structure)
                    .weight(weight::BOLD)
                    .type_px(20.0, 28.0)
                    .text_color(p.ink(1).solid())
                    .child(name),
            )
            .children(act.map(|act| div().flex_none().child(act)))
            .child(fixed());
        let page = paper::flat_surface(
            ground,
            div()
                .id(id)
                .debug_selector(move || page)
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(x))
                .right(px(-x))
                .when(shown < 1.0, |el| el.opacity(shown))
                .when(x > 0.0, |el| {
                    el.shadow(vec![
                        BoxShadow {
                            color: p.shadow_ink.alpha(PAGE_SHADE),
                            offset: point(px(-2.0), px(0.0)),
                            blur_radius: px(22.0),
                            spread_radius: px(0.0),
                            inset: false,
                        },
                        BoxShadow {
                            color: p.local_hairline(),
                            offset: point(px(-surface::HAIRLINE), px(0.0)),
                            blur_radius: px(0.0),
                            spread_radius: px(0.0),
                            inset: false,
                        },
                    ])
                })
                .map(|el| match over {
                    None => el
                        .flex()
                        .flex_col()
                        .child(head)
                        .child(div().flex_1().min_h_0().child(body)),
                    Some(shown) => {
                        el.child(div().absolute().inset_0().child(body))
                            .when(shown > 0.0, |el| {
                                // The head is read over whatever has moved
                                // under it: the ground lies under all of it
                                // and only fades out below it.
                                el.child(
                                    head.absolute()
                                        .top_0()
                                        .left_0()
                                        .right_0()
                                        .bg(ground.solid())
                                        .child(
                                            div()
                                                .absolute()
                                                .top_full()
                                                .left_0()
                                                .right_0()
                                                .h(px(PAGE_HEAD_FADE))
                                                .bg(gpui::linear_gradient(
                                                    180.0,
                                                    gpui::linear_color_stop(ground.solid(), 0.0),
                                                    gpui::linear_color_stop(ground.alpha(0.0), 1.0),
                                                )),
                                        )
                                        .opacity(shown),
                                )
                            })
                    }
                }),
        );
        div()
            .absolute()
            .inset_0()
            // Nothing under a page takes the finger, not even where the page
            // has moved aside.
            .occlude()
            .child(Come(|lies| lies.page.set(true)))
            .child(page)
            .when(!stays, |el| {
                let (state, back) = (state.downgrade(), back.clone());
                el.child(closes_on_back(move |window, cx| {
                    leave(&state, &back, window, cx)
                }))
            })
            .child(taken_along(lift, state.downgrade(), back))
            .into_any_element()
    }
}

/// Whether `bounds` hold a finger at `at`.
pub fn holds(bounds: Option<Bounds<Pixels>>, at: gpui::Point<Pixels>) -> bool {
    bounds.is_some_and(|b| b.contains(&at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn a_finger_on_what_still_slides_knows_how_fast_it_went() {
        let mut coast = Coast::default();
        let mut now = Instant::now();
        let mut slides = |coast: &mut Coast, step: f32| {
            coast.turn(TouchPhase::Started);
            coast.turn(TouchPhase::Ended);
            assert!(coast.on && !coast.was_below(f32::MAX), "just let go");
            for _ in 0..12 {
                now += Duration::from_millis(16);
                coast.hear(step, now);
            }
            // The finger comes down.
            coast.turn(TouchPhase::Ended);
            coast.turn(TouchPhase::Started);
            assert!(!coast.on);
        };
        slides(&mut coast, 8.0);
        assert!(!coast.was_below(AS_AT_REST) && !coast.was_below(450.0) && coast.was_below(550.0));
        slides(&mut coast, 1.0);
        assert!(coast.was_below(AS_AT_REST), "62 px a second");
        coast.turn(TouchPhase::Ended);
        assert!(!coast.was_below(f32::MAX), "its own pan is over");
    }

    #[test]
    fn what_is_carried_near_an_edge_scrolls_that_way_the_nearer_the_faster() {
        let list = Bounds::new(point(px(0.0), px(100.0)), size(px(300.0), px(600.0)));
        let at = |y: f32| carry_step(list, point(px(150.0), px(y)));
        // Toward the top: what is above comes down.
        assert!(at(110.0) > at(140.0) && at(140.0) > 0.0);
        assert!(at(690.0) < at(660.0) && at(660.0) < 0.0);
        assert_eq!(at(400.0), 0.0);
        assert_eq!(at(101.0) + at(699.0), 0.0);
        // Off the list it is not the list's.
        assert_eq!((at(90.0), at(710.0)), (0.0, 0.0));
        assert!(at(100.0) <= CARRY_STEP);
    }
}
