//! The window's own chrome: where the traffic lights sit, which strips move
//! the window, the buttons fixed right of the traffic lights (全部项目, the
//! Project Home, the notification center, the account menu, the search and the
//! left sidebar's overlapping moon pair), the right sidebar's overlapping moon pair
//! (`W25Final`, `kernel-v5.md` §17 「栏开关」: in the other corner while the
//! right column is shut, just left of its Tabs while it is open), each
//! column's split toggle beside its moons, and the Windows caption pill.

use dr_ui::{
    Theme,
    components::{IconButton, overlay, tooltip},
    glass::{self, Kind, Mode, Spec, Tone},
    sand::{self, Icon, MoonOutline},
    tokens::glass as g,
};
use gpui::{
    AnyElement, App, Bounds, Context, Entity, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, WindowControlArea, div, point,
    prelude::FluentBuilder as _, px,
};

use super::Workspace;
use super::fill::{FillPlace, MoonHalf};
use super::sidebar::Side;
use crate::actions::{ShowProjectHome, ToggleNotifications, ToggleProjects};
use crate::notifications::Notifications;
use crate::strings::t;
use dr_i18n::keys;

/// The window-controls row (`--window-titlebar-height`): the traffic lights,
/// the toggles, the dock and the sidebars' tab rows share its centre line.
pub const TITLEBAR_HEIGHT: f32 = 42.0;

/// The row of projects dropped from the window's top edge: the title row, the
/// row's head and one row of cards.
pub const PROJECTS_H: f32 = TITLEBAR_HEIGHT + 284.0;

/// The close button's top-left corner. GPUI centres the 14pt buttons in a
/// strip `2 * y` taller, so `y = 14` centres them on the 42pt row.
pub const TRAFFIC_LIGHT_POSITION: Point<Pixels> = point(px(18.), px(14.));

/// Where the left cluster starts, clear of the window controls: macOS 94px,
/// Windows 110px (8 + the 96px caption pill + 6).
pub const LEADING_INSET: f32 = if cfg!(target_os = "windows") {
    110.0
} else {
    94.0
};

/// Round buttons before the left moon pair: 全部项目, Project Home,
/// Notifications, Account, the search.
pub const CLUSTER_ROUND_BUTTONS: usize = 5;

/// Overlapping moon glyph size (`W25Final`: `size = 18`).
pub const MOON_SIZE: f32 = 18.0;
/// Centre-to-centre distance between the two overlapping moons (`W25Final`: `off = 8`).
pub const MOON_OFFSET: f32 = 8.0;
/// Resting opacity of the back moon (`W25Final`: `dim = 0.42`).
pub const MOON_DIM: f32 = 0.42;
/// Dimmed opacity when the right full moon cannot fill (`Stats` / `Agent`).
/// `W25Final` only says it is dim and does nothing; no board gives a value
/// for the overlapping pair (the retired two-halves switch on `W11Right`
/// drew its disabled half at 0.35).
pub const MOON_DISABLED_DIM: f32 = 0.18;

/// The gap between controls in the titlebar cluster.
pub const TOGGLE_GAP: f32 = 6.0;

/// The right toggle's distance from the window's right edge.
pub const TRAILING_INSET: f32 = 8.0;

/// Centre X of the left crescent moon (`244px` on macOS, `W25Final`).
pub const LEFT_CRESCENT_X: f32 =
    LEADING_INSET + CLUSTER_ROUND_BUTTONS as f32 * (g::ROUND + TOGGLE_GAP) + g::ROUND / 2.0;

/// Where the left cluster ends (the right edge of the left moon pair's hitbox).
pub const CLUSTER_END: f32 = LEFT_CRESCENT_X + MOON_OFFSET + g::ROUND / 2.0;

/// Distance from the right window edge to the inner edge of the right moon
/// pair while the right column is shut (open, its Tabs stand between).
pub const RIGHT_TOGGLE_END: f32 = TRAILING_INSET + g::ROUND + MOON_OFFSET;

/// A moon pair's width.
pub const MOON_PAIR_WIDTH: f32 = g::ROUND + MOON_OFFSET;

/// A split toggle's slot beside its moons: the gap and the round button
/// (2026-12-03: 0.1's two hanging scrolls, right of the left moons and left
/// of the right ones).
pub const SPLIT_SLOT: f32 = TOGGLE_GAP + g::ROUND;

