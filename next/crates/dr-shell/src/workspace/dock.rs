//! The tab dock on the paper's top edge (workspace.md, 「标签页在稿纸顶部」),
//! drawn by F5's `TabDock`.
//!
//! At rest the open documents are a row of sand marks on the window-controls
//! line (a split tab's two side by side), the open one a small pill by its
//! name. Each mark grows into a glass pill with its title at the head of the
//! page in front and as that page is brought back down, and falls back as it
//! is read on ([`Reading`](super::reading::Reading); the author, 2026-12-27,
//! instead of the lock there was at the row's start). Under the hand they
//! grow wherever the page is, and stay so once it leaves, until the page is
//! read on from there. A preview's title is italic and its mark hollow. A split tab's
//! pill is two halves joined by a short line. The `+` is at the end: it opens
//! the 「新建」 page, and is lit while that page shows (r1204; that page takes
//! no pill, and the `+` no longer goes home). The shell gives the tabs, the
//! `+` and what a click, a drag and a drop do; the dock keeps its own hover.
//! While the workspace tour's 「新建」 step points at the `+`, the dock is held
//! open so the `+` shows (2026-12-04).
//!
//! While a panel fills (`W11Right`) the row stays above it and looks and
//! answers the same, but for the page under it, which is not read then: dots
//! that grow into pills under the hand and stay so until the panel is
//! scrolled on; a click on a pill leaves the fill and shows that document. A side fill passes under
//! the row without moving it; pills too many for the room over the paper
//! may reach on over the fill (2026-12-03). The row is centred on the whole
//! window (2026-12-28). The row keeps its own
//! wheel: scrolling it never scrolls the page under it.
//!
//! Pills drag: dropped on another pill a tab takes its place; dropped on the
//! paper's left or right half it splits the page with the active one. A
//! click activates, a double click keeps a preview, a middle click closes.

use dr_ui::{
    Theme,
    components::{DockMark, DockTab, IconButton, Pill, TabDock},
    sand::{self, Icon, KindMark},
    tokens::Rgb,
};
use gpui::{
    AnyElement, App, Context, DispatchPhase, ElementId, Entity, InteractiveElement, IntoElement,
    MouseButton, ParentElement, ScrollEvent, SharedString, StatefulInteractiveElement, Styled,
    Window, canvas, div, prelude::FluentBuilder as _, px,
};

use super::chrome::{self, LEADING_INSET, TITLEBAR_HEIGHT, TOGGLE_GAP};
use super::fill::FillPlace;
use super::papers::Paper;
use super::sidebar::Side;
use super::{PageSide, Workspace};
use crate::actions::NewEntity;
use crate::book::Book;
use crate::nav::{Leaf, Tab};
use crate::strings::t;
use dr_i18n::keys;

/// A pill being dragged: its place in the row, and the tab it is of (none:
/// Project Home's).
#[derive(Clone, Debug)]
pub struct DockDrag {
    pub from: usize,
    pub tab: Option<usize>,
}

/// A module's workbench (CM3): its pill and its mark at rest are 「线装」.
fn is_workbench(target: &crate::nav::Target) -> bool {
    matches!(target, crate::nav::Target::Module(_))
}

/// An entry template editor: its pill and resting mark use the movable-type
/// icon so it reads distinctly from ordinary entries (Smoke #15).
fn is_template(target: &crate::nav::Target) -> bool {
    matches!(target, crate::nav::Target::Template(_))
}

fn special_icon(target: &crate::nav::Target) -> Option<Icon> {
    if is_workbench(target) {
        Some(Icon::Stitched)
    } else if is_template(target) {
        Some(Icon::MovableType)
    } else {
        None
    }
}

/// Project Home's mark in the row: the torii of the window's own button.
fn home_mark() -> DockMark {
    DockMark::new(sand::Kind::All, None).icon(Icon::Torii)
}

/// The tab a paper is; Project Home is none.
fn paper_tab(ws: &Workspace, paper: Paper) -> Option<&Tab> {
    match paper {
        Paper::Home => None,
        Paper::Tab(index) => ws.nav.tabs().get(index),
    }
}

/// Whether the paper at `place` is a split tab, whose halves hear the clicks
/// themselves.
fn is_split(ws: &Workspace, place: usize) -> bool {
    let paper = ws.papers().get(place).copied();
    let tab = paper.and_then(|paper| paper_tab(ws, paper));
    matches!(tab, Some(Tab::Split(_)))
}

