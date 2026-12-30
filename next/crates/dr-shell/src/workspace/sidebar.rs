//! The two sidebars (workspace.md): a drawer from each window edge, one or
//! two halves, each half its own tab row over its own panel.
//!
//! - Left: 章节 / 要素 / 构想; right: 审阅 / 关系 / 素材库 / 统计 / 帮手.
//! - Opening and closing is the structural motion (420 ms); switching a
//!   half's tab changes its panel in place (2026-12-03), and only the glass
//!   block under the tab moves, pushed over like a block of ice (265 ms),
//!   the left column's Tabs alike (`Segmented::panel_tabs`, 2026-12-04).
//! - A half's minimum width is its tab row's; two halves fit when the
//!   sidebar is twice that plus the hairline between them.
//! - The left panels and the material library list the book from F3's
//!   queries (chapters by storyline or the whole book, elements by category,
//!   ideas by group, materials by folder); their modules (M-chapters,
//!   M-elements, …) add hover cards, sorting and editing. Stats is M07's
//!   (`dr-view-stats`); review and the Agent are empty until theirs arrive.
//! - The chapter panel (M04): its summary line switches between the
//!   storylines and the whole book in reading order, where each act starts
//!   with its heading (第N幕 · name). A chapter cell can be picked up and
//!   dropped on another chapter: it moves to that place in reading order
//!   (F3's `chapter.move`), into that act if the place is in another.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::SystemTime;

use dr_i18n::{Key, keys};
use dr_ui::{
    Theme, anim,
    components::{
        Button, Layer as FloatLayer, PanelIconButton, Place, SandCell, Segmented,
        menu::{float_shadow, slab_edge},
        overlay, paper, scroll_x, scroll_y,
    },
    fonts::{Role, weight},
    glass::{self, Ground},
    sand::{self, Icon},
    style::DrStyled,
    tokens::{Rgb, menu as m, radius, surface},
};
use dr_workspace::dto::GroupInfo;
use gpui::{
    AnyElement, App, AppContext as _, Context, DragMoveEvent, ElementId, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, TextRun,
    Window, div, prelude::FluentBuilder as _, px, uniform_list,
};
use serde::{Deserialize, Serialize};

use super::Workspace;
use super::chrome::{self, RIGHT_TOGGLE_END, TITLEBAR_HEIGHT, TOGGLE_GAP};
use super::fill::{FillPlace, MIN_FILL_WIDTH};
use crate::book::Book;
use crate::dialogs::FollowUpNotice;
use crate::nav::{Open, Target};
use crate::notifications::{self, Notifications};
use crate::panes::{PaneId, Panes};
use crate::strings::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LeftTab {
    // Preserve current v3 layouts that were written before the cutover;
    // all former fixed tabs now show the one canonical entry structure.
    #[serde(alias = "chapters", alias = "elements", alias = "drifts")]
    Structure,
}

