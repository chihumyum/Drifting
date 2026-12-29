//! The middle column: the paper (one page, or two side by side in a split),
//! the dock over its top edge, the window-drag strip under the dock, and
//! at its foot the Bottom Panel (the timeline,
//! [`super::bottom`]), which the pages make room for.
//!
//! The page is the one raised surface (surfaces.md). Changing pages
//! dissolves in place (`PageTurn`, 180 ms). A page is its editor
//! (`dr-editor`, see [`super::editors`]): one prose document's, or the
//! whole book's (M05).

use dr_i18n::keys;
use dr_ui::{
    Theme, anim,
    components::IconButton,
    fonts::Role,
    glass::{self, Ground, Kind as GlassKind, Mode, Spec, Tone},
    sand::Icon,
    style::DrStyled,
    tokens::{glass as g, surface},
    transitions::PageTurn,
};
use gpui::{
    AnyElement, AnyView, App, AppContext as _, Context, DragMoveEvent, ElementId, Entity, EntityId,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point, ScrollDelta,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled, Window, div, point,
    prelude::FluentBuilder as _, px, relative,
};

use super::chrome::{self, TITLEBAR_HEIGHT};
use super::dock::DockDrag;
use super::editors::PageView;
use super::fill::FillPlace;
use super::sidebar::{NoPreview, Side};
use super::{PageSide, Workspace, bottom, corner, outline};
use crate::Settings;
use crate::nav::{Tab, Target};
use crate::settings::registry as r;
use crate::strings::t;
use crate::v3::page::EntryPage;
use gpui_prose::ProseEditor;

/// What a split-editor divider drags.
#[derive(Clone, Copy, Debug)]
pub struct SplitResizeDrag(pub usize);

/// The seam between a split's two pages (tests).
pub const SPLIT_SEAM: &str = "split-seam";
/// The upright pill on the seam, under the hand: swap and unsplit (tests).
pub const SPLIT_SEAM_CONTROLS: &str = "split-seam-controls";
/// The pill's inset round its buttons, and between them.
const SEAM_GRIP_INSET: f32 = 2.0;
/// The pill: two round buttons, an inset round and between them.
const SEAM_GRIP_WIDTH: f32 = g::ROUND + 2.0 * SEAM_GRIP_INSET;
const SEAM_GRIP_HEIGHT: f32 = 2.0 * g::ROUND + 3.0 * SEAM_GRIP_INSET;
/// What a hand is on: the seam, or its buttons.
const SEAM: &str = "split-divider";
const SEAM_GRIP: &str = "split-seam-grip";

pub fn on_split_resize(
    ws: &mut Workspace,
    e: &DragMoveEvent<SplitResizeDrag>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let window_w = f32::from(window.viewport_size().width);
    // Immersed, the columns' room has closed (2026-12-06: it closes as they
    // slide out).
    let left_w = ws.sidebar_room(Side::Left);
    let right_w = ws.sidebar_room(Side::Right);
    let column_w = (window_w - left_w - right_w).max(1.0);
    let ratio = ((f32::from(e.event.position.x) - left_w) / column_w).clamp(0.2, 0.8);
    ws.nav.set_ratio(e.drag(cx).0, ratio);
    ws.changed(cx);
}

/// The editor settings the paper itself follows (its width).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorLook {
    pub font_size: f32,
    pub line_height: f32,
    pub paragraph_spacing: f32,
    pub page_width: f32,
    pub indent: usize,
}

/// The 0.1 client's H1, H2 and H3 (`.page__body .ProseMirror h1…h3`: 28,
/// 22 and 18 px) over its 17 px body text.
pub const HEADING_SCALE: [f32; 3] = [28.0 / 17.0, 22.0 / 17.0, 18.0 / 17.0];

impl EditorLook {
    /// The size of a paragraph's text: the font size, or a heading's.
    pub fn size_of(&self, heading: u8) -> f32 {
        match heading {
            1..=3 => (self.font_size * HEADING_SCALE[heading as usize - 1]).round(),
            _ => self.font_size,
        }
    }

    pub fn read(cx: &App) -> EditorLook {
        let file = Settings::read(cx);
        EditorLook {
            font_size: file.number(r::FONT_SIZE) as f32,
            line_height: file.number(r::LINE_HEIGHT) as f32,
            paragraph_spacing: file.number(r::PARAGRAPH_SPACING) as f32,
            page_width: file.number(r::PAGE_WIDTH) as f32,
            indent: match file.str(r::PARAGRAPH_INDENT).as_deref() {
                Some("one") => 1,
                Some("two") => 2,
                _ => 0,
            },
        }
    }
}