/// A page's mark at rest: its kind's, 「线装」 for a module's workbench, or
/// 「活字」 for an entry template editor.
fn dock_mark(
    target: &crate::nav::Target,
    kind: sand::Kind,
    color: Option<Rgb>,
    hollow: bool,
) -> DockMark {
    let mark = DockMark::new(kind, color).hollow(hollow);
    match special_icon(target) {
        Some(icon) => mark.icon(icon),
        None => mark,
    }
}

fn mark(id: SharedString, (kind, color): (sand::Kind, Option<Rgb>), hollow: bool) -> KindMark {
    let mark = KindMark::new(ElementId::Name(id), kind).hollow(hollow);
    match color {
        Some(c) => mark.color(c),
        None => mark,
    }
}

pub fn dock(ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) -> AnyElement {
    let window_w = f32::from(window.viewport_size().width);
    let papers = ws.papers();
    let active = ws.front_paper();
    let book = ws.book.clone();
    let docked: Vec<DockTab> = papers
        .iter()
        .enumerate()
        .map(|(place, paper)| {
            let pill = pill(place, *paper, ws, &book, cx);
            match paper_tab(ws, *paper) {
                None => DockTab::new(pill).marks([home_mark()], 0),
                Some(Tab::Leaf(leaf)) => {
                    let tab = DockTab::new(pill);
                    if special_icon(&leaf.target).is_some() {
                        let (kind, color) = book.mark(&leaf.target);
                        tab.marks([dock_mark(&leaf.target, kind, color, leaf.preview)], 0)
                    } else {
                        tab
                    }
                }
                Some(Tab::Split(split)) => {
                    let marks = [PageSide::Left, PageSide::Right].map(|side| {
                        let leaf = split.side(side);
                        let (kind, color) = book.mark(&leaf.target);
                        dock_mark(&leaf.target, kind, color, leaf.preview)
                    });
                    let focused = match split.focused {
                        PageSide::Left => 0,
                        PageSide::Right => 1,
                    };
                    DockTab::new(pill).marks(marks, focused)
                }
            }
        })
        .collect();
    let new_label = t(cx, keys::template_editor::NEW_ENTRY);
    let creating = ws.nav.creating() && ws.filled().is_none();
    let on_change = cx.entity();
    let on_drop = cx.entity();
    let on_each = cx.entity();
    let on_hover = cx.entity();
    // The tour's 「新建」 step points at the `+`, which shows only while the
    // dock is open: held open for that step.
    let shown_for_tour =
        crate::pages::tour_points_at(crate::pages::anchors::DOCK_CREATE, window, cx);
    let filled = ws.filled().is_some();
    let stays = ws.row_stays(cx);
    let p = Theme::of(window, cx).palette;
    let ground = if filled {
        p.desk
    } else {
        super::phone::paper_ground(ws, p)
    };
    let tab_dock = TabDock::new("dock", docked, active)
        .open(shown_for_tour || stays)
        .on_hover(move |_, cx| on_hover.update(cx, |ws, cx| ws.bring_row(cx)))
        .ground(ground)
        .trailing(move |_, cx| {
            // Only drawn while the dock is open (tests look for it). The
            // tour's 「新建」 step points at it.
            crate::pages::anchor(
                crate::pages::anchors::DOCK_CREATE,
                div().debug_selector(|| DOCK_NEW.into()).child(
                    IconButton::new("dock-new", Icon::Plus)
                        .label(new_label.clone())
                        .selected(creating)
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(NewEntity), cx)),
                ),
                cx,
            )
        })
        .on_change(move |i, window, cx| {
            on_change.update(cx, |ws, cx| ws.bring_paper(i, window, cx))
        })
        .draggable(
            move |i| DockDrag {
                from: i,
                tab: match papers.get(i) {
                    Some(Paper::Tab(tab)) => Some(*tab),
                    _ => None,
                },
            },
            move |drag: &DockDrag, to, _, cx| {
                on_drop.update(cx, |ws, cx| ws.move_paper(drag.from, to, cx))
            },
        )
        .map_pill(move |i, pill, el| {
            // Single-leaf tabs handle double-click promote and middle-click close
            // here; split tabs handle them per-half inside `pill()`.
            let promote = on_each.clone();
            let close = on_each.clone();
            el.group(pill_group(pill))
                .on_click(move |e, _, cx| {
                    if e.click_count() > 1 {
                        promote.update(cx, |ws, cx| {
                            if !is_split(ws, i) {
                                ws.keep_paper(i, cx);
                            }
                        })
                    }
                })
                .on_mouse_up(MouseButton::Middle, move |_, _, cx| {
                    close.update(cx, |ws, cx| {
                        if !is_split(ws, i) {
                            ws.close_paper(i, cx);
                        }
                    })
                })
        });
    let place = dock_place(ws, window_w, window, cx);
    let span = (place.to - place.from).max(0.0);
    // The row keeps its centre: at least as wide as the room either side
    // of it allows alike, centred there. Pills too many for that slide on
    // towards the roomier side only as far as they need (a fill's room
    // over the fill), never past `from` or `to`; past that they scroll. The
    // two gaps give way alike to the row (each shrinks by half of it: their
    // shrink factors cancel their bases) and stop at nothing. The factors
    // are kept at 1 or more, or flexbox would only give way that fraction
    // of the overflow.
    let lead = (place.centre - place.from).clamp(0.0, span);
    let trail = span - lead;
    let least = 2.0 * lead.min(trail);
    let scale = lead.max(trail).max(1.0);
    let gap = |basis: f32| {
        div()
            .h_full()
            .min_w_0()
            .flex_basis(px(basis))
            .flex_shrink(scale / basis.max(1.0))
    };
    div()
        .absolute()
        .top_0()
        .left(px(place.from))
        .w(px(span))
        .h(px(TITLEBAR_HEIGHT))
        .flex()
        .flex_row()
        .items_center()
        .child(gap(lead))
        .child(
            div()
                .debug_selector(|| DOCK_ROW.into())
                .flex_none()
                .h_full()
                .min_w(px(least))
                .max_w(px(span))
                .flex()
                .justify_center()
                .items_center()
                .child(tab_dock),
        )
        .child(gap(trail))
        .when(filled && stays, |el| el.child(fill_read(cx.entity())))
        .into_any_element()
}

