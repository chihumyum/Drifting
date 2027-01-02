//! The workspace on a phone (`docs/rust-rewrite/phone.md`): the same
//! [`Workspace`], drawn for one hand and one paper.
//!
//! - **One paper** fills the window. A sideways pan pushes it aside and
//!   shows the panel under it (the left column from the left, the right one
//!   from the right), 52 px of paper left in the window; a further pan fills
//!   the window with the panel (铺满), a pan back undoes one step.
//! - **The foot row** is where the hand is: the moons at its ends, the open
//!   papers' pills between them, a new page. A pan up from its rounds lifts
//!   the timeline over the paper's lower half, then over the window; so does
//!   the round at the paper's lower right. The pills pulled up spread the
//!   papers out ([`spread`]).
//! - What the desktop opens beside a thing opens as one card across the
//!   window's foot ([`dr_ui::touch::sheet`]).
//!
//! Which panel is open, filled or put away is the desktop's own state
//! (`left.open`, `right.open`, `fill`, `bottom.layout`), changed through the
//! desktop's own ways, so every view hears of it as it always did; what is
//! only the phone's (where the paper is now, the pan under the finger, the
//! card that is open) is [`Phone`]. The rules of where a pan leads are
//! [`stand`]'s.

mod cards;
mod foot;
mod fore_edge;
mod nudge;
mod projects;
mod spread;
pub mod stand;
mod ways;

use dr_ui::{
    Theme,
    anim::{self, Tween},
    components::{PILL_COVER, overlay},
    glass::{self, Ground},
    tokens::{Palette, Rgb, motion, surface},
    touch,
};
use gpui::{
    AnyElement, App, Context, DispatchPhase, Focusable as _, HitboxBehavior,
    InteractiveElement as _, IntoElement, MouseDownEvent, ParentElement as _, Pixels, Point,
    ScrollDelta, ScrollEvent, ScrollHandle, ScrollSource, StatefulInteractiveElement as _,
    Styled as _, Task, TouchDragEvent, TouchPhase, Window, canvas, div, linear_color_stop,
    linear_gradient, prelude::FluentBuilder as _, px,
};

use super::fill::FillPlace;
use super::sidebar::{self, LeftTab, RightTab, Side};
use super::{Workspace, stage};
use crate::nav::{Page, Target};
pub(super) use stand::Stand;

pub(super) use projects::{ProjectsPush, pushes_projects};
pub use ways::{CLOSE_FOOT, TITLE_CLEAR};

/// The switch that draws the app for a phone on a computer (development).
pub const PHONE_ENV: &str = "DRIFTING_PHONE";
/// The window a phone's drawing opens in on a computer.
pub const WINDOW: (f32, f32) = (393.0, 852.0);
/// The room a phone's own window keeps at its top and foot, for a window on
/// a computer to stand in for one.
const STAND_IN_INSETS: (f32, f32) = (47.0, 34.0);

/// The foot row's height, without the home indicator's room under it.
pub const FOOT_ROW: f32 = 52.0;
/// The shell's round buttons, all of one size wherever they stand (the foot
/// row's, the paper's corners): how far from the window's sides, and how far
/// from each other. One over another is right over it.
const ROUND: f32 = 44.0;
const ROUND_SIDE: f32 = 10.0;
const ROUND_APART: f32 = 8.0;
/// The timeline's round top corners, lying over the paper's foot.
const FOOT_RADIUS: f32 = 14.0;
/// How far a page fades out under the system's line at the top.
const CLOCK_FADE: f32 = 12.0;
/// The strip at the timeline's top a finger takes it by.
const GRAB: f32 = 22.0;

/// Built for a system that runs on phones alone, where the keyboard and the
/// room around the window are the system's to say.
const ON_A_PHONE: bool = cfg!(any(target_os = "ios", target_os = "android"));

/// Android says how high the keyboard is on every frame of its way. iOS says
/// at once where it will be, and the way there is ours to go.
const KEYBOARD_TOLD_AS_IT_GOES: bool = cfg!(target_os = "android");

/// Whether this program draws for a phone: always on iOS and Android, and on
/// a computer when [`PHONE_ENV`] asks.
pub fn wanted() -> bool {
    ON_A_PHONE || std::env::var(PHONE_ENV).is_ok_and(|v| v == "1")
}

/// The system's Back (Android's): one step out of whatever is on top. A card
/// or a page closes first, then what Esc closes, then what lies over the
/// paper, words held selected on it are let go, a page a name led to gives
/// way to the one the name was in, and the 「新建」 page to the one it was
/// opened over. False when the paper stands alone:
/// there is nothing of the app's left to close.
pub fn back(ws: &gpui::Entity<Workspace>, window: &mut Window, cx: &mut App) -> bool {
    dr_ui::touch::back(window, cx)
        || ws.update(cx, |ws, cx| {
            if ws.dismiss(window, cx) {
                return true;
            }
            let covered = ws.stand(cx) != Stand::Paper;
            if covered {
                ws.stand_at(Stand::Paper, window, cx);
            }
            covered || ws.let_words_go(cx) || ws.back_along_name(cx) || ws.leave_new(cx)
        })
}