/// The key a page's paper is known by (where it lies, for immersion).
pub(super) fn page_key(target: Option<&Target>) -> SharedString {
    match target {
        Some(target) => target.key().into(),
        None => "home".into(),
    }
}

/// The key a page is turned by: which page it is. One entry is one page,
/// whichever of its modules a target names, so going from `entry:X` to
/// `entry:X/<module>` turns to nothing. Turning there would draw the one
/// page view twice in a frame, underneath and in front, and its focused
/// element would claim the accessibility focus twice: GPUI's debug builds
/// panic on that (closing an entry's tab and opening it again by module in
/// one frame, sc-scenarios-v5, 2026-11-16).
fn turn_key(target: Option<&Target>) -> SharedString {
    match target {
        Some(Target::Entry { id, .. }) => Target::Entry {
            id: id.clone(),
            module: None,
        }
        .key()
        .into(),
        other => page_key(other),
    }
}

pub fn mid(ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) -> AnyElement {
    let entity = cx.entity();
    let look = EditorLook::read(cx);
    // The middle column's size, for the outline rail's margin: the room
    // the columns leave it (a fill lies over it, and changes nothing here).
    let viewport = window.viewport_size();
    let window_w = f32::from(viewport.width);
    let column_w = (window_w - ws.sidebar_room(Side::Left) - ws.sidebar_room(Side::Right)).max(0.0);
    // A module filling the middle column (CM2): the paper at the column's
    // widest, the bottom panel put away ([`Workspace::bottom_open`]). It
    // opens and closes as a panel's fill does (CR): the paper widens and
    // narrows over the structural motion while the panel slides.
    ws.prune_module_fill(cx);
    let module_t = ws.fill.module_progress();
    anim::keep_going(ws.fill.animating(), window);
    let look = if module_t > 0.0 {
        // Only an entry's page fills a module, and it lies on the desk in a
        // layer wider than the page by the sheet's shadow at each side
        // (`paper`): the widest page leaves that room too, so the sheet
        // still stands the inset and the shadow's room in from the edges.
        let room = super::fill::MODULE_FILL_INSET + dr_ui::components::paper::SHEET_REACH;
        let widest = look.page_width.max(column_w - 2.0 * room);
        EditorLook {
            page_width: if module_t >= 1.0 {
                widest
            } else {
                (look.page_width + (widest - look.page_width) * module_t).round()
            },
            ..look
        }
    } else {
        look
    };
    // The Bottom Panel takes the column's foot; the pages have the rest.
    let panel = bottom::panel(ws, f32::from(viewport.height), window, cx);
    let column_h = f32::from(viewport.height) - panel.as_ref().map_or(0.0, |(_, h)| *h);
    let active = ws.nav.active_index();
    let pages: AnyElement = match ws.nav.active_tab().cloned() {
        Some(Tab::Split(split)) => {
            let index = active.unwrap_or(0);
            let ratio = split.ratio;
            let theme = Theme::of(window, cx);
            let side = |which: PageSide, cx: &mut Context<Workspace>| {
                let leaf = split.side(which).clone();
                let focused = split.focused == which;
                let focus = cx.entity();
                div()
                    .id(match which {
                        PageSide::Left => "split-left",
                        PageSide::Right => "split-right",
                    })
                    .h_full()
                    .when(which == PageSide::Left, |el| el.w(relative(ratio)))
                    .when(which == PageSide::Right, |el| el.flex_1())
                    .min_w_0()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        if !focused {
                            focus.update(cx, |ws, cx| {
                                ws.nav.focus_side(index, which);
                                ws.changed(cx);
                            });
                        }
                    })
                    .relative()
                    .child(page_turn(
                        match which {
                            PageSide::Left => "page-left",
                            PageSide::Right => "page-right",
                        },
                        Some(&leaf.target),
                        Some(&split.side(which.other()).target),
                        false,
                        &entity,
                        look,
                    ))
            };
            let left_target = split.side(PageSide::Left).target.clone();
            let right_target = split.side(PageSide::Right).target.clone();
            // No rail while a module's fill closes (the papers still wide).
            let left_rail = (module_t <= 0.0)
                .then(|| {
                    outline::rail(
                        ws,
                        &entity,
                        Some(&left_target),
                        column_w * ratio,
                        column_h,
                        window,
                        cx,
                    )
                })
                .flatten();
            let right_rail = (module_t <= 0.0)
                .then(|| {
                    outline::rail(
                        ws,
                        &entity,
                        Some(&right_target),
                        column_w * (1.0 - ratio),
                        column_h,
                        window,
                        cx,
                    )
                })
                .flatten();
            let left = side(PageSide::Left, cx)
                .children(left_rail)
                .child(crate::sync::paper_corner(
                    ws,
                    "split-left",
                    false,
                    window,
                    cx,
                ))
                .child(corner::corner(
                    ws,
                    &entity,
                    Some(&left_target),
                    false,
                    window,
                    cx,
                ));
            let right = side(PageSide::Right, cx)
                .children(right_rail)
                .child(crate::sync::paper_corner(
                    ws,
                    "split-right",
                    true,
                    window,
                    cx,
                ))
                .child(corner::corner(
                    ws,
                    &entity,
                    Some(&right_target),
                    true,
                    window,
                    cx,
                ));
            let p = theme.palette;
            let swap_entity = entity.clone();
            let close_entity = entity.clone();
            let focused_side = split.focused;
            // Swap and unsplit, under the hand on the seam: clear glass with
            // its resting line and no fill of its own, as the paper's corner
            // and the buttons by the traffic lights (the author, 2026-12-04;
            // it had the paper's fill).
            let grip = glass::glass_box(
                "split-seam-controls",
                GlassKind::Surface,
                Mode::default(),
                false,
                Spec::new(Tone::Clear, (g::PILL_HEIGHT + 4.0) / 2.0)
                    .rim(8.0)
                    .ground(Ground::Uneven),
                window,
                cx,
            )
            .debug_selector(|| SPLIT_SEAM_CONTROLS.into())
            .rounded_full()
            .p(px(SEAM_GRIP_INSET))
            .flex()
            .flex_col()
            .gap(px(SEAM_GRIP_INSET))
            .child(
                IconButton::new("split-swap", Icon::Swap)
                    .in_tray()
                    .label(t(cx, keys::shell_ui::SWAP_SPLIT))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        swap_entity.update(cx, |ws, cx| {
                            if ws.nav.swap_split(index) {
                                ws.changed(cx);
                            }
                        });
                    }),
            )
            .child(
                IconButton::new("split-unsplit", Icon::Close)
                    .in_tray()
                    .label(t(cx, keys::shell_ui::UNSPLIT))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        close_entity.update(cx, |ws, cx| {
                            if ws.nav.close_side(index, focused_side) {
                                ws.changed(cx);
                            }
                        });
                    }),
            );
            // The seam's line, broken under the clear buttons while they
            // show, or it would run through the two of them.
            let line = |el: gpui::Div| el.w(px(surface::HAIRLINE)).bg(p.local_hairline());
            // The buttons show under a hand on the seam, and stay under one
            // on them: they are four times as wide as it.
            let buttons = div()
                .group(SEAM_GRIP)
                // What is under them is not pressed with them.
                .block_mouse_except_scroll()
                .relative()
                .flex_none()
                .w(px(SEAM_GRIP_WIDTH))
                .h(px(SEAM_GRIP_HEIGHT))
                .flex()
                .justify_center()
                .child(
                    div()
                        .h_full()
                        .group_hover(SEAM_GRIP, |st| st.invisible())
                        .child(line(div().h_full()).group_hover(SEAM, |st| st.invisible())),
                )
                .child(
                    div()
                        .id("split-seam-grip")
                        .absolute()
                        .inset_0()
                        .invisible()
                        .group_hover(SEAM, |st| st.visible())
                        .hover(|st| st.visible())
                        .child(grip),
                );
            // Over both halves: laid between them, the right one covered
            // half of the buttons (the author, 2026-12-28).
            let seam = div()
                .id("split-divider")
                .debug_selector(|| SPLIT_SEAM.into())
                .group(SEAM)
                .absolute()
                .top_0()
                .left(relative(ratio))
                .w(px(7.0))
                .ml(px(-3.0))
                .h_full()
                .cursor_col_resize()
                .flex()
                .flex_col()
                .items_center()
                .on_drag(SplitResizeDrag(index), |_, _, _, cx| cx.new(|_| NoPreview))
                .child(line(div().flex_1()))
                .child(buttons)
                .child(line(div().flex_1()));
            div()
                .relative()
                .size_full()
                .flex()
                .flex_row()
                .overflow_hidden()
                .child(left)
                .child(right)
                .child(seam)
                .into_any_element()
        }
        tab => {
            let target = tab.map(|t| t.focused().target.clone());
            // No tab: the home page, or the 「新建」 page (r1204).
            let creating = target.is_none() && ws.nav.creating();
            // A module filling the column leaves no margin for the rail,
            // until the paper is back at its width.
            let rail = if module_t > 0.0 {
                None
            } else {
                outline::rail(ws, &entity, target.as_ref(), column_w, column_h, window, cx)
            };
            div()
                .relative()
                .size_full()
                .child(page_turn(
                    "page-main",
                    target.as_ref(),
                    None,
                    creating,
                    &entity,
                    look,
                ))
                .children(rail)
                .child(crate::sync::paper_corner(ws, "main", false, window, cx))
                .child(corner::corner(
                    ws,
                    &entity,
                    target.as_ref(),
                    true,
                    window,
                    cx,
                ))
                .into_any_element()
        }
    };
    let immersive = ws.immersive;
    let strip = chrome::drag_region(
        div()
            .id("drag-strip")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(TITLEBAR_HEIGHT)),
        cx,
    );
    // The find bar, at the paper's top right under the dock.
    let find = ws.find.clone().map(|bar| {
        div()
            .absolute()
            .top(px(TITLEBAR_HEIGHT + 8.0))
            .right(px(corner::CORNER_INSET))
            .child(bar)
    });
    let leave = immersive.then(|| super::immersive::exit(ws, window, cx));
    let dragging = cx.has_active_drag() && ws.nav.active_index().is_some();
    let bottom_fill_t = ws.fill.progress(FillPlace::Bottom);
    let desk = Theme::of(window, cx).palette.desk.solid();
    let pages = div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        // KB: a press on the paper gives it the keyboard back from the left
        // column, caret and selection as they were (`left_keys.rs`).
        .capture_any_mouse_down(
            cx.listener(|ws, _: &gpui::MouseDownEvent, window, cx| ws.pressing_paper(window, cx)),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|ws, _: &gpui::MouseDownEvent, window, cx| ws.pressed_paper(window, cx)),
        )
        .child(pages)
        .when(bottom_fill_t > 0.0, |el| {
            el.child(div().absolute().inset_0().bg(desk).opacity(bottom_fill_t))
        })
        .when(dragging, |el| el.child(drop_zones(window, cx)));
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(pages)
        .children(panel.map(|(el, _)| Workspace::on_sea("sea-bottom", el, ws.ebbing(), cx)))
        .child(strip)
        .children(find)
        .children(leave)
        .into_any_element()
}

