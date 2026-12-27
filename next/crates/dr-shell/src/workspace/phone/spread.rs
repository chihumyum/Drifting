//! The open papers spread out on the desk (docs/rust-rewrite/phone.md): the
//! row of pills pulled up. Each is a slip with what its page begins with, as
//! the left column's board draws an entry, × at its corner; under them all of
//! them are closed at once, a new one is begun, or the desk is left as it was.
//!
//! The slips come up along with the finger, and are in the row's order, two
//! beside each other. One closed, the ones after it glide into its place; one
//! held comes along with the finger and is put down somewhere else in the
//! order, the others making way. A finger down where no slip is puts them all
//! back together (the author, 2026-12-27: 「总览页空白的位置，如果下滑，应该
//! 可以快速收起总览页」).

use std::collections::HashMap;
use std::time::Instant;

use dr_i18n::keys;
use dr_ui::{
    Theme,
    anim::{self, Tween},
    components::{menu::float_shadow, scroll_y},
    fonts::{Role, weight},
    glass::{self, Ground, Kind, Mode, Spec, Tone},
    sand::{self, Icon, KindMark},
    style::DrStyled,
    tokens::{motion, surface},
    touch,
};
use gpui::{
    AnyElement, App, Bounds, Context, DispatchPhase, ElementId, InteractiveElement as _,
    IntoElement as _, LongPressEvent, ParentElement as _, Pixels, Point, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, TouchPhase, Window, canvas, div,
    linear_color_stop, linear_gradient, point, prelude::FluentBuilder as _, px, size,
};

use super::super::Workspace;
use super::super::papers::{Face, centered};
use super::{FOOT_ROW, ROUND_SIDE, Room, foot, stand};
use crate::pages::PageViewHost;
use crate::strings::t;

/// The room round the slips and between two of them.
const SIDE: f32 = 14.0;
const GAP: f32 = 12.0;
/// A slip: at least this wide, two beside each other all the same, and this
/// tall; its head's height, and how much of its foot fades out.
const LEAST: f32 = 168.0;
const TALL: f32 = 190.0;
const HEAD: f32 = 42.0;
const FADE: f32 = 28.0;
/// The glass line round a slip, which what it shows does not cover.
const EDGE: f32 = 2.0;
/// Where a slip's words begin: a card's own room inside that line.
const INSET: f32 = EDGE + 12.0;
const MARK: f32 = 14.0;
/// What stands for a page that has no words to show.
const LARGE: f32 = 34.0;
/// How far a finger pulls until they are all out, and how far under their
/// places they start.
const PULL: f32 = 190.0;
const RISE: f32 = 64.0;

pub(super) struct Spread {
    pub(super) open: bool,
    /// How far they are out, 0 to 1.
    out: Tween,
    scroll: ScrollHandle,
    /// Where each slip is, or is going, by its paper.
    places: HashMap<String, (Tween, Tween)>,
    /// They were just called: the front one is to be in the window.
    to_front: bool,
    /// The one a finger has, and where in the window each was last drawn.
    held: Option<Held>,
    drawn: Vec<Bounds<Pixels>>,
}

/// A slip a finger holds.
struct Held {
    /// Whose it is.
    key: String,
    /// Where on it the finger is, and where the finger is in the window.
    grab: Point<Pixels>,
    at: Point<Pixels>,
    /// Which one it is in the order if it is let go here.
    to: usize,
    /// When it last scrolled what it is held over.
    scrolled: Instant,
}

impl Default for Spread {
    fn default() -> Spread {
        Spread {
            open: false,
            out: Tween::still(0.0),
            scroll: ScrollHandle::new(),
            places: HashMap::new(),
            to_front: false,
            held: None,
            drawn: Vec::new(),
        }
    }
}

impl Spread {
    pub(super) fn out(&self) -> f32 {
        self.out.value(anim::now())
    }

    /// A finger has pulled the row `up` px.
    pub(super) fn pulled(&mut self, up: f32) {
        if self.out() <= 0.0 {
            self.begin();
        }
        self.out = Tween::still((up / PULL).clamp(0.0, 1.0));
    }

