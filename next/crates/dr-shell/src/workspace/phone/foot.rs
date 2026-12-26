//! The phone's foot: the row under the thumb (the moons, the open papers,
//! the timeline's button), and the timeline that rises from it.

use dr_i18n::keys;
use dr_ui::{
    Theme,
    components::{PillRow, menu::float_shadow},
    fonts::Role,
    glass::{self, Ground, Kind, Mode, Spec, Tone},
    sand::{self, Icon, KindMark},
    style::DrStyled,
    tokens::color::Rgb,
    touch,
};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Pixels, Point, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px,
};

use super::super::sidebar::Side;
use super::super::{Workspace, chrome, title_of};
use super::cards::Card;
use super::stand::{self, Stand};
use super::{FOOT_RADIUS, FOOT_ROW, GRAB, Room};
use crate::actions::ShowProjectHome;
use crate::strings::t;

/// A button of the row, and a paper's mark in it.
const BUTTON: f32 = 44.0;
pub(super) const MARK_W: f32 = 34.0;
/// Half of a pair of moons: its two buttons overlap a little.
const HALF_MOON: f32 = 34.0;
const MOON: f32 = 24.0;
const PILL_H: f32 = 40.0;
/// The row's room at the window's sides.
const PAD: f32 = 10.0;
/// What scrolls under the row fades into the desk over this much above it.
const FADE: f32 = 24.0;
/// Room between the pills and the rounds they go on under.
const PILL_PAD: f32 = 4.0;
/// The front paper's pill, at most.
pub(super) const PILL_MAX: f32 = 148.0;

/// The row of open papers: all of them, sliding along under a finger once
/// they are more than fit.
#[derive(Default)]
pub(super) struct Pills {
    scroll: ScrollHandle,
    /// The front paper and how many there were when the row last went to it.
    shown: Option<(usize, usize)>,
}

impl Pills {
    /// Whether there are more papers than the row holds, as last drawn.
    pub(super) fn slide(&self) -> bool {
        self.scroll.max_offset().x > px(0.5)
    }

    /// Brings the paper in front into the middle of a row `room` wide, when
    /// it is another one than before or papers came or went.
    fn bring(&mut self, front: usize, count: usize, room: f32) {
        if self.shown == Some((front, count)) {
            return;
        }
        self.shown = Some((front, count));
        self.scroll.set_offset(gpui::point(
            px(-stand::pills_along(front, count, room)),
            px(0.0),
        ));
    }
}

impl Workspace {
    /// Whether `at` is over the papers between the moon and the timeline's
    /// button, with no panel open.
    pub(super) fn on_pills(&self, at: Point<Pixels>, window: &Window) -> bool {
        let w = f32::from(window.viewport_size().width);
        let x = f32::from(at.x);
        x > PAD + BUTTON && x < w - PAD - 2.0 * BUTTON
    }
}

/// The row at the window's foot, over whatever scrolls under it.
pub(super) fn row(
    ws: &mut Workspace,
    stand: Stand,
    room: Room,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let p = Theme::of(window, cx).palette;
    let height = room.foot_height();
    // Over the paper the row stands on it; anywhere else on the desk.
    let ground = match stand {
        Stand::Paper => super::paper_ground(ws, p),
        _ => p.desk,
    };
    let timeline = ws.has_bottom_view(cx).then(|| {
        let shown = matches!(stand, Stand::Foot | Stand::FootFull);
        let entity = cx.entity();
        button(
            "phone-timeline-toggle",
            Icon::Bamboo,
            shown,
            t(
                cx,
                if shown {
                    keys::v3_shell::COLLAPSE_TIMELINE
                } else {
                    keys::v3_shell::EXPAND_TIMELINE
                },
            ),
            move |window, cx| {
                let to = if shown { Stand::Paper } else { Stand::Foot };
                entity.update(cx, |ws, cx| ws.stand_at(to, window, cx))
            },
            window,
            cx,
        )
    });
    let left = moons(ws, Side::Left, stand, window, cx);
    let right = moons(ws, Side::Right, stand, window, cx);
    let [left_w, right_w] = [Side::Left, Side::Right].map(|side| moons_width(ws, side, stand));
    let between = left_w + right_w + if timeline.is_some() { BUTTON } else { 0.0 };
    let room = f32::from(window.viewport_size().width) - 2.0 * PAD - between - 2.0 * PILL_PAD;
    let papers = papers(ws, room, window, cx);
    // The pills go on under the rounds beside them.
    let (after, last) = match timeline {
        Some(timeline) => (timeline, Some(right)),
        None => (right, None),
    };
    let papers = PillRow::new("phone-papers", &ws.phone.pills.scroll, papers)
        .before(left_w - BUTTON)
        .leading(Some(left))
        .trailing(Some(after))
        .ground(ground);
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(height + FADE))
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top_0()
                .h(px(FADE))
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(ground.alpha(0.0), 0.0),
                    linear_color_stop(ground.solid(), 1.0),
                )),
        )
        .child(
            div()
                .id("phone-foot")
                .debug_selector(|| "phone-foot".into())
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(px(height))
                .occlude()
                .bg(ground.solid())
                .child(
                    div()
                        .h(px(FOOT_ROW))
                        .px(px(PAD))
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(div().flex_1().min_w_0().child(papers))
                        .children(last),
                )
                .child(touch::fixed()),
        )
        .into_any_element()
}