/// The page in front on a phone, filling a paper `width` wide: a split tab's
/// focused half alone.
pub(super) fn phone_page(
    ws: &mut Workspace,
    width: f32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let entity = cx.entity();
    ws.prune_module_fill(cx);
    let look = EditorLook {
        page_width: width,
        ..EditorLook::read(cx)
    };
    let target = ws.nav.active_tab().map(|t| t.focused().target.clone());
    let creating = target.is_none() && ws.nav.creating();
    // Over the way back, when that has the paper's corner.
    let foot = ws.phone.foot_up + if ws.came_by_name() { 52.0 } else { 0.0 };
    let find = ws.find.clone().map(|bar| {
        div()
            .absolute()
            .top(px(dr_ui::touch::head(cx) + 4.0))
            .right(px(8.0))
            .child(bar)
    });
    div()
        .size_full()
        .relative()
        .capture_any_mouse_down(
            cx.listener(|ws, _: &gpui::MouseDownEvent, window, cx| ws.pressing_paper(window, cx)),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|ws, _: &gpui::MouseDownEvent, window, cx| ws.pressed_paper(window, cx)),
        )
        .child(page_turn(
            "page-main",
            target.as_ref(),
            None,
            creating,
            &entity,
            look,
        ))
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(foot))
                .h(px(1.0))
                .child(crate::sync::paper_corner(ws, "main", false, window, cx)),
        )
        .children(find)
        .into_any_element()
}