/// The room the window keeps clear: the status bar's at the top, the home
/// indicator's (or the keyboard's) at the foot.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    pub top: f32,
    pub foot: f32,
    pub keyboard: f32,
}

/// How high the keyboard stands over the foot of a window on a computer,
/// which has none of its own (tests).
pub struct StandInKeyboard(pub f32);
impl gpui::Global for StandInKeyboard {}

pub fn room(window: &Window, cx: &App) -> Room {
    let insets = window.insets();
    let (top, foot) = (
        f32::from(insets.safe_area.top),
        f32::from(insets.safe_area.bottom),
    );
    if !ON_A_PHONE && top == 0.0 && foot == 0.0 {
        return Room {
            top: STAND_IN_INSETS.0,
            foot: STAND_IN_INSETS.1,
            keyboard: cx.try_global::<StandInKeyboard>().map_or(0.0, |k| k.0),
        };
    }
    Room {
        top,
        foot,
        keyboard: f32::from(insets.ime.bottom),
    }
}

/// A page over the whole window, without the foot row (All Projects).
pub(super) fn whole_window(ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let room = ws.phone_room(window, cx);
    let foot = room.foot.max(room.keyboard);
    touch::set_room(room.top, foot, foot, cx);
    let now = ws.phone.rise(room, window, cx);
    let behind = foot - room.foot.max(now);
    touch::set_behind(behind, behind, cx);
}

impl Room {
    /// The foot row's whole height: the row, and what of the home
    /// indicator's room the row does not already clear.
    pub fn foot_height(self) -> f32 {
        FOOT_ROW + (self.foot - 14.0).max(8.0)
    }

    /// How far over the window's foot the row for writing reaches, on the
    /// keyboard or at the foot.
    pub fn writing_row_top(self) -> f32 {
        super::phone_keys::top(self.foot, self.keyboard)
    }
}

/// A pan the shell has taken (or may yet).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pan {
    /// It has no direction yet (a trackpad's first steps).
    Waiting { at: Point<Pixels> },
    /// Pushing the paper aside.
    Paper,
    /// From the foot row's rounds or the timeline's top edge.
    Foot,
    /// Up from the pills: the papers spread out.
    Spread,
    /// Down over them, spread out: they go back together.
    Gather,
    /// Over the pills, with nothing open and all of them in the row.
    Pills,
    /// Someone else's (a scroll, a timeline's lanes).
    Elsewhere,
}

#[derive(Clone, Copy, Debug)]
struct Panning {
    kind: Pan,
    moved: (f32, f32),
}

/// What only the phone keeps.
pub struct Phone {
    /// The workspace is drawn for a phone.
    pub on: bool,
    /// How far right of its place the paper is, px.
    paper: Tween,
    /// Where the timeline's top is, as a share of the window's height.
    foot: Tween,
    pan: Option<Panning>,
    /// What is left of a pan the shell took: the fling after the finger went.
    coasting: bool,
    /// A finger is moving something.
    finger: bool,
    card: Option<cards::Card>,
    ways: ways::Ways,
    fore_edge: fore_edge::ForeEdge,
    /// The finger on the fore-edge has not moved yet: soon it rests there.
    fore_edge_rest: Option<Task<()>>,
    /// The row of open papers, and the one it was last brought to.
    pills: foot::Pills,
    /// Where the formats of the row over the keyboard are scrolled to.
    pub(super) formats: ScrollHandle,
    /// Them spread out on the desk.
    spread: spread::Spread,
    /// What the first book opened shows of the panels ([`nudge`]).
    pub(super) nudge: nudge::Nudge,
    /// A page was opened: the panel over the paper goes at the next frame.
    show_paper: bool,
    /// The room the window keeps clear, as last drawn.
    room: Room,
    /// What the panels keep clear of at their foot, on its way with the
    /// keyboard.
    lift: Tween,
    /// How high the keyboard is on its way to where it will be: the row on it
    /// is carried up by it.
    risen: Tween,
    /// The keyboard went: what was written in lets go, unless it comes back.
    keyboard_gone: Option<Task<()>>,
    /// How far the search's bar is spread over the left panel's head, 0 to 1.
    search: Tween,
    /// How far over the paper's own foot what stands there does: over the
    /// foot row, or on the timeline's top edge.
    pub(super) foot_up: f32,
    /// How far over the window's foot the keyboard's row reaches, while it
    /// is drawn: a notice stands over it.
    pub(super) keys_top: Option<f32>,
}

impl Phone {
    pub fn new(on: bool) -> Phone {
        Phone {
            on,
            paper: Tween::still(0.0),
            foot: Tween::still(1.0),
            pan: None,
            coasting: false,
            finger: false,
            card: None,
            ways: ways::Ways::default(),
            fore_edge: fore_edge::ForeEdge::default(),
            fore_edge_rest: None,
            pills: foot::Pills::default(),
            formats: ScrollHandle::new(),
            spread: spread::Spread::default(),
            nudge: nudge::Nudge::default(),
            show_paper: false,
            room: Room::default(),
            lift: Tween::still(0.0),
            risen: Tween::still(0.0),
            keyboard_gone: None,
            search: Tween::still(0.0),
            foot_up: 0.0,
            keys_top: None,
        }
    }