/// Makes `el` a strip that moves the window: on macOS a press that moves
/// starts a native window drag and a double click does what the system
/// setting says; on Windows the strip is the caption. Only presses nothing
/// over the strip kept for itself reach it: a pill, a Tab or a button on it
/// keeps its own ([`keeps_presses`]; the dock's pills, `TabDock`).
pub fn drag_region(el: Stateful<gpui::Div>, cx: &mut Context<Workspace>) -> Stateful<gpui::Div> {
    if cfg!(target_os = "windows") {
        return el.window_control_area(WindowControlArea::Drag);
    }
    el.on_mouse_down(
        MouseButton::Left,
        cx.listener(|ws, e: &MouseDownEvent, _, _| {
            ws.caption.presses += 1;
            ws.drag_armed = e.click_count == 1;
        }),
    )
    .on_mouse_up(
        MouseButton::Left,
        cx.listener(|ws, _, _, _| ws.drag_armed = false),
    )
    .on_mouse_move(cx.listener(|ws, e: &MouseMoveEvent, window, _| {
        if ws.drag_armed && e.pressed_button == Some(MouseButton::Left) {
            ws.drag_armed = false;
            ws.caption.moves += 1;
            window.start_window_move();
        }
    }))
    .on_click(cx.listener(|ws, e: &gpui::ClickEvent, window, _| {
        if e.click_count() == 2 {
            ws.caption.double_clicks += 1;
            window.titlebar_double_click();
        }
    }))
}

/// The strip over Settings that moves the window: the top of its content,
/// where nothing stands. Settings covers the strips under it, and the top of
/// its rail has the way back (X-w1-10).
pub fn settings_drag_strip(cx: &mut Context<Workspace>) -> Stateful<gpui::Div> {
    drag_region(
        div()
            .id("settings-drag-strip")
            .debug_selector(|| "settings-drag-strip".into())
            .absolute()
            .top_0()
            .left(px(dr_ui::tokens::menu::WIDTH_STANDARD))
            .right_0()
            .h(px(TITLEBAR_HEIGHT)),
        cx,
    )
}

/// A control (or a row of them) on a strip that moves the window keeps its
/// presses (the author, 2026-12-06: 「双击顶部药丸会穿透到MacOS窗口的双击动作」):
/// a double click on it does only what it does, never what a double click
/// on the window's caption does, and a press on it that moves never moves
/// the window. Its own listeners run first; the strip under it, painted
/// before it, never hears the press. On Windows the press is the app's, so
/// the system does not take it as the caption's either (GPUI hands a press
/// no listener stopped to the system's caption handling).
pub fn keeps_presses<E: InteractiveElement>(el: E) -> E {
    el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// A press on a button by the traffic lights (全部项目's own aside) or on a
/// split toggle puts 全部项目's row away, as a press anywhere off the row
/// does: the row's 「点别处收起」 lies under them and, now that they keep
/// their presses ([`keeps_presses`]), no longer hears them. Put it inside
/// the element that keeps the presses: listeners on one element run last
/// added first, and a stopped press goes no further.
fn puts_projects_away<E: InteractiveElement>(el: E, cx: &mut Context<Workspace>) -> E {
    el.on_mouse_down(
        MouseButton::Left,
        cx.listener(|ws, _: &MouseDownEvent, window, cx| ws.set_projects_open(false, window, cx)),
    )
}

/// What the window's caption strips took (tests): presses, presses that
/// went on to move the window, and double clicks handed to the system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptionLog {
    pub presses: usize,
    pub moves: usize,
    pub double_clicks: usize,
}

impl Workspace {
    /// What the window's caption strips have taken so far (tests).
    pub fn caption_log(&self) -> CaptionLog {
        self.caption
    }
}

/// The buttons right of the traffic lights and the two overlapping moon pairs
/// (`W25Final`): no outer ring or glass border on the moons; whichever state
/// the sidebar is in sits in front at full ink, and the other sits `8px` away
/// behind it at `0.42` opacity with the front moon's circle cut out (`gap = 0`).
/// A column wide enough for two halves shows its split toggle beside its
/// moons: right of the left pair, left of the right pair (2026-12-03), so
/// on the right the row reads split toggle, moons, Tabs towards the edge.
pub fn sidebar_toggles(
    ws: &Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let top = (TITLEBAR_HEIGHT - g::ROUND) / 2.0;
    let buttons = cluster(ws, window, cx);
    let left_moons = crate::pages::anchor(
        crate::pages::anchors::LEFT_MOONS,
        moon_pair(ws, Side::Left, window, cx),
        cx,
    );
    let right_moons = moon_pair(ws, Side::Right, window, cx);
    let right_inset = right_moons_inset(ws, window, cx);
    let left_split = split_toggle(ws, Side::Left, cx).map(|button| {
        keeps_presses(
            div()
                .absolute()
                .top(px(top))
                .left(px(CLUSTER_END + TOGGLE_GAP)),
        )
        .child(puts_projects_away(div(), cx).child(button))
    });
    let right_split = split_toggle(ws, Side::Right, cx).map(|button| {
        keeps_presses(
            div()
                .absolute()
                .top(px(top))
                .right(px(right_inset + MOON_PAIR_WIDTH + TOGGLE_GAP)),
        )
        .child(puts_projects_away(div(), cx).child(button))
    });
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(TITLEBAR_HEIGHT))
        // With the left column shut the cluster stands over the paper's
        // caption strip: its buttons keep their presses.
        .child(keeps_presses(div().absolute().top(px(top)).left(px(LEADING_INSET))).child(buttons))
        .child(
            div()
                .absolute()
                .top(px(top))
                .left(px(LEFT_CRESCENT_X - g::ROUND / 2.0))
                .child(left_moons),
        )
        .children(left_split)
        .child(
            div()
                .absolute()
                .top(px(top))
                .right(px(right_inset))
                .child(right_moons),
        )
        .children(right_split)
}

