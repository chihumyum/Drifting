//! The ways off a phone's page: back along the name that was followed to it,
//! and closing it.
//!
//! A name tapped in a text opens its entry in front of that text. While the
//! author is there, a button at the paper's foot, across from ⋯, has where
//! they came from and goes back to it: to the paragraph they were reading,
//! step by step if they followed more than one. Any other way to another
//! page is a new way, and the button goes.
//!
//! × is at the paper's upper right. Every page has it but Project Home while
//! nothing else is open; on the 「新建」 page it goes back to the one before.
//!
//! It is there with everything else that stands over a page ([`Around`]):
//! while the page's head shows, and as soon as a finger brings the page back
//! down. Read on, all of it is out of the way but the row of papers, small
//! ([`super::foot`]).

use std::time::{Duration, Instant};

use dr_i18n::keys;
use dr_ui::{
    Theme,
    anim::{self, Tween},
    fonts::Role,
    glass::{self, Ground, Kind, Mode, Spec, Tone},
    sand::{self, Icon},
    style::DrStyled,
    tokens::motion,
    touch,
};
use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_prose::layout::BookPos;

use super::super::editors::PageView;
use super::super::{Workspace, title_of};
use super::cards::{self, ROUND_UP};
use super::{ROUND, ROUND_SIDE};
use crate::nav::{Leaf, Open, Target};
use crate::strings::t;

/// How far the close button stands under the clock.
const CLOSE_DOWN: f32 = 4.0;
/// What a page's title keeps free for × at its right, inside the page's own
/// margin.
pub const TITLE_CLEAR: f32 = 30.0;
/// Where × ends, under the clock: what else stands at the paper's right edge
/// begins below it.
pub const CLOSE_FOOT: f32 = CLOSE_DOWN + ROUND;

/// A name followed: from where, to which page.
pub(super) struct Step {
    from: Leaf,
    to: Target,
    /// The paragraph at the top of the text it was in.
    place: Option<Place>,
}

/// A paragraph of the text of one of the page's modules, and how far below
/// the top of the window's its top was.
type Place = (String, (BookPos, f32));

#[derive(Default)]
pub(super) struct Ways {
    /// The names followed to the page in front, the last one last.
    steps: Vec<Step>,
    /// A page gone back to, and where in it, until its text is there.
    returning: Option<(Target, Place)>,
    pub around: Around,
}

/// How far a page is read for what stands over it to go, or to come again.
const WAY: f32 = 64.0;
/// A page moved further than this from one frame to the next was not read
/// there by a finger: it was opened at a place, or sent to one.
const LEAP: f32 = 480.0;
/// Let go on its way, it goes on to the nearer end after this long.
const REST: Duration = Duration::from_millis(70);
/// How far what fades on its way out also moves.
const ASIDE: f32 = 12.0;

/// How much is there of what stands over the page in front: ×, the round
/// buttons at its foot, and the row of papers, which is small without the
/// rest ([`super::foot`]). It goes with the finger that reads the page on and
/// comes with the one that brings it back, as Safari's bar does (the author,
/// 2026-12-27: 「移动端向下滑动的时候，底部的药丸和那些别的按钮就都隐藏起来……再
/// 向上滑动，底部的按钮就恢复原状，和右上角的关闭按钮一起显示出来」, 「参考
/// Safari吧」).
pub(super) struct Around {
    page: String,
    /// How far on the page was, and when it last moved.
    y: f32,
    moved: Instant,
    there: Tween,
    /// It was asked for: it stays until a finger moves the page again,
    /// however far that still goes on by itself (the author, 2026-12-27:
    /// 「点了一下上面的东西，就让药丸行展开，展开之后就别自动收起来。除非再滚动收
    /// 起」).
    asked: bool,
    reduce: bool,
}

impl Default for Around {
    fn default() -> Around {
        Around {
            page: String::new(),
            y: 0.0,
            moved: anim::now(),
            there: Tween::still(1.0),
            asked: false,
            reduce: false,
        }
    }
}

/// What the page in front is under.
#[derive(Clone, Copy, Default)]
pub(super) struct Hold {
    /// Something is over it, or it is written in: all of it is there.
    pub all: bool,
    /// A finger is on it.
    pub finger: bool,
}