    /// How far the search's bar is spread over the left panel's head.
    pub(super) fn searching(&self) -> f32 {
        self.search.value(anim::now())
    }

    /// Brings the keyboard's height on its way to where the system said it
    /// will be, which takes it a moment. How high it is now.
    fn rise(&mut self, room: Room, window: &mut Window, cx: &App) -> f32 {
        let (now, still) = (anim::now(), Theme::of(window, cx).reduce_motion);
        let at_once = still || KEYBOARD_TOLD_AS_IT_GOES;
        self.risen
            .retarget_motion(room.keyboard, now, motion::KEYBOARD, at_once);
        anim::keep_going(!self.risen.settled(now), window);
        self.risen.value(now).round()
    }

    /// Where the row over the keyboard stands now: on the keyboard, as far
    /// as that is up.
    pub(super) fn row_bottom(&self, foot: f32) -> f32 {
        let up = self.risen.value(anim::now()).round();
        super::phone_keys::row_bottom(foot, up).max(super::phone_keys::row_bottom(foot, 0.0))
    }

    /// Whether one of the shell's cards is up from the foot.
    pub(super) fn card_up(&self) -> bool {
        self.card.is_some()
    }

    /// How far right of its place the paper is now.
    pub fn paper_x(&self) -> f32 {
        self.paper.value(anim::now())
    }

    /// Where the timeline's top is now, as a share of the window's height.
    pub fn foot_top(&self) -> f32 {
        self.foot.value(anim::now())
    }
}

impl Workspace {
    /// Whether the workspace is drawn for a phone.
    pub fn is_phone(&self) -> bool {
        self.phone.on
    }