/// How far the right moon pair stands from the window's right edge: in the
/// corner while the column is shut; open, just left of the Tabs at the
/// window's edge (2026-12-03: 「把右栏的Toggle放到Tabs左边」), so neither
/// moves as the column's inner edge is dragged or the column fills. The
/// Tabs push the pair along as they slide in and out with the column (the
/// structural motion).
pub fn right_moons_inset(ws: &Workspace, window: &Window, cx: &App) -> f32 {
    // Immersed, the pair rides out with the column as both go
    // (2026-12-06); the column's drawn width says how far it has gone.
    let window_w = f32::from(window.viewport_size().width);
    let (laid_out, visible) = ws.sidebar_drawn_widths(Side::Right, window_w);
    if visible <= 0.0 {
        return TRAILING_INSET;
    }
    // How far the column's content still lies past the window's edge.
    let hidden = (laid_out - visible).max(0.0);
    let tabs = super::sidebar::right_edge_tabs_width(ws, window, cx);
    (TRAILING_INSET + tabs + TOGGLE_GAP - hidden).max(TRAILING_INSET)
}

/// Where the controls by the moons end, from the window's edge: the left
/// one's right end, the right one's left end. The pill row keeps clear of
/// them.
pub fn controls_extent(ws: &Workspace, side: Side, window: &Window, cx: &App) -> f32 {
    match side {
        Side::Left => {
            CLUSTER_END
                + if split_toggle_shown(ws, Side::Left) {
                    SPLIT_SLOT
                } else {
                    0.0
                }
        }
        Side::Right => {
            right_moons_inset(ws, window, cx)
                + MOON_PAIR_WIDTH
                + if split_toggle_shown(ws, Side::Right) {
                    SPLIT_SLOT
                } else {
                    0.0
                }
        }
    }
}

/// Whether `side`'s split toggle shows: the column open and wide enough
/// for two halves (「进入双栏宽度后始终可见」), not a page's own column,
/// and not while it fills (the split's halves stay as they were through a
/// fill).
pub fn split_toggle_shown(ws: &Workspace, side: Side) -> bool {
    let (open, can_split, place) = match side {
        Side::Left => (ws.left.open, ws.left.panes.can_split, FillPlace::Left),
        Side::Right => (ws.right.open, ws.right.panes.can_split, FillPlace::Right),
    };
    open && can_split
        && !ws.immersive
        && !ws.page_panels_shown()
        && !ws.is_filled(place)
        && ws.fill_progress(place) <= 0.0
}

/// 0.1's split button (`SidebarSplitButton`, the two hanging scrolls) as a
/// toggle by the moons: two halves or one. Its glass is held while the
/// column is split.
fn split_toggle(ws: &Workspace, side: Side, cx: &mut Context<Workspace>) -> Option<AnyElement> {
    if !split_toggle_shown(ws, side) {
        return None;
    }
    let split = match side {
        Side::Left => ws.left.panes.is_split(),
        Side::Right => ws.right.panes.is_split(),
    };
    let id = match side {
        Side::Left => "split-toggle-left",
        Side::Right => "split-toggle-right",
    };
    let label = if split {
        keys::shell_ui::SINGLE_COLUMN
    } else {
        keys::sidebar_layout::SPLIT
    };
    Some(
        IconButton::new(id, Icon::Split)
            .in_tray()
            .selected(split)
            .label(t(cx, label))
            .on_click(cx.listener(move |ws, _, window, cx| ws.toggle_split(side, window, cx)))
            .into_any_element(),
    )
}