impl Around {
    /// The page `page` is `y` px on. Whether it is to be asked again.
    fn at(&mut self, page: &str, y: f32, hold: Hold, reduce: bool, now: Instant) -> bool {
        self.reduce = reduce;
        let on = y - self.y;
        let leapt = self.page != page || on.abs() > LEAP;
        self.y = y;
        if leapt {
            page.clone_into(&mut self.page);
        }
        self.asked &= !hold.finger;
        let there = self.there.value(now);
        if hold.all || self.asked || leapt && y <= 0.0 {
            self.go(1.0, now);
        } else if !leapt && on != 0.0 {
            self.there = Tween::still((there - on / WAY).clamp(0.0, 1.0));
            self.moved = now;
        } else if self.there.settled(now) && there > 0.0 && there < 1.0 && !hold.finger {
            if now.saturating_duration_since(self.moved) < REST {
                return true;
            }
            self.go(if there > 0.5 || y <= 0.0 { 1.0 } else { 0.0 }, now);
        }
        !self.there.settled(now)
    }

    fn go(&mut self, to: f32, now: Instant) {
        self.there
            .retarget_motion(to, now, motion::dock::GROW, self.reduce);
    }

    /// How much of it is there now: 0 none, 1 all.
    pub fn there(&self) -> f32 {
        let there = self.there.value(anim::now());
        if self.reduce { there.round() } else { there }
    }

    /// What was asked for stays no longer than this.
    pub fn let_go(&mut self) {
        self.asked = false;
    }

    pub fn on_its_way(&self) -> bool {
        let there = self.there.value(anim::now());
        there > 0.0 && there < 1.0
    }

    /// The same for what fades: gone before the rest is.
    pub fn faded(&self) -> f32 {
        ((self.there() - 0.3) / 0.7).clamp(0.0, 1.0)
    }

    /// How far what fades is from its place.
    pub fn aside(&self) -> f32 {
        ASIDE * (1.0 - self.there())
    }

    /// All of it comes, and stays.
    pub fn come(&mut self) {
        self.asked = true;
        self.go(1.0, anim::now());
    }
}

impl Workspace {
    /// A name in the text in front was followed to `to`, which opens now.
    /// Only a phone has a use for it.
    pub fn name_followed(&mut self, to: &Target, cx: &App) {
        if !self.is_phone() {
            return;
        }
        let Some(from) = self.nav.active_tab().map(|tab| tab.focused().clone()) else {
            return;
        };
        if from.target.same_page(to) {
            return;
        }
        self.keep_steps();
        let place = self.editors.get(&from.target.key()).and_then(|page| {
            page.mounted
                .iter()
                .filter_map(|(module, text)| match &text.view {
                    PageView::Doc(text) => {
                        let place = text.read(cx).editor().read(cx).place()?;
                        Some((module.clone(), place))
                    }
                    // A whole book keeps where it was read itself.
                    PageView::Book(_) => None,
                })
                .min_by(|(_, (_, a)), (_, (_, b))| a.total_cmp(b))
        });
        self.phone.ways.steps.push(Step {
            from,
            to: to.clone(),
            place,
        });
    }

    /// Only while the page in front is the one the last name led to is there
    /// a way back.
    fn keep_steps(&mut self) {
        let there = |step: &Step| {
            self.nav
                .current()
                .is_some_and(|front| front.same_page(&step.to))
        };
        if self
            .phone
            .ways
            .steps
            .last()
            .is_some_and(|step| !there(step) || !self.book.exists(&step.from.target))
        {
            self.phone.ways.steps.clear();
        }
    }

    /// Whether the page in front was come to by a name in another.
    pub(in crate::workspace) fn came_by_name(&self) -> bool {
        self.phone.on && !self.phone.ways.steps.is_empty()
    }

    /// Back to where the name was that led here; whether one did.
    pub(super) fn back_along_name(&mut self, cx: &mut Context<Self>) -> bool {
        self.keep_steps();
        let Some(step) = self.phone.ways.steps.pop() else {
            return false;
        };
        let target = step.from.target;
        self.phone.ways.returning = step.place.map(|place| (target.clone(), place));
        let how = Open {
            preview: step.from.preview,
            ..Open::PREVIEW
        };
        self.open(target, how, cx);
        true
    }