    /// The room to draw in now; a keyboard that came or went since the last
    /// frame is seen here.
    fn phone_room(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Room {
        let room = room(window, cx);
        let before = std::mem::replace(&mut self.phone.room, room);
        if room.keyboard > 0.0 {
            self.phone.keyboard_gone = None;
        } else if before.keyboard > 0.0 {
            touch::write_at_head(false, cx);
            // What it is for moves.
            dr_ui::text_menu::hide(cx);
            self.phone.keyboard_gone = Some(super::phone_keys::keyboard_gone(window, cx));
        }
        room
    }

    /// Whether the keyboard is on screen, as last drawn.
    pub(super) fn keyboard_up(&self) -> bool {
        self.phone.room.keyboard > 0.0
    }

    /// What lies over the phone's paper now.
    pub fn stand(&self, cx: &App) -> Stand {
        match self.filled() {
            Some(FillPlace::Left) => return Stand::SideFull(Side::Left),
            Some(FillPlace::Right) => return Stand::SideFull(Side::Right),
            Some(FillPlace::Bottom) => return Stand::FootFull,
            None => {}
        }
        if self.left.open {
            Stand::Side(Side::Left)
        } else if self.right.open {
            Stand::Side(Side::Right)
        } else if self.bottom_open(cx) {
            Stand::Foot
        } else {
            Stand::Paper
        }
    }

    /// Whether the panels at the sides can fill the window (a page's own
    /// columns do not).
    pub(super) fn phone_fills(&self) -> bool {
        !self.page_panels_shown()
    }

    fn stand_fills(&self, stand: Stand) -> bool {
        stand.side().is_none() || self.phone_fills()
    }

    /// Brings the workspace to `to`, one thing over the paper at a time.
    pub fn stand_at(&mut self, to: Stand, window: &mut Window, cx: &mut Context<Self>) {
        self.phone.spread.open = false;
        if self.stand(cx) == to {
            cx.notify();
            return;
        }
        self.phone.card = None;
        // What is over the paper goes first, unless it is what stays.
        if self.left.open && to.side() != Some(Side::Left) {
            self.click_crescent(Side::Left, window, cx);
        }
        if self.right.open && to.side() != Some(Side::Right) {
            self.click_crescent(Side::Right, window, cx);
        }
        let foot = matches!(to, Stand::Foot | Stand::FootFull);
        if foot == self.bottom.layout.timeline_hidden {
            self.toggle_timeline(cx);
        }
        match to {
            Stand::Paper => {}
            Stand::Side(side) => {
                let open = match side {
                    Side::Left => self.left.open,
                    Side::Right => self.right.open,
                };
                if open {
                    self.exit_fill(window, cx);
                } else {
                    self.click_crescent(side, window, cx);
                }
            }
            Stand::SideFull(Side::Left) => {
                self.enter_fill(FillPlace::Left, window, cx);
            }
            Stand::SideFull(Side::Right) => {
                self.enter_fill(FillPlace::Right, window, cx);
            }
            Stand::Foot => {
                self.exit_fill(window, cx);
            }
            Stand::FootFull => {
                self.enter_fill(FillPlace::Bottom, window, cx);
            }
        }
        cx.notify();
    }

    /// On a phone, whatever hides the paper goes: a page was opened, or a
    /// panel sent the author to a place in the one in front. A timeline half
    /// up stays, with the paper over it.
    pub fn show_paper(&mut self) {
        self.phone.show_paper = self.phone.on;
    }

    /// A book's saved layout was read: a phone starts on its paper.
    pub(super) fn phone_restored(&mut self) {
        if !self.phone.on {
            return;
        }
        self.left.set_open(false, true);
        self.right.set_open(false, true);
        self.bottom.layout.timeline_hidden = true;
        self.phone.paper = Tween::still(0.0);
        self.phone.foot = Tween::still(1.0);
        self.phone.card = None;
        self.phone.pills = foot::Pills::default();
        self.phone.spread = spread::Spread::default();
    }

    /// The panels' widths in a phone's window: all of it but the paper's
    /// strip, one half each.
    pub(super) fn fit_phone(&mut self, window_w: f32) {
        let width = (window_w - stand::STRIP).max(200.0);
        self.left.drawn = width;
        self.right.drawn = width;
        self.left.panes.resize(false, &LeftTab::ORDER);
        self.right.panes.resize(false, &RightTab::ORDER);
    }

    /// The width a side panel is laid out at and how much of it shows.
    pub(super) fn phone_side_widths(&self, side: Side, window_w: f32) -> (f32, f32) {
        let x = self.phone.paper_x();
        let shown = match side {
            Side::Left => x.max(0.0),
            Side::Right => (-x).max(0.0),
        };
        let half = (window_w - stand::STRIP).max(200.0);
        (shown.max(half).round(), shown.round())
    }

    /// The papers do not take the finger: something is over them, or the
    /// author is writing.
    fn phone_held(&self, window: &Window, cx: &App) -> bool {
        self.covered()
            || self.immersive
            || self.projects_open
            || self.phone.card.is_some()
            || self.phone.spread.open
            || self.corner_menu.is_some()
            || self.notifications_open
            || self.account_open
            || self.phone_writing(window, cx)
    }

    /// The keyboard is up over a page's text, or a comment.
    pub(super) fn phone_writing(&self, window: &Window, cx: &App) -> bool {
        self.keyboard_up()
            || (!ON_A_PHONE
                && (self.text_focused(window, cx)
                    || dr_editor::assist::phone::comment_written(window, cx).is_some()))
            || self.phone_selecting(cx)
    }

    /// A pan anywhere in the window, before whatever lies under it hears of
    /// it (capture); `covered` when something over the workspace was under
    /// the finger. Whether the shell took it.
    fn phone_pan(
        &mut self,
        e: &ScrollEvent,
        covered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // A wheel's notches push nothing, but read on as a finger does.
        if matches!(e.delta, ScrollDelta::Lines(_)) {
            self.phone.ways.around.let_go();
            return false;
        }
        // What it goes on by itself after is no finger's.
        match e.touch_phase {
            TouchPhase::Started => self.phone.finger = true,
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.phone.finger = false;
                // What it left on its way goes on, also where nothing else
                // is drawn for the finger going.
                if self.phone.ways.around.on_its_way() {
                    cx.notify();
                }
            }
            _ => {}
        }
        let d = touch::pan_delta(e);
        let d = (f32::from(d.x), f32::from(d.y));
        let theirs = e.touch_phase == TouchPhase::Started && touch::take_sideways(cx);
        match e.touch_phase {
            TouchPhase::Started => {
                self.phone.coasting = false;
                let kind = if theirs && !self.at_foot(e.position, window) {
                    Pan::Elsewhere
                } else {
                    Pan::Waiting { at: e.position }
                };
                let held = if self.phone.spread.open {
                    self.covered() || !self.phone.spread.gathers(e.position)
                } else {
                    self.phone_held(window, cx)
                };
                self.phone.pan = (!covered && !held).then_some(Panning {
                    kind,
                    moved: (0.0, 0.0),
                });
            }
            _ if self.phone.coasting => return true,
            _ => {}
        }
        let Some(mut pan) = self.phone.pan else {
            return false;
        };
        pan.moved.0 += d.0;
        pan.moved.1 += d.1;
        if let Pan::Waiting { at } = pan.kind {
            let slop = if matches!(e.source, ScrollSource::Touch) {
                0.0
            } else {
                stand::SLOP
            };
            if pan.moved.0.hypot(pan.moved.1) > slop {
                pan.kind = self.pan_kind(at, pan.moved, window, cx);
                if pan.kind == Pan::Paper {
                    pan.moved.0 += self.take_nudged();
                }
            }
        }
        let taken = !matches!(pan.kind, Pan::Waiting { .. } | Pan::Elsewhere);
        match e.touch_phase {
            TouchPhase::Ended => {
                self.phone.pan = None;
                if taken {
                    self.phone.coasting = true;
                    self.pan_ended(pan, window, cx);
                    if matches!(e.source, ScrollSource::Touch) {
                        touch::stop_coasting(window, cx);
                    }
                }
                return taken;
            }
            // The system took the finger: everything goes back.
            TouchPhase::Cancelled => {
                self.phone.pan = None;
                if taken {
                    pan.moved = (0.0, 0.0);
                    self.pan_ended(pan, window, cx);
                }
                return taken;
            }
            _ => {}
        }
        self.phone.pan = Some(pan);
        if taken {
            self.pan_moved(pan, window, cx);
        }
        taken
    }

