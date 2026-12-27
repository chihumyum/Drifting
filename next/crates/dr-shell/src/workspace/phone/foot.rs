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
    tokens::{Palette, TypeScale, motion},
    touch::{self, pill},
};
use gpui::{
    AnyElement, App, Context, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Point, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, TextRun, Window, div, linear_color_stop,
    linear_gradient, prelude::FluentBuilder as _, px,
};

use super::super::papers::{Face, centered};
use super::super::sidebar::Side;
use super::super::{Workspace, chrome};
use super::cards::{self, Card};
use super::stand::{self, Stand};
use super::{FOOT_RADIUS, FOOT_ROW, GRAB, ROUND, ROUND_APART, ROUND_SIDE, Room};
use crate::strings::t;

/// A paper's mark in the row, before its name is out.
const MARK_W: f32 = 34.0;
/// Half of a pair of moons: its two buttons overlap a little.
const HALF_MOON: f32 = 34.0;
const MOON: f32 = 24.0;
/// Room between the pills and the rounds they go on under.
const PILL_PAD: f32 = 4.0;

/// The row's measures: the whole of it, and as small as it is once the page
/// is read on, the front one by its name and the others by their marks (the
/// author, 2026-12-27: 「当前打开的药丸向下收、变小，字也变小，居中；别的药丸变
/// 成记号，也变小」).
#[derive(Clone, Copy)]
struct Cut {
    height: f32,
    /// The room a mark alone has.
    alone: f32,
    /// A mark's size, of its own.
    mark: f32,
    /// From the pill's edges to what is in it.
    side: f32,
    /// From what the mark shows to the name.
    gap: f32,
    words: f32,
    line: f32,
}

/// The front pill's height in the small row, and what is left over it.
const SMALL: f32 = 26.0;
const SMALL_OVER: f32 = 10.0;

impl Cut {
    /// `whole` of the way from the small one to the whole one.
    fn at(whole: f32, s: &TypeScale) -> Cut {
        let between = |small: f32, full: f32| small + (full - small) * whole;
        Cut {
            height: between(SMALL, pill::HEIGHT),
            alone: between(24.0, MARK_W),
            mark: between(0.8, 1.0),
            side: between(10.0, pill::SIDE),
            gap: between(6.0, pill::GAP),
            words: between(s.caption - 1.0, s.body),
            line: between(s.line_caption, s.line_body),
        }
    }

    /// The room round a name whose mark shows `ink` of itself.
    fn around(&self, ink: f32) -> f32 {
        2.0 * self.side + ink * self.mark + self.gap
    }

    /// What the slot of that mark leaves clear on either side.
    fn clear(&self, ink: f32) -> f32 {
        (pill::MARK - ink * self.mark) / 2.0
    }
}

/// One paper's pill, as it comes to be what it is.
struct Opening {
    /// A new one grows out of its mark.
    grown: Tween,
    /// It is the front one, whose name stays.
    front: Tween,
}

#[derive(Clone, Copy)]
struct Opened {
    grown: f32,
    front: f32,
}

impl Opened {
    /// From its mark alone to its name beside it, in a row `whole` so far:
    /// the front one always, the others as far as the row is.
    fn at(self, whole: f32) -> f32 {
        self.grown * (self.front + (1.0 - self.front) * whole)
    }
}

/// Where a pill's parts are in the row.
#[derive(Clone, Copy)]
struct Lay {
    /// The room it takes, with what is between it and the next.
    cell: f32,
    apart: f32,
    /// From its edge to its mark's slot.
    lead: f32,
    /// From that slot to its name.
    gap: f32,
    words: f32,
}

impl Lay {
    fn new(
        (face, ink): (&Face, f32),
        opened: Opened,
        whole: f32,
        theme: &Theme,
        window: &Window,
    ) -> Lay {
        let cut = Cut::at(whole, &theme.scale);
        let full = pill_width(face, ink, cut, theme, window);
        let open = opened.at(whole);
        // Its mark stays in the middle of what a mark alone takes.
        let alone = (cut.alone - pill::MARK) / 2.0;
        Lay {
            cell: cut.alone + (full + pill::APART - cut.alone) * open,
            apart: pill::APART * open,
            lead: alone + (cut.side - cut.clear(ink) - alone) * open,
            gap: cut.gap - cut.clear(ink),
            words: (full - cut.around(ink)).max(0.0),
        }
    }

    /// `whole` of the way from this to `to`, all of it in a straight line.
    fn towards(self, to: Lay, whole: f32) -> Lay {
        let between = |a: f32, b: f32| a + (b - a) * whole;
        Lay {
            cell: between(self.cell, to.cell),
            apart: between(self.apart, to.apart),
            lead: between(self.lead, to.lead),
            gap: between(self.gap, to.gap),
            words: between(self.words, to.words),
        }
    }
}