/// What one overlapping moon pair shows (`W25Final`, `kernel-v5.md` §17
/// 「栏开关」): whichever state the sidebar is in sits in front.
///
/// | state  | front           | back (dim)       |
/// | ------ | --------------- | ---------------- |
/// | closed | hollow crescent | hollow full moon |
/// | open   | crescent        | hollow full moon |
/// | filled | black full moon | crescent         |
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoonLook {
    /// The crescent is in front (closed, open); the full moon only while
    /// the sidebar fills.
    pub crescent_in_front: bool,
    /// The glyph in front, always at full opacity.
    pub front: Icon,
    /// The glyph behind, with the front one's circle cut out of it.
    pub back: Icon,
    /// The glyph behind: [`MOON_DIM`] at rest, 1 while the pointer is on it
    /// (it only gets darker: its ink and the order stay), and
    /// [`MOON_DISABLED_DIM`] when it does nothing.
    pub back_opacity: f32,
    /// The full moon answers a click (the right one does not on Stats or
    /// Agent).
    pub can_fill: bool,
}

/// The look of `side`'s moon pair now.
pub fn moon_look(ws: &Workspace, side: Side) -> MoonLook {
    let (open, filled, can_fill, cresc_half, full_half, icons) = match side {
        Side::Left => (
            ws.left.open,
            ws.is_filled(FillPlace::Left),
            // A page's own columns do not fill (CM3, `page_panels.rs`).
            !ws.page_panels_shown(),
            MoonHalf::LeftCrescent,
            MoonHalf::LeftFull,
            [
                Icon::MoonLeftHollow,
                Icon::MoonLeft,
                Icon::MoonHollowfullLeft,
                Icon::MoonBlackLeft,
            ],
        ),
        Side::Right => {
            let filled = ws.is_filled(FillPlace::Right);
            (
                ws.right.open,
                filled,
                filled || (ws.right_can_fill() && !ws.page_panels_shown()),
                MoonHalf::RightCrescent,
                MoonHalf::RightFull,
                [
                    Icon::MoonRightHollow,
                    Icon::MoonRight,
                    Icon::MoonHollowfullRight,
                    Icon::MoonBlackRight,
                ],
            )
        }
    };
    let [cresc_closed, cresc_open, full_hollow, full_black] = icons;
    let cresc = if open { cresc_open } else { cresc_closed };
    let full = if filled { full_black } else { full_hollow };
    let crescent_in_front = !filled;
    let (front, back, back_half, back_enabled) = if crescent_in_front {
        (cresc, full, full_half, can_fill)
    } else {
        (full, cresc, cresc_half, true)
    };
    let back_opacity = if !back_enabled {
        MOON_DISABLED_DIM
    } else if ws.hovered_moon == Some(back_half) {
        1.0
    } else {
        MOON_DIM
    };
    MoonLook {
        crescent_in_front,
        front,
        back,
        back_opacity,
        can_fill,
    }
}

// The author chose the original weight after reviewing the native 1× captures.
const LOW_DENSITY_MOON_OUTLINE: MoonOutline = MoonOutline::Original;

fn moon_outline(scale: f32) -> MoonOutline {
    let outline = LOW_DENSITY_MOON_OUTLINE;
    #[cfg(debug_assertions)]
    let outline = {
        static CAPTURE_OUTLINE: std::sync::OnceLock<Option<MoonOutline>> =
            std::sync::OnceLock::new();
        CAPTURE_OUTLINE
            .get_or_init(|| match std::env::var("DRIFTING_MOON_OUTLINE").as_deref() {
                Ok("original") => Some(MoonOutline::Original),
                Ok("half") => Some(MoonOutline::Half),
                Ok("full") => Some(MoonOutline::Full),
                _ => None,
            })
            .unwrap_or(outline)
    };
    outline.for_scale(scale)
}