/// A round of the row.
fn button(
    id: &'static str,
    icon: Icon,
    selected: bool,
    label: SharedString,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let p = Theme::of(window, cx).palette;
    let ink = p.ink(if selected { 1 } else { 2 }).solid();
    glass::glass_box(
        id,
        Kind::Rest,
        Mode::default(),
        selected,
        Spec::new(Tone::Clear, BUTTON / 2.0).ground(Ground::Uneven),
        window,
        cx,
    )
    .debug_selector(move || id.into())
    .flex_none()
    .size(px(BUTTON))
    .rounded_full()
    .flex()
    .items_center()
    .justify_center()
    .role(gpui::Role::Button)
    .aria_label(label)
    .on_click(move |_, window, cx| on_click(window, cx))
    .child(sand::icon(icon, 22.0, ink))
    .into_any_element()
}

/// Whether the moon of `side` is a pair.
fn paired(ws: &Workspace, side: Side, stand: Stand) -> bool {
    stand.side() == Some(side) && ws.phone_fills()
}

fn moons_width(ws: &Workspace, side: Side, stand: Stand) -> f32 {
    if paired(ws, side, stand) {
        2.0 * HALF_MOON
    } else {
        BUTTON
    }
}

/// The moon of `side`: alone while its panel is shut; open, a pair in one
/// capsule, the crescent (shut it) and the full moon (fill the window).
fn moons(
    ws: &mut Workspace,
    side: Side,
    stand: Stand,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    use keys::left_sidebar::top as lt;
    use keys::right_sidebar::top as rt;
    use keys::v5_fill as vf;
    let p = Theme::of(window, cx).palette;
    let ink = p.ink(2).solid();
    let look = chrome::moon_look(ws, side);
    let (crescent, full) = if look.crescent_in_front {
        (look.front, look.back)
    } else {
        (look.back, look.front)
    };
    let open = stand.side() == Some(side);
    let filled = stand == Stand::SideFull(side);
    let (id, full_id) = match side {
        Side::Left => ("phone-moon-left", "phone-fill-left"),
        Side::Right => ("phone-moon-right", "phone-fill-right"),
    };
    let label = t(
        cx,
        match (side, open) {
            (Side::Left, true) => lt::CLOSE,
            (Side::Left, false) => lt::OPEN,
            (Side::Right, true) => rt::CLOSE,
            (Side::Right, false) => rt::OPEN,
        },
    );
    let entity = cx.entity();
    let to = if open {
        Stand::Paper
    } else {
        Stand::Side(side)
    };
    let glyph = |icon: Icon, dim: f32| {
        div().opacity(dim).child(sand::moon_icon(
            icon,
            MOON,
            ink,
            sand::MoonOutline::Original,
            None,
        ))
    };
    let half = |id: &'static str, label: SharedString| {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .w(px(HALF_MOON))
            .h(px(BUTTON))
            .flex()
            .items_center()
            .justify_center()
            .role(gpui::Role::Button)
            .aria_label(label)
    };
    if !paired(ws, side, stand) {
        return glass::glass_box(
            id,
            Kind::Rest,
            Mode::default(),
            open,
            Spec::new(Tone::Clear, BUTTON / 2.0).ground(Ground::Uneven),
            window,
            cx,
        )
        .debug_selector(move || id.into())
        .flex_none()
        .size(px(BUTTON))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .role(gpui::Role::Button)
        .aria_label(label)
        .on_click(move |_, window, cx| entity.update(cx, |ws, cx| ws.stand_at(to, window, cx)))
        .child(glyph(crescent, 1.0))
        .into_any_element();
    }
    let (front, back) = (1.0, chrome::MOON_DIM);
    let fill_entity = entity.clone();
    let crescent = half(id, label)
        .on_click(move |_, window, cx| entity.update(cx, |ws, cx| ws.stand_at(to, window, cx)))
        .child(glyph(crescent, if filled { back } else { front }));
    let full = half(
        full_id,
        t(
            cx,
            match (side, filled) {
                (_, true) => vf::EXIT_FILL,
                (Side::Left, false) => vf::FILL_LEFT,
                (Side::Right, false) => vf::FILL_RIGHT,
            },
        ),
    )
    .on_click(move |_, window, cx| {
        let to = if filled {
            Stand::Side(side)
        } else {
            Stand::SideFull(side)
        };
        fill_entity.update(cx, |ws, cx| ws.stand_at(to, window, cx))
    })
    .child(glyph(full, if filled { front } else { back }));
    glass::glass_box(
        ElementId::Name(format!("{id}-pair").into()),
        Kind::Rest,
        Mode::default(),
        false,
        Spec::new(Tone::Clear, BUTTON / 2.0).ground(Ground::Uneven),
        window,
        cx,
    )
    .flex_none()
    .h(px(BUTTON))
    .px(px(4.0))
    .rounded_full()
    .flex()
    .flex_row()
    .map(|el| match side {
        Side::Left => el.child(crescent).child(full.ml(px(-8.0))),
        Side::Right => el.child(full).child(crescent.ml(px(-8.0))),
    })
    .into_any_element()
}

