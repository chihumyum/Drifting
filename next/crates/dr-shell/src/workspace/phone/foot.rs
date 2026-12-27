//! The phone's foot: the row under the thumb (the moons, the open papers, a
//! new one), and the timeline that rises from it.

use std::collections::HashMap;

use dr_i18n::keys;
use dr_ui::{
    Theme,
    anim::{self, Tween},
    components::{PillRow, PillWave, RowGlide, menu::float_shadow},
    fonts::{Role, weight},
    glass::{self, Ground, Kind, Mode, Spec, Tone},
    sand::{self, Icon},
    style::DrStyled,
    tokens::{Palette, motion},
    touch::{self, pill},
};
use gpui::{
    AnyElement, App, Context, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Point, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, TextRun, Window, div, linear_color_stop,
    linear_gradient, prelude::FluentBuilder as _, px,
};

use super::super::sidebar::Side;
use super::super::{Workspace, chrome};
use super::papers::{Face, centered};
use super::stand::{self, Stand};
use super::{FOOT_RADIUS, FOOT_ROW, GRAB, ROUND, ROUND_APART, ROUND_SIDE, Room};
use crate::strings::t;

/// A paper's mark in the row.
const MARK_W: f32 = 34.0;
/// Half of a pair of moons: its two buttons overlap a little.
const HALF_MOON: f32 = 34.0;
const MOON: f32 = 24.0;
/// Room between the pills and the rounds they go on under.
const PILL_PAD: f32 = 4.0;

/// The row of open papers: all of them, sliding along under a finger once
/// they are more than fit.
#[derive(Default)]
pub(super) struct Pills {
    scroll: ScrollHandle,
    /// How far each paper's pill is open, from its mark alone to its name
    /// beside it.
    open: HashMap<String, Tween>,
    /// The front paper, the width of each open pill (its name is read after
    /// the first frames), whether all were open, and the row's own width, when
    /// it last went to the front one.
    shown: Option<(Option<usize>, Vec<i32>, bool, i32)>,
    /// The row keeps the front one in its middle while the pills open.
    following: bool,
    /// On its way there.
    glide: RowGlide,
}

impl Pills {
    /// Whether there are more papers than the row holds, as last drawn.
    pub(super) fn slide(&self) -> bool {
        self.scroll.max_offset().x > px(0.5)
    }

    /// How far each of `faces` is open now, all of them or the one in
    /// `front`; whether one is on its way.
    fn opened(
        &mut self,
        faces: &[Face],
        front: Option<usize>,
        all: bool,
        reduce: bool,
    ) -> (Vec<f32>, bool) {
        let now = anim::now();
        // One paper more grows out of its mark; one in another's place (a
        // preview's) is there as that was.
        let more = faces.len() > self.open.len() && !self.open.is_empty();
        let mut open = HashMap::with_capacity(faces.len());
        let mut moving = false;
        let opened = faces
            .iter()
            .enumerate()
            .map(|(i, face)| {
                let to = if all || front == Some(i) { 1.0 } else { 0.0 };
                let new = || Tween::still(if more { 0.0 } else { to });
                let mut tween = self.open.remove(&face.key).unwrap_or_else(new);
                tween.retarget_motion(to, now, motion::DOCK_PILL, reduce);
                moving |= !tween.settled(now);
                let value = tween.value(now);
                open.insert(face.key.clone(), tween);
                value
            })
            .collect();
        self.open = open;
        (opened, moving)
    }

    /// Brings the paper in front into the middle of a row `room` wide, when
    /// it is another one than before, papers came or went or got another name
    /// (`full` are their open pills' widths) or their pills opened: the row
    /// slides there. Drawn for the first time or turned with the window, it
    /// is there at once. Whether it is on its way.
    #[allow(clippy::too_many_arguments)]
    fn bring(
        &mut self,
        front: Option<usize>,
        all: bool,
        full: &[f32],
        widths: &[f32],
        moving: bool,
        room: f32,
        reduce: bool,
    ) -> bool {
        let full = full.iter().map(|w| w.round() as i32).collect();
        let shown = Some((front, full, all, room.round() as i32));
        // The 「新建」 page stands after the last.
        let front = front.unwrap_or(widths.len());
        let along = -stand::pills_along(widths, front, room);
        if self.shown != shown {
            let turned = self.shown.as_ref().map(|was| was.3) != Some(room.round() as i32);
            self.shown = shown;
            self.glide.stop();
            self.following = turned || reduce;
            if !self.following {
                self.glide.go(&self.scroll, along);
            }
        }
        if self.following {
            self.following = moving;
            self.scroll.set_offset(gpui::point(px(along), px(0.0)));
        }
        self.glide.aim(along);
        let most = widths.iter().sum::<f32>() - room;
        self.glide.step(&self.scroll, most)
    }
}