fn moon_pair(
    ws: &Workspace,
    side: Side,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    use keys::left_sidebar::top as lt;
    use keys::right_sidebar::top as rt;
    use keys::v5_fill as vf;

    let p = Theme::of(window, cx).palette;
    let pair_w = g::ROUND + MOON_OFFSET;
    let half_w = pair_w / 2.0;
    let glyph_top = (g::ROUND - MOON_SIZE) / 2.0;
    let look = moon_look(ws, side);
    let can_fill = look.can_fill;
    let outline = moon_outline(window.scale_factor());

    let (
        open,
        cresc_cx,
        full_cx,
        cresc_half,
        full_half,
        cresc_id,
        full_id,
        cresc_label,
        full_label,
        closed_anchor_id,
    ) = match side {
        Side::Left => {
            let open = ws.left.open;
            let filled = ws.is_filled(FillPlace::Left);
            (
                open,
                g::ROUND / 2.0,
                g::ROUND / 2.0 + MOON_OFFSET,
                MoonHalf::LeftCrescent,
                MoonHalf::LeftFull,
                "toggle-left",
                "fill-left",
                t(cx, if open { lt::CLOSE } else { lt::OPEN }),
                t(cx, if filled { vf::EXIT_FILL } else { vf::FILL_LEFT }),
                crate::pages::anchors::LEFT_SIDEBAR_CLOSED_TOGGLE,
            )
        }
        Side::Right => {
            let open = ws.right.open;
            let filled = ws.is_filled(FillPlace::Right);
            (
                open,
                g::ROUND / 2.0 + MOON_OFFSET,
                g::ROUND / 2.0,
                MoonHalf::RightCrescent,
                MoonHalf::RightFull,
                "toggle-right",
                "fill-right",
                t(cx, if open { rt::CLOSE } else { rt::OPEN }),
                t(
                    cx,
                    if filled {
                        vf::EXIT_FILL
                    } else {
                        vf::FILL_RIGHT
                    },
                ),
                crate::pages::anchors::RIGHT_SIDEBAR_CLOSED_TOGGLE,
            )
        }
    };
    // Opening starts at zero drawn width: the tabs are not painted yet.
    // Keep their existing toggle fallback through the reveal so the tour
    // cannot mistake that first frame for a missing step. It prefers the
    // actual Tab/Agent anchor as soon as that control is painted.
    let toggle_fallback = !open
        || match side {
            Side::Left => ws.left.shown() < 1.0,
            Side::Right => ws.right.shown() < 1.0,
        };

    let (front_cx, back_cx) = if look.crescent_in_front {
        (cresc_cx, full_cx)
    } else {
        (full_cx, cresc_cx)
    };
    let cut_on_right = front_cx > back_cx;
    // `W25Final`: both glyphs are drawn in the same ink. Pointing at the one
    // behind only lifts its opacity; pointing at the one in front changes
    // nothing.
    let ink = p.ink(2).solid();
    let (front_icon, back_icon, back_opacity) = (look.front, look.back, look.back_opacity);

    let back_glyph = div()
        .absolute()
        .left(px(back_cx - MOON_SIZE / 2.0))
        .top(px(glyph_top))
        .size(px(MOON_SIZE))
        .opacity(back_opacity)
        .child(sand::moon_icon(
            back_icon,
            MOON_SIZE,
            ink,
            outline,
            Some(cut_on_right),
        ));

    let front_glyph = div()
        .absolute()
        .left(px(front_cx - MOON_SIZE / 2.0))
        .top(px(glyph_top))
        .size(px(MOON_SIZE))
        .child(sand::moon_icon(front_icon, MOON_SIZE, ink, outline, None));

    let cresc_on_left = cresc_cx < full_cx;
    let cresc_hit = div()
        .id(cresc_id)
        .debug_selector(move || cresc_id.to_string())
        .w(px(half_w))
        .h(px(g::ROUND))
        .cursor_pointer()
        .role(gpui::Role::Button)
        .aria_label(cresc_label.clone())
        .tooltip(tooltip(cresc_label))
        .on_hover(cx.listener(move |ws, &hovered, _, cx| {
            let next = if hovered {
                Some(cresc_half)
            } else if ws.hovered_moon == Some(cresc_half) {
                None
            } else {
                ws.hovered_moon
            };
            if ws.hovered_moon != next {
                ws.hovered_moon = next;
                cx.notify();
            }
        }))
        .on_click(cx.listener(move |ws, _, window, cx| {
            ws.click_crescent(side, window, cx);
        }));
    let cresc_hit = div()
        .absolute()
        .top_0()
        .left(px(if cresc_on_left { 0.0 } else { half_w }))
        .child(closed_anchor(
            toggle_fallback,
            closed_anchor_id,
            cresc_hit,
            cx,
        ));

    let mut full_hit = div()
        .id(full_id)
        .debug_selector(move || full_id.to_string())
        .absolute()
        .top_0()
        .left(px(if cresc_on_left { half_w } else { 0.0 }))
        .w(px(half_w))
        .h(px(g::ROUND))
        .role(gpui::Role::Button)
        .aria_label(full_label.clone());
    if can_fill {
        full_hit = full_hit
            .cursor_pointer()
            .tooltip(tooltip(full_label))
            .on_hover(cx.listener(move |ws, &hovered, _, cx| {
                let next = if hovered {
                    Some(full_half)
                } else if ws.hovered_moon == Some(full_half) {
                    None
                } else {
                    ws.hovered_moon
                };
                if ws.hovered_moon != next {
                    ws.hovered_moon = next;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |ws, _, window, cx| {
                ws.click_full_moon(side, window, cx);
            }));
    }

    div()
        .relative()
        .w(px(pair_w))
        .h(px(g::ROUND))
        .occlude()
        .child(back_glyph)
        .child(front_glyph)
        .child(cresc_hit)
        .child(full_hit)
        .into_any_element()
}

/// Hides or shows the window's traffic lights (immersive writing, M26) by
/// their alpha.
#[cfg(target_os = "macos")]
pub fn set_traffic_lights_hidden(window: &Window, hidden: bool) {
    use objc2_app_kit::{NSView, NSWindowButton};
    use raw_window_handle::RawWindowHandle;

    let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return;
    };
    // SAFETY: GPUI hands out its window's content view, alive while the
    // window is; this runs on the main thread.
    let view: &NSView = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
    let Some(ns_window) = view.window() else {
        return;
    };
    let buttons: Vec<_> = [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ]
    .into_iter()
    .filter_map(|b| ns_window.standardWindowButton(b))
    .collect();
    for button in &buttons {
        button.setAlphaValue(if hidden { 0.0 } else { 1.0 });
    }
    // SAFETY: the title bar's views outlive this turn on the main thread.
    if let Some(titlebar_container) = buttons
        .first()
        .and_then(|b| unsafe { b.superview() })
        .and_then(|v| unsafe { v.superview() })
    {
        titlebar_container.layoutSubtreeIfNeeded();
    }
    window.set_traffic_light_position(TRAFFIC_LIGHT_POSITION);
}

#[cfg(not(target_os = "macos"))]
pub fn set_traffic_lights_hidden(_: &Window, _: bool) {}

/// Puts the window controls back at [`TRAFFIC_LIGHT_POSITION`].
#[cfg(target_os = "macos")]
pub fn place_traffic_lights(window: &Window) {
    window.set_traffic_light_position(TRAFFIC_LIGHT_POSITION);
}

#[cfg(not(target_os = "macos"))]
pub fn place_traffic_lights(_: &Window) {}

/// 全部项目, the Project Home, the notification center, and the account menu.
/// Over the open left column they show glass only under the pointer; with
/// the column shut they stand on the desk as clear glass with a resting
/// line, no fill of their own, as the paper's corner and the dock's pills
/// (the author, 2026-12-03, in place of 11-14's opaque fill).
pub(super) fn cluster(
    ws: &Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let p = Theme::of(window, cx).palette;
    let open = ws.left.open;
    let seat = |button: IconButton| if open { button.in_tray() } else { button };
    // The 「新建」 page has no tab either: the torii is lit on home alone.
    let home = ws.nav.page() == crate::nav::Page::Home && ws.filled().is_none();
    let bell = overlay::use_bounds("bell-bounds", window, cx);
    let account = overlay::use_bounds("account-bounds", window, cx);
    let projects = crate::pages::anchor(
        crate::pages::anchors::ALL_PROJECTS,
        seat(
            IconButton::new("projects", Icon::Books)
                .label(t(cx, dr_i18n::keys::all_projects::TITLE))
                .selected(ws.projects_open),
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleProjects), cx)),
        cx,
    );
    let home = crate::pages::anchor(
        crate::pages::anchors::PROJECT_HOME,
        seat(
            IconButton::new("home", Icon::Torii)
                .label(t(cx, keys::project_home::KICKER))
                .selected(home),
        )
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ShowProjectHome), cx)),
        cx,
    );
    let home = puts_projects_away(div().flex_none().flex(), cx).child(home);
    let notifications = puts_projects_away(div().relative(), cx)
        .child(overlay::probe(bell))
        .child(crate::pages::anchor(
            crate::pages::anchors::NOTIFICATIONS,
            seat(
                IconButton::new("notifications", Icon::Furin)
                    .label(t(cx, keys::notifications::TITLE))
                    .selected(ws.notifications_open),
            )
            .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleNotifications), cx)),
            cx,
        ))
        .when(Notifications::has_pinned(cx), |el| {
            el.child(crate::sync::bell_danger_seal(*p))
        });
    // A phone has the search's field in this place.
    let search = (!dr_ui::touch::is_phone(cx)).then(|| {
        puts_projects_away(div().flex_none().flex(), cx)
            // The press puts an open search away as one outside it: the
            // click after it does not open it again.
            .capture_any_mouse_down(cx.listener(|ws, _, _, _| {
                ws.search_pressed_away = ws.search.is_some();
            }))
            .child(
                seat(
                    IconButton::new("search", Icon::Search)
                        .label(t(cx, keys::settings::keys::actions::global_search::LABEL))
                        .selected(ws.search.is_some()),
                )
                .on_click(cx.listener(|ws, _, window, cx| {
                    if !std::mem::take(&mut ws.search_pressed_away) {
                        window.dispatch_action(Box::new(crate::actions::GlobalSearch), cx)
                    }
                })),
            )
    });
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(TOGGLE_GAP))
        .child(projects)
        .child(home)
        .child(notifications)
        .child(
            puts_projects_away(div().flex_none().flex(), cx)
                .child(account_button(ws, account, window, cx)),
        )
        .children(search)
        .into_any_element()
}