impl LeftTab {
    pub const ORDER: [LeftTab; 1] = [LeftTab::Structure];
    pub fn label(self) -> Key {
        keys::k4_pages::ENTRIES
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RightTab {
    Review,
    /// 「关系」 (RL, `kernel-v5.md` §19): drawn by a module
    /// ([`crate::pages::set_relations`]).
    Relations,
    Library,
    Stats,
    /// Agent.
    Companion,
}

impl RightTab {
    pub const ORDER: [RightTab; 5] = [
        RightTab::Review,
        RightTab::Relations,
        RightTab::Library,
        RightTab::Stats,
        RightTab::Companion,
    ];

    pub fn label(self) -> Key {
        match self {
            RightTab::Review => keys::right_sidebar::tabs::REVIEW,
            RightTab::Relations => keys::v5_relations::TAB,
            RightTab::Library => keys::right_sidebar::tabs::LIBRARY,
            RightTab::Stats => keys::right_sidebar::tabs::STATS,
            RightTab::Companion => keys::v3_settings::RAIL_AGENT,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// What a sidebar's resize handle drags.
#[derive(Clone, Copy, Debug)]
pub struct ResizeDrag(pub Side);

/// What the divider between two panes inside a split sidebar drags.
#[derive(Clone, Copy, Debug)]
pub struct SidebarSplitDrag(pub Side);

pub fn on_split_drag(
    ws: &mut Workspace,
    e: &DragMoveEvent<SidebarSplitDrag>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let x = f32::from(e.event.position.x);
    let window_w = f32::from(window.viewport_size().width);
    match e.drag(cx).0 {
        Side::Left => {
            if ws.is_filled(FillPlace::Left) {
                return;
            }
            let w = ws.left.drawn.max(1.0);
            ws.left.panes.set_ratio(x / w);
        }
        Side::Right => {
            if ws.is_filled(FillPlace::Right) {
                return;
            }
            let w = ws.right.drawn.max(1.0);
            let left_edge = window_w - w;
            ws.right.panes.set_ratio((x - left_edge) / w);
        }
    }
    ws.changed(cx);
}

/// The drag preview of a resize: nothing follows the pointer.
pub struct NoPreview;

impl Render for NoPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// A Panel Tab's padding on each side (`Segmented`'s).
const TAB_PAD: f32 = 10.0;

/// How wide the Tabs at the right column's window edge are drawn: the
/// moons and the split toggle stand left of them (`chrome.rs`).
pub(super) fn right_edge_tabs_width(ws: &Workspace, window: &Window, cx: &App) -> f32 {
    let labels: Vec<Key> = match ws.page_panels() {
        Some(panels) => panels
            .right
            .iter()
            .map(|tab| tab.label)
            .chain([RightTab::Companion.label()])
            .collect(),
        None => RightTab::ORDER.iter().map(|t| t.label()).collect(),
    };
    tabs_width(&labels, window, cx)
}

/// The width of a row of Panel Tabs (`Segmented`): each label with its
/// padding, rounded up.
fn tabs_width(labels: &[Key], window: &Window, cx: &App) -> f32 {
    let theme = Theme::of(window, cx);
    let size = px(theme.scale.label);
    let font = Role::Structure.font(weight::REGULAR);
    labels
        .iter()
        .map(|key| {
            let s = t(cx, *key);
            let run = TextRun {
                len: s.len(),
                font: font.clone(),
                color: theme.palette.ink(1).solid(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            f32::from(
                window
                    .text_system()
                    .layout_line(&s, size, &[run], None)
                    .width,
            )
            .ceil()
                + 2.0 * TAB_PAD
        })
        .sum()
}

/// The narrowest a sidebar may be (`split` false), or the width at which it
/// holds two halves: what its title band has to hold. The left one's holds
/// the buttons by the traffic lights, its Tabs being under it; the right
/// one's its Tabs and its moons.
pub fn min_width(side: Side, split: bool, window: &Window, cx: &App) -> f32 {
    match side {
        // Split, the half by the window's edge also holds the split toggle.
        Side::Left if split => (chrome::CLUSTER_END + chrome::SPLIT_SLOT) * 2.0 + 1.0,
        Side::Left => chrome::CLUSTER_END + 2.0 * TOGGLE_GAP,
        Side::Right => {
            let labels: Vec<Key> = RightTab::ORDER.iter().map(|t| t.label()).collect();
            let outer = tabs_width(&labels, window, cx) + 12.0 + RIGHT_TOGGLE_END + TOGGLE_GAP;
            match split {
                false => outer,
                // As on the left (`chrome.rs`): each half has room for it.
                true => (outer + chrome::SPLIT_SLOT) * 2.0 + 1.0,
            }
        }
    }
}

pub fn on_resize(
    ws: &mut Workspace,
    e: &DragMoveEvent<ResizeDrag>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let x = f32::from(e.event.position.x);
    let window_w = f32::from(window.viewport_size().width);
    match e.drag(cx).0 {
        Side::Left => {
            if ws.is_filled(FillPlace::Left) {
                if ws.can_drag_fill_edge(Side::Left) {
                    let max_w = ws.max_fill_width(Side::Left, window_w);
                    let fw = x.round().clamp(MIN_FILL_WIDTH, max_w);
                    ws.fill.set_custom_width((fw < max_w - 6.0).then_some(fw));
                    cx.notify();
                }
                return;
            }
            ws.left.width = x;
            ws.fit_sidebars(window_w, window, cx);
            ws.left.width = ws.left.drawn;
        }
        Side::Right => {
            if ws.is_filled(FillPlace::Right) {
                if ws.can_drag_fill_edge(Side::Right) {
                    let max_w = ws.max_fill_width(Side::Right, window_w);
                    let fw = (window_w - x).round().clamp(MIN_FILL_WIDTH, max_w);
                    ws.fill.set_custom_width((fw < max_w - 6.0).then_some(fw));
                    cx.notify();
                }
                return;
            }
            ws.right.width = window_w - x;
            ws.fit_sidebars(window_w, window, cx);
            ws.right.width = ws.right.drawn;
        }
    }
    ws.changed(cx);
}

pub fn left(ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) -> AnyElement {
    let window_w = f32::from(window.viewport_size().width);
    let (inner_w, visible) = ws.sidebar_drawn_widths(Side::Left, window_w);
    let can_resize = !ws.is_filled(FillPlace::Left) || ws.can_drag_fill_edge(Side::Left);
    let body = left_body(ws, TITLEBAR_HEIGHT, window, cx);
    // The column's Tabs lie under the title bar's band (v5), which the
    // buttons by the traffic lights and the moons share with nothing else:
    // its bare stretch moves the window as the rest of the band does
    // (2026-12-06; before, it did nothing). Drawn first, under the column:
    // whatever the column draws there keeps its presses.
    let body = div()
        .relative()
        .size_full()
        .child(chrome::drag_region(
            div()
                .id("left-drag-strip")
                .debug_selector(|| "left-drag-strip".into())
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(TITLEBAR_HEIGHT)),
            cx,
        ))
        .child(body);

    column(
        Side::Left,
        inner_w,
        visible,
        ws.sidebar_room(Side::Left),
        can_resize,
        ws.is_filled(FillPlace::Left),
        ws.left.shown(),
        ws.fill.animating(),
        body,
        window,
        cx,
    )
}

/// The left column's content, `head` px under its top.
fn left_body(
    ws: &mut Workspace,
    head: f32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> gpui::Div {
    // The page in front brings its own left column (the module workbench's
    // 「装什么」, CM3, `page_panels.rs`).
    if let Some(panels) = ws.page_panels() {
        div().size_full().flex().flex_col().pt(px(head)).child(
            div()
                .id("left-page-panel")
                .debug_selector(|| "left-page-panel".into())
                .flex_1()
                .min_h_0()
                .child(panels.left.clone()),
        )
    } else if ws.book.v3().is_some()
        && let Some(library) = ws.library.clone()
    {
        let host = crate::pages::PageViewHost {
            workspace: cx.weak_entity(),
            library,
            book_id: ws.book_id.clone(),
            book: ws.book.clone(),
        };
        let primary = ws
            .v3_sidebar
            .get_or_insert_with(|| cx.new(|cx| crate::v3::sidebar::Sidebar::new(host.clone(), cx)))
            .clone();
        let is_split = ws.left.panes.is_split();
        let left_filled = ws.is_filled(FillPlace::Left);
        let want_struct = std::mem::take(&mut ws.want_template_structure);
        let new_template = std::mem::take(&mut ws.want_new_template);
        let want_keyboard = ws.take_left_keyboard_wish();
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        if is_split {
            let secondary = ws
                .v3_sidebar_secondary
                .get_or_insert_with(|| {
                    cx.new(|cx| crate::v3::sidebar::Sidebar::new_secondary(host.clone(), cx))
                })
                .clone();
            // A split column's fill (the author, 2026-12-03: 「双栏铺满和收
            // 起，只有内栏动，外栏不应该动」): the half by the window's edge
            // keeps its place and width the whole way in and out; only the
            // half by the paper widens over it.
            primary.update(cx, |panel, cx| {
                panel.sync(host.clone(), cx);
                panel.sync_fill(
                    false,
                    &ws.tab_fill_layouts,
                    &ws.tab_unfilled_layouts,
                    &ws.tab_canvases,
                    cx,
                );
                // The split toggle is by the moons now (`chrome.rs`).
                panel.set_pane_controls(false, false, cx);
                if want_keyboard {
                    panel.take_keyboard(window, cx);
                }
            });
            secondary.update(cx, |panel, cx| {
                panel.sync(host, cx);
                panel.sync_fill(
                    left_filled,
                    &ws.tab_fill_layouts,
                    &ws.tab_unfilled_layouts,
                    &ws.tab_canvases,
                    cx,
                );
                panel.set_pane_controls(false, false, cx);
                if want_struct {
                    panel.enter_structure(window, cx);
                }
                if new_template {
                    panel.new_structure_template(window, cx);
                }
            });
            let filling = left_filled || ws.fill_progress(FillPlace::Left) > 0.0;
            let outer_pane = div()
                .flex_none()
                .w(px(outer_pane_width(
                    Side::Left,
                    ws.left.drawn,
                    ws.left.panes.ratio,
                )))
                .h_full()
                .min_w_0()
                .overflow_hidden()
                .child(primary);
            let divider = pane_divider(Side::Left, !filling, p.local_hairline());
            let inner_pane = div()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .child(secondary);
            div().size_full().flex().flex_col().pt(px(head)).child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(outer_pane)
                    .child(divider)
                    .child(inner_pane),
            )
        } else {
            primary.update(cx, |panel, cx| {
                panel.sync(host, cx);
                panel.sync_fill(
                    left_filled,
                    &ws.tab_fill_layouts,
                    &ws.tab_unfilled_layouts,
                    &ws.tab_canvases,
                    cx,
                );
                panel.set_pane_controls(false, false, cx);
                if want_struct {
                    panel.enter_structure(window, cx);
                }
                if new_template {
                    panel.new_structure_template(window, cx);
                }
                // ⌘⇧L (KB): the Tab's tree or the Tab row takes the keyboard.
                if want_keyboard {
                    panel.take_keyboard(window, cx);
                }
            });
            div()
                .size_full()
                .flex()
                .flex_col()
                .pt(px(head))
                .child(div().flex_1().min_h_0().child(primary))
        }
    } else {
        div().size_full().flex().flex_col()
    }
}

/// How tall the first row of a phone's side panel is, and its row of Tabs.
const PHONE_HEAD: f32 = 48.0;
const PHONE_TABS: f32 = 44.0;

/// Between the buttons of a phone's left panel and its search, and the
/// room at both ends of that row.
const PHONE_HEAD_GAP: f32 = 10.0;
const PHONE_HEAD_PAD: f32 = 12.0;
/// The search's bar, and its icon's place in it.
const PHONE_SEARCH: f32 = 40.0;

/// The left panel on a phone: the window's own buttons and the search along
/// its top, then the column as it is. A tap on the search spreads its bar
/// over the buttons to the whole of the row, with what is found in the
/// column's place; leaving it, the bar goes back to the right and the column
/// comes back (the author, 2026-12-27: 「可以让横条扩展，把左边的四个按钮占满……
/// 退出的时候，就把顶部的横条向右收缩」).
pub(super) fn phone_left(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let out = ws.phone.searching();
    let found = ws.search.clone();
    let row = overlay::use_bounds("phone-cluster", window, cx);
    let cluster_w = row.read(cx).map_or(0.0, |b| f32::from(b.size.width));
    let cluster = (out < 1.0).then(|| {
        div()
            .flex_none()
            .mr(px(PHONE_HEAD_GAP * (1.0 - out)))
            .when(out > 0.0, |el| {
                el.w(px((cluster_w * (1.0 - out)).round()))
                    .overflow_hidden()
                    .opacity((1.0 - 2.0 * out).max(0.0))
            })
            .child(
                div()
                    .relative()
                    .flex_none()
                    .when(out > 0.0, |el| el.w(px(cluster_w)))
                    .child(chrome::cluster(ws, window, cx))
                    // Its own width, not what is left of it.
                    .when(out <= 0.0, |el| el.child(overlay::probe(row))),
            )
    });
    let head = found.as_ref().map(|panel| {
        let head = panel.update(cx, |panel, cx| panel.head(cx).into_any_element());
        (panel.clone(), head)
    });
    let icon = |icon: Icon, shows: f32| {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .opacity(shows)
            .child(dr_ui::sand::icon(icon, 18.0, p.ink(3).solid()))
    };
    let back = cx.entity();
    let mark = div()
        .id("phone-search-back")
        .debug_selector(|| "phone-search-back".into())
        .relative()
        .flex_none()
        .size(px(PHONE_SEARCH))
        .when(out < 1.0, |el| el.child(icon(Icon::Search, 1.0 - out)))
        .when(out > 0.0, |el| el.child(icon(Icon::ChevronLeft, out)))
        .when(found.is_some(), |el| {
            el.role(gpui::Role::Button)
                .aria_label(t(cx, keys::shell_ui::BACK_PLAIN))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    back.update(cx, |ws, cx| ws.toggle_search(window, cx));
                })
        });
    let search = glass::glass_box(
        "phone-search",
        glass::Kind::Rest,
        glass::Mode::default(),
        false,
        glass::Spec::new(glass::Tone::Clear, PHONE_SEARCH / 2.0).ground(glass::Ground::Uneven),
        window,
        cx,
    )
    .debug_selector(|| "phone-search".into())
    .flex_1()
    .min_w_0()
    .h(px(PHONE_SEARCH))
    .rounded_full()
    .pl(px(4.0))
    .pr(px(6.0))
    .flex()
    .items_center()
    .font_role(Role::Ui)
    .type_px(s.body, s.line_body)
    .child(mark)
    .map(|el| match head {
        Some((panel, head)) => el
            .text_color(p.ink(1).solid())
            .on_click(move |_, window, cx| panel.update(cx, |panel, cx| panel.focus(window, cx)))
            .child(head),
        None => el
            .role(gpui::Role::Button)
            .aria_label(t(cx, keys::settings::keys::actions::global_search::LABEL))
            .on_click(|_, window, cx| {
                window.dispatch_action(Box::new(crate::actions::GlobalSearch), cx)
            })
            .child(
                div()
                    .truncate()
                    // As the field says it.
                    .text_color(p.ink(4).solid())
                    .child(t(cx, keys::phone::SEARCH)),
            ),
    });
    let column = (out < 1.0).then(|| {
        div()
            .absolute()
            .inset_0()
            .when(out > 0.0, |el| el.opacity(1.0 - out))
            .child(left_body(ws, 0.0, window, cx))
    });
    let found = found.map(|panel| {
        div()
            .absolute()
            .inset_0()
            .when(out < 1.0, |el| el.opacity(out))
            .bg(p.desk.solid())
            .occlude()
            .child(panel)
    });
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .flex_none()
                .h(px(PHONE_HEAD))
                .px(px(PHONE_HEAD_PAD))
                .flex()
                .flex_row()
                .items_center()
                .relative()
                .children(cluster)
                .child(search)
                .child(dr_ui::touch::fixed()),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .children(column)
                .children(found),
        )
        .into_any_element()
}

/// The right panel on a phone: its Tabs in a row that slides, then the
/// Tab's own head and body.
pub(super) fn phone_right(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    if let Some(panels) = ws.page_panels().cloned() {
        return page_panes(ws, &panels, window, cx).into_any_element();
    }
    let tab = ws.right.panes.focused_tab();
    let pane = ws.right.panes.focused;
    let labels: Vec<SharedString> = RightTab::ORDER.iter().map(|tab| t(cx, tab.key())).collect();
    let selected = RightTab::ORDER.iter().position(|t| *t == tab).unwrap_or(0);
    let scroll = window.use_keyed_state("phone-right-tabs", cx, |_, _| gpui::ScrollHandle::new());
    let scroll = scroll.read(cx).clone();
    let entity = cx.entity();
    let tabs = Segmented::new("phone-right-tabs", labels, selected)
        .panel_tabs()
        .text_size(theme.scale.body)
        .reveal_in(scroll.clone())
        .on_change(move |i, window, cx| {
            let tab = RightTab::ORDER[i];
            entity.update(cx, |ws, cx| {
                if ws.right.panes.focused_tab() == tab {
                    return;
                }
                RightTab::click(ws, pane, tab, window, cx);
            });
        });
    let r = theme.density.rail();
    let header_h = r.header_height(theme.scale);
    let header = right_header(tab, ws, pane, window, cx).map(|head| {
        div()
            .relative()
            .flex_none()
            .h(px(header_h))
            .px(px(r.pad_x))
            .border_t(px(surface::HAIRLINE))
            .border_color(p.local_hairline())
            .flex()
            .items_center()
            .child(head)
            .child(dr_ui::touch::fixed())
    });
    let body = right_body(tab, ws, pane, window, cx);
    let has_header = header.is_some();
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .relative()
                .flex_none()
                .h(px(PHONE_TABS))
                .w_full()
                .child(
                    scroll_x("phone-right-tab-row", cx)
                        .debug_selector(|| "phone-right-tab-row".into())
                        .size_full()
                        .track_scroll(&scroll)
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .child(div().flex_none().child(tabs)),
                )
                .child(dr_ui::touch::pans_sideways())
                .child(dr_ui::touch::fixed()),
        )
        .children(header)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .when(!has_header, |el| {
                    el.border_t(px(surface::HAIRLINE))
                        .border_color(p.local_hairline())
                })
                .child(body),
        )
        .into_any_element()
}

pub fn right(ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) -> AnyElement {
    let window_w = f32::from(window.viewport_size().width);
    let (inner_w, visible) = ws.sidebar_drawn_widths(Side::Right, window_w);
    if visible > 0.0 {
        ws.right_drawn = ws.right_tabs();
    }
    let can_resize = !ws.is_filled(FillPlace::Right) || ws.can_drag_fill_edge(Side::Right);
    // The page in front brings its own right tabs, then the Agent (CM3).
    if let Some(panels) = ws.page_panels().cloned() {
        let body = page_panes(ws, &panels, window, cx);
        return column(
            Side::Right,
            inner_w,
            visible,
            ws.sidebar_room(Side::Right),
            can_resize,
            false,
            ws.right.shown(),
            ws.fill.animating(),
            body,
            window,
            cx,
        );
    }
    let filled = ws.is_filled(FillPlace::Right) || ws.fill.progress(FillPlace::Right) > 0.0;
    let panes = ws.right.panes.clone();
    let body = panes_row(ws, Side::Right, &panes, filled, window, cx);
    column(
        Side::Right,
        inner_w,
        visible,
        ws.sidebar_room(Side::Right),
        can_resize,
        ws.is_filled(FillPlace::Right),
        ws.right.shown(),
        ws.fill.animating(),
        body,
        window,
        cx,
    )
}

/// The right column while the page in front brings its tabs
/// ([`crate::pages::PagePanels`]): one pane, its tab row on the title bar's
/// band as a pane's (the moons' slot kept), the page's tabs then 「Agent」;
/// a page tab's body straight under the row, the Agent with its own header
/// row, the same conversation as the 「Agent」 tab of the usual column.
fn page_panes(
    ws: &mut Workspace,
    panels: &crate::pages::PagePanels,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> gpui::Div {
    use crate::pages::AGENT_TAB;
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let Some(target) = ws.nav.current().cloned() else {
        return div();
    };
    let mut labels: Vec<SharedString> = panels.right.iter().map(|tab| t(cx, tab.label)).collect();
    labels.push(t(cx, RightTab::Companion.label()));
    let slugs: Rc<Vec<SharedString>> = Rc::new(
        panels
            .right
            .iter()
            .map(|tab| tab.slug.clone())
            .chain([SharedString::new_static(AGENT_TAB)])
            .collect(),
    );
    let current = ws
        .page_tab()
        .unwrap_or_else(|| SharedString::new_static(AGENT_TAB));
    let selected = slugs.iter().position(|s| *s == current).unwrap_or(0);
    let entity = cx.entity();
    let change = slugs.clone();
    let tabs = Segmented::new("right-page-tabs", labels, selected)
        .panel_tabs()
        .report_selected()
        .text_size(theme.scale.label)
        .on_change(move |i, _, cx| {
            if let Some(slug) = change.get(i) {
                let slug = slug.clone();
                let target = target.clone();
                entity.update(cx, |ws, cx| ws.show_page_tab(&target, &slug, cx));
            }
        });
    let tab_row = div()
        .id("right-page-tab-row")
        .debug_selector(|| "right-page-tab-row".into())
        .flex_none()
        .h(px(TITLEBAR_HEIGHT))
        .pl(px(6.0))
        .pr(px(chrome::TRAILING_INSET))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        // At the window's edge, the moons left of them (`chrome.rs`).
        .child(div().flex_1())
        // The row moves the window; the Tabs on it keep their presses.
        .child(
            chrome::keeps_presses(div().flex_none().flex()).child(crate::pages::anchor(
                crate::pages::anchors::AGENT_TAB,
                tabs,
                cx,
            )),
        );
    let tab_row = chrome::drag_region(tab_row, cx);
    let agent = slugs.get(selected).is_some_and(|s| s.as_ref() == AGENT_TAB);
    let r = theme.density.rail();
    let header_h = r.header_height(theme.scale);
    let companion = agent
        .then(|| companion_panel(ws, crate::panes::PaneId::Primary, window, cx))
        .flatten();
    let header = agent.then(|| {
        div()
            .flex_none()
            .h(px(header_h))
            .px(px(r.pad_x))
            .border_t(px(surface::HAIRLINE))
            .border_color(p.local_hairline())
            .flex()
            .flex_row()
            .items_center()
            .children(companion.as_ref().map(|c| {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .child(c.head.clone())
            }))
    });
    // The panel changes in place; only the Tab's glass block glides.
    let shown = slugs.get(selected).cloned().unwrap_or_default();
    let body = if shown.as_ref() == AGENT_TAB {
        companion.map_or_else(|| div().into_any_element(), |c| c.body.into_any_element())
    } else {
        panels
            .right
            .iter()
            .find(|tab| tab.slug == shown)
            .map_or_else(
                || div().into_any_element(),
                |tab| tab.body.clone().into_any_element(),
            )
    };
    let body = still_panel("right-page-panel".into(), body);
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(tab_row)
        .children(header)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .when(!agent, |el| {
                    el.border_t(px(0.5)).border_color(p.local_hairline())
                })
                .child(body),
        )
}

/// A column, lying over the row from the window's edge: as wide as it
/// shows, its content sliding with its inner edge. In the row it keeps only
/// its room ([`Workspace::sidebar_room`]); past that it lies over the paper
/// (a fill, `k4-panel-fill.md`) on the desk's colour, and nothing under it
/// answers the hand.
#[allow(clippy::too_many_arguments)]
fn column(
    side: Side,
    width: f32,
    visible: f32,
    room: f32,
    can_resize: bool,
    filled: bool,
    shown: f32,
    fill_animating: bool,
    content: gpui::Div,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    anim::keep_going((shown > 0.0 && shown < 1.0) || fill_animating, window);
    if visible <= 0.0 {
        return div().into_any_element();
    }
    let offset = visible - width;
    let over = visible > room + 0.5;
    let handle = can_resize.then(|| {
        let id = match (side, filled) {
            (Side::Left, false) => "resize-left",
            (Side::Left, true) => "fill-resize-left",
            (Side::Right, false) => "resize-right",
            (Side::Right, true) => "fill-resize-right",
        };
        let mut h = div()
            .id(id)
            .debug_selector(move || id.to_string())
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(6.0))
            .when(side == Side::Left, |el| {
                el.right(px(if filled { 0.0 } else { -3.0 }))
            })
            .when(side == Side::Right, |el| {
                el.left(px(if filled { 0.0 } else { -3.0 }))
            })
            .cursor_col_resize()
            .on_drag(ResizeDrag(side), |_, _, _, cx| cx.new(|_| NoPreview));
        if filled {
            h = h
                .role(gpui::Role::Button)
                .aria_label(t(cx, keys::v5_fill::RESIZE_FILL));
        }
        h
    });
    let id = match side {
        Side::Left => "column-left",
        Side::Right => "column-right",
    };
    let shown = glass::surface(
        Ground::flat(p.desk),
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .size_full()
            .overflow_hidden()
            .when(over, |el| el.occlude().bg(p.desk.solid()))
            .when(side == Side::Left, |el| {
                el.border_r(px(0.5)).border_color(p.hairline())
            })
            .when(side == Side::Right, |el| {
                el.border_l(px(0.5)).border_color(p.hairline())
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .w(px(width))
                    .when(side == Side::Left, |el| el.left(px(offset)))
                    .when(side == Side::Right, |el| el.right(px(offset)))
                    .child(content),
            ),
    );
    // The handle's outer half lies past the column, over the paper.
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .when(side == Side::Left, |el| el.left_0())
        .when(side == Side::Right, |el| {
            el.right_0()
                .capture_any_mouse_down(cx.listener(|ws, _, _, cx| ws.comments_beside(cx)))
        })
        .w(px(visible))
        .child(shown)
        .children(handle)
        .into_any_element()
}

fn panes_row<T>(
    ws: &mut Workspace,
    side: Side,
    panes: &Panes<T>,
    filled: bool,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> gpui::Div
where
    T: Copy + PartialEq + PanelTab + 'static,
{
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let n = panes.panes.len();
    let mut row = div().flex_1().min_h_0().flex().flex_row();
    let width = match side {
        Side::Left => ws.left.drawn,
        Side::Right => ws.right.drawn,
    };
    // The half by the window's edge is as wide in a fill as out of it: only
    // the half by the paper widens (2026-12-03).
    let outer_w = outer_pane_width(side, width, panes.ratio);
    for (i, pane) in panes.panes.iter().enumerate() {
        let outer = match side {
            Side::Left => i == 0,
            Side::Right => i == n - 1,
        };
        let is_filling = filled
            && match side {
                Side::Left => i == n - 1,
                Side::Right => i == 0,
            };
        let el = pane_view(ws, side, pane.id, pane.tab, outer, is_filling, window, cx);
        if i == 1 {
            row = row.child(pane_divider(side, !filled, p.local_hairline()));
        }
        let cell = if n == 2 && outer {
            div().flex_none().w(px(outer_w))
        } else {
            div().flex_1()
        };
        row = row.child(cell.min_w_0().h_full().overflow_hidden().child(el));
    }
    div().size_full().flex().flex_col().child(row)
}

/// How wide `side`'s half by the window's edge is while it is split.
pub(super) fn outer_half_width(side: Side, ws: &Workspace) -> f32 {
    match side {
        Side::Left => outer_pane_width(side, ws.left.drawn, ws.left.panes.ratio),
        Side::Right => outer_pane_width(side, ws.right.drawn, ws.right.panes.ratio),
    }
}

/// How wide the half of a split column by the window's edge is: its share
/// of the column's open width, the same whether the column fills or not.
/// The other half takes the rest, past the 1 px the divider takes.
fn outer_pane_width(side: Side, width: f32, ratio: f32) -> f32 {
    match side {
        Side::Left => width * ratio,
        Side::Right => width * (1.0 - ratio) - 1.0,
    }
}

/// The hairline between a split column's halves: it drags their share,
/// except while the column fills. It takes 1 px of the row either way, so
/// the halves stay where they are as a fill comes and goes.
fn pane_divider(side: Side, draggable: bool, hairline: gpui::Hsla) -> AnyElement {
    let id = match side {
        Side::Left => "left-split-divider",
        Side::Right => "right-panes-divider",
    };
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex_none()
        .w(px(5.0))
        .mx(px(-2.0))
        .h_full()
        .flex()
        .justify_center()
        .when(draggable, |el| {
            el.cursor_col_resize()
                .on_drag(SidebarSplitDrag(side), |_, _, _, cx| cx.new(|_| NoPreview))
        })
        .child(div().w(px(0.5)).h_full().bg(hairline))
        .into_any_element()
}

/// What a sidebar tab knows about itself.
pub trait PanelTab: Sized + 'static {
    const ORDER: &'static [Self];
    fn key(self) -> Key;
    fn slug(self) -> &'static str;
    fn click(
        ws: &mut Workspace,
        pane: PaneId,
        tab: Self,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    );
    fn header(
        self,
        ws: &Workspace,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Option<AnyElement>;
    fn body(
        self,
        ws: &Workspace,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> AnyElement;
}

impl PanelTab for RightTab {
    const ORDER: &'static [Self] = &RightTab::ORDER;
    fn key(self) -> Key {
        self.label()
    }
    fn slug(self) -> &'static str {
        match self {
            RightTab::Review => "review",
            RightTab::Relations => "relations",
            RightTab::Library => "library",
            RightTab::Stats => "stats",
            RightTab::Companion => "companion",
        }
    }
    fn click(
        ws: &mut Workspace,
        pane: PaneId,
        tab: Self,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let filled = ws.is_filled(FillPlace::Right);
        let is_fill_pane = pane == ws.right_fill_pane_id();
        if filled && is_fill_pane && ws.right_fill_tab() == tab {
            return;
        }
        if !ws.right.panes.click(pane, tab) {
            ws.click_crescent(Side::Right, window, cx);
            return;
        }
        if filled && !ws.right_can_fill() {
            ws.exit_fill(window, cx);
        }
        ws.changed(cx);
    }
    fn header(
        self,
        ws: &Workspace,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Option<AnyElement> {
        right_header(self, ws, pane, window, cx)
    }
    fn body(
        self,
        ws: &Workspace,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> AnyElement {
        right_body(self, ws, pane, window, cx)
    }
}

pub(super) fn pane_slug(pane: PaneId) -> &'static str {
    match pane {
        PaneId::Primary => "primary",
        PaneId::Secondary => "secondary",
    }
}

impl Workspace {
    /// The Tab each half of the right column is on, or the one of the page
    /// in front that brings its own.
    fn right_tabs(&self) -> Vec<SharedString> {
        if self.page_panels_shown() {
            return self.page_tab().into_iter().collect();
        }
        let panes = &self.right.panes.panes;
        panes
            .iter()
            .map(|pane| format!("{}-{}", pane_slug(pane.id), pane.tab.slug()).into())
            .collect()
    }

    /// Whether this exact Review pane still owns a visible destination.
    /// Requests may wait for its first render; hiding or replacing the pane
    /// cancels that wait without depending on the cached body rendering again.
    pub fn review_visible(&self, pane: PaneId) -> bool {
        self.right.open
            && !self.immersive
            && !self.page_panels_shown()
            && !self.covered()
            && self
                .right
                .panes
                .panes
                .iter()
                .any(|shown| shown.id == pane && shown.tab == RightTab::Review)
    }

    /// Whether this cached companion body is still shown in its own pane.
    /// Used to cancel UI-owned operations when a tab closes or is covered.
    pub fn companion_visible(&self, body: gpui::EntityId) -> bool {
        // A phone's workbench holds the same conversation under its preview.
        if self.bench_on_top() && self.settings.is_none() && !self.modal() {
            return self
                .companion
                .borrow()
                .get(pane_slug(PaneId::Primary))
                .and_then(Option::as_ref)
                .is_some_and(|panel| panel.body.entity_id() == body);
        }
        if !self.right.open || self.immersive || self.covered() {
            return false;
        }
        let panels = self.companion.borrow();
        // A page's right column (CM3) shows the primary pane's Agent.
        if self.page_panels_shown() {
            return self.page_tab().as_deref() == Some(crate::pages::AGENT_TAB)
                && panels
                    .get(pane_slug(PaneId::Primary))
                    .and_then(Option::as_ref)
                    .is_some_and(|panel| panel.body.entity_id() == body);
        }
        self.right.panes.panes.iter().any(|pane| {
            pane.tab == RightTab::Companion
                && panels
                    .get(pane_slug(pane.id))
                    .and_then(Option::as_ref)
                    .is_some_and(|panel| panel.body.entity_id() == body)
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn pane_view<T>(
    ws: &mut Workspace,
    side: Side,
    pane: PaneId,
    tab: T,
    outer: bool,
    is_filling: bool,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement
where
    T: Copy + PartialEq + PanelTab + 'static,
{
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let side_slug = if side == Side::Left { "left" } else { "right" };
    let id = |name: &str| SharedString::from(format!("{side_slug}-{}-{name}", pane_slug(pane)));
    let labels: Vec<SharedString> = T::ORDER.iter().map(|tab| t(cx, tab.key())).collect();
    let selected = T::ORDER.iter().position(|t| *t == tab).unwrap_or(0);
    let order = T::ORDER;
    let entity = cx.entity();
    // Panel Tabs: the glass block glides to the chosen word on the push's
    // curve, as the left column's does (`Segmented::panel_tabs`); the panel
    // under it changes in place (the author, 2026-12-03: 「只保留Tab的玻璃块
    // 移动效果」). The only half's chosen word closes the column
    // ([`RightTab::click`]).
    let tabs = Segmented::new(ElementId::Name(id("tabs")), labels, selected)
        .panel_tabs()
        .report_selected()
        .text_size(theme.scale.label)
        .on_change(move |i, window, cx| {
            let tab = order[i];
            entity.update(cx, |ws, cx| T::click(ws, pane, tab, window, cx));
        });
    // The right column's outer half keeps its Tabs at the window's edge,
    // with the moons and the split toggle left of them (`chrome.rs`): they
    // stay put as the column's inner edge is dragged, and a fill leaves the
    // pill row the room left of them (2026-12-03).
    let (lead, trail) = match (outer, side) {
        (true, Side::Left) => (chrome::CLUSTER_END + TOGGLE_GAP, 6.0),
        (true, Side::Right) => (6.0, chrome::TRAILING_INSET),
        _ => (6.0, 6.0),
    };
    let mut tab_row = div()
        .id(ElementId::Name(id("tab-row")))
        .flex_none()
        .h(px(TITLEBAR_HEIGHT))
        .pl(px(lead))
        .pr(px(trail))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0));
    // M24's tour rings the left tabs, and the Agent's tab on the right.
    let tabs = if side == Side::Left {
        crate::pages::anchor(crate::pages::anchors::LEFT_PANEL_TAB, tabs, cx)
    } else {
        match T::ORDER.iter().position(|tab| tab.slug() == "companion") {
            Some(agent) => tabs
                .wrap_option(
                    agent,
                    crate::pages::anchor_with(crate::pages::anchors::AGENT_TAB, cx),
                )
                .into_any_element(),
            None => tabs.into_any_element(),
        }
    };
    // The row moves the window; the Tabs on it keep their presses (a
    // double click on a Tab zoomed the window, 2026-12-06).
    let tabs = chrome::keeps_presses(div().flex_none().flex()).child(tabs);
    // Smoke #8/#10: the half that fills the middle keeps its tabs at its
    // right end too, clear of the pill row.
    if side == Side::Right && (outer || is_filling) {
        tab_row = tab_row.child(div().flex_1()).child(tabs);
    } else {
        tab_row = tab_row.child(tabs).child(div().flex_1());
    }
    let tab_row = chrome::drag_region(tab_row, cx);
    let r = theme.density.rail();
    let header_h = r.header_height(theme.scale);
    let header = tab.header(ws, pane, window, cx).map(|head| {
        div()
            .flex_none()
            .h(px(header_h))
            .px(px(r.pad_x))
            .border_t(px(surface::HAIRLINE))
            .border_color(p.local_hairline())
            .flex()
            .flex_row()
            .items_center()
            .child(head)
    });
    let body = still_panel(ElementId::Name(id("panel")), tab.body(ws, pane, window, cx));
    let has_header = header.is_some();
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(tab_row)
        .children(header)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .when(!has_header, |el| {
                    el.border_t(px(0.5)).border_color(p.local_hairline())
                })
                .child(body),
        )
        .into_any_element()
}

/// A right-column panel, laid out where the push used to lay it, changed
/// in place when its Tab changes.
fn still_panel(id: ElementId, body: AnyElement) -> AnyElement {
    let selector = id.to_string();
    div()
        .id(id)
        .relative()
        .size_full()
        .overflow_hidden()
        .child(
            div()
                .debug_selector(move || selector)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(body),
        )
        .into_any_element()
}

/// The meta line of a panel header: small index type, muted.
fn meta(text: SharedString, theme: &Theme) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .font_role(Role::Index)
        .tabular_nums()
        .type_px(theme.scale.caption, theme.scale.line_caption)
        .text_color(theme.palette.muted().solid())
        .child(text)
}

/// The 帮手 tab a module draws for `pane` ([`crate::pages::set_companion`]),
/// made the first time the pane shows it (or images are handed to it,
/// [`Workspace::give_agent_images`]), then kept.
pub(super) fn companion_panel(
    ws: &Workspace,
    pane: PaneId,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<crate::pages::LeftPanel> {
    let key = pane_slug(pane);
    if let Some(made) = ws.companion.borrow().get(key) {
        return made.clone();
    }
    let made = crate::pages::companion_for(cx.weak_entity(), window, cx);
    ws.companion.borrow_mut().insert(key, made.clone());
    made
}

/// The 素材库 tab a module draws for `pane` ([`crate::pages::set_library`]),
/// made the first time the pane shows it, then kept.
fn library_panel(
    ws: &Workspace,
    pane: PaneId,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<crate::pages::LeftPanel> {
    let key = pane_slug(pane);
    if let Some(made) = ws.library_panel.borrow().get(key) {
        return made.clone();
    }
    let made = crate::pages::library_for(cx.weak_entity(), window, cx);
    ws.library_panel.borrow_mut().insert(key, made.clone());
    made
}

/// The 「关系」 tab a module draws for `pane` ([`crate::pages::set_relations`]),
/// made the first time the pane shows it, then kept.
fn relations_panel(
    ws: &Workspace,
    pane: PaneId,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<crate::pages::LeftPanel> {
    let key = pane_slug(pane);
    if let Some(made) = ws.relations_panel.borrow().get(key) {
        return made.clone();
    }
    let made = crate::pages::relations_for(cx.weak_entity(), window, cx);
    ws.relations_panel.borrow_mut().insert(key, made.clone());
    made
}

fn right_header(
    tab: RightTab,
    ws: &Workspace,
    pane: PaneId,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let theme = Theme::of(window, cx);
    let row = div().size_full().flex().items_center();
    match tab {
        // Smoke #14: Review owns its own compact filter bar; drop the redundant 40px strip.
        RightTab::Review => None,
        RightTab::Relations => match relations_panel(ws, pane, window, cx) {
            // RL: the module's head row.
            Some(panel) => Some(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .child(panel.head)
                    .into_any_element(),
            ),
            None => None,
        },
        RightTab::Library => match library_panel(ws, pane, window, cx) {
            // M19: the module's head row.
            Some(panel) => Some(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .child(panel.head)
                    .into_any_element(),
            ),
            None => Some(
                row.child(meta(t(cx, keys::right_sidebar::kickers::LIBRARY), &theme))
                    .into_any_element(),
            ),
        },
        // A phone's have their own two Tabs there.
        RightTab::Stats if dr_ui::touch::is_phone(cx) => None,
        RightTab::Stats => {
            use keys::right_sidebar::kickers::stats as k;
            // Read from the navigation model: what the stats follow.
            let key = match ws.nav.current() {
                None => k::NONE,
                Some(t) if t.is_book() => keys::v3_shell::BOOK_VIEW,

                Some(Target::Material(_)) => k::MATERIAL,
                Some(Target::Entry { .. } | Target::Template(_)) => keys::v3_shell::ENTRIES,
                Some(_) => keys::v3_shell::BOOK_VIEW,
            };
            Some(row.child(meta(t(cx, key), &theme)).into_any_element())
        }
        RightTab::Companion => match companion_panel(ws, pane, window, cx) {
            Some(panel) => Some(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .child(panel.head)
                    .into_any_element(),
            ),
            None => None,
        },
    }
}

/// How far a level of a list is set in.
const INDENT: f32 = 12.0;
/// The space under each row.
const ROW_GAP: f32 = 2.0;

/// One row of a sidebar list.
#[derive(Clone, Debug)]
enum Row {
    /// A cell that opens `target`; `group` keeps its id unique where the
    /// same thing shows twice (a chapter on two storylines).
    Cell {
        target: Target,
        group: SharedString,
        depth: usize,
        structure: bool,
        /// A chapter's readout on the right (its date, its word count).
        meta: Option<SharedString>,
        /// A storyline's group folds (the chapter panel by storyline).
        fold: Option<Fold>,
        /// Its hover card shows what can be done to it (the chapter panel).
        card: bool,
    },
    /// A group's heading that opens nothing (未归属, 未分类, an idea group,
    /// a material folder).
    Heading {
        key: SharedString,
        label: SharedString,
        mark: Option<sand::Kind>,
        color: Option<Rgb>,
        depth: usize,
        fold: Option<Fold>,
    },
}

/// A group that folds (the 0.1 client's `GroupHeaderCell`): its id in
/// [`Workspace::folded`], whether it is folded, how many it holds.
#[derive(Clone, Debug)]
struct Fold {
    id: SharedString,
    pane: PaneId,
    folded: bool,
    count: usize,
}

impl Workspace {
    /// The chapter panel's folded groups in `pane`, for the book shown.
    pub fn folded_in(&self, pane: PaneId) -> HashSet<String> {
        self.folded
            .get(&(self.book_id.clone(), pane))
            .cloned()
            .unwrap_or_default()
    }

    /// Where sidebar list `list` (`left-primary-chapters`,
    /// `right-secondary-library` …) of the book shown is scrolled, once it
    /// has shown in this run.
    pub fn list_scroll(&self, list: &str) -> Option<gpui::UniformListScrollHandle> {
        self.list_scroll
            .borrow()
            .get(&format!("{}/{list}", self.book_id))
            .cloned()
    }

    /// Folds or opens one group of the chapter panel in `pane`.
    pub fn toggle_fold(&mut self, pane: PaneId, group: &str, cx: &mut Context<Self>) {
        let folded = self.folded.entry((self.book_id.clone(), pane)).or_default();
        if !folded.remove(group) {
            folded.insert(group.to_owned());
        }
        cx.notify();
    }
}

/// A group's count and its chevron at the end of its row: the chevron
/// folds or opens it (and only that: the row's own click is not run).
fn fold_tail(
    id: &SharedString,
    fold: &Fold,
    ws: &gpui::Entity<Workspace>,
    theme: &Theme,
) -> [AnyElement; 2] {
    let p = theme.palette;
    let count = div()
        .flex_none()
        .font_role(Role::Index)
        .tabular_nums()
        .type_px(theme.scale.caption, theme.scale.line_caption)
        .text_color(p.muted().solid())
        .child(fold.count.to_string())
        .into_any_element();
    let (ws, group, pane) = (ws.clone(), fold.id.to_string(), fold.pane);
    let chevron = div()
        .id(ElementId::Name(format!("{id}-fold").into()))
        .flex_none()
        .size(px(16.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .role(gpui::Role::Button)
        .aria_expanded(!fold.folded)
        .child(sand::icon(
            if fold.folded {
                Icon::ChevronRight
            } else {
                Icon::ChevronDown
            },
            11.0,
            p.ink(3).solid(),
        ))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            let group = group.clone();
            ws.update(cx, |ws, cx| ws.toggle_fold(pane, &group, cx));
        })
        .into_any_element();
    [count, chevron]
}

/// A sidebar list: every row is one cell high, so only the rows on screen
/// are built (a book of hundreds of chapters costs what one screenful
/// does).
fn rows_view(
    id: SharedString,
    rows: Vec<Row>,
    ws: &Workspace,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let rows = std::rc::Rc::new(rows);
    let book = ws.book.clone();
    let current = ws.nav.current().cloned();
    let entity = cx.entity();
    // What a hover card's rows are made with.
    let host = crate::pages::PageMenuHost {
        workspace: entity.downgrade(),
        library: ws.library.clone(),
        book_id: ws.book_id.clone(),
        book: book.clone(),
    };
    let list_id = id.clone();
    // Where this list was, if it showed before in this run.
    let scroll = ws
        .list_scroll
        .borrow_mut()
        .entry(format!("{}/{id}", ws.book_id))
        .or_default()
        .clone();
    uniform_list(ElementId::Name(id), rows.len(), move |range, window, cx| {
        let cards = window.use_keyed_state("legacy-sidebar-cards", cx, |_, _| {
            dr_ui::components::hover_card::SidebarCards::default()
        });
        let cards = cards.read(cx).clone();
        let theme = Theme::of(window, cx);
        range
            .map(|i| {
                let row = match &rows[i] {
                    Row::Cell {
                        target,
                        group,
                        depth,
                        structure,
                        meta,
                        fold,
                        card,
                    } => {
                        let id: SharedString = format!("{list_id}-{group}-{}", target.key()).into();
                        let el = cell(
                            id.clone(),
                            &book,
                            target.clone(),
                            *depth,
                            *structure,
                            meta.clone(),
                            fold.as_ref(),
                            current.as_ref() == Some(target),
                            &entity,
                            &theme,
                            cx,
                        );
                        if *card {
                            hover_card(id, el, target, &entity, &host, cards.clone())
                        } else {
                            el
                        }
                    }
                    Row::Heading {
                        key,
                        label,
                        mark,
                        color,
                        depth,
                        fold,
                    } => heading(
                        format!("{list_id}-{key}").into(),
                        label.clone(),
                        *mark,
                        *color,
                        *depth,
                        fold.as_ref(),
                        &entity,
                        &theme,
                    ),
                };
                div().pb(px(ROW_GAP)).child(row)
            })
            .collect::<Vec<_>>()
    })
    .track_scroll(&scroll)
    .size_full()
    .px(px(8.0))
    .py(px(6.0))
    .into_any_element()
}

/// A cell that opens `target` (components.md, 「Cell」): a click shows it
/// as a preview, a double click keeps it. A chapter's can be picked up and
/// dropped on another chapter's to move it there in reading order.
#[allow(clippy::too_many_arguments)]
fn cell(
    id: SharedString,
    book: &Book,
    target: Target,
    depth: usize,
    structure: bool,
    meta: Option<SharedString>,
    fold: Option<&Fold>,
    selected: bool,
    ws: &gpui::Entity<Workspace>,
    theme: &Theme,
    cx: &App,
) -> AnyElement {
    let tail = fold.map(|f| fold_tail(&id, f, ws, theme));
    let (mark, color) = book.mark(&target);
    let label = super::title_of(book, &target, cx);
    let entity = ws.clone();
    let readout = meta.map(|text| {
        div()
            .flex_none()
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(theme.scale.caption, theme.scale.line_caption)
            .text_color(theme.palette.muted().solid())
            .child(text)
    });
    let cell = SandCell::new(ElementId::Name(id), label)
        .mark(mark)
        .color_opt(color)
        .selected(selected)
        .font(if structure { Role::Structure } else { Role::Ui })
        .children(readout)
        .children(tail.into_iter().flatten())
        .on_click(move |e, _, cx| {
            let how = if e.click_count() > 1 {
                Open::KEEP
            } else {
                Open::PREVIEW
            };
            let target = target.clone();
            entity.update(cx, |ws, cx| ws.open(target, how, cx));
        });
    indented(depth, cell.into_any_element())
}

#[allow(clippy::too_many_arguments)]
fn heading(
    id: SharedString,
    label: SharedString,
    mark: Option<sand::Kind>,
    color: Option<Rgb>,
    depth: usize,
    fold: Option<&Fold>,
    ws: &gpui::Entity<Workspace>,
    theme: &Theme,
) -> AnyElement {
    let tail = fold.map(|f| fold_tail(&id, f, ws, theme));
    let mut cell = SandCell::new(ElementId::Name(id.clone()), label)
        .color_opt(color)
        .font(Role::Structure)
        .disabled(true)
        .children(tail.into_iter().flatten());
    if let Some(mark) = mark {
        cell = cell.mark(mark);
    }
    // A heading that folds folds on a click anywhere on it.
    let el = match fold {
        Some(fold) => {
            let (ws, group, pane) = (ws.clone(), fold.id.to_string(), fold.pane);
            div()
                .id(ElementId::Name(format!("{id}-toggle").into()))
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    let group = group.clone();
                    ws.update(cx, |ws, cx| ws.toggle_fold(pane, &group, cx));
                })
                .child(cell)
                .into_any_element()
        }
        None => cell.into_any_element(),
    };
    indented(depth, el)
}

/// A chapter panel row with its hover card: what the page can do (the same
/// rows as its ⋯ menu), under its name, words, storylines and summary.
fn hover_card(
    id: SharedString,
    el: AnyElement,
    target: &Target,
    ws: &gpui::Entity<Workspace>,
    host: &crate::pages::PageMenuHost,
    cards: dr_ui::components::hover_card::SidebarCards,
) -> AnyElement {
    build_card(id, el, target, ws, host, Rc::default(), None)
        .in_sidebar(dr_ui::components::hover_card::SidebarCard {
            cards,
            on_pointer_open: None,
            edge: None,
        })
        .into_any_element()
}

/// A hover card for a page, with extra rows before the dangerous ones.
fn build_card(
    id: SharedString,
    el: AnyElement,
    target: &Target,
    ws: &gpui::Entity<Workspace>,
    host: &crate::pages::PageMenuHost,
    extra: Rc<crate::pages::CardRows>,
    keys: Option<gpui::Entity<dr_ui::components::CardKeys>>,
) -> dr_ui::components::HoverCard {
    let (target, ws, host) = (target.clone(), ws.clone(), host.clone());
    let card_id = id.clone();
    let body_keys = keys.clone();
    dr_ui::components::HoverCard::new(
        ElementId::Name(format!("{id}-card").into()),
        el,
        move |window, cx| {
            card_body(
                &card_id,
                &target,
                &ws,
                &host,
                &extra,
                body_keys.as_ref(),
                window,
                cx,
            )
        },
    )
    .when_some(keys, |card, keys| card.keys(keys).beside())
}

/// A page's hover card around a module's own element (M14's slabs and lane
/// names): the chapter panel's card for `target` (its name, words,
/// storylines and summary, then what can be done to it, as its ⋯ menu),
/// with the module's own rows ([`crate::pages::CardRows`]: above the page's,
/// and before the dangerous ones). `id` is unique in the window. Call it
/// while drawing the module's view, not inside the workspace's own drawing
/// (it reads the workspace).
pub fn page_hover_card(
    id: impl Into<SharedString>,
    el: impl IntoElement,
    target: &Target,
    ws: &gpui::Entity<Workspace>,
    rows: crate::pages::CardRows,
    cx: &App,
) -> AnyElement {
    page_hover_card_keyed(id, el, target, ws, rows, None, cx)
}

/// Like [`page_hover_card`], opening beside the trigger instead of above or
/// below it (used by vertical rail labels such as Timeline lane labels).
pub fn page_hover_card_beside(
    id: impl Into<SharedString>,
    el: impl IntoElement,
    target: &Target,
    ws: &gpui::Entity<Workspace>,
    rows: crate::pages::CardRows,
    cx: &App,
) -> AnyElement {
    let host = crate::pages::PageMenuHost::of(ws, cx);
    build_card(
        id.into(),
        el.into_any_element(),
        target,
        ws,
        &host,
        Rc::new(rows),
        None,
    )
    .beside()
    .into_any_element()
}

/// [`page_hover_card`] the keyboard can walk (KB: a left-column Tab's row):
/// with `keys`, the card opens and closes with them ([`CardKeys`]), its
/// rows are lit by the keyboard and say which can be stopped on (a row
/// that does nothing cannot). The rows are [`crate::v3::card::rows`]' with
/// `rows`, in that order.
///
/// [`CardKeys`]: dr_ui::components::CardKeys
pub fn page_hover_card_keyed(
    id: impl Into<SharedString>,
    el: impl IntoElement,
    target: &Target,
    ws: &gpui::Entity<Workspace>,
    rows: crate::pages::CardRows,
    keys: Option<gpui::Entity<dr_ui::components::CardKeys>>,
    cx: &App,
) -> AnyElement {
    let host = crate::pages::PageMenuHost::of(ws, cx);
    build_card(
        id.into(),
        el.into_any_element(),
        target,
        ws,
        &host,
        Rc::new(rows),
        keys,
    )
    .into_any_element()
}

/// The left sidebar's page card shares its slot with the rest of the list.
pub fn sidebar_page_hover_card(
    id: impl Into<SharedString>,
    el: impl IntoElement,
    target: &Target,
    ws: &gpui::Entity<Workspace>,
    keys: Option<gpui::Entity<dr_ui::components::CardKeys>>,
    sidebar: dr_ui::components::hover_card::SidebarCard,
    cx: &App,
) -> AnyElement {
    let host = crate::pages::PageMenuHost::of(ws, cx);
    build_card(
        id.into(),
        el.into_any_element(),
        target,
        ws,
        &host,
        Rc::default(),
        keys,
    )
    .in_sidebar(sidebar)
    .into_any_element()
}

/// A page's hover card (the 0.1 client's `EntityHoverCard`): a chapter's
/// words, its storylines (the primary first) and summary; a storyline's
/// chapters and words, its summary. Then its actions.
#[allow(clippy::too_many_arguments)]
fn card_body(
    id: &SharedString,
    target: &Target,
    ws: &gpui::Entity<Workspace>,
    host: &crate::pages::PageMenuHost,
    extra: &crate::pages::CardRows,
    keys: Option<&gpui::Entity<dr_ui::components::CardKeys>>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    use dr_ui::components::{CardAction, CardBody};
    if host.book.v3().is_some() && matches!(target, Target::Entry { .. }) {
        return crate::v3::card::body_keyed(id, target, host, extra, keys, window, cx);
    }
    let (mark, color) = host.book.mark(target);
    let mut body = CardBody::new(
        ElementId::Name(format!("{id}-body").into()),
        super::title_of(&host.book, target, cx),
    )
    .mark(mark, color);
    let sections = super::page_actions::with_rows(
        super::page_actions::page_actions(ws, host, target, cx),
        extra,
    );
    for section in sections {
        let rows = section
            .items
            .into_iter()
            .map(|item| {
                let run = item.run.clone();
                let mut action = CardAction::new(
                    ElementId::Name(format!("{id}-{}", item.id).into()),
                    item.icon,
                    item.label,
                )
                .current(item.checked)
                .on_click(move |_, window, cx| run(window, cx));
                if item.danger {
                    action = action.danger();
                }
                action.into_any_element()
            })
            .collect();
        body = body.section(rows);
    }
    body.into_any_element()
}

fn indented(depth: usize, el: AnyElement) -> AnyElement {
    if depth == 0 {
        return el;
    }
    div()
        .pl(px(INDENT * depth as f32))
        .child(el)
        .into_any_element()
}

/// Groups in their list's order, each followed by its children (a cycle
/// stops at the depth limit).
fn walk_groups<'a>(
    groups: &'a [GroupInfo],
    parent: Option<&str>,
    depth: usize,
    out: &mut Vec<(&'a GroupInfo, usize)>,
) {
    if depth > 4 {
        return;
    }
    for g in groups.iter().filter(|g| g.parent.as_deref() == parent) {
        out.push((g, depth));
        walk_groups(groups, Some(&g.id), depth + 1, out);
    }
}

fn open_row(target: Option<Target>, group: &str, depth: usize, structure: bool) -> Option<Row> {
    target.map(|target| Row::Cell {
        target,
        group: SharedString::from(group.to_owned()),
        depth,
        structure,
        meta: None,
        fold: None,
        card: false,
    })
}

fn heading_row(
    key: impl Into<SharedString>,
    label: SharedString,
    mark: Option<sand::Kind>,
    color: Option<Rgb>,
    depth: usize,
) -> Row {
    Row::Heading {
        key: key.into(),
        label,
        mark,
        color,
        depth,
        fold: None,
    }
}

fn v3_stats_scope(target: Option<&Target>) -> Option<dr_view_stats::v3::Scope> {
    use dr_view_stats::v3::Scope;
    match target {
        None => Some(Scope::Book),
        Some(t) if t.is_book() => Some(Scope::Book),
        Some(Target::Entry { id, module }) => Some(Scope::Entry {
            id: id.to_string(),
            module: module.as_ref().map(ToString::to_string),
        }),
        Some(Target::Material(id)) => Some(Scope::Material(id.to_string())),
        _ => None,
    }
}

fn v3_stats_target(scope: dr_view_stats::v3::Scope) -> Option<Target> {
    use dr_view_stats::v3::Scope;
    Some(match scope {
        Scope::Book => return None,
        Scope::Entry { id, module } => Target::Entry {
            id: id.parse().ok()?,
            module: module.map(|m| m.parse()).transpose().ok()?,
        },
        Scope::Material(id) => Target::Material(id.parse().ok()?),
    })
}

/// The inner None is the real whole-book scope; the outer None rejects pages
/// such as templates rather than silently turning them into whole-book review.
fn v3_review_scope(target: Option<&Target>) -> Option<Option<dr_view_review::v3::Target>> {
    use dr_view_review::v3::Target as ReviewTarget;
    Some(match target {
        None => None,
        Some(t) if t.is_book() => None,
        Some(Target::Entry { id, module }) => Some(ReviewTarget::Entry {
            id: id.to_string(),
            module: module.as_ref().map(ToString::to_string),
        }),
        Some(Target::Material(id)) => Some(ReviewTarget::Material(id.to_string())),
        _ => return None,
    })
}

fn v3_review_target(target: dr_view_review::v3::Target) -> Option<Target> {
    use dr_view_review::v3::Target as ReviewTarget;
    Some(match target {
        ReviewTarget::Entry { id, module } => Target::Entry {
            id: id.parse().ok()?,
            module: module.map(|m| m.parse()).transpose().ok()?,
        },
        ReviewTarget::Material(id) => Target::Material(id.parse().ok()?),
    })
}

/// A cached panel may outlive a book or library switch. Its navigation
/// callback owns neither the workspace nor a lease on the previous library.
struct V3PanelOwner {
    book: String,
    library: usize,
}
impl V3PanelOwner {
    fn of(ws: &Workspace) -> Option<Self> {
        let library = ws.library.as_ref()?;
        (ws.book.v3().is_some() && ws.book.id == ws.book_id).then(|| Self {
            book: ws.book_id.clone(),
            library: library.library() as *const _ as usize,
        })
    }
    fn matches(&self, ws: &Workspace) -> bool {
        ws.book_id == self.book
            && ws.book.id == self.book
            && ws.book.v3().is_some()
            && ws
                .library
                .as_ref()
                .is_some_and(|lib| lib.library() as *const _ as usize == self.library)
    }
}

fn v3_stats_open(
    ws: &Workspace,
    cx: &mut Context<Workspace>,
) -> Option<dr_view_stats::v3_panel::Open> {
    let owner = V3PanelOwner::of(ws)?;
    let shell = cx.weak_entity();
    Some(Rc::new(move |scope, _, cx| {
        let Some(target) = v3_stats_target(scope) else {
            return;
        };
        shell
            .update(cx, |ws, cx| {
                if owner.matches(ws) && ws.book.exists(&target) {
                    ws.open(target, Open::KEEP, cx);
                }
            })
            .ok();
    }))
}

fn v3_stats_open_history(
    ws: &Workspace,
    cx: &mut Context<Workspace>,
) -> Option<dr_view_stats::v3_panel::OpenHistory> {
    let owner = V3PanelOwner::of(ws)?;
    let shell = cx.weak_entity();
    Some(Rc::new(move |doc, name, window, cx| {
        shell
            .update(cx, |ws, cx| {
                if owner.matches(ws) {
                    ws.open_history(doc.clone(), &name, window, cx);
                }
            })
            .ok();
    }))
}

fn v3_review_open(
    ws: &Workspace,
    cx: &mut Context<Workspace>,
) -> Option<dr_view_review::v3_panel::Open> {
    let owner = V3PanelOwner::of(ws)?;
    let shell = cx.weak_entity();
    Some(Rc::new(move |source, window, cx| {
        let Some(target) = v3_review_target(source) else {
            return;
        };
        shell
            .update(cx, |ws, cx| {
                if owner.matches(ws) && ws.book.exists(&target) {
                    ws.open_review_target(target, window, cx);
                }
            })
            .ok();
    }))
}

fn v3_review_open_agent(
    ws: &Workspace,
    pane: PaneId,
    cx: &mut Context<Workspace>,
) -> Option<dr_view_review::v3_panel::OpenAgent> {
    let owner = V3PanelOwner::of(ws)?;
    let shell = cx.weak_entity();
    Some(Rc::new(move |req, window, cx| {
        shell
            .update(cx, |ws, cx| {
                if owner.matches(ws) {
                    ws.open_companion_for_comment(pane, req, window, cx);
                }
            })
            .ok();
    }))
}

/// Whether any of the right column is on the window: its panes are built
/// even while it is closed.
fn right_drawn(ws: &Workspace, window: &Window) -> bool {
    let window_w = f32::from(window.viewport_size().width);
    (!ws.immersive || ws.right.shown() > 0.0)
        && ws.sidebar_drawn_widths(Side::Right, window_w).1 > 0.0
}

/// Keeps the numbers of the page in front ready for every pane whose 「统计」
/// tab does not show.
pub(super) fn warm_stats(ws: &Workspace, window: &Window, cx: &mut App) {
    if ws.book_id.is_empty() {
        return;
    }
    let Some(scope) = v3_stats_scope(ws.nav.current()) else {
        return;
    };
    let strings = crate::Strings::get(cx);
    let (locale, platform) = (strings.locale(), strings.platform());
    let shows = right_drawn(ws, window) && !ws.page_panels_shown();
    for pane in &ws.right.panes.panes {
        if shows && pane.tab == RightTab::Stats {
            continue;
        }
        dr_view_stats::v3_panel::warm(
            &format!("stats-{}", pane_slug(pane.id)),
            &ws.book_id,
            scope.clone(),
            locale,
            platform,
            cx,
        );
    }
}

fn right_pane_width_for_total(ws: &Workspace, pane: PaneId, total: f32) -> f32 {
    if ws.right.panes.is_split() {
        let outer = outer_pane_width(Side::Right, ws.right.drawn, ws.right.panes.ratio);
        if pane == ws.right_fill_pane_id() {
            (total - outer - 1.0).max(160.0)
        } else {
            outer
        }
    } else {
        total
    }
}

fn right_pane_drawn_width(ws: &Workspace, pane: PaneId, window: &Window) -> f32 {
    let (total, _) = ws.sidebar_drawn_widths(Side::Right, f32::from(window.viewport_size().width));
    right_pane_width_for_total(ws, pane, total)
}

fn right_pane_library_geometry(
    ws: &Workspace,
    pane: PaneId,
    window: &Window,
) -> crate::pages::LibraryPaneGeometry {
    let window_w = f32::from(window.viewport_size().width);
    let drawn_w = right_pane_drawn_width(ws, pane, window);
    let is_fill_pane = pane == ws.right_fill_pane_id();
    let narrow_w = right_pane_width_for_total(ws, pane, ws.right.drawn);
    let filled_total = ws.target_fill_width(Side::Right, window_w).round();
    let filled_w = right_pane_width_for_total(ws, pane, filled_total);
    let fill_progress = if is_fill_pane {
        ws.fill_progress(FillPlace::Right)
    } else {
        0.0
    };
    let filled = is_fill_pane && ws.is_filled(FillPlace::Right);
    crate::pages::LibraryPaneGeometry {
        narrow_w,
        filled_w,
        drawn_w,
        fill_progress,
        filled,
    }
}

fn right_pane_fill_width(ws: &Workspace, pane: PaneId, window: &Window) -> Option<f32> {
    (ws.is_filled(FillPlace::Right) && pane == ws.right_fill_pane_id()).then(|| {
        let total = ws.target_fill_width(Side::Right, f32::from(window.viewport_size().width));
        if ws.right.panes.is_split() {
            let outer = outer_pane_width(Side::Right, ws.right.drawn, ws.right.panes.ratio);
            (total - outer - 1.0).max(240.0)
        } else {
            total
        }
    })
}

fn right_body(
    tab: RightTab,
    ws: &Workspace,
    pane: PaneId,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let fill_width = right_pane_fill_width(ws, pane, window);
    match tab {
        // The workbench over a phone's window holds the conversation; one
        // view is drawn in one place.
        RightTab::Companion if ws.bench_on_top() => div().size_full().into_any_element(),
        // M31: the 帮手 panel, when the app has one.
        RightTab::Companion => match companion_panel(ws, pane, window, cx) {
            Some(panel) => {
                crate::pages::notify_companion_fill_width(&panel.body, fill_width, cx);
                div().size_full().child(panel.body).into_any_element()
            }
            None => div().size_full().into_any_element(),
        },
        // RL: the module's panel, when the app has one.
        RightTab::Relations => match relations_panel(ws, pane, window, cx) {
            Some(panel) => {
                crate::pages::notify_relations_fill_width(&panel.body, fill_width, cx);
                div().size_full().child(panel.body).into_any_element()
            }
            None => div().size_full().into_any_element(),
        },
        // M19: the module's panel, when the app has one.
        RightTab::Library if let Some(panel) = library_panel(ws, pane, window, cx) => {
            let geom = right_pane_library_geometry(ws, pane, window);
            crate::pages::notify_library_pane_geometry(&panel.body, geom, cx);
            div().size_full().child(panel.body).into_any_element()
        }
        RightTab::Library => {
            let book = ws.book.clone();
            let material = |id: &str| id.parse().ok().map(Target::Material);
            let mut rows = Vec::new();
            // Folders (素材夹) first, each with its materials; then the
            // materials in no folder.
            let mut folders = Vec::new();
            walk_groups(book.material_folders(), None, 0, &mut folders);
            for (f, depth) in folders {
                rows.push(heading_row(
                    format!("folder-{}", f.id),
                    f.name.clone().into(),
                    None,
                    None,
                    depth,
                ));
                rows.extend(
                    book.material_items()
                        .iter()
                        .filter(|m| m.folder.as_deref() == Some(f.id.as_str()))
                        .filter_map(|m| open_row(material(&m.id), "mat", depth + 1, false)),
                );
            }
            let filed = |m: &&crate::book::MaterialInfo| {
                m.folder
                    .as_ref()
                    .is_some_and(|f| book.material_folders().iter().any(|x| &x.id == f))
            };
            rows.extend(
                book.material_items()
                    .iter()
                    .filter(|m| !filed(m))
                    .filter_map(|m| open_row(material(&m.id), "mat", 0, false)),
            );
            rows_view(
                format!("right-{}-library", pane_slug(pane)).into(),
                rows,
                ws,
                cx,
            )
        }
        // M07: word counts and writing days; M20: the page's own readings.
        // A row opens its page (a chapter of the whole book is shown there);
        // 「历史快照…」 opens M09's history.
        RightTab::Stats => {
            // Behind a closed column [`warm_stats`] keeps it.
            if !right_drawn(ws, window) {
                return div().into_any_element();
            }
            let strings = crate::Strings::get(cx);
            let (locale, platform) = (strings.locale(), strings.platform());

            let Some(scope) = v3_stats_scope(ws.nav.current()) else {
                return div().into_any_element();
            };
            let open = v3_stats_open(ws, cx);
            let open_history = v3_stats_open_history(ws, cx);
            let stats_id = format!("stats-{}", pane_slug(pane));
            let scope_label = match &scope {
                dr_view_stats::v3::Scope::Book => keys::workspace_word_tally::BOOK,
                dr_view_stats::v3::Scope::Entry { .. } => keys::k4_book::ENTRY_WORDS,
                dr_view_stats::v3::Scope::Material(_) => keys::k4_book::MATERIAL_WORDS,
            };
            let panel = dr_view_stats::v3_panel::panel(
                &stats_id,
                &ws.book_id,
                scope,
                locale,
                platform,
                open,
                cx,
            );
            dr_view_stats::v3_panel::set_open_history(&stats_id, open_history, cx);
            dr_view_stats::v3_panel::set_fill_width(&stats_id, fill_width, cx);
            div()
                .id(SharedString::from(format!("v3-stats-{}", pane_slug(pane))))
                .size_full()
                .role(gpui::Role::Group)
                .aria_label(t(cx, keys::right_sidebar::tabs::STATS))
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "v3-stats-scope-{}",
                            pane_slug(pane)
                        )))
                        .size_full()
                        .role(gpui::Role::Group)
                        .aria_label(t(cx, scope_label))
                        .child(panel),
                )
                .into_any_element()
        }
        // M18: comments and TODOs.
        RightTab::Review => {
            let strings = crate::Strings::get(cx);
            let (locale, platform) = (strings.locale(), strings.platform());

            let Some(scope) = v3_review_scope(ws.nav.current()) else {
                return div().into_any_element();
            };
            let Some(open) = v3_review_open(ws, cx) else {
                return div().into_any_element();
            };
            let open_agent = v3_review_open_agent(ws, pane, cx);
            let book = ws.book.clone();
            let marks = Rc::new(move |target: &dr_view_review::v3::Target| {
                v3_review_target(target.clone()).map(|t| book.mark(&t).0)
            });
            let review_id = format!("review-{}", pane_slug(pane));
            let panel = dr_view_review::v3_panel::panel(
                &review_id,
                &ws.book_id,
                scope,
                locale,
                platform,
                open,
                marks,
                cx,
            );
            let book_for_colors = ws.book.clone();
            let mark_colors = Rc::new(move |target: &dr_view_review::v3::Target| {
                v3_review_target(target.clone()).and_then(|t| book_for_colors.mark(&t).1)
            });
            dr_view_review::v3_panel::set_fill_width(&review_id, fill_width, cx);
            dr_view_review::v3_panel::set_open_agent(&review_id, open_agent, cx);
            dr_view_review::v3_panel::set_mark_colors(&review_id, Some(mark_colors), cx);
            div()
                .id(SharedString::from(format!("v3-review-{}", pane_slug(pane))))
                .size_full()
                .role(gpui::Role::Group)
                .aria_label(t(cx, keys::right_sidebar::tabs::REVIEW))
                .child(panel)
                .into_any_element()
        }
    }
}

/// The account menu, dropping from its button right of the traffic lights.
pub fn account_menu(
    _ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let anchor = *overlay::use_bounds("account-bounds", window, cx).read(cx);
    let entity = cx.entity();
    let close: crate::account::Close = std::rc::Rc::new(move |_, cx| {
        entity.update(cx, |ws, cx| {
            ws.account_open = false;
            cx.notify();
        })
    });
    crate::account::menu("workspace-account", anchor, close, window, cx)
}

/// The notification center: from the bell, upwards when there is no room
/// below; the menus' rich surface.
pub fn notification_center(
    _ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let s = theme.scale;
    let bell = *overlay::use_bounds("bell-bounds", window, cx).read(cx);
    let place = match bell {
        Some(rect) => Place::Rect {
            rect,
            align: dr_ui::components::Align::Start,
            gap: m::HOVER_CARD_GAP,
        },
        None => Place::Center,
    };
    let now = SystemTime::now();
    let items = Notifications::items(cx).to_vec();
    let entity = cx.entity();
    let mut list = div().flex().flex_col();
    if items.is_empty() {
        list = list.child(
            div()
                .px(px(m::HOVER_CARD_PAD))
                .py(px(12.0))
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_body)
                .text_color(p.muted().solid())
                .child(t(cx, keys::notifications::EMPTY)),
        );
    }
    for notice in items {
        let id = notice.id;
        // A crash follow-up opens the feedback dialog about that crash (M39).
        let follow_up = notice.crash_id.clone().map(|crash_id| FollowUpNotice {
            notice: id,
            crash_id,
            at: notice.at,
        });
        let open_follow_up = entity.clone();
        list = list.child(
            div()
                .px(px(m::HOVER_CARD_PAD))
                .py(px(6.0))
                .flex()
                .flex_row()
                .gap(px(8.0))
                .child(
                    div()
                        .id(SharedString::from(format!("notice-text-{id}")))
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .when_some(follow_up, |el, follow_up| {
                            el.cursor_pointer().on_click(move |_, window, cx| {
                                let follow_up = follow_up.clone();
                                open_follow_up.update(cx, |ws, cx| {
                                    ws.open_feedback(Some(follow_up), window, cx)
                                })
                            })
                        })
                        .when_some(notice.opens.clone(), |el, (book, doc)| {
                            let ws = entity.clone();
                            el.cursor_pointer().on_click(move |_, window, cx| {
                                let (book, doc) = (book.clone(), doc.clone());
                                ws.update(cx, |ws, cx| ws.open_noticed(&book, &doc, window, cx))
                            })
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .font_role(Role::Index)
                                .tabular_nums()
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.muted().solid())
                                .when(notice.running, |el| {
                                    el.child(sand::icon(Icon::Rotate, 11.0, p.accent.solid()))
                                })
                                .child(t(cx, notice.source.label()))
                                .child(notifications::ago(notice.at, now, cx)),
                        )
                        .child(
                            div()
                                .font_role(Role::Ui)
                                .type_px(s.secondary, s.line_body)
                                .text_color(p.ink(1).solid())
                                .child(notice.text.clone()),
                        )
                        .when_some(notice.progress, |el, value| {
                            el.child(
                                div().pt(px(4.0)).child(
                                    sand::Readout::new(
                                        SharedString::from(format!("notice-progress-{id}")),
                                        value,
                                    )
                                    .color(p.accent),
                                ),
                            )
                        })
                        .when_some(notice.action.clone(), |el, action| {
                            let run = action.run.clone();
                            el.child(
                                div().pt(px(2.0)).child(
                                    Button::new(
                                        SharedString::from(format!("notice-action-{id}")),
                                        action.label,
                                    )
                                    .text()
                                    .small()
                                    .on_click(
                                        move |_, window, cx| {
                                            // Not the row's click as well (a
                                            // crash follow-up's).
                                            cx.stop_propagation();
                                            run(id, window, cx)
                                        },
                                    ),
                                ),
                            )
                        }),
                )
                .when(!notice.pinned && !notice.running, |el| {
                    el.child(
                        PanelIconButton::new(
                            SharedString::from(format!("notice-{id}")),
                            Icon::Close,
                        )
                        .label(t(cx, keys::notifications::REMOVE))
                        .on_click(move |_, _, cx| Notifications::remove(id, cx)),
                    )
                }),
        );
    }
    let header = div()
        .px(px(m::HOVER_CARD_PAD))
        .pt(px(10.0))
        .pb(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .child(
            div()
                .flex_1()
                .font_role(Role::Structure)
                .weight(weight::BOLD)
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(1).solid())
                .child(t(cx, keys::notifications::TITLE)),
        )
        .child(
            Button::new("notifications-clear", t(cx, keys::notifications::CLEAR))
                .text()
                .small()
                .disabled(!Notifications::has_clearable(cx))
                .on_click(|_, _, cx| Notifications::clear(cx)),
        );
    // A phone opens it at its foot.
    if dr_ui::touch::is_phone(cx) {
        return dr_ui::touch::sheet(
            "notification-center",
            div().pb(px(m::PAD_Y)).child(header).child(list),
            std::rc::Rc::new(move |_, cx| {
                entity.update(cx, |ws, cx| {
                    ws.notifications_open = false;
                    cx.notify();
                })
            }),
            window,
            cx,
        );
    }
    let panel = scroll_y("notification-center")
        .occlude()
        .relative()
        .w(px(m::WIDTH_WIDE))
        .max_h(px(480.0))
        .pb(px(m::PAD_Y))
        .rounded(px(radius::SHEET))
        .shadow(float_shadow(p))
        .child(slab_edge(p, radius::SHEET))
        .child(header)
        .child(list)
        .on_mouse_down_out(move |e, _, cx| {
            // The bell toggles it itself.
            if bell.is_some_and(|b| b.contains(&e.position)) {
                return;
            }
            entity.update(cx, |ws, cx| {
                ws.notifications_open = false;
                cx.notify();
            })
        });
    overlay::float(
        place,
        FloatLayer::Popover,
        paper::flat_surface(p.desk, panel),
    )
    .into_any_element()
}