/// The room of the small row, and of the whole one.
#[derive(Clone, Copy)]
struct Rooms {
    small: f32,
    whole: f32,
}

/// The row of open papers: all of them, sliding along under a finger once
/// they are more than fit.
#[derive(Default)]
pub(super) struct Pills {
    scroll: ScrollHandle,
    open: HashMap<String, Opening>,
    /// The front paper, the width of each open pill (its name is read after
    /// the first frames) and the row's own width, when it last went to the
    /// front one.
    shown: Option<(Option<usize>, Vec<i32>, i32)>,
    /// The row keeps the front one in its middle while the pills open.
    following: bool,
    /// Where that is.
    along: f32,
    /// On its way there.
    glide: RowGlide,
}

impl Pills {
    /// Whether there are more papers than the row holds, as last drawn.
    pub(super) fn slide(&self) -> bool {
        self.scroll.max_offset().x > px(0.5)
    }

    /// How far each of `faces` has grown, and how far it is the one in
    /// `front`. Whether one is on its way.
    fn opened(
        &mut self,
        faces: &[Face],
        front: Option<usize>,
        reduce: bool,
    ) -> (Vec<Opened>, bool) {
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
                let to = if front == Some(i) { 1.0 } else { 0.0 };
                let new = || Opening {
                    grown: Tween::still(if more { 0.0 } else { 1.0 }),
                    front: Tween::still(to),
                };
                let mut one = self.open.remove(&face.key).unwrap_or_else(new);
                (one.grown).retarget_motion(1.0, now, motion::DOCK_PILL, reduce);
                (one.front).retarget_motion(to, now, motion::DOCK_PILL, reduce);
                moving |= !one.grown.settled(now) || !one.front.settled(now);
                let opened = Opened {
                    grown: one.grown.value(now),
                    front: one.front.value(now),
                };
                open.insert(face.key.clone(), one);
                opened
            })
            .collect();
        self.open = open;
        (opened, moving)
    }

    /// Brings the paper in front into the middle of a row `room` wide, when
    /// it is another one than before, papers came or went or got another name:
    /// the row slides there. Drawn for the first time, or made wider or
    /// narrower while it was there, it is there at once. All of it is the
    /// whole row's, `named` the widths its pills come to and `widths` what
    /// they have now: as the page is read on nothing slides. Whether it is on
    /// its way.
    fn bring(
        &mut self,
        front: Option<usize>,
        named: &[f32],
        widths: &[f32],
        moving: bool,
        room: f32,
        reduce: bool,
    ) -> bool {
        let named = named.iter().map(|w| w.round() as i32).collect();
        let shown = Some((front, named, room.round() as i32));
        // The 「新建」 page stands after the last.
        let front = front.unwrap_or(widths.len());
        let along = -stand::pills_along(widths, front, room);
        if self.shown != shown {
            let at = f32::from(self.scroll.offset().x);
            let turned = self
                .shown
                .as_ref()
                .is_none_or(|was| was.2 != room.round() as i32 && (at - self.along).abs() < 1.0);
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
        self.along = along;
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
        let there = self.phone.ways.around.there();
        let [left, right] =
            [Side::Left, Side::Right].map(|side| moons_width(self, side, stand) * there);
        let new = (ROUND_APART + ROUND) * there;
        x > ROUND_SIDE + left && x < w - ROUND_SIDE - right - new
    }

    /// How much of the window's foot is the row's.
    pub(super) fn row_height(&self) -> f32 {
        let small = self.small_row_up() + SMALL + SMALL_OVER;
        small + (self.phone.room.foot_height() - small) * self.phone.ways.around.there()
    }

    /// How far over the window's foot the small row stands: just clear of the
    /// system's own line, which ends 13 up on an iPhone (of the 34 it keeps
    /// free) and 14 up on an Android phone (of 24), or of its buttons (48).
    fn small_row_up(&self) -> f32 {
        match self.phone.room.foot {
            foot if foot > 40.0 => foot - 9.0,
            foot if foot > 0.0 => 17.0,
            _ => 6.0,
        }
    }

    /// A finger held on the pill at `index`: what ⋯ opens, for that paper,
    /// which comes to the front for it (the author, 2026-12-27: 「长按哪个药丸
    /// 改为和点三点按钮一样，唤出那个菜单来」).
    fn paper_card(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.bring_paper(index, window, cx);
        self.show_card(Some(Card::Page), cx);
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
/// 的不透明度，然后移除它们的实色背景」). As a page is read on, its rounds
/// go and the papers alone are left, small and low in the window's middle; a
/// tap anywhere on it brings it all back.
pub(super) fn row(
    ws: &mut Workspace,
    stand: Stand,
    room: Room,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let height = ws.row_height();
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
    let (there, faded) = (ws.phone.ways.around.there(), ws.phone.ways.around.faded());
    let left = moons(ws, Side::Left, stand, window, cx);
    let right = (faded > 0.0).then(|| moons(ws, Side::Right, stand, window, cx));
    let [left_w, right_w] = [Side::Left, Side::Right].map(|side| moons_width(ws, side, stand));
    let w = f32::from(window.viewport_size().width);
    let small = w - 2.0 * ROUND_SIDE - 2.0 * PILL_PAD;
    let rooms = Rooms {
        small,
        whole: small - (left_w + right_w + ROUND_APART + ROUND),
    };
    let papers = papers(ws, rooms, window, cx);
    // The pills go on under the rounds beside them.
    let papers = PillRow::new("phone-papers", &ws.phone.pills.scroll, papers)
        .before(left_w - ROUND)
        .end(ROUND_APART + right_w)
        .there(there, faded)
        .ground(ground)
        .leading(Some(left))
        .trailing(Some(new.bg(cover).into_any_element()));
    // Where the middle of it is over the window's foot.
    let up = {
        let small = ws.small_row_up() + SMALL / 2.0;
        small + (room.foot_height() - FOOT_ROW / 2.0 - small) * there
    };
    let top = height - up - FOOT_ROW / 2.0;
    let whole = cx.entity();
    div()
        .id("phone-foot")
        .debug_selector(|| "phone-foot".into())
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(height))
        .occlude()
        .when(there < 0.5, |el| {
            el.on_click(move |_, _, cx| {
                whole.update(cx, |ws, cx| {
                    ws.phone.ways.around.come();
                    cx.notify();
                })
            })
        })
        .child(
            div()
                .absolute()
                .top(px(top))
                .left_0()
                .right_0()
                .h(px(FOOT_ROW))
                .px(px(ROUND_SIDE))
                .flex()
                .flex_row()
                .items_center()
                .child(div().flex_1().min_w_0().child(papers)),
        )
        .children(right.map(|right| {
            div()
                .absolute()
                .top(px(top + (FOOT_ROW - ROUND) / 2.0))
                .right(px(ROUND_SIDE))
                .opacity(faded)
                .child(right)
        }))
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

/// How wide `face`'s pill is with its name, its mark showing `ink`: as wide as
/// the name is, up to [`pill::MAX`].
fn pill_width(face: &Face, ink: f32, cut: Cut, theme: &Theme, window: &Window) -> f32 {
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
    let words = f32::from(words) * cut.words / theme.scale.body;
    // A little over: a name is not cut by a fraction.
    (cut.around(ink) + words.ceil() + 1.0).min(pill::MAX)
}

/// The open papers, in the middle of the row's `rooms`: all of them by name,
/// or, while the page is read on, the front one alone and small, the others by
/// their marks (the author, 2026-12-27: 「当前entry药丸依然展示全名，只有其他药
/// 丸变成记号」). Both rows are laid out, and between them every pill goes in
/// a straight line from its place in the one to its place in the other (「直接
/// 知道最终目标位置来计算放大缩小，而不是……一边变大，一边重新左右调整定位」). A
/// preview, whose place the next page opened takes, has a hollow mark and a
/// paler name, and a second tap on it keeps it, as a double click does in the
/// desktop's dock.
fn papers(
    ws: &mut Workspace,
    rooms: Rooms,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let book = ws.book.clone();
    let faces = ws.faces(cx);
    let front = ws.front_paper();
    let reduce = theme.reduce_motion;
    let there = ws.phone.ways.around.there();
    let cut = Cut::at(there, &s);
    let (opened, moving) = ws.phone.pills.opened(&faces, front, reduce);
    anim::keep_going(moving, window);
    let inks: Vec<f32> = faces.iter().map(|face| face.mark_width(&book)).collect();
    let marked = || faces.iter().zip(inks.iter().copied());
    let lay = |whole: f32| -> Vec<Lay> {
        (marked().zip(&opened))
            .map(|(face, opened)| Lay::new(face, *opened, whole, &theme, window))
            .collect()
    };
    let (small, whole) = (lay(0.0), lay(1.0));
    let named: Vec<f32> = marked()
        .map(|(face, ink)| pill_width(face, ink, Cut::at(1.0, &s), &theme, window))
        .collect();
    let cells: Vec<f32> = whole.iter().map(|lay| lay.cell).collect();
    let going = ws
        .phone
        .pills
        .bring(front, &named, &cells, moving, rooms.whole, reduce);
    anim::keep_going(going, window);
    // The whole row begins where its pills are in the middle of it, or at its
    // start, slid along, once they are more than fit.
    let over = cells.iter().sum::<f32>() - rooms.whole;
    let (most, start) = (over.max(0.0), (-over / 2.0).max(0.0));
    let along = f32::from(ws.phone.pills.scroll.offset().x).clamp(-most, 0.0);
    // The small one has the front paper in its very middle, however many are
    // on either side, and slides nowhere.
    let (mut before, mut middle, mut fronts) = (0.0, 0.0, 0.0);
    for (lay, opened) in small.iter().zip(&opened) {
        middle += opened.front * (before + lay.cell / 2.0);
        fronts += opened.front;
        before += lay.cell;
    }
    middle += (1.0 - fronts).max(0.0) * before / 2.0;
    let small_start = rooms.small / 2.0 - middle - along;
    let mut left = small_start + (start - small_start) * there;
    let room = rooms.small + (rooms.whole - rooms.small) * there;
    // On the way the widths are no whole pixels: rounded, they would leave
    // too little to slide, and the row would not be back where it was.
    let spare = f32::from(most > 0.0 && there < 1.0) * 2.0;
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
        .relative()
        .w(px(room + most + spare))
        .h(px(ROUND))
        .mx(px(PILL_PAD));
    // Each is put where it is to be: in a row of them the rounding of one
    // to whole pixels would push all after it.
    for (index, face) in faces.into_iter().enumerate() {
        let on = front == Some(index);
        let open = opened[index].at(there);
        let lay = small[index].towards(whole[index], there);
        let ink = |on: bool| if on { 1 } else { 2 };
        let tone = face.color(&book).map_or(Tone::Clear, Tone::Color);
        let spec = Spec::new(tone, cut.height / 2.0)
            .ground(Ground::Uneven)
            .origin(glass::SAMPLE_ORIGINS[index % 4]);
        let mark = face.mark(
            format!("phone-paper-mark-{index}"),
            &book,
            p.ink(ink(on)).solid(),
            cut.mark,
        );
        let selector = format!("phone-pill-{index}");
        let (go, held) = (entity.clone(), entity.clone());
        // In the small row a tap is the row's, and nothing is held.
        let small = there < 0.5;
        let does = !small && cards::has_actions(face.target.as_ref(), cx);
        // Going, it is out of the way before its glass is.
        let clear = ((open - 0.45) / 0.55).clamp(0.0, 1.0);
        let name = (clear > 0.0).then(|| {
            div()
                .flex_none()
                .ml(px(lay.gap))
                .w(px(lay.words))
                .truncate()
                .font_role(Role::Structure)
                .type_px(cut.words, cut.line)
                .text_color(p.ink(if face.preview { 3 } else { ink(on) }).solid())
                .when(clear < 1.0, |el| el.opacity(clear))
                .child(face.name.clone())
        });
        let id = ElementId::Name(format!("phone-pill-{}", face.key).into());
        let state = glass::use_state(
            id.clone(),
            Kind::Rest,
            Mode::default(),
            on && !wave.travelling(),
            theme,
            window,
            cx,
        );
        // A mark alone lies on the paper as it is (the author, 2026-12-27:
        // 「为什么没展开的药丸需要加小圆药丸底？不加也行吧」).
        let glass = (open > 0.0).then(|| {
            div()
                .absolute()
                .inset_0()
                .rounded_full()
                .bg(cover)
                .opacity(open * open)
                .child(glass::layer(state.clone(), spec, theme))
        });
        let pill = glass::wire(div().id(id).absolute().children(glass), &state, true)
            .debug_selector(move || selector)
            .left(px(left + lay.apart / 2.0))
            .top(px((ROUND - cut.height) / 2.0))
            .w(px(lay.cell - lay.apart))
            .h(px(cut.height))
            .pl(px(lay.lead))
            .rounded_full()
            .overflow_hidden()
            .flex()
            .flex_row()
            .items_center()
            .child(wave.over(index, spec, p))
            .child(centered(mark, pill::MARK))
            .children(name)
            .role(gpui::Role::Button)
            .aria_label(face.name)
            .when(!small, |el| {
                el.on_click(move |e, window, cx| {
                    go.update(cx, |ws, cx| {
                        if e.click_count() > 1 && ws.front_paper() == Some(index) {
                            ws.keep_paper(index, cx);
                        } else {
                            ws.bring_paper(index, window, cx);
                        }
                    })
                })
            })
            .when(does, |el| {
                el.child(touch::on_hold(move |_, window, cx| {
                    held.update(cx, |ws, cx| ws.paper_card(index, window, cx))
                }))
            });
        left += lay.cell;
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