    /// A finger has pushed them `down` px.
    pub(super) fn pushed(&mut self, down: f32) {
        self.out = Tween::still((1.0 - down / PULL).clamp(0.0, 1.0));
    }

    /// Whether a finger that goes down from `at` puts them together: from
    /// beside the slips it does (the author, 2026-12-27), and from anywhere
    /// while their first row is in the window, where there is nothing to
    /// scroll back to. Many of them leave little beside them.
    pub(super) fn gathers(&self, at: Point<Pixels>) -> bool {
        self.scroll.offset().y > px(-1.0)
            || !self.drawn.iter().any(|b| b.dilate(px(GAP)).contains(&at))
    }

    /// Nothing holds them: they go on to where they rest.
    pub(super) fn rest(&mut self, reduce: bool) {
        let to = if self.open { 1.0 } else { 0.0 };
        let now = anim::now();
        self.out
            .retarget_motion(to, now, motion::STRUCTURAL, reduce);
    }

    pub(super) fn settled(&self) -> bool {
        self.out.settled(anim::now())
    }

    fn begin(&mut self) {
        self.places.clear();
        self.held = None;
        self.to_front = true;
    }
}

impl Workspace {
    /// Spreads the open papers out, or puts them back together.
    pub(super) fn spread_papers(&mut self, open: bool, cx: &mut Context<Self>) {
        let spread = &mut self.phone.spread;
        if open && !spread.open && spread.out() <= 0.0 {
            spread.begin();
        }
        spread.open = open;
        spread.held = None;
        if open {
            self.phone.card = None;
        }
        cx.notify();
    }

    /// The finger that holds a slip moved or was lifted; whether one is held.
    fn carry_slip(&mut self, e: &LongPressEvent, cx: &mut Context<Self>) -> bool {
        let Some(held) = &mut self.phone.spread.held else {
            return false;
        };
        cx.notify();
        if e.phase == TouchPhase::Moved {
            held.at = e.position;
            return true;
        }
        let held = self.phone.spread.held.take();
        if let Some(Held { key, to, .. }) = held.filter(|_| e.phase == TouchPhase::Ended) {
            let from = self.faces(cx).iter().position(|face| face.key == key);
            if let Some(from) = from {
                self.move_paper(from, to, cx);
            }
        }
        true
    }
}

/// How many slips stand beside each other in a window `w` wide, and how wide
/// each is.
fn columns(w: f32) -> (usize, f32) {
    let room = w - 2.0 * SIDE + GAP;
    let n = ((room / (LEAST + GAP)).floor() as usize).max(2);
    (n, (room / n as f32 - GAP).floor())
}

/// Where the slip at `index` stands, under the head's room.
fn place(index: usize, (columns, width): (usize, f32)) -> (f32, f32) {
    let (column, row) = (index % columns, index / columns);
    (
        SIDE + column as f32 * (width + GAP),
        row as f32 * (TALL + GAP),
    )
}

/// Where the slip whose middle is at `x`, `y` belongs among `n`.
fn slot(x: f32, y: f32, n: usize, (columns, width): (usize, f32)) -> usize {
    let nth = |along: f32, each: f32| ((along + GAP / 2.0) / (each + GAP)).max(0.0) as usize;
    let column = nth(x - SIDE, width).min(columns - 1);
    (nth(y, TALL) * columns + column).min(n.saturating_sub(1))
}

/// Which place the slip at `index` has while the one at `from` is held over
/// the place `to`.
fn making_way(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if index > from && index <= to {
        index - 1
    } else if index < from && index >= to {
        index + 1
    } else {
        index
    }
}