/// Brief arrival pill shown under the bell for a few seconds when a new notice
/// lands while the notification center is closed.
pub fn arrival_flash(
    ws: &Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    if ws.notifications_open || ws.immersive {
        return None;
    }
    let text = Notifications::arrival_flash(cx)?.text.clone();
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let s = theme.scale;
    let entity = cx.entity();
    let rect = (*overlay::use_bounds("bell-bounds", window, cx).read(cx))?;
    let place = Place::Rect {
        rect,
        align: dr_ui::components::Align::Start,
        gap: m::HOVER_CARD_GAP,
    };
    let card = div()
        .id("notification-arrival-flash")
        .debug_selector(|| "notification-arrival-flash".into())
        .occlude()
        .cursor_pointer()
        .max_w(px(300.0))
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(radius::SHEET))
        .bg(p.desk.solid())
        .shadow(float_shadow(p))
        .child(slab_edge(p, radius::SHEET))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .on_click(move |_, _, cx| {
            entity.update(cx, |ws, cx| {
                ws.notifications_open = true;
                Notifications::mark_read(cx);
                cx.notify();
            });
        })
        .child(sand::icon(Icon::Furin, 13.0, p.accent.solid()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(1).solid())
                .child(text),
        );
    Some(
        overlay::float(
            place,
            FloatLayer::Popover,
            glass::surface(Ground::flat(p.desk), card),
        )
        .into_any_element(),
    )
}

