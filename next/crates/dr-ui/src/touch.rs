//! What a finger needs that a pointer does not (the phone shell).
//!
//! [`set_phone`] turns the phone's drawing on for the whole app: every view
//! then reads [`Density::Touch`] from its theme ([`Theme::touch`]) and draws
//! rows and buttons a finger can hit. Three things of the phone's belong to
//! no one view and live here:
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

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, Bounds, DispatchPhase, ElementId, Global, HitboxBehavior, InteractiveElement,
    IntoElement, LongPressEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent,
    StatefulInteractiveElement as _, Styled, TouchDragEvent, TouchEvent, TouchId, TouchPhase,
    Window, canvas, div, point, px,
};

use crate::{
    Theme,
    components::{
        menu::{float_shadow, slab_edge},
        overlay::{self, Layer, Place},
    },
    glass::{self, Ground},
    theme::ThemeSettings,
};

/// How far a card at the foot stands from the window's sides.
pub const SHEET_INSET: f32 = 8.0;
/// Its corners.
pub const SHEET_RADIUS: f32 = 18.0;
/// The room kept between a card and the window's top.
const SHEET_TOP: f32 = 64.0;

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

/// Whether the app is drawn for a phone.
pub fn is_phone(cx: &App) -> bool {
    cx.try_global::<ThemeSettings>().is_some_and(|s| s.phone)
}

/// What of the window the page keeps clear of: the status bar at its head,
/// the shell's foot row (or the keyboard) at its foot. Written by the shell
/// as it draws.
#[derive(Clone, Copy, Default, PartialEq)]
struct Room {
    head: f32,
    foot: f32,
    edge: f32,
}

impl Global for Room {}

/// `foot` is what lies over the page's foot, `edge` what of it is the
/// system's own: the home indicator's room, or the keyboard.
pub fn set_room(head: f32, foot: f32, edge: f32, cx: &mut App) {
    let room = Room { head, foot, edge };
    if cx.try_global::<Room>() != Some(&room) {
        cx.set_global(room);
    }
}

/// The room at the window's head (0 off a phone).
pub fn head(cx: &App) -> f32 {
    cx.try_global::<Room>().map_or(0.0, |r| r.head)
}

/// The room at the window's foot (0 off a phone).
pub fn foot(cx: &App) -> f32 {
    cx.try_global::<Room>().map_or(0.0, |r| r.foot)
}

/// The system's own room at the window's foot, for what covers the shell's
/// foot row as well (a dialog).
pub fn edge(cx: &App) -> f32 {
    cx.try_global::<Room>().map_or(0.0, |r| r.edge)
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

/// Laid once in the window's root on a phone: a lifted finger is nowhere.
/// GPUI leaves its pointer where the last tap was, and what comes to lie
/// there (a row of the card that tap opened) would look hovered.
pub fn lifts() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, _, window, cx| {
            if !is_phone(cx) {
                return;
            }
            window.on_mouse_event(|_: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && window.last_input_was_touch() {
                    hand_on(nowhere(), window, cx);
                }
            });
        },
    )
    .absolute()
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
const CARRY_TICK: Duration = Duration::from_millis(16);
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
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        |_, hitbox, window, cx| {
            if !is_phone(cx) {
                return;
            }
            window.on_mouse_event(move |e: &LongPressEvent, phase, window, cx| {
                match (phase, e.phase) {
                    (DispatchPhase::Bubble, TouchPhase::Started) => {
                        if !hitbox.is_hovered(window) {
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

/// How far a thing carried at `at` scrolls `bounds` at a time: the nearer
/// the edge the further, nothing away from it.
fn carry_step(bounds: Bounds<Pixels>, at: Point<Pixels>) -> f32 {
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

/// One card across the window's foot, above the foot row ([`foot`]), over a
/// clear veil: a press off the card runs `close`. A card taller than the
/// window scrolls.
pub fn sheet(
    id: impl Into<ElementId>,
    content: impl IntoElement,
    close: Close,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let id: ElementId = id.into();
    let viewport = window.viewport_size();
    let foot = foot(cx) + 4.0;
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
                    .on_click(move |_, window, cx| close(window, cx)),
            )
            .child(surface),
    )
    .into_any_element()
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