/// Hears the panel under the row being read on: which of its lists moves is
/// the panel's own.
fn fill_read(ws: Entity<Workspace>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |row, _, window, _| {
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                // The row's own wheel moves the row.
                if phase != DispatchPhase::Capture || e.position.y < row.bottom() {
                    return;
                }
                let by = -f32::from(e.delta.pixel_delta(window.line_height()).y);
                ws.update(cx, |ws, cx| ws.read_fill(by, cx));
            });
        },
    )
    .absolute()
    .size_full()
}

/// The dock row's debug selector (tests).
pub const DOCK_ROW: &str = "dock-row";
/// The `+` at the end of the open dock (tests): there only while the dots
/// have grown into pills. It opens the 「新建」 page.
pub const DOCK_NEW: &str = "dock-new";

/// Where the pill row lies: from `from` to `to` (from the window's left
/// edge) about `centre`.
struct DockPlace {
    from: f32,
    to: f32,
    centre: f32,
}

/// Where the pill row lies. About the middle of the window whatever stands
/// either side of it (the author, 2026-12-28: 「药丸应该沿整个窗口宽度居中，
/// 而不是沿左栏那些按钮到右栏按钮之间的空白区域宽度居中」), within the
/// paper's room between the columns, clear of the controls by the moons. A
/// fill lies over the paper and moves nothing under it, the row neither (the author,
/// 2026-12-03: 「应该让左右栏直接从药丸底下穿过去，药丸不动。除非药丸能变得
/// 更宽」): pills too many for the room over the paper may then reach on
/// over the fill up to the controls on its side (a right fill's Tabs and
/// moons). Immersed, the sidebars and the toggles are not drawn: the row is
/// clear of the window controls on both sides alike.
fn dock_place(ws: &Workspace, window_w: f32, window: &Window, cx: &App) -> DockPlace {
    if ws.immersive {
        return DockPlace {
            from: LEADING_INSET,
            to: window_w - LEADING_INSET,
            centre: window_w / 2.0,
        };
    }
    let left_end = chrome::controls_extent(ws, Side::Left, window, cx) + TOGGLE_GAP;
    let right_end = chrome::controls_extent(ws, Side::Right, window, cx) + TOGGLE_GAP;
    let (mut lead, mut trail) = (
        (ws.sidebar_room(Side::Left) + 12.0).max(left_end),
        (ws.sidebar_room(Side::Right) + 12.0).max(right_end),
    );
    if lead + trail > window_w - 80.0 {
        lead = left_end;
        trail = right_end;
    }
    let (from, to) = match ws.filled() {
        Some(FillPlace::Left) => (left_end, window_w - trail),
        Some(FillPlace::Right) => (lead, window_w - right_fill_end(ws, right_end, window, cx)),
        _ => (lead, window_w - trail),
    };
    let to = to.max(from);
    DockPlace {
        from,
        to,
        // A column past the middle of a narrow window leaves the row beside
        // it.
        centre: (window_w / 2.0).clamp(from, to),
    }
}