/// The papers, spread out over everything of the workspace; none while they
/// are together.
pub(super) fn layer(
    ws: &mut Workspace,
    room: Room,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let out = ws.phone.spread.out();
    if out <= 0.0 {
        ws.phone.spread.places.clear();
        ws.phone.spread.drawn.clear();
        return None;
    }
    let p = Theme::of(window, cx).palette;
    let (w, h) = {
        let size = window.viewport_size();
        (f32::from(size.width), f32::from(size.height))
    };
    let foot_h = room.foot_height();
    let faces = ws.faces(cx);
    let front = ws.front_paper();
    let grid = columns(w);
    let head = room.top + GAP;
    let tall = (faces.len().div_ceil(grid.0)) as f32 * (TALL + GAP) + head + foot_h;
    let spread = &mut ws.phone.spread;
    if std::mem::take(&mut spread.to_front) {
        let y = place(front.unwrap_or(faces.len()), grid).1;
        let middle = (h - head - foot_h - TALL) / 2.0;
        let along = (y - middle).clamp(0.0, (tall - h).max(0.0));
        spread.scroll.set_offset(point(px(0.0), px(-along)));
    }
    let now = anim::now();
    let reduce = Theme::of(window, cx).reduce_motion;
    let mut moving = false;
    let scroll = spread.scroll.clone();
    // The held one is where the finger has it, over the others.
    let from = spread
        .held
        .as_ref()
        .and_then(|held| faces.iter().position(|face| face.key == held.key));
    if from.is_none() {
        spread.held = None;
    }
    let carried = spread.held.as_mut().map(|held| {
        let view = Bounds::from_corners(point(px(0.0), px(head)), point(px(w), px(h - foot_h)));
        // Past the edge it goes as fast as on it.
        let last = view.bottom_right() - point(px(1.0), px(1.0));
        let step = touch::carry_step(view, held.at.clamp(&view.origin, &last));
        let ticks = now.saturating_duration_since(held.scrolled).as_secs_f32()
            / touch::CARRY_TICK.as_secs_f32();
        held.scrolled = now;
        let was = f32::from(scroll.offset().y);
        let along = (was + step * ticks.min(3.0)).clamp((h - tall).min(0.0), 0.0);
        if along != was {
            scroll.set_offset(point(px(0.0), px(along)));
        }
        moving |= step != 0.0;
        let at = held.at - held.grab;
        let (x, y) = (f32::from(at.x), f32::from(at.y) - along - head);
        held.to = slot(x + grid.1 / 2.0, y + TALL / 2.0, faces.len(), grid);
        ((x, y), held.to)
    });
    let mut places = HashMap::with_capacity(faces.len());
    let at: Vec<(f32, f32)> = faces
        .iter()
        .enumerate()
        .map(|(i, face)| {
            let (x, y) = match (from, carried) {
                (Some(from), Some((at, _))) if i == from => {
                    let still = (Tween::still(at.0), Tween::still(at.1));
                    spread.places.insert(face.key.clone(), still);
                    at
                }
                (Some(from), Some((_, to))) => place(making_way(i, from, to), grid),
                _ => place(i, grid),
            };
            let known = spread.places.remove(&face.key);
            let (mut ax, mut ay) = known.unwrap_or((Tween::still(x), Tween::still(y)));
            ax.retarget_motion(x, now, motion::PAGE_AWAY, reduce);
            ay.retarget_motion(y, now, motion::PAGE_AWAY, reduce);
            moving |= !ax.settled(now) || !ay.settled(now);
            let at = (ax.value(now), ay.value(now));
            places.insert(face.key.clone(), (ax, ay));
            at
        })
        .collect();
    spread.places = places;
    anim::keep_going(moving, window);
    let scrolled = -f32::from(scroll.offset().y);
    spread.drawn = at
        .iter()
        .map(|(x, y)| {
            let at = point(px(*x), px(head + y - scrolled));
            Bounds::new(at, size(px(grid.1), px(TALL)))
        })
        .collect();
    let host = ws.library.clone().map(|library| PageViewHost {
        workspace: cx.weak_entity(),
        library,
        book_id: ws.book_id.clone(),
        book: ws.book.clone(),
    });
    let single = faces.len() == 1 && faces[0].target.is_none();
    let mut order: Vec<usize> = (0..faces.len()).collect();
    order.sort_by_key(|i| from == Some(*i));
    let slips: Vec<AnyElement> = order
        .into_iter()
        .map(|i| (i, (&faces[i], &at[i])))
        // Only what is in the window, or just out of it.
        .filter(|(_, (_, (_, y)))| {
            let y = head + y - scrolled;
            y + TALL > -GAP && y < h + RISE
        })
        .map(|(index, (face, at))| {
            let slip = Slip {
                index,
                face,
                at: (at.0, head + at.1),
                width: grid.1,
                on: front == Some(index),
                closes: !single,
                carries: faces.len() > 1,
                held: from == Some(index),
            };
            slip.draw(ws, host.as_ref(), window, cx)
        })
        .collect();
    let bar = bar(ws, foot_h, window, cx);
    let entity = cx.entity();
    let carry = entity.clone();
    let layer = div()
        .id("phone-spread")
        .debug_selector(|| "phone-spread".into())
        .absolute()
        .inset_0()
        .occlude()
        .overflow_hidden()
        .bg(p.desk.solid())
        .when(out < 1.0, |el| el.opacity(out))
        .child(
            scroll_y("phone-spread-scroll")
                .debug_selector(|| "phone-spread-scroll".into())
                .absolute()
                .left_0()
                .right_0()
                .top(px((RISE * (1.0 - out)).round()))
                .h(px(h))
                .track_scroll(&scroll)
                .child(div().relative().w_full().h(px(tall.max(h))).children(slips)),
        )
        .children(super::under_the_clock(room.top, p.desk))
        .child(bar)
        // Heard before anything else: the held slip is drawn anew under it.
        .child(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    window.on_mouse_event(move |e: &LongPressEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture
                            && e.phase != TouchPhase::Started
                            && carry.update(cx, |ws, cx| ws.carry_slip(e, cx))
                        {
                            cx.stop_propagation();
                        }
                    });
                },
            )
            .absolute(),
        )
        .child(touch::closes_on_back(move |_, cx| {
            entity.update(cx, |ws, cx| ws.spread_papers(false, cx))
        }));
    Some(glass::surface(Ground::flat(p.desk), layer).into_any_element())
}