    /// The page gone back to is where it was left, once its text is there.
    fn arrive(&mut self, cx: &mut Context<Self>) {
        let Some((target, place)) = self.phone.ways.returning.take() else {
            return;
        };
        if self.nav.current() != Some(&target) {
            return;
        }
        let text = self
            .editors
            .get(&target.key())
            .and_then(|page| page.mounted.get(&place.0))
            .map(|text| text.view.prose(cx));
        match text {
            Some(prose) => prose.update(cx, |e, cx| e.go_to_place(place.1, cx)),
            None => self.phone.ways.returning = Some((target, place)),
        }
    }

    /// Closes the page in front. One a name led to gives way to the page the
    /// name was in, if that is still open.
    pub(super) fn close_front(&mut self, cx: &mut Context<Self>) {
        let Some(front) = self.front_paper() else {
            self.leave_new(cx);
            return;
        };
        self.keep_steps();
        let from = self.phone.ways.steps.pop().map(|step| step.from.target);
        let open = from.and_then(|from| self.nav.tabs().iter().position(|t| t.contains(&from)));
        if let Some(open) = open {
            self.nav.activate(open);
        }
        self.close_paper(front, cx);
    }
}

/// What of these the page in front has now; asked once a frame, before the
/// paper is drawn.
pub(super) fn keep(ws: &mut Workspace, hold: Hold, window: &Window, cx: &mut Context<Workspace>) {
    ws.keep_steps();
    ws.arrive(cx);
    let (page, y) = ws.front_read(cx);
    let reduce = Theme::of(window, cx).reduce_motion;
    let around = &mut ws.phone.ways.around;
    let again = around.at(&page, y, hold, reduce, anim::now());
    anim::keep_going(again, window);
}

/// Back to where the author came from, at the paper's foot across from ⋯.
pub(super) fn back_button(
    ws: &Workspace,
    window_w: f32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let shown = ws.phone.ways.around.faded();
    if shown <= 0.0 {
        return None;
    }
    let from = &ws.phone.ways.steps.last()?.from.target;
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let name = title_of(&ws.book, from, cx);
    let label = format!("{} {name}", t(cx, keys::shell_ui::BACK_PLAIN));
    let cover = super::cover(ws, p);
    let entity = cx.entity();
    let room = window_w - ROUND_SIDE - cards::corner_width(ws, cx) - 4.0;
    let button = glass::glass_box(
        "phone-back-along-name",
        Kind::Rest,
        Mode::default(),
        false,
        Spec::new(Tone::Clear, ROUND / 2.0).ground(Ground::Uneven),
        window,
        cx,
    )
    .debug_selector(|| "phone-back-along-name".into())
    .h(px(ROUND))
    .max_w(px(room.min(240.0)))
    .pl(px(10.0))
    .pr(px(18.0))
    .rounded(px(ROUND / 2.0))
    .flex()
    .flex_row()
    .items_center()
    .gap(px(4.0))
    .role(gpui::Role::Button)
    .aria_label(label)
    .on_click(move |_, _, cx| {
        entity.update(cx, |ws, cx| {
            ws.back_along_name(cx);
        })
    })
    .child(sand::icon(Icon::ChevronLeft, 20.0, p.ink(2).solid()))
    .child(
        div()
            .min_w_0()
            .truncate()
            .font_role(Role::Ui)
            .type_px(s.label, 22.0)
            .text_color(p.ink(1).solid())
            .child(name),
    );
    Some(
        div()
            .absolute()
            .left(px(ROUND_SIDE))
            .bottom(px(
                ws.phone.foot_up + ROUND_UP - ws.phone.ways.around.aside()
            ))
            .occlude()
            .rounded(px(ROUND / 2.0))
            .bg(cover)
            .opacity(if ws.immersive {
                super::super::chrome::MOON_DIM
            } else {
                shown
            })
            .child(button)
            .child(touch::fixed())
            .into_any_element(),
    )
}