#[cfg(test)]
mod v3_panel_tests {
    use super::*;
    use dr_view_stats::v3::Scope;
    use gpui::{TestAppContext, VisualTestContext};
    use std::time::{Duration, Instant};

    #[test]
    fn scope_roundtrips_modules_without_a_legacy_book_sentinel() {
        for key in [
            "entry:one",
            "entry:one/mod-prose",
            "entry:one/mod-fields",
            "material:one",
        ] {
            let target = Target::from_key(key).unwrap();
            let scope = v3_stats_scope(Some(&target)).unwrap();
            assert_eq!(v3_stats_target(scope), Some(target));
        }
        assert_eq!(v3_stats_scope(None), Some(Scope::Book));
        assert_eq!(
            v3_stats_scope(Some(&Target::from_key("book:one").unwrap())),
            Some(Scope::Book)
        );
        assert!(v3_stats_target(Scope::Book).is_none());
        {
            let key = "template:tpl-chapter";
            assert_eq!(v3_stats_scope(Some(&Target::from_key(key).unwrap())), None);
        }
        for key in ["book", "book:", "chapter:one", "element:one"] {
            assert!(Target::from_key(key).is_none());
        }
        assert!(
            v3_stats_target(Scope::Entry {
                id: "one".into(),
                module: Some(String::new()),
            })
            .is_none()
        );
        assert_eq!(v3_review_scope(None), Some(None));
        assert_eq!(
            v3_review_scope(Some(&Target::from_key("book:one").unwrap())),
            Some(None)
        );
        for key in [
            "entry:one",
            "entry:one/mod-prose",
            "entry:one/mod-fields",
            "material:one",
        ] {
            let target = Target::from_key(key).unwrap();
            let scope = v3_review_scope(Some(&target)).unwrap().unwrap();
            assert_eq!(v3_review_target(scope), Some(target));
        }
        assert_eq!(
            v3_review_scope(Some(&Target::from_key("template:tpl-chapter").unwrap())),
            None
        );
    }