impl Workspace {
    /// Whether `at` is over the papers between the rounds of the row.
    pub(super) fn on_pills(&self, at: Point<Pixels>, stand: Stand, window: &Window) -> bool {
        let w = f32::from(window.viewport_size().width);
        let x = f32::from(at.x);
        let [left, right] = [Side::Left, Side::Right].map(|side| moons_width(self, side, stand));
        x > ROUND_SIDE + left && x < w - ROUND_SIDE - right - ROUND_APART - ROUND
    }

    /// Every pill with its name, as they are at first (the author,
    /// 2026-12-27: 「要不直接让底部药丸默认全都展开得了」), or the front one
    /// alone: a finger held on one turns it over. Kept with the book's layout.
    pub(super) fn turn_pills(&mut self, cx: &mut Context<Self>) {
        self.papers_marked = !self.papers_marked;
        self.changed(cx);
    }
}

/// What a panel or the timeline scrolls goes out over the row's room, which
/// they keep clear: on their own ground, so it goes where they go. A paper
/// scrolls on under the row.
pub(super) fn fade(p: &Palette, up: f32) -> impl IntoElement {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(up))
        .h(px(stand::BAR_FADE))
        .bg(linear_gradient(
            180.0,
            linear_color_stop(p.desk.alpha(0.0), 0.0),
            linear_color_stop(p.desk.solid(), 1.0),
        ))
}

/// The row at the window's foot. It has no ground of its own: its rounds and
/// pills lie on whatever is under them, each on as much of the paper's as the
/// desktop's pills (the author, 2026-12-27: 「那些按钮也和桌面端底部药丸有同样
/// 的不透明度，然后移除它们的实色背景」).
pub(super) fn row(
    ws: &mut Workspace,
    stand: Stand,
    room: Room,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let height = room.foot_height();
    let p = Theme::of(window, cx).palette;
    let (ground, cover) = (super::paper_ground(ws, p), super::cover(ws, p));
    let entity = cx.entity();
    let new = button(
        "phone-new",
        Icon::Plus,
        ws.nav.creating() && stand == Stand::Paper,
        t(cx, keys::shell_ui::NEW_ENTRY_PLAIN),
        move |window, cx| entity.update(cx, |ws, cx| ws.new_paper(window, cx)),
        window,
        cx,
    );
    let left = moons(ws, Side::Left, stand, window, cx);
    let right = moons(ws, Side::Right, stand, window, cx);
    let [left_w, right_w] = [Side::Left, Side::Right].map(|side| moons_width(ws, side, stand));
    let between = left_w + right_w + ROUND_APART + ROUND;
    let w = f32::from(window.viewport_size().width);
    let papers = papers(
        ws,
        w - 2.0 * ROUND_SIDE - between - 2.0 * PILL_PAD,
        window,
        cx,
    );
    // The pills go on under the rounds beside them.
    let papers = PillRow::new("phone-papers", &ws.phone.pills.scroll, papers)
        .before(left_w - ROUND)
        .ground(ground)
        .leading(Some(left))
        .trailing(Some(new.bg(cover).into_any_element()));
    div()
        .id("phone-foot")
        .debug_selector(|| "phone-foot".into())
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(height))
        .occlude()
        .overflow_hidden()
        .child(
            div()
                .h(px(FOOT_ROW))
                .px(px(ROUND_SIDE))
                .gap(px(ROUND_APART))
                .flex()
                .flex_row()
                .items_center()
                .child(div().flex_1().min_w_0().child(papers))
                .child(right),
        )
        .child(touch::fixed())
        .into_any_element()
}

