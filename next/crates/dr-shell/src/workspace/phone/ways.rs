//! The ways off a phone's page: back along the name that was followed to it,
//! and closing it.
//!
//! A name tapped in a text opens its entry in front of that text. While the
//! author is there, a button at the paper's foot, across from ⋯, has where
//! they came from and goes back to it: to the paragraph they were reading,
//! step by step if they followed more than one. Any other way to another
//! page is a new way, and the button goes.
//!
//! × is at the paper's upper right while the page's head shows, and as soon
//! as a finger brings the page back down; read on, or come back to where it
//! was read, it is out of the way. Every page has it but Project Home while
//! nothing else is open; on the 「新建」 page it goes back to the one before.

use dr_i18n::keys;
use dr_ui::{
    Theme,
    anim::{self, Tween},
    fonts::Role,
    glass::{self, Ground, Kind, Mode, Spec, Tone},
    sand::{self, Icon},
    style::DrStyled,
    tokens::Easing,
    touch,
};
use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_prose::layout::BookPos;

use super::super::editors::PageView;
use super::super::{Workspace, title_of};
use super::cards::{self, ROUND, ROUND_RIGHT, ROUND_UP};
use crate::nav::{Leaf, Open, Page, Target};
use crate::strings::t;

/// The close button: its size, and how far it stands under the clock.
const CLOSE: f32 = 40.0;
const CLOSE_DOWN: f32 = 6.0;
/// What a page's title keeps free for × at its right, inside the page's own
/// margin.
pub const TITLE_CLEAR: f32 = 28.0;
/// A page no further on than this shows its head.
const HEAD: f32 = 24.0;
/// How far a page is read on before × goes, and brought back before it
/// comes: more than a finger resting on it moves it.
const ON: f32 = 14.0;
const BACK: f32 = 28.0;
/// × coming and going.
const FADE: std::time::Duration = std::time::Duration::from_millis(160);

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
    close: Closing,
}

/// Whether × shows, as the page in front moves.
struct Closing {
    page: Option<String>,
    /// Where the page last turned: the furthest it was read on while × is
    /// away, the least while it is there.
    turn: f32,
    shown: Tween,
}

impl Default for Closing {
    fn default() -> Closing {
        Closing {
            page: None,
            turn: 0.0,
            shown: Tween::still(1.0),
        }
    }
}