struct Slip<'a> {
    index: usize,
    face: &'a Face,
    at: (f32, f32),
    width: f32,
    /// The one in front.
    on: bool,
    closes: bool,
    /// A finger can hold it and carry it off, and has it now.
    carries: bool,
    held: bool,
}

impl Slip<'_> {
    fn draw(
        &self,
        ws: &Workspace,
        host: Option<&PageViewHost>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let (face, index) = (self.face, self.index);
        let key = &face.key;
        let mark = face.mark(
            format!("phone-slip-mark-{key}"),
            &ws.book,
            p.ink(2).solid(),
            1.0,
        );
        let shown = face.target.as_ref().zip(host).and_then(|(target, host)| {
            crate::pages::paper_preview(target, host, self.width - 2.0 * EDGE, window, cx)
        });
        let words = shown.is_some();
        let body = shown.unwrap_or_else(|| self.bare(ws, &theme));
        let (go, close) = (cx.entity(), cx.entity());
        let selector = format!("phone-slip-{index}");
        let paper = p.paper;
        let slip = glass::glass_box(
            ElementId::Name(format!("phone-slip-{key}").into()),
            Kind::Rest,
            Mode::default(),
            self.on,
            Spec::new(Tone::Clear, surface::PAGE_RADIUS).filled(paper),
            window,
            cx,
        )
        .debug_selector(move || selector)
        .size_full()
        .rounded(px(surface::PAGE_RADIUS))
        .bg(paper.solid())
        .overflow_hidden()
        .flex()
        .flex_col()
        .role(gpui::Role::Button)
        .aria_label(face.name.clone())
        .on_click(move |_, window, cx| {
            go.update(cx, |ws, cx| ws.bring_paper(index, window, cx));
        })
        .child(
            div()
                .flex_none()
                .h(px(HEAD))
                .pl(px(INSET))
                .pr(px(if self.closes { HEAD - 6.0 } else { INSET }))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(centered(mark, MARK))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_role(Role::Ui)
                        .weight(weight::MEDIUM)
                        .type_px(s.body, s.line_body)
                        .text_color(p.ink(if face.preview { 3 } else { 1 }).solid())
                        .child(face.name.clone()),
                ),
        )
        .child(
            div()
                .flex_none()
                .h(px(surface::HAIRLINE))
                .mx(px(INSET))
                .bg(p.hairline()),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                // Clear of the slip's own edge.
                .mx(px(EDGE))
                .mb(px(EDGE))
                .overflow_hidden()
                .child(body)
                .when(words, |el| {
                    el.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(px(FADE))
                            .bg(linear_gradient(
                                180.0,
                                linear_color_stop(paper.alpha(0.0), 0.0),
                                linear_color_stop(paper.solid(), 1.0),
                            )),
                    )
                }),
        );
        let selector = format!("phone-slip-close-{index}");
        let label = format!("{} {}", t(cx, keys::top_timeline::CLOSE_TAB), face.name);
        let close = self.closes.then(|| {
            div()
                .id(ElementId::Name(format!("phone-slip-close-{key}").into()))
                .debug_selector(move || selector)
                .absolute()
                .top_0()
                .right_0()
                .size(px(HEAD))
                .flex()
                .items_center()
                .justify_center()
                .occlude()
                .role(gpui::Role::Button)
                .aria_label(label)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    close.update(cx, |ws, cx| ws.close_paper(index, cx));
                })
                .child(sand::icon(Icon::Close, 15.0, p.ink(3).solid()))
        });
        let (held, key) = (cx.entity(), key.clone());
        div()
            .absolute()
            .left(px(self.at.0))
            .top(px(self.at.1))
            .w(px(self.width))
            .h(px(TALL))
            .rounded(px(surface::PAGE_RADIUS))
            .when(self.held, |el| el.shadow(float_shadow(p)))
            .child(slip)
            .when(self.carries, |el| {
                el.child(touch::on_hold(move |e, _, cx| {
                    held.update(cx, |ws, cx| {
                        let spread = &mut ws.phone.spread;
                        let Some(drawn) = spread.drawn.get(index) else {
                            return;
                        };
                        spread.held = Some(Held {
                            key: key.clone(),
                            grab: e.start_position - drawn.origin,
                            at: e.position,
                            to: index,
                            scrolled: anim::now(),
                        });
                        cx.notify();
                    })
                }))
            })
            .children(close)
            .into_any_element()
    }

    /// A page with no words of its own to show: the project's name for
    /// Project Home, else its mark, large.
    fn bare(&self, ws: &Workspace, theme: &Theme) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let Some(target) = &self.face.target else {
            return div()
                .pt(px(12.0))
                .px(px(12.0))
                .font_role(Role::Structure)
                .type_px(s.title, s.line_title)
                .text_color(p.ink(2).solid())
                .child(dr_ui::text::wrapped(ws.book.name.trim().to_owned()))
                .into_any_element();
        };
        let (kind, color) = ws.book.mark(target);
        let id = ElementId::Name(format!("phone-slip-large-{}", self.face.key).into());
        let mark = KindMark::new(id, kind).scale(LARGE / MARK).strength(0.5);
        let mark = match color {
            Some(color) => mark.color(color),
            None => mark,
        };
        div()
            .size_full()
            .pb(px(10.0))
            .flex()
            .items_center()
            .justify_center()
            .child(mark)
            .into_any_element()
    }
}