/// A round of the row, and of the one the spread papers have in its place.
/// What it lies on is the caller's to say.
pub(super) fn button(
    id: &'static str,
    icon: Icon,
    selected: bool,
    label: SharedString,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let p = Theme::of(window, cx).palette;
    let ink = p.ink(if selected { 1 } else { 2 }).solid();
    glass::glass_box(
        id,
        Kind::Rest,
        Mode::default(),
        selected,
        Spec::new(Tone::Clear, ROUND / 2.0).ground(Ground::Uneven),
        window,
        cx,
    )
    .debug_selector(move || id.into())
    .flex_none()
    .size(px(ROUND))
    .rounded_full()
    .flex()
    .items_center()
    .justify_center()
    .role(gpui::Role::Button)
    .aria_label(label)
    .on_click(move |_, window, cx| on_click(window, cx))
    .child(sand::icon(icon, 22.0, ink))
}

/// Whether the moon of `side` is a pair.
fn paired(ws: &Workspace, side: Side, stand: Stand) -> bool {
    stand.side() == Some(side) && ws.phone_fills()
}

fn moons_width(ws: &Workspace, side: Side, stand: Stand) -> f32 {
    if paired(ws, side, stand) {
        2.0 * HALF_MOON
    } else {
        ROUND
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
    let cover = super::cover(ws, p);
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
            .h(px(ROUND))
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
            Spec::new(Tone::Clear, ROUND / 2.0).ground(Ground::Uneven),
            window,
            cx,
        )
        .debug_selector(move || id.into())
        .flex_none()
        .size(px(ROUND))
        .rounded_full()
        .bg(cover)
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
        Spec::new(Tone::Clear, ROUND / 2.0).ground(Ground::Uneven),
        window,
        cx,
    )
    .flex_none()
    .h(px(ROUND))
    .px(px(4.0))
    .rounded_full()
    .bg(cover)
    .flex()
    .flex_row()
    .map(|el| match side {
        Side::Left => el.child(crescent).child(full.ml(px(-8.0))),
        Side::Right => el.child(full).child(crescent.ml(px(-8.0))),
    })
    .into_any_element()
}

