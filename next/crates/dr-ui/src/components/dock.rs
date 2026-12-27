//! The tab dock on the paper's top edge (workspace.md, 「标签页在稿纸顶部」).
//!
//! At rest the open documents are a row of sand marks, one per page (a
//! split tab's two side by side), with a wider space where the kind of
//! thing changes; the open tab's mark is drawn a size up, and a page still
//! being prepared has a small ring of glass drifting round its mark. Under
//! the hand, while its owner keeps it open (the shell: at a page's head and
//! as the page is brought back down), or while one of its pills is in the
//! hand, each mark grows in place into its glass pill
//! ([`crate::tokens::motion::dock`]): the glass widens out of the mark's width, the words come
//! in last, the mark spreads away under the glass. Leaving, the dock waits
//! [`dwell::DOCK_COLLAPSE`] and the pills give way to marks that arrive like
//! sand. The `+` (the owner's) stands after the pills and only the pills
//! scroll, on under it ([`PillRow`]). The open tab's pill is brought into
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

use std::time::Instant;

use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Task, Window, div,
    prelude::FluentBuilder as _, px,
};
use smallvec::SmallVec;

use super::{
    Build, PILL_COVER, Pill, PillGroup, PillRow, RowGlide,
    reorder::{self, MARK_WIDTH},
    reveal_pill_at,
};
use crate::{
    glass::{self, Kind, Mode, Spec, Tone},
    sand::{self, KindMark},
    style::child_id,
    theme::Theme,
    tokens::{
        Rgb,
        motion::{self, dwell},
    },
};

/// A mark of a split tab's pair is a little narrower.
const PAIR_MARK_WIDTH: f32 = 17.0;
/// The extra space where the kind of thing changes.
const CLUSTER_BREAK: f32 = 8.0;
/// The open tab's mark, a size up.
const ACTIVE_SCALE: f32 = 1.35;
/// The glass ring round a mark whose page is still being prepared.
const LOADING_RING: f32 = 18.0;
/// The row of marks is this tall.
const MARK_ROW_HEIGHT: f32 = 22.0;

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
    open: bool,
    opened_at: Option<Instant>,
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
    shape: Vec<ShapePills>,
}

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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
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
            open: initially,
            opened_at: None,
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
        let (opened_at, scroll_handle, need_reveal) = state.update(cx, |s, _| {
            if open && !s.open {
                s.opened_at = Some(crate::anim::now());
                s.need_reveal = true;
            }
            if s.last_active != active {
                s.last_active = active;
                s.need_reveal = true;
                s.glide.stop();
            }
            s.open = open;
            let scroll = s.scroll.clone();
            let most = f32::from(scroll.max_offset().x);
            crate::anim::keep_going(s.glide.step(&scroll, most), window);
            (s.opened_at, scroll, s.need_reveal)
        });
        let hover = state.clone();
        let root = div()
            .id(self.id.clone())
            .min_w(px(40.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .on_hover(move |hovered, _, cx| hover.update(cx, |s, cx| s.hover(*hovered, cx)))
            // The wheel over the dock is the dock's: its pills scroll (the
            // inner row's own listener runs first), and nothing under it
            // does (a page under the dock scrolled with it, 2026-12-03).
            .on_scroll(|_, _, cx| cx.stop_propagation())
            // A press too, once its pills and `+` have had it (their
            // listeners run first): the caption strip under the row never
            // hears it (2026-12-06).
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if !open {
            return root.child(marks_row(
                &self.id,
                &self.tabs,
                self.active,
                theme,
                window,
                cx,
            ));
        }
        let n = self.tabs.len();
        let active_idx = self.active;
        let trails = self.trailing.is_some();
        let pills: Vec<Pill> = self.tabs.into_iter().map(|t| t.pill).collect();
        let holding = state.clone();
        let reveal_state = state.clone();
        let reveal_scroll = scroll_handle.clone();
        let mut group =
            PillGroup::new(child_id(&self.id, "pills"), pills, self.active.unwrap_or(n))
                .grown_since(opened_at)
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
        // and widening: it is kept in view until they have grown.
        let reduce = theme.reduce_motion;
        let growing = !reduce
            && opened_at.is_some_and(|since| {
                reorder::growing(crate::anim::now().saturating_duration_since(since))
            });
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
                            if sc.bounds().size.width <= px(0.0) {
                                return;
                            }
                            let to = reveal_pill_at(&sc, bounds, false, trails, cx);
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
        let trailing = self.trailing.map(|build| {
            div()
                .rounded_full()
                .bg(ground.alpha(PILL_COVER))
                .child(build(window, cx))
                .into_any_element()
        });
        root.child(
            PillRow::new(self.id.clone(), &scroll_handle, group)
                .ground(ground)
                .trailing(trailing),
        )
    }
}