/// While a pill is in the hand: the paper's halves, to split onto.
fn drop_zones(window: &mut Window, cx: &mut Context<Workspace>) -> impl IntoElement {
    let theme = Theme::of(window, cx);
    let wash = theme.palette.wash_accent();
    let zone = |id: &'static str, side: PageSide, cx: &mut Context<Workspace>| {
        div()
            .id(id)
            .absolute()
            .top(px(TITLEBAR_HEIGHT))
            .bottom_0()
            .w(relative(0.5))
            .when(side == PageSide::Left, |el| el.left_0())
            .when(side == PageSide::Right, |el| el.right_0())
            // Project Home is no half of a page.
            .can_drop(|drag, _, _| {
                let pill = drag.downcast_ref::<DockDrag>();
                pill.is_some_and(|pill| pill.tab.is_some())
            })
            .drag_over::<DockDrag>(move |style, _, _, _| style.bg(wash))
            .on_drop(cx.listener(move |ws, drag: &DockDrag, _, cx| {
                if drag.tab.is_some_and(|tab| ws.nav.split_with(tab, side)) {
                    ws.changed(cx);
                }
            }))
    };
    div()
        .absolute()
        .inset_0()
        .child(zone("drop-left", PageSide::Left, cx))
        .child(zone("drop-right", PageSide::Right, cx))
}