/// How wide `face`'s pill is with its name: as wide as the name is, up to
/// [`pill::MAX`].
fn pill_width(face: &Face, theme: &Theme, window: &Window) -> f32 {
    if face.name.is_empty() {
        return MARK_W;
    }
    // One line, whatever was typed.
    let name: SharedString = match face.name.find('\n') {
        Some(end) => face.name[..end].to_owned().into(),
        None => face.name.clone(),
    };
    let run = TextRun {
        len: name.len(),
        font: Role::Structure.font(weight::REGULAR),
        color: theme.palette.ink(1).solid(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let words = window
        .text_system()
        .shape_line(name, px(theme.scale.body), &[run], None)
        .width();
    let around = pill::BEFORE + pill::MARK + pill::GAP + pill::AFTER;
    // A little over: a name is not cut by a fraction.
    (around + f32::from(words).ceil() + 1.0).min(pill::MAX)
}

/// The open papers, in the middle of a row at least `room` wide: the front
/// one by name, the others by their marks, or all of them by name
/// ([`Workspace::turn_pills`]). A preview, whose place the next page opened
/// takes, has a hollow mark and a paler name, and a second tap on it keeps
/// it, as a double click does in the desktop's dock.
fn papers(
    ws: &mut Workspace,
    room: f32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let book = ws.book.clone();
    let faces = ws.faces(cx);
    let front = ws.front_paper();
    let all = !ws.papers_marked;
    let (opened, moving) = ws
        .phone
        .pills
        .opened(&faces, front, all, theme.reduce_motion);
    anim::keep_going(moving, window);
    let full: Vec<f32> = faces
        .iter()
        .map(|face| pill_width(face, &theme, window))
        .collect();
    let cells: Vec<f32> = full
        .iter()
        .zip(&opened)
        .map(|(full, open)| MARK_W + (full + pill::APART - MARK_W) * open)
        .collect();
    let reduce = theme.reduce_motion;
    let going = ws
        .phone
        .pills
        .bring(front, all, &full, &cells, moving, room, reduce);
    anim::keep_going(going, window);
    let cover = super::cover(ws, p);
    let keys = faces
        .iter()
        .map(|face| ElementId::Name(face.key.clone().into()))
        .collect();
    let row_scroll = ws.phone.pills.scroll.clone();
    let wave = PillWave::between(
        "phone-papers-wave",
        keys,
        front,
        Some(&row_scroll),
        window,
        cx,
    );
    let entity = cx.entity();
    let mut row = div()
        .flex_none()
        .min_w(px(room))
        .h(px(ROUND))
        .mx(px(PILL_PAD))
        .flex()
        .flex_row()
        .items_center()
        .justify_center();
    for (index, face) in faces.into_iter().enumerate() {
        let on = front == Some(index);
        let open = opened[index];
        let ink = |on: bool| if on { 1 } else { 2 };
        // A mark alone lies on the paper as it is (the author, 2026-12-27:
        // 「为什么没展开的药丸需要加小圆药丸底？不加也行吧」).
        let named = on || all;
        let tone = face.color(&book).map_or(Tone::Clear, Tone::Color);
        let spec = Spec::new(tone, pill::HEIGHT / 2.0)
            .ground(Ground::Uneven)
            .origin(glass::SAMPLE_ORIGINS[index % 4]);
        let mark = face.mark(
            format!("phone-paper-mark-{index}"),
            &book,
            p.ink(ink(on)).solid(),
        );
        let selector = format!("phone-pill-{index}");
        let (go, held) = (entity.clone(), entity.clone());
        let words = full[index] - pill::BEFORE - pill::MARK - pill::GAP - pill::AFTER;
        let apart = pill::APART * open;
        let name = (open > 0.0).then(|| {
            div()
                .flex_none()
                .w(px(words.max(0.0)))
                .truncate()
                .font_role(Role::Structure)
                .type_px(s.body, s.line_body)
                .text_color(p.ink(if face.preview { 3 } else { ink(on) }).solid())
                .when(open < 1.0, |el| el.opacity(open))
                .child(face.name.clone())
        });
        let pill = glass::glass_box(
            ElementId::Name(format!("phone-pill-{}", face.key).into()),
            if named { Kind::Rest } else { Kind::Hidden },
            Mode::default(),
            on && !wave.travelling(),
            spec,
            window,
            cx,
        )
        .debug_selector(move || selector)
        .flex_none()
        .w(px(cells[index] - apart))
        .h(px(pill::HEIGHT))
        .mx(px(apart / 2.0))
        // Its mark stays in the middle of what a mark alone takes.
        .pl(px(
            (MARK_W - pill::MARK) / 2.0 + (pill::BEFORE - (MARK_W - pill::MARK) / 2.0) * open
        ))
        .rounded_full()
        .when(named, |el| el.bg(cover))
        .overflow_hidden()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(pill::GAP))
        .child(wave.over(index, spec, p))
        .child(centered(mark, pill::MARK))
        .children(name)
        .role(gpui::Role::Button)
        .aria_label(face.name)
        .on_click(move |e, window, cx| {
            go.update(cx, |ws, cx| {
                if e.click_count() > 1 && ws.front_paper() == Some(index) {
                    ws.keep_paper(index, cx);
                } else {
                    ws.bring_paper(index, window, cx);
                }
            })
        })
        .child(touch::on_hold(move |_, _, cx| {
            held.update(cx, |ws, cx| ws.turn_pills(cx))
        }));
        row = row.child(pill);
    }
    row.into_any_element()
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
    // A tap on its grip: the whole window, or its half again.
    let (to, turn) = match ws.stand(cx) {
        Stand::FootFull => (Stand::Foot, keys::v5_fill::EXIT_FILL),
        _ => (Stand::FootFull, keys::v3_shell::EXPAND_TIMELINE),
    };
    let turn = t(cx, turn);
    let entity = cx.entity();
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
                        .id("phone-timeline-grip")
                        .debug_selector(|| "phone-timeline-grip".into())
                        .role(gpui::Role::Button)
                        .aria_label(turn)
                        .on_click(move |_, window, cx| {
                            entity.update(cx, |ws, cx| ws.stand_at(to, window, cx))
                        })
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
                .child(div().flex_1().min_h_0().w_full().child(view))
                .child(fade(p, foot_h)),
        )
        .into_any_element(),
    )
}
