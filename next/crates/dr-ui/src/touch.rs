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
//! - **A page over the window** ([`Page`]), which a finger takes off again.

mod moving;

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, BoxShadow, DispatchPhase, Element, ElementId, Empty, Global,
    GlobalElementId, HitboxBehavior, InspectorElementId, InteractiveElement, IntoElement, LayoutId,
    LongPressEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    Pixels, PlatformInput, RenderOnce, ScrollDelta, ScrollEvent, ScrollSource, SharedString,
    StatefulInteractiveElement as _, Styled, TouchEvent, TouchId, TouchPhase, Window, canvas, div,
    point, prelude::FluentBuilder as _, px,
};
use moving::{Lift, Moving, leave, taken_along};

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

/// How much of what moves under it a head that lies over its page's body
/// covers, and how far below it the ground fades out.
const PAGE_HEAD_GROUND: f32 = 0.96;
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

/// The room at the window's head (0 off a phone).
pub fn head(cx: &App) -> f32 {
    cx.try_global::<Room>().map_or(0.0, |r| r.head)
}

/// The room at the window's foot (0 off a phone): the shell's foot row, or,
/// for what is on a [`Page`], [`edge`], since the page covers the row.
pub fn foot(cx: &App) -> f32 {
    cx.try_global::<Room>()
        .map_or(0.0, |r| if r.over_the_row() { r.edge } else { r.foot })
}

/// The system's own room at the window's foot, for what covers the shell's
/// foot row as well (a dialog).
pub fn edge(cx: &App) -> f32 {
    cx.try_global::<Room>().map_or(0.0, |r| r.edge)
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
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        |_, hitbox, window, cx| {
            if !is_phone(cx) {
                return;
            }
            let caught = cx.default_global::<Caught>().0.clone();
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, _| {
                // The catching touch starts its pan at once, unmoved.
                if phase == DispatchPhase::Capture
                    && e.touch_phase == TouchPhase::Started
                    && e.source == ScrollSource::Touch
                    && pan_delta(e) == gpui::Point::default()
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
            let caught = cx.default_global::<Caught>().0.clone();
            let sideways = cx.default_global::<Sideways>().0.clone();
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                // Nothing said of the last pan is taken for this one's.
                if e.touch_phase == TouchPhase::Started {
                    sideways.set(false);
                }
                let Some((at, moved)) = caught.get() else {
                    return;
                };
                let d = pan_delta(e);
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
            window.on_mouse_event(|_: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && window.last_input_was_touch() {
                    window.defer(cx, |window, cx| {
                        let away = MouseMoveEvent {
                            position: gpui::point(px(-1.0), px(-1.0)),
                            ..Default::default()
                        };
                        window.dispatch_event(PlatformInput::MouseMove(away), cx);
                    });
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
        .child(listens)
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

/// How a card closes.
pub type Close = Rc<dyn Fn(&mut Window, &mut App)>;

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
        let foot = cx.try_global::<Room>().map_or(0.0, |r| {
            if r.lies.page.get() && !r.lies.workspace.get() {
                r.edge
            } else {
                r.foot
            }
        });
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
/// further.
fn begun_elsewhere(ours: Rc<Cell<bool>>) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let tapped = ours.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                if e.click_count <= 1 {
                    tapped.set(hitbox.is_hovered(window));
                } else if !tapped.get() {
                    cx.stop_propagation();
                }
            });
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && e.click_count > 1 && !ours.get() {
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
            .child(begun_elsewhere(ours)),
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
                                        .bg(ground.alpha(PAGE_HEAD_GROUND))
                                        .child(
                                            div()
                                                .absolute()
                                                .top_full()
                                                .left_0()
                                                .right_0()
                                                .h(px(PAGE_HEAD_FADE))
                                                .bg(gpui::linear_gradient(
                                                    180.0,
                                                    gpui::linear_color_stop(
                                                        ground.alpha(PAGE_HEAD_GROUND),
                                                        0.0,
                                                    ),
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
            .child(taken_along(lift, state.downgrade(), back))
            .into_any_element()
    }
}

/// Whether `bounds` hold a finger at `at`.
pub fn holds(bounds: Option<Bounds<Pixels>>, at: gpui::Point<Pixels>) -> bool {
    bounds.is_some_and(|b| b.contains(&at))
}