/// How far from the window's right edge a right fill's own controls reach:
/// the Tabs and moons at the edge, or, split, the filling half's Tabs at
/// its right end beside the outer half.
fn right_fill_end(ws: &Workspace, controls: f32, window: &Window, cx: &App) -> f32 {
    if !ws.right.panes.is_split() {
        return controls;
    }
    let outer = super::sidebar::outer_half_width(Side::Right, ws);
    let tabs = super::sidebar::right_edge_tabs_width(ws, window, cx);
    controls.max(outer + 1.0 + 6.0 + tabs + TOGGLE_GAP)
}

/// One page of a pill: a tab's leaf, or one side of a split.
struct Half {
    preview: bool,
    /// Optional brush icon replacing the kind mark (「线装」 for a module workbench,
    /// 「活字」 for an entry template).
    icon: Option<Icon>,
    mark: (sand::Kind, Option<Rgb>),
    name: SharedString,
    side: Option<PageSide>,
}

/// How far past the mark's slot its close stroke answers.
const CLOSE_REACH: f32 = 3.0;

/// How wide a page's name gets in the row, for one like a pasted paragraph.
const NAME_MOST: f32 = 360.0;

/// The hover group a pill's close stroke shows in.
fn pill_group(pill: &Pill) -> SharedString {
    format!(
        "pill-{}",
        pill.key.clone().unwrap_or_else(|| pill.label.clone())
    )
    .into()
}