/// The account menu's button: the avatar in a round of glass, seated as the
/// cluster's other buttons are (clear, with no fill of its own).
fn account_button(
    ws: &Workspace,
    bounds: Entity<Option<Bounds<Pixels>>>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let on_desk = !ws.left.open;
    let spec = Spec::new(Tone::Clear, g::ROUND / 2.0).ground(glass::Ground::Uneven);
    let toggle = cx.entity();
    glass::glass_box(
        "account",
        if on_desk { Kind::Rest } else { Kind::Hidden },
        Mode::default(),
        ws.account_open,
        spec,
        window,
        cx,
    )
    .debug_selector(|| "account".into())
    .size(px(g::ROUND))
    .flex()
    .flex_none()
    .items_center()
    .justify_center()
    .rounded_full()
    .cursor_pointer()
    .role(gpui::Role::Button)
    .aria_label(crate::account::menu_aria_label(cx))
    .on_click(move |_, _, cx| {
        toggle.update(cx, |ws, cx| {
            ws.account_open = !ws.account_open;
            ws.notifications_open = false;
            cx.notify();
        })
    })
    .child(overlay::probe(bounds))
    .child(crate::account::avatar(20.0, window, cx))
    .into_any_element()
}

fn closed_anchor(
    closed: bool,
    id: &'static str,
    toggle: impl IntoElement,
    cx: &App,
) -> gpui::AnyElement {
    if closed {
        crate::pages::anchor(id, toggle, cx)
    } else {
        toggle.into_any_element()
    }
}