    /// Whether `at` is on the foot row.
    fn on_row(&self, at: Point<Pixels>, window: &Window) -> bool {
        let h = f32::from(window.viewport_size().height);
        f32::from(at.y) >= h - self.row_height()
    }

    /// Whether `at` is on the foot row, or on the open timeline's top edge.
    fn at_foot(&self, at: Point<Pixels>, window: &Window) -> bool {
        let h = f32::from(window.viewport_size().height);
        let y = f32::from(at.y);
        let row = self.on_row(at, window);
        let top = self.phone.foot_top() * h + self.foot_head();
        row || (self.phone.foot_top() < 0.99 && y >= top - 10.0 && y <= top + GRAB + 24.0)
    }

    /// The room the filled timeline keeps at its top (the status bar's),
    /// growing as it fills.
    fn foot_head(&self) -> f32 {
        let t = 1.0 - (self.phone.foot_top() / stand::PAPER_SHARE).clamp(0.0, 1.0);
        self.phone.room.top * t
    }

    fn pan_kind(&self, at: Point<Pixels>, moved: (f32, f32), window: &Window, cx: &App) -> Pan {
        if self.phone.spread.open {
            return if moved.1 > moved.0.abs() {
                Pan::Gather
            } else {
                Pan::Elsewhere
            };
        }
        let stand = self.stand(cx);
        let foot = self.at_foot(at, window);
        let pills = self.on_row(at, window) && self.on_pills(at, stand, window);
        if moved.0.abs() > moved.1.abs() {
            if pills {
                // More of them than the row holds: it slides along. Never
                // what is over the paper (the author, 2026-12-27:
                // 「药丸行的左右横滑不应该穿透到左右栏里面」).
                let whole = self.phone.ways.around.there() >= 0.5;
                if stand == Stand::Paper && !(whole && self.phone.pills.slide()) {
                    Pan::Pills
                } else {
                    Pan::Elsewhere
                }
            } else if matches!(stand, Stand::Foot | Stand::FootFull) {
                Pan::Elsewhere
            } else {
                Pan::Paper
            }
        } else if pills && moved.1 < 0.0 {
            Pan::Spread
        } else if foot {
            Pan::Foot
        } else {
            Pan::Elsewhere
        }
    }

    fn pan_moved(&mut self, pan: Panning, window: &Window, cx: &mut Context<Self>) {
        let stand = self.stand(cx);
        let size = window.viewport_size();
        match pan.kind {
            Pan::Paper => {
                let w = f32::from(size.width);
                let fills = self.stand_fills(stand);
                self.phone.paper = Tween::still(stand.follow_x(pan.moved.0, w, fills));
            }
            Pan::Foot if stand.side().is_none() && self.has_bottom_view(cx) => {
                self.phone.foot = Tween::still(stand.follow_y(pan.moved.1, f32::from(size.height)));
            }
            Pan::Spread => self.phone.spread.pulled(-pan.moved.1),
            Pan::Gather => self.phone.spread.pushed(pan.moved.1),
            _ => {}
        }
        cx.notify();
    }