/// What can be done with all of them, in the foot row's place.
fn bar(
    ws: &Workspace,
    height: f32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let (all, new, done) = (cx.entity(), cx.entity(), cx.entity());
    let some = !ws.nav.tabs().is_empty();
    let close = words(
        "phone-spread-close-all",
        t(cx, keys::phone::CLOSE_ALL_TABS),
        some,
        &theme,
        move |window, cx| {
            all.update(cx, |ws, cx| {
                ws.close_papers(cx);
                ws.stand_at(stand::Stand::Paper, window, cx);
            })
        },
    );
    let new = foot::button(
        "phone-spread-new",
        Icon::Plus,
        false,
        t(cx, keys::shell_ui::NEW_ENTRY_PLAIN),
        move |window, cx| new.update(cx, |ws, cx| ws.new_paper(window, cx)),
        window,
        cx,
    );
    let done = words(
        "phone-spread-done",
        t(cx, keys::guide::DONE),
        true,
        &theme,
        move |_, cx| done.update(cx, |ws, cx| ws.spread_papers(false, cx)),
    );
    let side = || div().flex_1().flex().flex_row();
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(height + stand::BAR_FADE))
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top_0()
                .h(px(stand::BAR_FADE))
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(p.desk.alpha(0.0), 0.0),
                    linear_color_stop(p.desk.solid(), 1.0),
                )),
        )
        .child(
            div()
                .id("phone-spread-bar")
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(px(height))
                .occlude()
                .bg(p.desk.solid())
                .child(
                    div()
                        .h(px(FOOT_ROW))
                        .px(px(ROUND_SIDE))
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(side().child(close))
                        .child(new)
                        .child(side().justify_end().child(done)),
                )
                .child(touch::fixed()),
        )
        .into_any_element()
}