/// × at the paper's upper right.
pub(super) fn close_button(
    ws: &Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let shown = ws.phone.ways.around.faded();
    if shown <= 0.0 || !ws.front_closes() || ws.find.is_some() {
        return None;
    }
    let p = Theme::of(window, cx).palette;
    let cover = super::cover(ws, p);
    let entity = cx.entity();
    let button = glass::glass_box(
        "phone-close-page",
        Kind::Rest,
        Mode::default(),
        false,
        Spec::new(Tone::Clear, ROUND / 2.0).ground(Ground::Uneven),
        window,
        cx,
    )
    .debug_selector(|| "phone-close-page".into())
    .size(px(ROUND))
    .rounded_full()
    .flex()
    .items_center()
    .justify_center()
    .role(gpui::Role::Button)
    .aria_label(t(cx, keys::top_timeline::CLOSE_TAB))
    .on_click(move |_, _, cx| entity.update(cx, |ws, cx| ws.close_front(cx)))
    .child(sand::icon(Icon::Close, 20.0, p.ink(2).solid()));
    Some(
        div()
            .absolute()
            .right(px(ROUND_SIDE))
            .top(px(
                touch::head(cx) + CLOSE_DOWN - ws.phone.ways.around.aside()
            ))
            .occlude()
            .rounded_full()
            .bg(cover)
            .opacity(shown)
            .child(button)
            .child(touch::fixed())
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page being read, and its clock.
    struct Read(Around, Instant);

    impl Read {
        fn at(&mut self, page: &str, y: f32) -> f32 {
            self.0.at(page, y, Hold::default(), false, self.1);
            self.0.there.value(self.1)
        }

        /// The finger lifted, and a while.
        fn rest(&mut self) -> f32 {
            let (page, y) = (self.0.page.clone(), self.0.y);
            for _ in 0..40 {
                self.1 += Duration::from_millis(16);
                self.at(&page, y);
            }
            self.0.there.value(self.1)
        }
    }

    #[test]
    fn what_stands_over_a_page_goes_with_the_finger_that_reads_it_on() {
        let mut read = Read(Around::default(), anim::now());
        assert_eq!(read.at("a", 0.0), 1.0);
        assert_eq!(read.at("a", WAY / 4.0), 0.75, "with the finger");
        assert_eq!(read.rest(), 1.0, "too little");
        assert_eq!(read.at("a", WAY), 0.25);
        assert_eq!(read.rest(), 0.0, "on its way, it goes on");
        read.at("a", 440.0);
        assert_eq!(read.at("a", 440.0 - WAY / 4.0), 0.25);
        assert_eq!(read.rest(), 0.0, "a finger that only rests on it");
        assert_eq!(read.at("a", 424.0 - WAY), 1.0, "brought back");
        // Sent somewhere else, or another page: as it was, but for a head.
        assert_eq!(read.at("a", 2000.0), 1.0);
        assert_eq!(read.at("b", 600.0), 1.0);
        assert_eq!(read.at("b", 700.0), 0.0);
        assert_eq!(read.at("a", 2000.0), 0.0);
        read.at("c", 0.0);
        assert_eq!(read.rest(), 1.0);
    }

    #[test]
    fn it_all_stands_while_something_is_over_the_page() {
        let mut read = Read(Around::default(), anim::now());
        read.at("a", 0.0);
        assert_eq!(read.at("a", 300.0), 0.0);
        let hold = Hold {
            all: true,
            finger: false,
        };
        read.0.at("a", 300.0, hold, false, read.1);
        assert_eq!(read.rest(), 1.0, "and stays when that goes");
        // Not while a finger holds it half way.
        let half = 300.0 + WAY / 2.0;
        assert_eq!(read.at("a", half), 0.5);
        let held = Hold {
            all: false,
            finger: true,
        };
        read.1 += Duration::from_secs(2);
        assert!(!read.0.at("a", half, held, false, read.1));
        assert_eq!(read.0.there.value(read.1), 0.5);
        assert_eq!(read.rest(), 0.0);
    }

    #[test]
    fn asked_for_it_stays_until_a_finger_reads_on() {
        let mut read = Read(Around::default(), anim::now());
        read.at("a", 0.0);
        assert_eq!(read.at("a", 300.0), 0.0);
        read.0.come();
        // The page still goes on from the push before.
        read.at("a", 400.0);
        read.at("a", 440.0);
        assert_eq!(read.rest(), 1.0);
        let finger = Hold {
            all: false,
            finger: true,
        };
        read.0.at("a", 440.0 + WAY, finger, false, read.1);
        assert_eq!(read.0.there.value(read.1), 0.0);
        assert_eq!(read.rest(), 0.0);
    }
}