/// Windows: close, minimize, maximize as a glass pill in the top-left
/// corner where the traffic lights are, in their order.
pub fn windows_caption(window: &mut Window, cx: &mut App) -> impl IntoElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .when(cfg!(target_os = "windows"), |row| {
            row.child(caption_tray(window, cx))
        })
}

/// The pill of [`windows_caption`]. The system carries out what its buttons
/// do: it asks what is under the pointer and takes the first answer of the
/// controls painted there. So the pill covers the strip that moves the
/// window, which runs under it and was painted before it (X-w1-1).
fn caption_tray(window: &mut Window, cx: &mut App) -> gpui::Div {
    let max_icon = if window.is_maximized() {
        Icon::WindowRestore
    } else {
        Icon::WindowMax
    };
    use keys::window_caption as wc;
    let max_label = if window.is_maximized() {
        wc::RESTORE
    } else {
        wc::MAXIMIZE
    };
    let labels: [SharedString; 3] = [wc::CLOSE, wc::MINIMIZE, max_label].map(|k| t(cx, k));
    let button = |id: &'static str, icon: Icon, area: WindowControlArea, label: &SharedString| {
        div()
            .id(id)
            .window_control_area(area)
            // The system says what its own buttons do when the pointer
            // rests on them; ours would be a second one (X-w1-9).
            .child(
                IconButton::new(id, icon)
                    .label(label.clone())
                    .no_tooltip()
                    .in_tray(),
            )
    };
    let top = (TITLEBAR_HEIGHT - g::ROUND) / 2.0 - g::TRAY_PADDING;
    let tray = glass::glass_box(
        "caption",
        Kind::Surface,
        Mode::default(),
        false,
        Spec::new(Tone::Clear, g::ROUND / 2.0 + g::TRAY_PADDING).ground(glass::Ground::Uneven),
        window,
        cx,
    );
    div().absolute().top(px(top)).left(px(CAPTION_LEFT)).child(
        tray.occlude()
            .p(px(g::TRAY_PADDING))
            .flex()
            .flex_row()
            .gap(px(CAPTION_GAP))
            .rounded_full()
            .child(button(
                "caption-close",
                Icon::Close,
                WindowControlArea::Close,
                &labels[0],
            ))
            .child(button(
                "caption-min",
                Icon::Minus,
                WindowControlArea::Min,
                &labels[1],
            ))
            .child(button(
                "caption-max",
                max_icon,
                WindowControlArea::Max,
                &labels[2],
            )),
    )
}

/// [`caption_tray`]'s distance from the window's left edge.
const CAPTION_LEFT: f32 = 8.0;