impl Closing {
    /// The page `page` is `y` px on.
    fn at(&mut self, page: &str, y: f32, reduce: bool) {
        if self.page.as_deref() != Some(page) {
            *self = Closing {
                page: Some(page.to_owned()),
                turn: y,
                shown: Tween::still(if y <= HEAD { 1.0 } else { 0.0 }),
            };
            return;
        }
        let there = self.shown.to > 0.0;
        self.turn = if there {
            self.turn.min(y)
        } else {
            self.turn.max(y)
        };
        let show = if y <= HEAD {
            true
        } else if there {
            y - self.turn < ON
        } else {
            self.turn - y > BACK
        };
        if show != there {
            self.turn = y;
            let duration = if reduce { Default::default() } else { FADE };
            self.shown.retarget(
                if show { 1.0 } else { 0.0 },
                anim::now(),
                duration,
                Easing::EASE_OUT,
            );
        }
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

    /// How far on the page in front is, in px; nothing for one that does not
    /// say.
    fn front_scrolled(&self, cx: &App) -> f32 {
        let desk = |view| {
            crate::pages::desk_scroll(view, cx).map_or(0.0, |scroll| -f32::from(scroll.offset().y))
        };
        let Some(target) = self.nav.current() else {
            let home = self.v3_home.as_ref().filter(|_| !self.nav.creating());
            return home.map_or(0.0, |home| desk(home.entity_id()));
        };
        let Some(page) = self.editors.get(&target.key()) else {
            return 0.0;
        };
        if let Some(entry) = &page.v3 {
            -f32::from(entry.read(cx).scroll_handle().offset().y)
        } else if let Some(module) = &page.module {
            desk(module.view.entity_id())
        } else {
            page.view
                .as_ref()
                .map_or(0.0, |view| view.prose(cx).read(cx).scroll_y().0 as f32)
        }
    }
}

/// What of these the page in front has now; asked once a frame, before the
/// paper is drawn.
pub(super) fn keep(ws: &mut Workspace, window: &Window, cx: &mut Context<Workspace>) {
    ws.keep_steps();
    ws.arrive(cx);
    if !ws.front_closes() {
        ws.phone.ways.close.page = None;
        return;
    }
    let page = match ws.nav.page() {
        Page::Target(target) => target.key(),
        Page::Home => "home".to_owned(),
        Page::New => "new".to_owned(),
    };
    let y = ws.front_scrolled(cx);
    let reduce = Theme::of(window, cx).reduce_motion;
    ws.phone.ways.close.at(&page, y, reduce);
}

/// Back to where the author came from, at the paper's foot across from ⋯.
pub(super) fn back_button(
    ws: &Workspace,
    window_w: f32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let from = &ws.phone.ways.steps.last()?.from.target;
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let name = title_of(&ws.book, from, cx);
    let label = format!("{} {name}", t(cx, keys::shell_ui::BACK_PLAIN));
    let ground = super::paper_ground(ws, p);
    let entity = cx.entity();
    let room = window_w - ROUND_RIGHT - cards::corner_width(ws, cx) - 4.0;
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
            .left(px(ROUND_RIGHT))
            .bottom(px(ws.phone.foot_up + ROUND_UP))
            .occlude()
            .rounded(px(ROUND / 2.0))
            .bg(ground.solid())
            .when(ws.immersive, |el| {
                el.opacity(super::super::chrome::MOON_DIM)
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
    let now = anim::now();
    let close = &ws.phone.ways.close;
    let shown = close.shown.value(now);
    anim::keep_going(!close.shown.settled(now), window);
    if shown <= 0.0 || close.page.is_none() || ws.find.is_some() {
        return None;
    }
    let p = Theme::of(window, cx).palette;
    let ground = super::paper_ground(ws, p);
    let entity = cx.entity();
    let button = glass::glass_box(
        "phone-close-page",
        Kind::Rest,
        Mode::default(),
        false,
        Spec::new(Tone::Clear, CLOSE / 2.0).ground(Ground::Uneven),
        window,
        cx,
    )
    .debug_selector(|| "phone-close-page".into())
    .size(px(CLOSE))
    .rounded_full()
    .flex()
    .items_center()
    .justify_center()
    .role(gpui::Role::Button)
    .aria_label(t(cx, keys::top_timeline::CLOSE_TAB))
    .on_click(move |_, _, cx| entity.update(cx, |ws, cx| ws.close_front(cx)))
    .child(sand::icon(Icon::Close, 18.0, p.ink(2).solid()));
    Some(
        div()
            .absolute()
            .right(px(ROUND_RIGHT))
            .top(px(touch::head(cx) + CLOSE_DOWN))
            .occlude()
            .rounded_full()
            .bg(ground.solid())
            .when(shown < 1.0, |el| el.opacity(shown))
            .child(button)
            .child(touch::fixed())
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shows(close: &Closing) -> bool {
        close.shown.to > 0.0
    }

    #[test]
    fn the_close_button_goes_as_a_page_is_read_on_and_comes_with_it_back() {
        let mut close = Closing::default();
        close.at("a", 0.0, true);
        assert!(shows(&close), "as a page opens");
        close.at("a", 30.0, true);
        assert!(!shows(&close), "read on");
        close.at("a", 900.0, true);
        close.at("a", 890.0, true);
        assert!(!shows(&close), "a finger that only rests on it");
        close.at("a", 870.0, true);
        assert!(shows(&close), "brought back");
        close.at("a", 880.0, true);
        assert!(shows(&close));
        close.at("a", 890.0, true);
        assert!(!shows(&close), "and on again");
        close.at("a", 20.0, true);
        assert!(shows(&close), "its head shows");
        close.at("b", 600.0, true);
        assert!(!shows(&close), "another page, left in its middle");
        close.at("a", 0.0, true);
        assert!(shows(&close));
    }
}