/// The key the 「新建」 page is turned by (no target has it).
const NEW_PAGE_KEY: &str = "new";

/// `beside`: the page in the other half of the split.
fn page_turn(
    id: &'static str,
    target: Option<&Target>,
    beside: Option<&Target>,
    creating: bool,
    ws: &Entity<Workspace>,
    look: EditorLook,
) -> PageTurn {
    let ws = ws.clone();
    let shown = target.cloned();
    let beside = beside.map(|page| turn_key(Some(page)));
    let key = if creating {
        NEW_PAGE_KEY.into()
    } else {
        turn_key(target)
    };
    PageTurn::new(id, key, move |key, window, cx| {
        if key.as_ref() == NEW_PAGE_KEY {
            return create_page(&ws, window, cx);
        }
        // The page in front is drawn for its target, module and all; one
        // being turned away from, by its page. The halves swapped, that is
        // drawn in the other half already: one editor is not drawn twice in
        // a frame (its screen-reader nodes would have one id twice).
        let shown = shown.clone().filter(|t| turn_key(Some(t)) == *key);
        if shown.is_none() && beside.as_ref() == Some(key) {
            return div().into_any_element();
        }
        let target = shown.or_else(|| Target::from_key(key));
        paper(&ws, target.as_ref(), look, window, cx)
    })
}