/// A button of words in the bar.
fn words(
    id: &'static str,
    label: SharedString,
    live: bool,
    theme: &Theme,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .id(id)
        .debug_selector(move || id.into())
        .h(px(44.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .font_role(Role::Ui)
        .type_px(s.body, s.line_body)
        .text_color(p.ink(if live { 1 } else { 4 }).solid())
        .when(live, |el| {
            el.on_click(move |_, window, cx| on_click(window, cx))
        })
        .child(label)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_slips_stand_beside_each_other_on_any_phone() {
        for w in [320.0, 360.0, 393.0, 440.0] {
            let (n, width) = columns(w);
            assert_eq!(n, 2, "{w}");
            let right = place(1, (n, width)).0 + width;
            assert!(
                right <= w - SIDE + 0.5 && right > w - SIDE - 2.0,
                "{w}: {right}"
            );
        }
        let grid = columns(393.0);
        assert_eq!(place(2, grid), (SIDE, TALL + GAP));
        // A tablet's window holds more.
        assert!(columns(834.0).0 > 2);
    }

    #[test]
    fn a_held_slip_belongs_where_its_middle_is() {
        let grid = columns(393.0);
        let middle = |i: usize| {
            let (x, y) = place(i, grid);
            (x + grid.1 / 2.0, y + TALL / 2.0)
        };
        for i in 0..5 {
            let (x, y) = middle(i);
            assert_eq!(slot(x, y, 5, grid), i);
            // Not yet half of the way to the next.
            assert_eq!(slot(x + 60.0, y - 60.0, 5, grid), i);
        }
        // Past the last one, and off the window.
        let (x, y) = middle(5);
        assert_eq!(slot(x, y, 5, grid), 4);
        assert_eq!(slot(x, 4000.0, 5, grid), 4);
        assert_eq!(slot(-80.0, -80.0, 5, grid), 0);
        // The others keep their order, one place each.
        let all = |from, to| (0..5).map(|i| making_way(i, from, to)).collect::<Vec<_>>();
        assert_eq!(all(1, 3), [0, 3, 1, 2, 4]);
        assert_eq!(all(3, 0), [1, 2, 3, 0, 4]);
        assert_eq!(all(2, 2), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn the_slips_follow_the_finger() {
        let mut spread = Spread::default();
        spread.pulled(PULL / 2.0);
        assert_eq!(spread.out(), 0.5);
        spread.pulled(PULL * 3.0);
        assert_eq!(spread.out(), 1.0);
        spread.pulled(-20.0);
        assert_eq!(spread.out(), 0.0);
        spread.pushed(PULL / 2.0);
        assert_eq!(spread.out(), 0.5);
        spread.pushed(-20.0);
        assert_eq!(spread.out(), 1.0);
        spread.pushed(PULL * 3.0);
        assert_eq!(spread.out(), 0.0);
        // Let go too soon, they go back.
        spread.pulled(20.0);
        spread.rest(true);
        assert_eq!(spread.out(), 0.0);
        spread.open = true;
        spread.rest(true);
        assert_eq!(spread.out(), 1.0);
    }
}