    fn pan_ended(&mut self, pan: Panning, window: &mut Window, cx: &mut Context<Self>) {
        let stand = self.stand(cx);
        let fills = self.stand_fills(stand);
        match pan.kind {
            Pan::Paper => self.stand_at(stand.after_x(pan.moved.0, fills), window, cx),
            Pan::Foot => {
                let to = stand.after_y(pan.moved.1, fills);
                if !matches!(to, Stand::Foot | Stand::FootFull) || self.has_bottom_view(cx) {
                    self.stand_at(to, window, cx);
                }
            }
            Pan::Spread => self.spread_papers(pan.moved.1 < -stand::NUDGE, cx),
            Pan::Gather => self.spread_papers(pan.moved.1 <= stand::NUDGE, cx),
            Pan::Pills => {
                let papers = self.papers().len();
                // The 「新建」 page stands after the last.
                let front = self.front_paper().unwrap_or(papers);
                if let Some(to) = stand::paper_beside(front, papers, pan.moved.0) {
                    self.bring_paper(to, window, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// A page's own text has the keyboard.
    fn text_focused(&self, window: &Window, cx: &App) -> bool {
        self.all_prose(cx)
            .iter()
            .any(|p| p.focus_handle(cx).is_focused(window))
    }

    /// The page in front has the keyboard: its text, or a field of it.
    fn page_focused(&self, window: &Window, cx: &App) -> bool {
        window
            .focused(cx)
            .is_some_and(|handle| self.front_page_holds(&handle, window, cx))
    }

    /// A finger moves over what is written with the keyboard up. GPUI puts
    /// the keyboard away under one that goes down, as a list in a chat does;
    /// here the author is only reading back, and goes on writing (the author,
    /// 2026-12-26: 「向上滚动会自动把键盘收起来，这个不太合理吧」). Asked for
    /// again in the same touch, it never moves.
    fn keep_keyboard(&self, window: &Window, cx: &App) {
        if self.keeps_keyboard(window, cx) {
            window.request_virtual_keyboard();
        }
    }

    /// Whether the keyboard is up for what is written on the page in front
    /// (its text, a comment on it), and stays while that is moved about. A
    /// field of a list or a search lets it go.
    pub fn keeps_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.keyboard_up()
            && (self.page_focused(window, cx)
                || dr_editor::assist::phone::comment_written(window, cx).is_some())
    }

    fn has_bottom_view(&self, cx: &App) -> bool {
        !self.book_id.is_empty() && crate::pages::has_bottom_panel_for(&self.book, cx)
    }
}

/// Everything between the desk's ground and the layers over the workspace:
/// the panels, the paper, the timeline, the foot row.
pub(super) fn desk(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let size = window.viewport_size();
    let (w, h) = (f32::from(size.width), f32::from(size.height));
    let room = ws.phone_room(window, cx);
    let now = anim::now();
    if std::mem::take(&mut ws.phone.show_paper)
        && !matches!(ws.stand(cx), Stand::Paper | Stand::Foot)
    {
        ws.stand_at(Stand::Paper, window, cx);
    }
    // The search goes with the panel it is in.
    if ws.search.is_some() && ws.stand(cx).side() != Some(Side::Left) {
        ws.search = None;
        ws.refocus(window, cx);
    }
    let to = if ws.search.is_some() { 1.0 } else { 0.0 };
    (ws.phone.search).retarget_motion(to, now, motion::STRUCTURAL, theme.reduce_motion);
    ws.nudge(window, cx);
    let stand = ws.stand(cx);
    // The page is written in while the timeline is half up: with the
    // keyboard under it there is no room for the page, and the timeline goes
    // until the keyboard does.
    let yields = stand == Stand::Foot && room.keyboard > 0.0 && ws.page_focused(window, cx);
    if ws.phone.pan.is_none() && !ws.nudged() {
        let rest = |tween: &mut Tween, to: f32| {
            if tween.to != to {
                tween.retarget_motion(to, now, motion::STRUCTURAL, theme.reduce_motion);
            }
        };
        rest(&mut ws.phone.paper, stand.paper_x(w));
        rest(
            &mut ws.phone.foot,
            if yields { 1.0 } else { stand.foot_top() },
        );
    }
    let spreading = |pan: Panning| matches!(pan.kind, Pan::Spread | Pan::Gather);
    if !ws.phone.pan.is_some_and(spreading) {
        ws.phone.spread.rest(theme.reduce_motion);
    }
    anim::keep_going(
        !ws.phone.paper.settled(now)
            || !ws.phone.foot.settled(now)
            || !ws.phone.search.settled(now)
            || !ws.phone.spread.settled(),
        window,
    );
    let x = ws.phone.paper.value(now).round();
    let foot_top = (ws.phone.foot.value(now) * h).round();

    let writing = ws.phone_writing(window, cx);
    let foot_h = room.foot_height();
    let bare = ws.immersive || writing;
    let alone = stand == Stand::Paper && x == 0.0 && foot_top >= h.round();
    let hold = ways::Hold {
        all: !alone || bare,
        finger: ws.phone.finger,
    };
    ways::keep(ws, hold, window, cx);
    // What a comment is written in stands on the row for it.
    let commenting = bare
        .then(|| super::phone_keys::under_a_comment((room.foot, room.keyboard), window, cx))
        .flatten()
        .unwrap_or(0.0);
    let rest = if bare { room.foot } else { foot_h };
    let foot = match room.keyboard > 0.0 {
        true => room.keyboard,
        false => rest,
    };
    let edge = room.foot.max(room.keyboard).max(commenting);
    touch::set_room(room.top, foot.max(commenting), edge, cx);
    // Where it all is now, on its way there.
    let risen = ws.phone.rise(room, window, cx);
    let keys_top = ws.phone.row_bottom(room.foot) + super::phone_keys::HEIGHT;
    let risen = match commenting > 0.0 {
        true => risen.max(keys_top + super::phone_keys::OVER),
        false => risen,
    };
    touch::set_behind(
        foot.max(commenting) - rest.max(risen),
        edge - room.foot.max(risen),
        cx,
    );

    // Spread out, the papers cover everything else.
    let spread = spread::layer(ws, room, window, cx);
    if ws.phone.spread.out() >= 1.0 {
        ws.phone.keys_top = None;
        let desk = div()
            .absolute()
            .inset_0()
            .children(spread)
            .child(hears_pans(cx));
        return touch::in_workspace(desk).into_any_element();
    }

    // The panels lie under the paper, at the window's edges; what is typed at
    // the foot of one (the Agent's box) stands on the keyboard. Unless it is
    // at a panel's head that the author writes (a conversation's name).
    let over = if touch::writes_at_head(cx) {
        0.0
    } else {
        room.keyboard
    };
    let panel_foot = {
        // It comes up and goes down with it.
        let (to, lift) = (over.max(foot_h).max(commenting), &mut ws.phone.lift);
        if x == 0.0 {
            lift.set(to);
        }
        lift.retarget_motion(to, now, motion::KEYBOARD, theme.reduce_motion);
        anim::keep_going(!lift.settled(now), window);
        lift.value(now).round()
    };
    let left = (x > 0.0).then(|| side_panel(ws, Side::Left, w, room, panel_foot, window, cx));
    let right = (x < 0.0).then(|| side_panel(ws, Side::Right, w, room, panel_foot, window, cx));

    // In whole points, as the places are: a window may be a broken number of
    // them high, and what rests at its foot is not on its way up.
    let foot_view = (foot_top < h.round())
        .then(|| foot::timeline(ws, foot_top, h, foot_h, window, cx))
        .flatten();
    let half = (h * stand::PAPER_SHARE).round();
    let paper_h = if foot_view.is_some() && !yields {
        (foot_top + FOOT_RADIUS).max(half)
    } else {
        h
    };
    // What stands at the paper's foot goes along with the timeline's top
    // edge, from where it is over the foot row.
    ws.phone.foot_up = paper_h - (h - foot).min(foot_top.max(half));
    // Off the window, or all under the timeline: nothing of it to draw.
    let gone = x.abs() >= w.round() || (foot_view.is_some() && foot_top <= 0.0);
    let (paper, rounds) = (!gone)
        .then(|| paper(ws, (x, w), (paper_h, h), stand, window, cx))
        .unzip();

    ws.phone.keys_top = (commenting > 0.0).then_some(keys_top);
    let row = if commenting > 0.0 && ws.composer.is_some() {
        // Over the card's veil, with the card (`Workspace::composer_overlay`).
        None
    } else if commenting > 0.0 {
        // Its card may be the page's own (a material's), veil and all.
        row_over_a_card(ws, window, cx)
    } else if bare {
        super::phone_keys::row(ws, (room.foot, room.keyboard), window, cx)
    } else {
        super::phone_keys::cleared(room.foot, ws, window, cx);
        None
    };
    let has_keys = row.is_some();
    // The foot row makes way for the row for writing. With nothing to take its
    // place it stays, and the keyboard slides over it: gone at once, the
    // window's foot stood empty until the keyboard was there.
    let own_row = commenting <= 0.0 && !has_keys && !ws.immersive;
    let row = match own_row {
        true => Some(foot::row(ws, stand, room, window, cx)),
        false => row,
    };
    if bare && has_keys {
        ws.phone.keys_top = Some(keys_top);
    }
    let desk = div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .children(Workspace::backdrop(window, cx))
        .children(left)
        .children(right)
        .children(paper)
        .children(rounds)
        .children(foot_view)
        .children(row)
        .children(spread)
        .children(cards::layer(ws, window, cx))
        .child(hears_pans(cx))
        .bg(p.desk.solid());
    touch::in_workspace(desk).into_any_element()
}

/// Laid last on the desk, so it hears of a pan after the things that move
/// sideways themselves have said so, and before anything scrolls.
fn hears_pans(cx: &Context<Workspace>) -> impl IntoElement + use<> {
    let entity = cx.entity();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            // GPUI offers every finger that comes down as a drag.
            let down = entity.clone();
            window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                if e.phase == TouchPhase::Started {
                    down.update(cx, |ws, cx| ws.touched_while_nudged(cx));
                } else {
                    down.read(cx).keep_keyboard(window, cx);
                }
            });
            let down = entity.clone();
            window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    down.update(cx, |ws, cx| ws.touched_while_nudged(cx));
                }
            });
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                if matches!(e.source, ScrollSource::Touch) {
                    entity.read(cx).keep_keyboard(window, cx);
                }
                let covered = !hitbox.should_handle_scroll(window);
                if entity.update(cx, |ws, cx| ws.phone_pan(e, covered, window, cx)) {
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// The row over the keyboard for the comment written in the card at the
/// window's foot: over the card's veil, under the card. None while the desk
/// has no row (keys of the author's own, and no keyboard on screen).
pub(super) fn row_over_a_card(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    ws.phone.keys_top?;
    let room = ws.phone.room;
    let row = super::phone_keys::row(ws, (room.foot, room.keyboard), window, cx)?;
    let viewport = window.viewport_size();
    let over = overlay::float(
        overlay::Place::Window,
        overlay::Layer::Popover,
        div()
            .relative()
            .w(viewport.width)
            .h(viewport.height)
            .child(row),
    );
    Some(over.into_any_element())
}

fn side_panel(
    ws: &mut Workspace,
    side: Side,
    window_w: f32,
    room: Room,
    foot_h: f32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let p = Theme::of(window, cx).palette;
    let (width, _) = ws.phone_side_widths(side, window_w);
    let body = match side {
        Side::Left => sidebar::phone_left(ws, window, cx),
        Side::Right => sidebar::phone_right(ws, window, cx),
    };
    div()
        .id(match side {
            Side::Left => "phone-left",
            Side::Right => "phone-right",
        })
        .debug_selector(move || {
            match side {
                Side::Left => "phone-left",
                Side::Right => "phone-right",
            }
            .into()
        })
        .absolute()
        .top_0()
        .bottom_0()
        .when(side == Side::Left, |el| el.left_0())
        .when(side == Side::Right, |el| el.right_0())
        .w(px(width))
        .pt(px(room.top))
        .pb(px(foot_h))
        .overflow_hidden()
        // Its own ground: a book just opened, the sea is still going out
        // under the paper, and its characters would stand among the words.
        .bg(p.desk.solid())
        .child(body)
        .child(foot::fade(p, room.foot_height()))
        .into_any_element()
}

/// What the paper in front is drawn on: an entry, a whole book, a material
/// and Project Home are white pages, anything else lies on the desk.
pub(super) fn paper_ground(ws: &Workspace, p: &Palette) -> Rgb {
    if white(&ws.nav.page()) {
        p.page
    } else {
        p.desk
    }
}

fn white(page: &Page) -> bool {
    match page {
        Page::Home => true,
        Page::New => false,
        Page::Target(target) => {
            target.is_book() || matches!(target, Target::Entry { .. } | Target::Material(_))
        }
    }
}

/// What a round button or a pill over the paper lies on: as much of its
/// ground as the desktop's pills have.
fn cover(ws: &Workspace, p: &Palette) -> gpui::Hsla {
    paper_ground(ws, p).alpha(PILL_COVER)
}

/// The system's own line over the paper: a page scrolls away under it, not
/// through the clock.
fn under_the_clock(top: f32, ground: Rgb) -> Option<impl IntoElement> {
    (top > 0.0).then(|| {
        div()
            .debug_selector(|| "phone-clock".into())
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .child(div().h(px(top - CLOCK_FADE / 2.0)).bg(ground.solid()))
            .child(div().h(px(CLOCK_FADE)).bg(linear_gradient(
                180.0,
                linear_color_stop(ground.solid(), 0.0),
                linear_color_stop(ground.alpha(0.0), 1.0),
            )))
    })
}

/// The paper and what lies on it, pushed `x` aside, `height` tall in a window
/// `window_h` high; and the round buttons at its corners, which stand on what
/// fades out over the foot row.
fn paper(
    ws: &mut Workspace,
    (x, window_w): (f32, f32),
    (height, window_h): (f32, f32),
    stand: Stand,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> (AnyElement, AnyElement) {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let page = stage::phone_page(ws, window_w, window, cx);
    let aside = x != 0.0;
    // Aside by itself: a tap on it is the page's own.
    let nudged = ws.nudged();
    let entity = cx.entity();
    let writing = ws.phone_writing(window, cx);
    // The timeline half up leaves it its own head and foot.
    let alone = matches!(stand, Stand::Paper | Stand::Foot) && !aside && !writing;
    let quiet = alone && !ws.immersive;
    // The finger that began on it is its own until it lifts. It is as long
    // as the window, whatever of it the timeline still covers.
    let edge = ((quiet && stand == Stand::Paper) || ws.phone.fore_edge.pushing)
        .then(|| fore_edge::strip(ws, window_h, window, cx))
        .flatten();
    let corner = if quiet {
        cards::corner(ws, stand, window, cx)
    } else {
        Vec::new()
    };
    // The row over the keyboard has its own.
    let leave = (ws.immersive && !writing).then(|| cards::leave_immersion(ws, window, cx));
    let back = alone
        .then(|| ways::back_button(ws, window_w, window, cx))
        .flatten();
    let close = quiet.then(|| ways::close_button(ws, window, cx)).flatten();
    let head = under_the_clock(ws.phone.room.top, paper_ground(ws, p));
    let sheet = div()
        .id("phone-paper")
        .debug_selector(|| "phone-paper".into())
        .absolute()
        .top_0()
        .left(px(x))
        .w(px(window_w))
        .h(px(height))
        .overflow_hidden()
        .occlude()
        .bg(p.desk.solid())
        .child(page)
        .children(head)
        .children(edge)
        // Pushed aside, the paper has its own edge, and a tap on what is
        // left of it brings it back.
        .when(aside, |el| {
            el.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .when(x > 0.0, |el| el.left_0())
                    .when(x < 0.0, |el| el.right_0())
                    .w(px(surface::HAIRLINE))
                    .bg(p.local_hairline()),
            )
        })
        .when(aside && !nudged, |el| {
            el.child(
                div()
                    .id("phone-paper-back")
                    .debug_selector(|| "phone-paper-back".into())
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |ws, cx| ws.stand_at(Stand::Paper, window, cx))
                    }),
            )
        });
    let rounds = div()
        .absolute()
        .top_0()
        .left(px(x))
        .w(px(window_w))
        .h(px(height))
        .children(corner)
        .children(leave)
        .children(back)
        .children(close);
    let on_desk = |el: AnyElement| glass::surface(Ground::flat(p.desk), el).into_any_element();
    (
        on_desk(sheet.into_any_element()),
        on_desk(rounds.into_any_element()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strip under the clock is the page's own colour: a picture's page
    /// is white as an entry's is (X-r4p-8).
    #[test]
    fn a_materials_page_is_white_to_the_top() {
        let material = Target::Material(dr_model::id::MediaItemId::new_v7());
        assert!(white(&Page::Target(material)));
        assert!(!white(&Page::New));
    }
}