/// One page: the raised paper on the desk, its content scrolling inside.
fn paper(
    ws: &Entity<Workspace>,
    target: Option<&Target>,
    look: EditorLook,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let key = page_key(target);
    // A page a module draws whole lies on the desk at full width, with no
    // sheet: M19's picture is itself the raised paper (the 0.1 client's
    // shell mode).
    //
    // An entry's page lies on the desk in the column (r1204, 「纸片一摞」):
    // its prose is written on a raised sheet of its own and its other
    // modules lie on slips (`v3/page.rs`), so the stage draws no sheet
    // under it.
    let on_desk = matches!(target, Some(Target::Entry { .. })) && ws.read(cx).book.v3().is_some();
    // GPUI clips a scrolling column at its sides too, so on the desk the
    // page scrolls in a layer wider than the column by the sheet's shadow at
    // each side and keeps that much room (`v3/page.rs`). The column itself
    // is the sheet's width: as wide as the setting asks, or all the middle
    // column has, touching the columns at its sides (2026-12-06, the author:
    // 「稿纸外边距可以是0」); the layer's overhang then lies under them and
    // the middle column clips it.
    let reach = if on_desk {
        dr_ui::components::paper::SHEET_REACH
    } else {
        0.0
    };

    // Project Home has no prose, so no white sheet: it lies on the desk in
    // the paper's place and draws its own slips (r1204 H, the author's
    // 2026-12-03 「桌面分区」).
    let desk_page = target.is_none() && {
        let w = ws.read(cx);
        w.book.v3().is_some() && w.v3_home.is_some()
    };
    let content = match target {
        None => home(ws, window, cx),
        Some(target) => document(ws, target, window, cx),
    };
    // Where this page's paper is (a press off it leaves typed immersion).
    let papers = ws.read(cx).immersion.papers.clone();
    let probe_key = key.to_string();
    let probe = gpui::canvas(
        move |bounds, _, _| {
            papers.borrow_mut().insert(probe_key.clone(), bounds);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0();
    let content = if on_desk {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(-reach))
            .right(px(-reach))
            .overflow_y_hidden()
            // Its overhang is the page's too: the desk under it does not
            // scroll the page again.
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(content)
            .into_any_element()
    } else {
        content
    };
    let column = div()
        .id(ElementId::Name(format!("paper-{key}").into()))
        .debug_selector({
            let key = key.clone();
            move || format!("paper-{key}")
        })
        .h_full()
        .w(px(look.page_width))
        .max_w(relative(1.0))
        .relative()
        // The wheel over the column is the page's own (what scrolls in it
        // took it): the desk round it does not scroll it again.
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .child(probe)
        .child(content);
    let column = if on_desk {
        column
    } else if desk_page {
        column.overflow_hidden()
    } else {
        column
            .overflow_hidden()
            .bg(p.page.solid())
            .rounded(px(surface::PAGE_RADIUS))
            .shadow(dr_ui::components::paper::sheet_shadow(p))
    };
    // While the sea ebbs (M24) the desk leaves its colour to it.
    let ebbing = ws.read(cx).ebbing();
    let ground = if on_desk || desk_page { p.desk } else { p.page };
    // The author, 2026-12-05: 「应该整个编辑器都能触发滚动。」 The wheel over
    // the desk round the column (this page's half of the middle column)
    // scrolls the page as over the column; only what lies over the desk and
    // keeps the wheel (a fill, the pills, a rail that scrolls, a card) stops
    // it on its way here. Taken here, it goes no further: the page being
    // turned away from, underneath, stays where it is. A sideways swipe and
    // a mouse wheel's notches go as they go over the page (r1205 F2).
    let wheel_ws = ws.clone();
    let wheel_target = target.cloned();
    div()
        .size_full()
        .when(!ebbing, |el| el.bg(p.desk.solid()))
        .flex()
        .justify_center()
        .on_scroll(move |event, window, cx| {
            cx.stop_propagation();
            let line = window.line_height();
            wheel_page(&wheel_ws, wheel_target.as_ref(), event.delta, line, cx);
        })
        .child(glass::surface(Ground::flat(ground), column))
        .into_any_element()
}

/// What a wheel over the desk beside a page's column scrolls.
enum PageWheel {
    /// An entry's page (a chapter's, any entry's): its own scroll.
    Entry(Entity<EntryPage>),
    /// An editor that scrolls itself (the whole book, a document's page).
    Prose(Entity<ProseEditor>),
    /// A page a module draws whole that handed the shell its scroll
    /// ([`crate::pages::scroll_with_desk`]): Project Home, a template's
    /// editor, the module workbench. The view, and its handle.
    Module(EntityId, ScrollHandle),
}

/// A notch of a mouse wheel over GPUI's `list()` (the editors that scroll
/// themselves): it takes one as 20 px, not as the window's line height.
const LIST_NOTCH: f32 = 20.0;

/// How far GPUI's own wheel moves a `div` that scrolls up and down only
/// (`Div::paint_scroll_listener`): by the vertical part, or, when there is
/// none, by the sideways one (a sideways swipe scrolls it too).
fn div_scroll(delta: Point<Pixels>) -> Pixels {
    if delta.y != px(0.0) { delta.y } else { delta.x }
}

/// Scrolls the page `target` shows (Project Home for `None`) by a wheel of
/// `delta` over the desk beside its column, as the same wheel over its
/// column would: each page by its own container's measure (GPUI's sign: up
/// the page when positive). A page a module draws whole that did not hand
/// the shell its scroll (a material's viewer, which keeps its own wheel) is
/// left alone, and so is a page not open yet.
fn wheel_page(
    ws: &Entity<Workspace>,
    target: Option<&Target>,
    delta: ScrollDelta,
    line_height: Pixels,
    cx: &mut App,
) {
    let wheel = {
        let ws = ws.read(cx);
        let module = |view: &AnyView| {
            let id = view.entity_id();
            crate::pages::desk_scroll(id, cx).map(|scroll| PageWheel::Module(id, scroll))
        };
        let wheel = match target {
            None => ws.book.v3().and(ws.v3_home.as_ref()).and_then(module),
            Some(target) => {
                ws.page_of(target)
                    .and_then(|page| match (&page.v3, &page.view, &page.module) {
                        (Some(entry), _, _) => Some(PageWheel::Entry(entry.clone())),
                        (None, Some(PageView::Doc(e)), _) => {
                            Some(PageWheel::Prose(e.read(cx).editor().clone()))
                        }
                        (None, Some(PageView::Book(e)), _) => {
                            Some(PageWheel::Prose(e.read(cx).editor().clone()))
                        }
                        (None, None, Some(page)) => module(&page.view),
                        (None, None, None) => None,
                    })
            }
        };
        let Some(wheel) = wheel else {
            return;
        };
        wheel
    };
    match wheel {
        PageWheel::Entry(page) => {
            let dy = div_scroll(delta.pixel_delta(line_height));
            if dy != px(0.0) {
                page.update(cx, |page, cx| page.wheel(dy, cx));
            }
        }
        // As its own drag past an edge does (down the text when positive).
        // A flow editor is scrolled by its page's `div`, any other by its
        // own `list()`, which takes the vertical part alone.
        PageWheel::Prose(editor) => editor.update(cx, |editor, cx| {
            let dy = if editor.is_flow() {
                div_scroll(delta.pixel_delta(line_height))
            } else {
                delta.pixel_delta(px(LIST_NOTCH)).y
            };
            if dy != px(0.0) {
                editor.scroll_by_estimate(-f64::from(f32::from(dy)), cx);
            }
        }),
        PageWheel::Module(view, scroll) => {
            let dy = div_scroll(delta.pixel_delta(line_height));
            if dy != px(0.0) {
                // Kept within the page by its next layout, as GPUI's own
                // wheel is.
                let offset = scroll.offset();
                scroll.set_offset(point(offset.x, offset.y + dy));
                cx.notify(view);
            }
        }
    }
}

/// The 「新建」 page (r1204, the author's prototype 甲): on the desk, no
/// raised paper (that is for text alone), what the registered view draws
/// ([`crate::pages::set_v3_create`]).
fn create_page(ws: &Entity<Workspace>, window: &mut Window, cx: &mut App) -> AnyElement {
    let desk = Theme::of(window, cx).palette.desk.solid();
    let ebbing = ws.read(cx).ebbing();
    let view = ws.read(cx).v3_create.clone();
    div()
        .id("page-new")
        .debug_selector(|| NEW_PAGE.into())
        .size_full()
        .when(!ebbing, |el| el.bg(desk))
        .children(view)
        .into_any_element()
}

/// The 「新建」 page's debug selector (tests).
pub const NEW_PAGE: &str = "page-new";

fn home(ws: &Entity<Workspace>, window: &mut Window, cx: &mut App) -> AnyElement {
    if ws.read(cx).book.v3().is_some()
        && let Some(view) = ws.read(cx).v3_home.clone()
    {
        return view.into_any_element();
    }
    // Project Home (M02, dr-view-home) when the app registered it.

    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let s = theme.scale;
    let name = ws.read(cx).book.name.clone();
    div()
        .pt(px(120.0))
        .px(px(64.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .font_role(Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(p.muted().solid())
                .child(t(cx, keys::project_home::KICKER)),
        )
        .child(
            div()
                .font_role(Role::Structure)
                .type_px(s.heading + 16.0, s.heading + 26.0)
                .text_color(p.ink(1).solid())
                .child(name),
        )
        .into_any_element()
}

/// A page: its editor (one document's, or the whole book's), the edit
/// menu's commands handed to it.
fn document(ws: &Entity<Workspace>, target: &Target, _: &mut Window, cx: &mut App) -> AnyElement {
    if ws.read(cx).book.v3().is_some()
        && let Some(view) = ws.read(cx).turning_module_page(target)
    {
        return view.clone().into_any_element();
    }
    let Some(view) = ws.read(cx).turning_page_view(target).map(|v| v.view()) else {
        return div().into_any_element();
    };
    let id = ElementId::Name(format!("editor-{}", target.key()).into());
    super::editors::forward_edit_actions(div().id(id).size_full())
        .child(view)
        .into_any_element()
}