/// The open papers: Project Home, then each tab; the front one by name, the
/// others by their marks, in the middle of a row at least `room` wide. A
/// preview, whose place the next page opened takes, has a hollow mark and a
/// paler name, and a second tap on it keeps it, as a double click does in the
/// desktop's dock.
fn papers(
    ws: &mut Workspace,
    room: f32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let book = ws.book.clone();
    let front = ws.front_paper();
    let count = ws.nav.tabs().len() + 1;
    ws.phone.pills.bring(front, count, room);
    let entity = cx.entity();
    let mut row = div()
        .flex_none()
        .min_w(px(room))
        .h(px(BUTTON))
        .mx(px(PILL_PAD))
        .flex()
        .flex_row()
        .items_center()
        .justify_center();
    for index in 0..count {
        let leaf = index
            .checked_sub(1)
            .and_then(|i| ws.nav.tabs().get(i))
            .map(|tab| tab.focused());
        let preview = leaf.is_some_and(|leaf| leaf.preview);
        let target = leaf.map(|leaf| leaf.target.clone());
        let name = match &target {
            Some(target) => title_of(&book, target, cx),
            None => t(cx, keys::project_home::KICKER),
        };
        let mark = |ink: gpui::Hsla| match &target {
            None => sand::icon(Icon::Torii, 18.0, ink).into_any_element(),
            Some(target) => {
                let (kind, color): (sand::Kind, Option<Rgb>) = book.mark(target);
                let mark = KindMark::new(
                    ElementId::Name(format!("phone-paper-mark-{index}").into()),
                    kind,
                )
                .hollow(preview);
                match color {
                    Some(c) => mark.color(c),
                    None => mark,
                }
                .into_any_element()
            }
        };
        let on = index == front;
        let id = ElementId::Name(format!("phone-pill-{index}").into());
        let selector = format!("phone-pill-{index}");
        let go = entity.clone();
        let held = entity.clone();
        let hold = target.is_some().then(|| {
            touch::on_hold(move |_, _, cx| {
                held.update(cx, |ws, cx| {
                    ws.phone.card = Some(Card::Paper(index - 1));
                    cx.notify();
                })
            })
        });
        let pill = if on {
            glass::glass_box(
                id,
                Kind::Rest,
                Mode::default(),
                false,
                Spec::new(Tone::Clear, PILL_H / 2.0).ground(Ground::Uneven),
                window,
                cx,
            )
            .flex_none()
            .h(px(PILL_H))
            .max_w(px(PILL_MAX))
            .min_w_0()
            .pl(px(11.0))
            .pr(px(14.0))
            .rounded_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(7.0))
            .child(div().flex_none().child(mark(p.ink(1).solid())))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_role(Role::Structure)
                    .type_px(s.body, s.line_body)
                    .text_color(p.ink(if preview { 3 } else { 1 }).solid())
                    .child(name.clone()),
            )
        } else {
            div()
                .id(id)
                .relative()
                .flex_none()
                .w(px(MARK_W))
                .h(px(BUTTON))
                .flex()
                .items_center()
                .justify_center()
                .child(mark(p.ink(3).solid()))
        };
        row = row.child(
            pill.debug_selector(move || selector)
                .role(gpui::Role::Button)
                .aria_label(name)
                .on_click(move |e, window, cx| {
                    go.update(cx, |ws, cx| {
                        if e.click_count() > 1 && ws.front_paper() == index {
                            ws.keep_paper(index, cx);
                        } else {
                            ws.bring_paper(index, window, cx);
                        }
                    })
                })
                .children(hold),
        );
    }
    row.into_any_element()
}

