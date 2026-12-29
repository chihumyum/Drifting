//! The tab dock on the paper's top edge (workspace.md, 「标签页在稿纸顶部」).
//!
//! At rest the open documents are a row of sand marks, one per page (a
//! split tab's two side by side), with a wider space where the kind of
//! thing changes, and the open tab among them a small pill by its name, its
//! words small too (the author, 2026-12-27: 「保留当前打开的Entry药丸，只让其他
//! 药丸变成记号……当前药丸也应该缩小，里面的文字也应该缩小」); a page still being
//! prepared has a small ring of glass drifting round its mark. Under the
//! hand, while its owner keeps it open (the shell: at a page's head and as
//! the page is brought back down), or while one of its pills is in the hand,
//! each mark grows in place into its glass pill
//! ([`motion::dock::GROW`]): the glass widens out of the mark's width, the
//! words come in last, the mark spreads away under the glass, and the open
//! tab's pill grows to its size. Leaving, the dock waits
//! [`dwell::DOCK_COLLAPSE`] and it all goes back the same way. The `+` (the
//! owner's) stands after the pills and only the pills scroll, on under it
//! ([`PillRow`]); it goes with them. The open tab's pill is brought into
//! view when the dock opens (kept in view while the pills grow) and glides
//! there whenever another tab becomes the open one, a preview replaced in its
//! place too (the author, 2026-12-06: 「现在打开某个编辑器，药丸行也不会定位
//! 露出当前编辑器所在的药丸」).
//!
//! A press on the dock is the dock's (the author, 2026-12-06: 「双击顶部药丸
//! 会穿透到MacOS窗口的双击动作」): nothing under it hears it, so the window's
//! caption strip under the row neither zooms the window on a double click
//! nor moves it when a pill is dragged, and on Windows the press is not the
//! caption's either.
//!
//! The pills are a [`PillGroup`]: the wave between them, and dragging with
//! the others making way, the slot closing far from the row and the landing
//! spring.

use gpui::{
    AnyElement, App, Context, Div, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Task, Window, div,
    prelude::FluentBuilder as _, px,
};
use smallvec::SmallVec;

use super::{
    Build, PILL_COVER, Pill, PillGroup, PillRow, RowGlide,
    choice::{REST_HEIGHT, Rest, leaving_mark},
    reorder::MARK_WIDTH,
    reveal_pill_at,
};
use crate::{
    anim::{self, Tween},
    glass::{self, Kind, Mode, Spec, Tone},
    sand,
    style::child_id,
    theme::Theme,
    tokens::{
        Rgb,
        motion::{self, dwell},
    },
};

/// Between what the two marks of a split tab show: they lie close, as one,
/// among marks on their own (the author, 2026-12-29: 「让他们的记号靠近一点。
/// 和其他单独的药丸区分」).
const PAIR_GAP: f32 = 3.0;
/// The room more on either side of a pair: the long marks (a storyline's dash)
/// nearly fill their slots, and two on their own lie as close as a pair would.
const PAIR_AIR: f32 = 4.0;
/// The extra space where the kind of thing changes.
const CLUSTER_BREAK: f32 = 8.0;
/// The glass ring round a mark whose page is still being prepared.
const LOADING_RING: f32 = 18.0;

/// One page's mark in the resting dock.
#[derive(Clone, Copy, Debug)]
pub struct DockMark {
    pub kind: sand::Kind,
    pub color: Option<Rgb>,
    /// A preview: hollow.
    pub hollow: bool,
    /// A brush icon drawn in the kind's mark's place (a module's workbench:
    /// 「线装」, the one mark every module has), in the ink a pill's icon
    /// takes; the dock still groups the tab by `kind`'s family.
    pub icon: Option<sand::Icon>,
}

impl DockMark {
    pub fn new(kind: sand::Kind, color: Option<Rgb>) -> DockMark {
        DockMark {
            kind,
            color,
            hollow: false,
            icon: None,
        }
    }

    pub fn hollow(mut self, hollow: bool) -> DockMark {
        self.hollow = hollow;
        self
    }

    /// Drawn as `icon` instead of the kind's mark.
    pub fn icon(mut self, icon: sand::Icon) -> DockMark {
        self.icon = Some(icon);
        self
    }