/// The gap between [`caption_tray`]'s buttons.
const CAPTION_GAP: f32 = 2.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_moon_outline_is_original_and_previews_only_apply_below_one_and_a_half() {
        assert_eq!(
            LOW_DENSITY_MOON_OUTLINE.for_scale(1.0),
            MoonOutline::Original
        );
        for grade in [MoonOutline::Original, MoonOutline::Half, MoonOutline::Full] {
            assert_eq!(grade.for_scale(1.0), grade);
            assert_eq!(grade.for_scale(1.5), MoonOutline::Original);
            assert_eq!(grade.for_scale(2.0), MoonOutline::Original);
        }
    }

    /// The three window buttons of Windows lie over the strip that moves the
    /// window. What is under the pointer there is the button, never the strip
    /// too: the system would take the button for the title bar (X-w1-1).
    #[gpui::test]
    fn the_strip_that_moves_the_window_stays_out_from_under_its_buttons(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::{Services, SettingsFile, ShellInfo};
        use gpui::{Render, size};
        use std::cell::Cell;
        use std::rc::Rc;

        struct Caption {
            on_strip: Rc<Cell<bool>>,
        }
        impl Render for Caption {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let on_strip = self.on_strip.clone();
                div()
                    .relative()
                    .size_full()
                    .child(
                        div()
                            .id("caption")
                            .w_full()
                            .h(px(TITLEBAR_HEIGHT))
                            .on_hover(move |over, _, _| on_strip.set(*over)),
                    )
                    .child(caption_tray(window, cx))
            }
        }

        cx.update(|cx| {
            crate::init(
                ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "test",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
        });
        let on_strip = Rc::new(Cell::new(false));
        let (_, cx) = cx.add_window_view(|_, _| Caption {
            on_strip: on_strip.clone(),
        });
        cx.simulate_resize(size(px(1280.), px(900.)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        for (n, name) in ["close", "minimize", "maximize"].into_iter().enumerate() {
            cx.simulate_mouse_move(point(px(600.), px(20.)), None, gpui::Modifiers::none());
            assert!(on_strip.get(), "the bare strip");
            let x = CAPTION_LEFT
                + g::TRAY_PADDING
                + g::ROUND / 2.0
                + n as f32 * (g::ROUND + CAPTION_GAP);
            cx.simulate_mouse_move(
                point(px(x), px(TITLEBAR_HEIGHT / 2.0)),
                None,
                gpui::Modifiers::none(),
            );
            assert!(!on_strip.get(), "{name}");
        }
    }

    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn a_moon_press_does_not_arm_the_caption_mid_fill(cx: &mut gpui::TestAppContext) {
        use crate::{Services, SettingsFile, ShellInfo};
        use gpui::{AppContext as _, Modifiers, Render, size};
        use std::time::{Duration, Instant};

        struct Chrome {
            ws: Entity<Workspace>,
        }
        impl Render for Chrome {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.ws.update(cx, |ws, cx| {
                    div()
                        .relative()
                        .size_full()
                        .child(drag_region(
                            div().id("caption").w_full().h(px(TITLEBAR_HEIGHT)),
                            cx,
                        ))
                        .child(sidebar_toggles(ws, window, cx))
                })
            }
        }

        cx.update(|cx| {
            crate::init(
                ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "test",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
        });
        let (chrome, cx) = cx.add_window_view(|window, cx| Chrome {
            ws: cx.new(|cx| Workspace::new(window, cx)),
        });
        let ws = chrome.read_with(cx, |chrome, _| chrome.ws.clone());
        let start = Instant::now();
        dr_ui::anim::freeze(Some(start));
        ws.update(cx, |ws, cx| {
            assert!(ws.enter_fill_with_motion(FillPlace::Right, false, cx));
        });
        dr_ui::anim::freeze(Some(start + Duration::from_millis(120)));
        cx.simulate_resize(size(px(1280.), px(900.)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let progress = ws.read_with(cx, |ws, _| ws.fill_progress(FillPlace::Right));
        dr_ui::anim::freeze(None);
        assert!(progress > 0.0 && progress < 1.0);

        for selector in ["fill-right", "toggle-left"] {
            let at = cx.debug_bounds(selector).expect("painted moon").center();
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
            assert!(!ws.read_with(cx, |ws, _| ws.drag_armed), "{selector}");
            // Cancel the press outside the controls, then draw a fresh frame.
            cx.simulate_mouse_up(
                point(px(600.), px(100.)),
                MouseButton::Left,
                Modifiers::none(),
            );
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        cx.simulate_mouse_down(
            point(px(600.), px(20.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        assert!(
            ws.read_with(cx, |ws, _| ws.drag_armed),
            "bare caption is interactive"
        );
    }
}