impl Workspace {
    /// The front paper among the open ones: Project Home is the first.
    pub(super) fn front_paper(&self) -> usize {
        self.nav.active_index().map_or(0, |i| i + 1)
    }

    /// Keeps paper `index` (0 is Project Home, always there): the next page
    /// opened comes beside it, not in its place.
    pub(super) fn keep_paper(&mut self, index: usize, cx: &mut Context<Self>) {
        let target = index
            .checked_sub(1)
            .and_then(|i| self.nav.tabs().get(i))
            .map(|tab| tab.focused().target.clone());
        if let Some(target) = target {
            self.promote(&target, cx);
        }
    }

    /// Brings paper `index` forward (0 is Project Home), alone.
    pub(super) fn bring_paper(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stand_at(Stand::Paper, window, cx);
        match index.checked_sub(1) {
            None => window.dispatch_action(Box::new(ShowProjectHome), cx),
            Some(i) => {
                self.nav.activate(i);
                self.changed(cx);
            }
        }
    }
}

/// The timeline from the foot, its top at `top`.
pub(super) fn timeline(
    ws: &mut Workspace,
    top: f32,
    window_h: f32,
    foot_h: f32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let p = Theme::of(window, cx).palette;
    let view = super::super::bottom::phone_view(ws, window, cx)?;
    let head = ws.foot_head();
    // Rising, it is laid out as tall as its half at once, and only shows
    // as much as has risen.
    let height = (window_h - top).max((window_h * (1.0 - stand::PAPER_SHARE)).round());
    let radius = FOOT_RADIUS * (top / (window_h * 0.1)).clamp(0.0, 1.0);
    Some(
        glass::surface(
            Ground::flat(p.desk),
            div()
                .id("phone-timeline")
                .debug_selector(|| "phone-timeline".into())
                .absolute()
                .left_0()
                .right_0()
                .top(px(top))
                .h(px(height))
                .rounded_t(px(radius))
                .shadow(float_shadow(p))
                .bg(p.desk.solid())
                .occlude()
                .overflow_hidden()
                .flex()
                .flex_col()
                .pt(px(head))
                .pb(px(foot_h))
                .child(
                    div()
                        .flex_none()
                        .h(px(GRAB))
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .w(px(36.0))
                                .h(px(4.0))
                                .rounded_full()
                                .bg(p.ink(1).alpha(0.18)),
                        ),
                )
                .child(div().flex_1().min_h_0().w_full().child(view)),
        )
        .into_any_element(),
    )
}