    /// How wide what it shows is, in the middle of its slot.
    fn ink(&self) -> f32 {
        match self.icon {
            Some(icon) => icon.ink_width(sand::MARK_SLOT),
            None => self.kind.ink_width(self.hollow),
        }
    }

    /// The room its slot leaves clear on either side of what it shows.
    pub fn clear(&self) -> f32 {
        ((sand::MARK_SLOT - self.ink()) / 2.0).max(0.0)
    }
}

/// One open document: its pill when the dock is open, its marks at rest.
#[derive(Clone, Debug)]
pub struct DockTab {
    pub pill: Pill,
    /// One per page; a split tab has two.
    pub marks: SmallVec<[DockMark; 2]>,
    /// Which of its marks is the focused page (a split tab's side).
    pub focused: usize,
}

impl DockTab {
    /// A tab of one page: the pill's own mark (hollow while a preview).
    pub fn new(pill: Pill) -> DockTab {
        let marks = pill
            .mark
            .map(|(kind, color)| DockMark::new(kind, color).hollow(pill.preview))
            .into_iter()
            .collect();
        DockTab {
            pill,
            marks,
            focused: 0,
        }
    }

    /// A split tab's two pages, and which one has the focus.
    pub fn marks(mut self, marks: impl IntoIterator<Item = DockMark>, focused: usize) -> DockTab {
        self.marks = marks.into_iter().collect();
        self.focused = focused;
        self
    }
}

/// Which family a kind belongs to: the dock leaves a wider space where it
/// changes (chapters, drifts, elements and categories, storylines,
/// materials, the rest).
pub fn kind_family(kind: sand::Kind) -> u8 {
    match kind {
        sand::Kind::Chapter(_) => 0,
        sand::Kind::Drift { .. } => 1,
        sand::Kind::Element | sand::Kind::Category => 2,
        sand::Kind::Storyline => 3,
        sand::Kind::Material => 4,
        _ => 5,
    }
}

/// Whether the dock is open and since when.
pub struct DockState {
    hovered: bool,
    /// One of its pills is in the hand.
    holding: bool,
    collapse: Option<Task<()>>,
    /// How far it is open, from its marks to its pills.
    whole: Tween,
    scroll: gpui::ScrollHandle,
    glide: RowGlide,
    /// The open tab, by place and by who it is: a preview replaced in its
    /// place is another tab.
    last_active: (Option<usize>, Option<SharedString>),
    need_reveal: bool,
}

impl DockState {
    fn hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.collapse = None;
            if !self.hovered {
                self.hovered = true;
                cx.notify();
            }
            return;
        }
        if !self.hovered || self.collapse.is_some() {
            return;
        }
        // Leaving waits long enough to cross the gap to the plus.
        self.collapse = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(dwell::DOCK_COLLAPSE).await;
            this.update(cx, |s, cx| {
                s.hovered = false;
                s.collapse = None;
                cx.notify();
            })
            .ok();
        }));
    }
}

type ShapePills = Box<dyn FnOnce(PillGroup) -> PillGroup>;

#[derive(IntoElement)]
pub struct TabDock {
    id: ElementId,
    tabs: Vec<DockTab>,
    active: Option<usize>,
    open: bool,
    ground: Option<Rgb>,
    trailing: Option<Build>,
    on_change: Option<super::OnIndex>,
    on_hover: Option<OnHover>,
    shape: Vec<ShapePills>,
}

type OnHover = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

impl TabDock {
    pub fn new(id: impl Into<ElementId>, tabs: Vec<DockTab>, active: Option<usize>) -> TabDock {
        TabDock {
            id: id.into(),
            tabs,
            active,
            open: false,
            ground: None,
            trailing: None,
            on_change: None,
            on_hover: None,
            shape: Vec::new(),
        }
    }

    /// Pills even with no one there: kept open by its owner for now. The
    /// dock is open by itself under the hand and while one of its own pills
    /// is in it.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// What the dock lies on, where that is not the desk
    /// ([`PillGroup::ground`]).
    pub fn ground(mut self, ground: Rgb) -> Self {
        self.ground = Some(ground);
        self
    }

    /// After the pills (the `+`); shown only while the dock is open.
    pub fn trailing(
        mut self,
        build: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.trailing = Some(std::rc::Rc::new(build));
        self
    }