    fn fixture() -> (tempfile::TempDir, dr_workspace::Workspace, String) {
        let dir = tempfile::tempdir().unwrap();
        let store = dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev"))
            .unwrap();
        let made = dr_testkit::seed::generate_v3(
            dr_testkit::seed::Preset::Tiny,
            dr_testkit::seed::DEFAULT_SEED,
        )
        .unwrap();
        let book = made.books[0].book_id().to_string();
        made.write_to(&store).unwrap();
        store.close().unwrap();
        let library = dr_workspace::Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
        let notes_root = dr_testkit::seed::acceptance::novel_root(&library, &book, "tpl-group");
        library
            .call(
                &dr_workspace::Actor::User,
                "entry_template.put",
                serde_json::json!({
                    "book": &book,
                    "template": {
                        "id": "tpl-custom-media",
                        "name": "自定义媒体",
                        "modules": [{"id": "mod-media", "kind": "media", "name": "附件"}]
                    }
                }),
            )
            .unwrap();
        library
            .call(
                &dr_workspace::Actor::User,
                "asset.put",
                serde_json::json!({
                    "book": &book,
                    "id": "00000000-0000-7000-8000-0000000000f1",
                    "kind": "image",
                    "mime": "image/png",
                    "size": 68,
                    "sha256": "00000000000000000000000000000000000000000000000000000000000000f1",
                    "width": 16,
                    "height": 16
                }),
            )
            .unwrap();
        let media_entry = library
            .call(
                &dr_workspace::Actor::User,
                "entry.create",
                serde_json::json!({
                    "book": &book,
                    "template": "tpl-custom-media",
                    "parent": notes_root,
                    "title": "附图"
                }),
            )
            .unwrap()["output"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        library
            .call(
                &dr_workspace::Actor::User,
                "module.put_media",
                serde_json::json!({
                    "book": &book,
                    "entry": media_entry,
                    "module": "mod-media",
                    "item": {
                        "id": "00000000-0000-7000-8000-0000000000f2",
                        "asset": "00000000-0000-7000-8000-0000000000f1"
                    }
                }),
            )
            .unwrap();
        (dir, library, book)
    }

    fn wait(cx: &mut VisualTestContext, done: impl Fn(&App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            cx.executor().advance_clock(Duration::from_millis(50));
            cx.run_until_parked();
            if cx.update(|_, cx| done(cx)) {
                break;
            }
            assert!(Instant::now() < deadline, "v3 panel host did not settle");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[gpui::test]
    fn actual_panel_keeps_scope_and_rejects_old_book_or_library_callbacks(cx: &mut TestAppContext) {
        let (_dir, lib, book) = fixture();
        let (_other_dir, other_lib, same_book) = fixture();
        assert_eq!(
            book, same_book,
            "same IDs cannot substitute for library identity"
        );
        cx.executor().allow_parking();
        cx.update(|cx| {
            crate::init(
                crate::ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "0.2.0-dev",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                crate::Services {
                    library: Some(lib.clone()),
                    book: Some(book.clone()),
                    ..Default::default()
                },
                crate::SettingsFile::in_memory(),
                cx,
            );
        });
        let (shell, cx) = cx.add_window_view(Workspace::new);
        wait(cx, |cx| shell.read(cx).book.v3().is_some());
        let (entry, other_entry, root, nonprose, material) = shell.read_with(cx, |ws, _| {
            let v = ws.book.v3().unwrap();
            let mut chapters = v
                .entries
                .iter()
                .filter(|e| e.template.as_deref() == Some("tpl-chapter"));
            let entry = chapters.next().unwrap();
            let other = chapters.next().unwrap();
            let nonprose = v
                .template_of(&entry.id)
                .unwrap()
                .modules
                .iter()
                .find(|m| m.kind != "prose")
                .unwrap();
            (
                entry.id.clone(),
                other.id.clone(),
                v.roots[0].clone(),
                nonprose.id.clone(),
                v.materials[0].id.clone(),
            )
        });
        for target in [
            None,
            Target::from_key(&format!("book:{root}")),
            Target::from_key(&format!("entry:{entry}")),
            Target::from_key(&format!("entry:{entry}/mod-prose")),
            Target::from_key(&format!("entry:{entry}/{nonprose}")),
            Target::from_key(&format!("material:{material}")),
        ] {
            let expected = v3_stats_scope(target.as_ref()).unwrap();
            shell.update_in(cx, |ws, window, cx| {
                if let Some(target) = target {
                    // One entry is one tab (kernel v5, T1): each target on a
                    // tab of its own, so the panel follows exactly it.
                    ws.nav.close_active();
                    ws.open(target, Open::KEEP, cx);
                }
                drop(right_body(RightTab::Stats, ws, PaneId::Primary, window, cx));
            });
            let panel = cx
                .update(|_, cx| dr_view_stats::v3_panel::view("stats-primary", cx))
                .unwrap();
            wait(cx, |cx| {
                panel.read(cx).loaded().is_some_and(|d| d.scope == expected)
            });
            panel.read_with(cx, |view, _| {
                let data = view.loaded().unwrap();
                if matches!(&expected, Scope::Entry { module: Some(m), .. } if m == &nonprose) {
                    assert!(
                        data.documents.is_empty(),
                        "non-prose has no fallback to manuscript words"
                    );
                }
                if matches!(&expected, Scope::Entry { module: Some(m), .. } if m == "mod-prose") {
                    assert_eq!(data.documents.len(), 1);
                    assert_eq!(data.documents[0].module.as_deref(), Some("mod-prose"));
                }
            });
        }
        let open = shell.update(cx, |ws, cx| v3_stats_open(ws, cx).unwrap());
        let scope = Scope::Entry {
            id: entry,
            module: Some("mod-prose".into()),
        };
        let other_scope = Scope::Entry {
            id: other_entry,
            module: Some("mod-prose".into()),
        };
        let target = v3_stats_target(scope.clone()).unwrap();
        cx.update(|window, cx| open(scope, window, cx));
        shell.read_with(cx, |ws, _| assert_eq!(ws.nav.current(), Some(&target)));
        shell.update(cx, |ws, _| ws.book_id = "different-book".into());
        cx.update(|window, cx| open(other_scope.clone(), window, cx));
        shell.read_with(cx, |ws, _| assert_eq!(ws.nav.current(), Some(&target)));
        shell.update(cx, |ws, _| {
            ws.book_id = book;
            ws.library = Some(other_lib);
        });
        cx.update(|window, cx| open(other_scope, window, cx));
        shell.read_with(cx, |ws, _| assert_eq!(ws.nav.current(), Some(&target)));
        cx.update(|_, cx| dr_view_stats::release(cx));
    }

    #[gpui::test]
    fn review_panel_follows_exact_module_and_isolates_cached_navigation(cx: &mut TestAppContext) {
        use dr_workspace::Actor;
        use serde_json::json;
        use std::collections::BTreeSet;

        let (_dir, lib, book) = fixture();
        let (_other_dir, other_lib, same_book) = fixture();
        assert_eq!(book, same_book);
        let snapshot = Book::load(&lib, &book).unwrap();
        let v = snapshot.v3().unwrap();
        let root = v.roots[0].clone();
        let mut chapters = v
            .entries
            .iter()
            .filter(|e| e.template.as_deref() == Some("tpl-chapter"));
        let entry = chapters.next().unwrap().id.clone();
        let other_entry = chapters.next().unwrap().id.clone();
        let nonprose = v
            .template_of(&entry)
            .unwrap()
            .modules
            .iter()
            .find(|m| m.kind != "prose")
            .unwrap()
            .id
            .clone();
        let mat_info = v.media_items.values().next().unwrap();
        let material = mat_info.id.clone();
        let mat_entry = mat_info.entry.clone().unwrap();
        let mat_mod = mat_info.module.clone().unwrap();
        let mat_file = mat_info.asset.clone().unwrap();
        // Floating/unlocated comments need no range anchoring. This host test
        // exercises scope and navigation through the actual panel.
        let inputs = [
            json!({"target":{"kind":"entry","id":entry},"module":"mod-prose"}),
            json!({"target":{"kind":"entry","id":entry}}),
            json!({"target":{"kind":"entry","id":other_entry},"module":"mod-prose"}),
            json!({"target":{"kind":"entry","id":mat_entry},"module":mat_mod,"part":{"kind":"media","asset":mat_file}}),
            json!({}),
        ];
        let comments: Vec<String> = inputs
            .into_iter()
            .enumerate()
            .map(|(i, mut input)| {
                input["book"] = book.clone().into();
                input["body"] = format!("Synthetic review host {i}").into();
                lib.call(&Actor::User, "comment.create", input).unwrap()["output"]["id"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        let listed = |view: &dr_view_review::ReviewView| -> BTreeSet<String> {
            let listing = view.listing();
            listing
                .open
                .iter()
                .chain(&listing.resolved)
                .flat_map(|g| &g.items)
                .filter(|i| comments.contains(&i.id))
                .map(|i| i.id.clone())
                .collect()
        };
        cx.executor().allow_parking();
        cx.update(|cx| {
            crate::init(
                crate::ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "0.2.0-dev",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                crate::Services {
                    library: Some(lib.clone()),
                    book: Some(book.clone()),
                    ..Default::default()
                },
                crate::SettingsFile::in_memory(),
                cx,
            )
        });
        let (shell, cx) = cx.add_window_view(Workspace::new);
        wait(cx, |cx| shell.read(cx).book.v3().is_some());
        shell.update_in(cx, |ws, window, cx| {
            drop(right_body(
                RightTab::Review,
                ws,
                PaneId::Primary,
                window,
                cx,
            ));
        });
        let panel = cx
            .update(|_, cx| dr_view_review::view("review-primary", cx))
            .unwrap();
        wait(cx, |cx| listed(panel.read(cx)).len() == comments.len());
        panel.update(cx, |v, cx| {
            v.set_filter(dr_view_review::Filter::All, cx);
            v.set_current_only(true, cx);
        });
        for (target, expected) in [
            (
                Target::from_key(&format!("book:{root}")).unwrap(),
                vec![0, 1, 2, 3, 4],
            ),
            (
                Target::from_key(&format!("entry:{entry}")).unwrap(),
                vec![0, 1],
            ),
            (
                Target::from_key(&format!("entry:{entry}/mod-prose")).unwrap(),
                vec![0],
            ),
            (
                Target::from_key(&format!("entry:{entry}/{nonprose}")).unwrap(),
                vec![],
            ),
            (
                Target::from_key(&format!("material:{material}")).unwrap(),
                vec![3],
            ),
        ] {
            shell.update_in(cx, |ws, window, cx| {
                // One entry is one tab (kernel v5, T1): each target on a
                // tab of its own, so the panel follows exactly it.
                ws.nav.close_active();
                ws.open(target, Open::KEEP, cx);
                drop(right_body(
                    RightTab::Review,
                    ws,
                    PaneId::Primary,
                    window,
                    cx,
                ));
            });
            let expected: BTreeSet<_> = expected.into_iter().map(|i| comments[i].clone()).collect();
            panel.read_with(cx, |v, _| assert_eq!(listed(v), expected));
        }
        // Jump through the actual ReviewView's stored opener, with the module
        // intact; changing scope must not rewrite a comment's source identity.
        cx.update(|window, cx| panel.update(cx, |v, cx| v.jump(&comments[0], window, cx)));
        let target = Target::from_key(&format!("entry:{entry}/mod-prose")).unwrap();
        shell.read_with(cx, |ws, _| assert_eq!(ws.nav.current(), Some(&target)));
        let old_open = shell.update(cx, |ws, cx| v3_review_open(ws, cx).unwrap());
        let material = dr_view_review::v3::Target::Material(material);
        shell.update(cx, |ws, _| ws.book_id = "different-book".into());
        cx.update(|window, cx| old_open(material.clone(), window, cx));
        shell.read_with(cx, |ws, _| assert_eq!(ws.nav.current(), Some(&target)));
        shell.update(cx, |ws, _| {
            ws.book_id = book;
            ws.library = Some(other_lib);
        });
        cx.update(|window, cx| old_open(material, window, cx));
        shell.read_with(cx, |ws, _| assert_eq!(ws.nav.current(), Some(&target)));
        cx.update(|_, cx| dr_view_review::release(cx));
    }

    #[gpui::test]
    fn library_pane_geometry_matches_drawn_width_at_fill_endpoints(cx: &mut TestAppContext) {
        use std::cell::Cell;

        struct StubLibraryView;
        impl gpui::Render for StubLibraryView {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
            }
        }

        struct Unfreeze;
        impl Drop for Unfreeze {
            fn drop(&mut self) {
                dr_ui::anim::freeze(None);
            }
        }

        let _unfreeze = Unfreeze;
        let t0 = Instant::now();
        dr_ui::anim::freeze(Some(t0));

        let last_notified = Rc::new(Cell::new(None::<crate::pages::LibraryPaneGeometry>));
        let notified_sink = last_notified.clone();

        cx.update(|cx| {
            crate::init(
                crate::ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "0.2.0-dev",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                crate::Services::default(),
                crate::SettingsFile::in_memory(),
                cx,
            );
            crate::pages::set_library(cx, |_, _, cx| {
                let head = cx.new(|_| StubLibraryView).into();
                let body = cx.new(|_| StubLibraryView).into();
                crate::pages::LeftPanel { head, body }
            });
            crate::pages::set_library_pane_geometry(cx, move |_, geom, _| {
                notified_sink.set(Some(geom));
            });
        });

        let (shell, cx) = cx.add_window_view(Workspace::new);

        shell.update_in(cx, |ws, window, cx| {
            ws.left.set_open(false, true);
            ws.right.set_open(true, true);
            ws.right.drawn = 320.5;
            assert!(!ws.right.panes.is_split());

            let primary = PaneId::Primary;
            drop(right_body(RightTab::Library, ws, primary, window, cx));
            let g0 = right_pane_library_geometry(ws, primary, window);
            assert_eq!(last_notified.get(), Some(g0));
            assert_eq!(g0.fill_progress, 0.0);
            assert!(!g0.filled);
            assert_eq!(g0.narrow_w, right_pane_drawn_width(ws, primary, window));
            assert_eq!(g0.drawn_w, g0.narrow_w);
            assert!(g0.filled_w > g0.narrow_w);

            assert!(ws.enter_fill_with_motion(FillPlace::Right, false, cx));
            let mid = t0 + dr_ui::tokens::motion::STRUCTURAL.duration / 2;
            dr_ui::anim::freeze(Some(mid));
            let g_mid = right_pane_library_geometry(ws, primary, window);
            assert!(g_mid.filled);
            assert!(g_mid.fill_progress > 0.0 && g_mid.fill_progress < 1.0);
            assert_eq!(g_mid.narrow_w, g0.narrow_w);
            assert_eq!(g_mid.filled_w, g0.filled_w);
            assert_eq!(g_mid.drawn_w, right_pane_drawn_width(ws, primary, window));
            assert!(g_mid.drawn_w > g_mid.narrow_w && g_mid.drawn_w < g_mid.filled_w);

            let settled =
                t0 + dr_ui::tokens::motion::STRUCTURAL.duration + Duration::from_millis(1);
            dr_ui::anim::freeze(Some(settled));
            drop(right_body(RightTab::Library, ws, primary, window, cx));
            let g1 = right_pane_library_geometry(ws, primary, window);
            assert_eq!(last_notified.get(), Some(g1));
            assert_eq!(g1.fill_progress, 1.0);
            assert!(g1.filled);
            assert_eq!(g1.filled_w, right_pane_drawn_width(ws, primary, window));
            assert_eq!(g1.drawn_w, g1.filled_w);
            assert_eq!(g1.narrow_w, g0.narrow_w);
        });

        shell.update_in(cx, |ws, window, cx| {
            assert!(ws.exit_fill_with_motion(true, cx));
            ws.right.drawn = 520.5;
            ws.right.panes.resize(true, &RightTab::ORDER);
            ws.right.panes.set_ratio(0.6);
            assert!(ws.right.panes.is_split());

            let fill_pane = ws.right_fill_pane_id();
            let outer_pane = ws
                .right
                .panes
                .panes
                .iter()
                .find(|p| p.id != fill_pane)
                .unwrap()
                .id;

            drop(right_body(RightTab::Library, ws, fill_pane, window, cx));
            let inner0 = right_pane_library_geometry(ws, fill_pane, window);
            assert_eq!(last_notified.get(), Some(inner0));
            assert_eq!(inner0.fill_progress, 0.0);
            assert!(!inner0.filled);
            assert_eq!(
                inner0.narrow_w,
                right_pane_drawn_width(ws, fill_pane, window)
            );
            assert_eq!(inner0.drawn_w, inner0.narrow_w);
            assert!(inner0.filled_w > inner0.narrow_w);

            drop(right_body(RightTab::Library, ws, outer_pane, window, cx));
            let outer0 = right_pane_library_geometry(ws, outer_pane, window);
            assert_eq!(last_notified.get(), Some(outer0));
            assert_eq!(outer0.fill_progress, 0.0);
            assert!(!outer0.filled);
            assert_eq!(
                outer0.narrow_w,
                right_pane_drawn_width(ws, outer_pane, window)
            );
            assert_eq!(outer0.filled_w, outer0.narrow_w);
            assert_eq!(outer0.drawn_w, outer0.narrow_w);

            assert!(ws.enter_fill_with_motion(FillPlace::Right, true, cx));
            drop(right_body(RightTab::Library, ws, fill_pane, window, cx));
            let inner1 = right_pane_library_geometry(ws, fill_pane, window);
            assert_eq!(last_notified.get(), Some(inner1));
            assert_eq!(inner1.fill_progress, 1.0);
            assert!(inner1.filled);
            assert_eq!(
                inner1.filled_w,
                right_pane_drawn_width(ws, fill_pane, window)
            );
            assert_eq!(inner1.drawn_w, inner1.filled_w);
            assert_eq!(inner1.narrow_w, inner0.narrow_w);

            drop(right_body(RightTab::Library, ws, outer_pane, window, cx));
            let outer1 = right_pane_library_geometry(ws, outer_pane, window);
            assert_eq!(last_notified.get(), Some(outer1));
            assert_eq!(outer1.fill_progress, 0.0);
            assert!(!outer1.filled);
            assert_eq!(
                outer1.drawn_w,
                right_pane_drawn_width(ws, outer_pane, window)
            );
            assert_eq!(outer1.narrow_w, outer0.narrow_w);
            assert_eq!(outer1.filled_w, outer0.filled_w);
            assert_eq!(outer1.drawn_w, outer0.drawn_w);
        });
    }

    #[gpui::test]
    fn shared_entry_drag_retains_gesture_and_rejects_other_or_stale_hosts(cx: &mut TestAppContext) {
        use crate::{pages::PageViewHost, v3::EntryDrag};
        use std::cell::Cell;

        let (_dir, lib, book) = fixture();
        let (_other_dir, other_lib, same_book) = fixture();
        assert_eq!(book, same_book);
        cx.executor().allow_parking();
        cx.update(|cx| {
            crate::init(
                crate::ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "0.2.0-dev",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                crate::Services {
                    library: Some(lib.clone()),
                    book: Some(book.clone()),
                    ..Default::default()
                },
                crate::SettingsFile::in_memory(),
                cx,
            )
        });
        let (shell, cx) = cx.add_window_view(Workspace::new);
        wait(cx, |cx| shell.read(cx).book.v3().is_some());
        let page = shell.read_with(cx, |ws, _| PageViewHost {
            workspace: shell.downgrade(),
            library: lib.clone(),
            book_id: book.clone(),
            book: ws.book.clone(),
        });
        let entry = page.book.v3().unwrap().entries[0].id.clone();
        let private_press = Rc::new(Cell::new(41_u32));
        let mut drag = EntryDrag::new(page.clone(), &entry, "Synthetic shared drag")
            .with_source(private_press.clone());
        drag.span = Some(7.0);
        let cloned = drag.clone();
        cloned.set_grab(23.0);
        cloned.set_grab(f32::NAN);
        cloned.source::<Rc<Cell<u32>>>().unwrap().set(42);
        assert_eq!(drag.grab(), 23.0);
        assert_eq!(drag.span, Some(7.0));
        assert_eq!(drag.source::<Rc<Cell<u32>>>().unwrap().get(), 42);
        assert!(drag.source::<String>().is_none());
        assert!(drag.matches(&page));
        assert!(cx.update(|_, cx| drag.is_current(cx)));
        assert!(!EntryDrag::new(page.clone(), "missing-entry", "Synthetic missing").matches(&page));
        assert!(!drag.matches(&PageViewHost {
            library: other_lib.clone(),
            ..page.clone()
        }));
        assert!(!drag.matches(&PageViewHost {
            book_id: "different-book".into(),
            ..page.clone()
        }));
        let other_shell = cx.update(|window, cx| cx.new(|cx| Workspace::new(window, cx)));
        assert!(!drag.matches(&PageViewHost {
            workspace: other_shell.downgrade(),
            ..page.clone()
        }));
        lib.call(
            &dr_workspace::Actor::User,
            "entry.update",
            serde_json::json!({"book":book,"id":entry,"title":"Synthetic concurrent drag rename"}),
        )
        .unwrap();
        let new_book = Rc::new(Book::load(&lib, &book).unwrap());
        assert!(!drag.matches(&PageViewHost {
            book: new_book.clone(),
            ..page.clone()
        }));
        shell.update(cx, |ws, _| ws.book = new_book);
        assert!(!cx.update(|_, cx| drag.is_current(cx)));
        shell.update(cx, |ws, _| {
            ws.book = page.book.clone();
            ws.book_id = "different-book".into();
        });
        assert!(!cx.update(|_, cx| drag.is_current(cx)));
        shell.update(cx, |ws, _| {
            ws.book_id = book;
            ws.library = Some(other_lib);
        });
        assert!(!cx.update(|_, cx| drag.is_current(cx)));
    }
}