/// The resting row: a mark per page, a wider space between families.
fn marks_row(
    id: &ElementId,
    tabs: &[DockTab],
    active: Option<usize>,
    theme: Theme,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut row = div()
        .id(child_id(id, "marks"))
        .role(gpui::Role::TabList)
        .h(px(MARK_ROW_HEIGHT))
        .flex()
        .flex_row()
        .items_center();
    let mut last = None;
    for (i, tab) in tabs.iter().enumerate() {
        let Some(first) = tab.marks.first() else {
            continue;
        };
        let family = kind_family(first.kind);
        let gap = match last {
            Some(f) if f != family => CLUSTER_BREAK,
            _ => 0.0,
        };
        last = Some(family);
        let pair = tab.marks.len() > 1;
        let width = if pair { PAIR_MARK_WIDTH } else { MARK_WIDTH };
        let is_active = active == Some(i);
        let key: SharedString = tab
            .pill
            .key
            .clone()
            .unwrap_or_else(|| tab.pill.label.clone());
        let mut slot = div()
            .id(child_id(&child_id(id, "tab"), key.clone()))
            .ml(px(gap))
            .flex()
            .flex_row()
            .items_center()
            .role(gpui::Role::Tab)
            .aria_label(tab.pill.label.clone())
            .aria_selected(is_active);
        for (j, m) in tab.marks.iter().enumerate() {
            let focused = is_active && j == tab.focused;
            let loading = tab.pill.loading && j == tab.focused;
            let mid = child_id(&child_id(id, "mark"), format!("{key}-{j}"));
            let scale = if focused { ACTIVE_SCALE } else { 1.0 };
            let mark = match m.icon {
                Some(icon) => div()
                    .id(mid.clone())
                    .debug_selector({
                        let key = key.clone();
                        move || format!("dock-icon-{key}")
                    })
                    .size(px(sand::MARK_SLOT * scale))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(sand::icon(
                        icon,
                        sand::MARK_SLOT * scale,
                        theme.palette.ink(2).solid(),
                    ))
                    .into_any_element(),
                None => {
                    let mark = KindMark::new(mid.clone(), m.kind)
                        .hollow(m.hollow)
                        .fades_in(motion::dock::MARKS)
                        .scale(scale);
                    match m.color {
                        Some(c) => mark.color(c),
                        None => mark,
                    }
                    .into_any_element()
                }
            };
            let ring = loading.then(|| {
                let ring = glass::use_state(
                    child_id(&mid, "ring"),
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
                    .left(px((width - LOADING_RING) / 2.0))
                    .top(px((MARK_ROW_HEIGHT - LOADING_RING) / 2.0))
                    .size(px(LOADING_RING))
                    .child(glass::layer(
                        ring,
                        Spec::new(tone, LOADING_RING / 2.0).ground(glass::Ground::Uneven),
                        theme,
                    ))
            });
            slot = slot.child(
                div()
                    .relative()
                    .w(px(width))
                    .h(px(MARK_ROW_HEIGHT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(ring)
                    .child(mark),
            );
        }
        row = row.child(slot);
    }
    row.into_any_element()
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