    /// A pill was clicked (its index).
    pub fn on_change(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(std::rc::Rc::new(f));
        self
    }

    /// The pointer came over the dock: an owner that keeps it open from
    /// then on has it stay open once the pointer has left.
    pub fn on_hover(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(std::rc::Rc::new(f));
        self
    }

    /// The pills can be picked up and reordered: see
    /// [`PillGroup::draggable`].
    pub fn draggable<T: 'static>(
        mut self,
        payload: impl Fn(usize) -> T + 'static,
        on_drop: impl Fn(&T, usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.shape
            .push(Box::new(move |group| group.draggable(payload, on_drop)));
        self
    }

    /// Adds to each pill what the dock does not do: see
    /// [`PillGroup::map_pill`]. It adds to the dock's own (the open pill
    /// brought into view), never in its place.
    pub fn map_pill(
        mut self,
        f: impl Fn(usize, &Pill, gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> + 'static,
    ) -> Self {
        self.shape.push(Box::new(move |group| group.map_pill(f)));
        self
    }
}

impl RenderOnce for TabDock {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let initially = self.open;
        let active = (
            self.active,
            self.active.and_then(|i| self.tabs.get(i)).map(|tab| {
                tab.pill
                    .key
                    .clone()
                    .unwrap_or_else(|| tab.pill.label.clone())
            }),
        );
        let first = active.clone();
        let state = window.use_keyed_state(child_id(&self.id, "dock"), cx, |_, _| DockState {
            hovered: false,
            holding: false,
            collapse: None,
            whole: Tween::still(if initially { 1.0 } else { 0.0 }),
            scroll: gpui::ScrollHandle::new(),
            glide: RowGlide::default(),
            last_active: first,
            // Drawn open at once: the open tab shows.
            need_reveal: initially,
        });
        let open = {
            let s = state.read(cx);
            s.hovered || s.holding || self.open
        };
        let reduce = theme.reduce_motion;
        let now = anim::now();
        let (whole, moving, scroll_handle, need_reveal) = state.update(cx, |s, _| {
            let to = if open { 1.0 } else { 0.0 };
            if s.whole.to != to {
                s.need_reveal = true;
            }
            (s.whole).retarget_motion(to, now, motion::dock::GROW, reduce);
            if s.last_active != active {
                s.last_active = active;
                s.need_reveal = true;
                s.glide.stop();
            }
            let scroll = s.scroll.clone();
            let most = f32::from(scroll.max_offset().x);
            let moving = !s.whole.settled(now);
            let gliding = s.glide.step(&scroll, most);
            anim::keep_going(moving || gliding, window);
            (s.whole.value(now), moving, scroll, s.need_reveal)
        });
        let (hover, on_hover) = (state.clone(), self.on_hover.take());
        let root = div()
            .id(self.id.clone())
            .min_w(px(40.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .on_hover(move |hovered, window, cx| {
                hover.update(cx, |s, cx| s.hover(*hovered, cx));
                if let Some(f) = on_hover.as_ref().filter(|_| *hovered) {
                    f(window, cx);
                }
            })
            // The wheel over the dock is the dock's: its pills scroll (the
            // inner row's own listener runs first), and nothing under it
            // does (a page under the dock scrolled with it, 2026-12-03).
            .on_scroll(|_, _, cx| cx.stop_propagation())
            // A press too, once its pills and `+` have had it (their
            // listeners run first): the caption strip under the row never
            // hears it (2026-12-06).
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let n = self.tabs.len();
        let active_idx = self.active;
        let trails = self.trailing.is_some();
        let mut last = None;
        let pills: Vec<Pill> = (self.tabs.into_iter())
            .map(|tab| resting(&self.id, tab, &mut last))
            .collect();
        let holding = state.clone();
        let reveal_state = state.clone();
        let reveal_scroll = scroll_handle.clone();
        let mut group =
            PillGroup::new(child_id(&self.id, "pills"), pills, self.active.unwrap_or(n))
                .whole(whole)
                .scrolled_by(&scroll_handle)
                .when_some(self.ground, |group, ground| group.ground(ground))
                .on_lift(move |held, _, cx| {
                    holding.update(cx, |s, cx| {
                        s.holding = held;
                        if !held {
                            // GPUI hovers nothing while something is dragged,
                            // so letting go counts as just leaving: the dock
                            // waits, and a pointer still over it keeps it open.
                            s.hovered = true;
                            s.collapse = None;
                            s.hover(false, cx);
                        }
                        cx.notify();
                    })
                });
        // While the pills grow out of their marks the open one keeps moving
        // and widening: it is kept in view until they have grown. On their
        // way back the row is left to come to rest first.
        let growing = moving && open;
        let folding = moving && !open;
        if need_reveal && let Some(active) = active_idx {
            group = group.map_pill(move |i, _, el| {
                if i != active {
                    return el;
                }
                let st = reveal_state.clone();
                let sc = reveal_scroll.clone();
                el.child(
                    gpui::canvas(
                        move |bounds, window, cx| {
                            if folding || sc.bounds().size.width <= px(0.0) {
                                return;
                            }
                            let to = reveal_pill_at(&sc, bounds, false, trails && open, cx);
                            st.update(cx, |s, _| {
                                s.need_reveal = growing;
                                match to {
                                    Some(to) if growing || reduce => {
                                        sc.set_offset(gpui::point(px(to), sc.offset().y));
                                    }
                                    Some(to) => s.glide.go(&sc, to),
                                    None => {}
                                }
                            });
                            if to.is_some() {
                                window.request_animation_frame();
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            });
        }
        if let Some(f) = self.on_change {
            group = group.on_change(move |i, w, cx| f(i, w, cx));
        }
        for shape in self.shape {
            group = shape(group);
        }
        let ground = self.ground.unwrap_or(theme.palette.desk);
        // The `+` lies over the same text the pills do.
        let faded = ((whole - 0.3) / 0.7).clamp(0.0, 1.0);
        let trailing = self.trailing.map(|build| {
            if faded <= 0.0 {
                return div().into_any_element();
            }
            div()
                .rounded_full()
                .bg(ground.alpha(PILL_COVER))
                .child(build(window, cx))
                .into_any_element()
        });
        root.child(
            PillRow::new(self.id.clone(), &scroll_handle, group)
                .ground(ground)
                .there(whole, faded)
                .trailing(trailing),
        )
    }
}

/// `tab`'s pill, and what stands in its place at rest: a mark per page, with
/// a wider space before it where the family is not the `last` one's.
fn resting(id: &ElementId, tab: DockTab, last: &mut Option<u8>) -> Pill {
    let DockTab {
        pill,
        marks,
        focused,
    } = tab;
    let Some(first) = marks.first() else {
        return pill;
    };
    let family = kind_family(first.kind);
    let before = match last.replace(family) {
        Some(last) if last != family => CLUSTER_BREAK,
        _ => 0.0,
    };
    let pair = marks.len() > 1;
    let places = mark_places(&marks);
    let air = if pair { PAIR_AIR } else { 0.0 };
    let width = places.last().copied().unwrap_or_default() + MARK_WIDTH + air;
    let key: SharedString = pill.key.clone().unwrap_or_else(|| pill.label.clone());
    let loading = pill.loading;
    let rest = Rest {
        width,
        before,
        clear: first.clear() + air,
        plain: !pair && !loading && first.icon.is_none(),
        pair,
        build: std::rc::Rc::new({
            let id = id.clone();
            move |window, cx| {
                let theme = Theme::of(window, cx);
                let mut slot = div().flex_none().relative().w(px(width)).h(px(REST_HEIGHT));
                for (j, (m, left)) in marks.iter().zip(&places).enumerate() {
                    let mid = child_id(&child_id(&id, "mark"), format!("{key}-{j}"));
                    let loading = loading && j == focused;
                    let mark = resting_mark(mid, &key, *m, loading, theme, window, cx);
                    slot = slot.child(mark.absolute().top_0().left(px(*left)));
                }
                slot.into_any_element()
            }
        }),
    };
    pill.rest(rest)
}

/// Where each mark of a tab starts, each as wide as one on its own: a pair
/// has [`PAIR_GAP`] inside and [`PAIR_AIR`] more round it than one mark has.
fn mark_places(marks: &[DockMark]) -> SmallVec<[f32; 2]> {
    let mut at = if marks.len() > 1 { PAIR_AIR } else { 0.0 };
    let mut places = SmallVec::new();
    for (j, mark) in marks.iter().enumerate() {
        if j > 0 {
            at += (marks[j - 1].ink() + mark.ink()) / 2.0 + PAIR_GAP;
        }
        places.push(at);
    }
    places
}

/// One page's mark at rest, in a glass ring while the page is `loading`.
fn resting_mark(
    id: ElementId,
    key: &SharedString,
    m: DockMark,
    loading: bool,
    theme: Theme,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let mark = match m.icon {
        Some(icon) => {
            let key = key.clone();
            div()
                .id(id.clone())
                .debug_selector(move || format!("dock-icon-{key}"))
                .flex_none()
                .child(sand::icon(
                    icon,
                    sand::MARK_SLOT,
                    theme.palette.ink(2).solid(),
                ))
                .into_any_element()
        }
        None => leaving_mark((m.kind, m.color), m.hollow, 0.0, theme.palette).into_any_element(),
    };
    let ring = loading.then(|| {
        let ring = glass::use_state(
            child_id(&id, "ring"),
            Kind::Rest,
            Mode {
                loading: true,
                ..Mode::default()
            },
            false,
            theme,
            window,
            cx,
        );
        let tone = m.color.map_or(Tone::Clear, Tone::Color);
        div()
            .absolute()
            .left(px((MARK_WIDTH - LOADING_RING) / 2.0))
            .top(px((REST_HEIGHT - LOADING_RING) / 2.0))
            .size(px(LOADING_RING))
            .child(glass::layer(
                ring,
                Spec::new(tone, LOADING_RING / 2.0).ground(glass::Ground::Uneven),
                theme,
            ))
    });
    div()
        .w(px(MARK_WIDTH))
        .h(px(REST_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .children(ring)
        .child(mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_page_tab_takes_its_pills_mark() {
        let t = DockTab::new(
            Pill::new("第三章")
                .mark(sand::Kind::Element, None)
                .preview(true),
        );
        assert_eq!(t.marks.len(), 1);
        assert!(t.marks[0].hollow);
        let split = DockTab::new(Pill::new("两半")).marks(
            [
                DockMark::new(sand::Kind::Element, None),
                DockMark::new(sand::Kind::Storyline, None),
            ],
            1,
        );
        assert_eq!(split.marks.len(), 2);
        assert_eq!(split.focused, 1);
    }

    /// What two marks of a pair show lies [`PAIR_GAP`] apart, and any mark
    /// beside them at least three times as far off.
    #[test]
    fn a_split_tabs_marks_lie_close() {
        let mark = |kind| DockMark::new(kind, None);
        let kinds = [
            sand::Kind::Element,
            sand::Kind::Storyline,
            sand::Kind::Category,
            sand::Kind::All,
        ];
        for a in kinds {
            for b in kinds {
                let pair = [mark(a), mark(b)];
                let places = mark_places(&pair);
                let inks = (mark(a).ink() + mark(b).ink()) / 2.0;
                let apart = places[1] - places[0] - inks;
                assert!((apart - PAIR_GAP).abs() < 0.01, "{a:?} {b:?}");
                let beside = PAIR_AIR + MARK_WIDTH - inks;
                assert!(beside >= PAIR_GAP * 3.0, "{a:?} {b:?}: {beside}");
            }
        }
        assert_eq!(mark_places(&[mark(sand::Kind::Element)]).as_slice(), [0.0]);
    }

    #[test]
    fn a_mark_can_be_a_brush_icon_in_its_kinds_place() {
        let plain = DockMark::new(sand::Kind::Element, None);
        assert!(plain.icon.is_none());
        let stitched = plain.icon(sand::Icon::Stitched);
        assert!(matches!(stitched.icon, Some(sand::Icon::Stitched)));
        // Its kind still says where the dock groups it.
        assert_eq!(kind_family(stitched.kind), kind_family(sand::Kind::Element));
    }

    #[test]
    fn families_break_where_the_kind_changes() {
        assert_eq!(
            kind_family(sand::Kind::Element),
            kind_family(sand::Kind::Category)
        );
        assert_ne!(
            kind_family(sand::Kind::Element),
            kind_family(sand::Kind::Storyline)
        );
    }
}