/// One paper as a pill: its mark and name (italic while a preview), a split
/// tab's two halves joined by a short line. Under the hand the close stroke
/// stands where the mark does (as in Safari), so the pill keeps no room for
/// it: what is before its mark is as wide as what is after its name. Drifts
/// while its page takes longer than the loading delay.
fn pill(
    place: usize,
    paper: Paper,
    ws: &Workspace,
    book: &Book,
    cx: &mut Context<Workspace>,
) -> Pill {
    let index = match paper {
        Paper::Home => 0,
        Paper::Tab(index) => index,
    };
    let tab = paper_tab(ws, paper);
    let key: SharedString = tab.map_or_else(|| "home".into(), |tab| tab.key().into());
    let front = tab.map(|tab| tab.focused().clone());
    let (kind, color) = front
        .as_ref()
        .map_or((sand::Kind::All, None), |leaf| book.mark(&leaf.target));
    let slow = tab.into_iter().flat_map(Tab::leaves);
    let slow = slow
        .filter_map(|leaf| ws.editors.get(&leaf.target.key()))
        .any(|page| page.slow());
    let label = match &front {
        Some(leaf) => super::title_of(book, &leaf.target, cx),
        None => t(cx, keys::project_home::KICKER),
    };
    // Project Home alone is what is left with everything closed.
    let closes = !ws.home_alone();
    let group: SharedString = format!("pill-{key}").into();
    let half = |leaf: &Leaf, side: Option<PageSide>| Half {
        preview: leaf.preview,
        icon: special_icon(&leaf.target),
        mark: book.mark(&leaf.target),
        name: super::title_of(book, &leaf.target, cx),
        side,
    };
    let halves: Vec<Half> = match tab {
        None => vec![Half {
            preview: false,
            icon: home_mark().icon,
            mark: (kind, color),
            name: label.clone(),
            side: None,
        }],
        Some(Tab::Leaf(leaf)) => vec![half(leaf, None)],
        Some(Tab::Split(split)) => [PageSide::Left, PageSide::Right]
            .into_iter()
            .map(|side| half(split.side(side), Some(side)))
            .collect(),
    };
    let entity = cx.entity();
    let pill_key = key.clone();
    let close_label = t(cx, keys::top_timeline::CLOSE_TAB);
    Pill::new(label)
        .key(key)
        .mark(kind, color)
        .preview(front.is_some_and(|leaf| leaf.preview))
        .loading(slow)
        .content(move |whole, window, cx| {
            let theme = Theme::of(window, cx);
            let p = theme.palette;
            let mut row = div().flex().flex_row().items_center().gap(px(8.0));
            for (
                n,
                Half {
                    preview,
                    icon,
                    mark: m,
                    name,
                    side,
                },
            ) in halves.iter().enumerate()
            {
                if n > 0 {
                    row = row.child(div().w(px(1.0)).h(px(12.0)).bg(p.rule_strong.solid()));
                }
                let close_entity = entity.clone();
                let side = *side;
                // Tests and the debug bridge find a pill (a split's half) by
                // its tab: `dock-pill-<key>` (`-Left` / `-Right` for a half),
                // and its close stroke after that.
                let selector: SharedString = match side {
                    None => format!("dock-pill-{pill_key}"),
                    Some(side) => format!("dock-pill-{pill_key}-{side:?}"),
                }
                .into();
                // The hand anywhere on a pill shows its stroke; on a split
                // tab, that of the half it is on.
                let under: SharedString = match side {
                    None => group.clone(),
                    Some(side) => format!("{group}-{side:?}").into(),
                };
                let part = under.clone();
                let close_selector = selector.clone();
                // A row still growing has nothing to press by mistake.
                let close = (closes && whole >= 1.0).then(|| {
                    div()
                        .id(ElementId::Name(format!("{pill_key}-close-{side:?}").into()))
                        .debug_selector(move || format!("{close_selector}-close"))
                        .role(gpui::Role::Button)
                        .aria_label(close_label.clone())
                        .absolute()
                        .inset(px(-CLOSE_REACH))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .opacity(0.0)
                        .group_hover(under.clone(), |st| st.opacity(1.0))
                        .hover(|st| st.bg(p.wash_active()))
                        .child(sand::icon(Icon::Close, 12.0, p.ink(3).solid()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            close_entity.update(cx, |ws, cx| match side {
                                Some(side) => {
                                    ws.nav.close_side(index, side);
                                    ws.changed(cx);
                                }
                                None => ws.close_paper(place, cx),
                            })
                        })
                });
                let shows = DockMark {
                    icon: *icon,
                    ..DockMark::new(m.0, m.1).hollow(*preview)
                };
                let lead = match icon {
                    Some(icon) => {
                        let tint = m.1.map_or_else(|| p.ink(2).solid(), Rgb::solid);
                        sand::icon(*icon, 14.0, tint).into_any_element()
                    }
                    None => mark(format!("{pill_key}-mark-{side:?}").into(), *m, *preview)
                        .into_any_element(),
                };
                let lead = div()
                    .when(close.is_some(), |el| {
                        el.group_hover(under.clone(), |st| st.opacity(0.0))
                    })
                    .child(lead);
                let (mark_selector, name_selector) =
                    (format!("{selector}-mark"), format!("{selector}-name"));
                let lead = div()
                    .debug_selector(move || mark_selector.clone())
                    .relative()
                    .flex_none()
                    .size(px(sand::MARK_SLOT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .mx(px(-shows.clear()))
                    .child(lead)
                    .children(close);
                let mut half = div()
                    .id(ElementId::Name(format!("{pill_key}-half-{side:?}").into()))
                    .debug_selector(move || selector.to_string())
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(lead)
                    .child(
                        div()
                            .debug_selector(move || name_selector.clone())
                            .ml(px(6.0 + 2.0 * whole))
                            .max_w(px(NAME_MOST))
                            .truncate()
                            .when(*preview, |el| el.text_color(p.ink(3).solid()))
                            .child(name.clone()),
                    );
                if let Some(side) = side {
                    half = half.group(part);
                    let focus = entity.clone();
                    let mid_close = entity.clone();
                    half = half
                        .on_click(move |e, window, cx| {
                            let clicks = e.click_count();
                            focus.update(cx, |ws, cx| {
                                ws.exit_fill(window, cx);
                                ws.nav.focus_side(index, side);
                                if clicks > 1
                                    && let Some(Tab::Split(split)) = ws.nav.tabs().get(index)
                                {
                                    let target = split.side(side).target.clone();
                                    ws.promote(&target, cx);
                                }
                                ws.changed(cx);
                            })
                        })
                        .on_mouse_up(MouseButton::Middle, move |_, _, cx| {
                            cx.stop_propagation();
                            mid_close.update(cx, |ws, cx| {
                                if ws.nav.close_side(index, side) {
                                    ws.changed(cx);
                                }
                            })
                        });
                }
                row = row.child(half);
            }
            row.into_any_element()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::Target;

    #[test]
    fn a_workbench_rests_as_its_stitched_mark_and_pages_as_their_kind() {
        let module = Target::Module(dr_model::id::CustomModuleId::new_v7());
        let mark = dock_mark(&module, sand::Kind::Element, None, false);
        assert!(matches!(mark.icon, Some(Icon::Stitched)));
        let tpl = Target::Template(dr_model::id::EntryTemplateId::new_v7());
        let mark = dock_mark(&tpl, sand::Kind::Element, None, false);
        assert!(matches!(mark.icon, Some(Icon::MovableType)));
        let entry = Target::Entry {
            id: dr_model::id::EntryId::new_v7(),
            module: None,
        };
        let mark = dock_mark(&entry, sand::Kind::Element, None, true);
        assert!(mark.icon.is_none());
        assert!(mark.hollow);
    }
}
