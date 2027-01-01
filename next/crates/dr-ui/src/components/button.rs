//! Buttons (components.md, 「主按钮」「次按钮与文字按钮」「危险操作的按钮」
//! 「工作区级按钮」「面板与菜单里的图标按钮」).
//!
//! - [`Button`]: primary (the accent's selected glass at rest, accent ink,
//!   never a fill), secondary (a resting line), text (no glass; the pointer
//!   deepens the words), danger (a resting line, words and icon in the
//!   danger colour) and another service's way in (white, in both themes).
//! - [`IconButton`]: round glass, one size (28px, a 16px brush icon). A
//!   resting line on its own, nothing at rest inside a tray, an opaque
//!   paper fill when it floats.
//! - [`PanelIconButton`]: the plain low-level button of a panel header: no
//!   glass, the pointer deepens the icon over a desk wash; a danger one
//!   (a book card's trash) turns the danger colour instead.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Transformation, Window, div, percentage,
    prelude::FluentBuilder as _, px,
};

use crate::{
    anim,
    assets::Brand,
    fonts::{Role, weight},
    glass::{self, Kind, Mode, Spec, Tone},
    sand::{self, Icon},
    style::DrStyled,
    theme::Theme,
    tokens::{motion, radius, surface},
};

pub type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Variant {
    Primary,
    #[default]
    Secondary,
    Text,
    Danger,
    /// [`Button::way_in`].
    WayIn,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    #[default]
    Regular,
    /// 4px lower, for a row (a version's restore, a relation card's delete).
    Small,
}

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    icon: Option<Icon>,
    brand: Option<Brand>,
    variant: Variant,
    size: Size,
    disabled: bool,
    busy: bool,
    full_width: bool,
    wide: bool,
    truncate: bool,
    tooltip: Option<SharedString>,
    shortcut: Option<SharedString>,
    on_click: Option<OnClick>,
}

/// How high a [`Button::wide`] is; its ends are round.
const WIDE: f32 = 48.0;
/// A text button's: before and after its words, its icon when small, and
/// what is between the two.
const TEXT_PAD_X: f32 = 7.0;
const TEXT_ICON: f32 = 13.0;
const TEXT_GAP: f32 = 5.0;

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
        Button {
            id: id.into(),
            label: label.into(),
            icon: None,
            brand: None,
            variant: Variant::Secondary,
            size: Size::Regular,
            disabled: false,
            busy: false,
            full_width: false,
            wide: false,
            truncate: false,
            tooltip: None,
            shortcut: None,
            on_click: None,
        }
    }

    /// How wide a small text button with an icon is with `label`, for a
    /// place that has only so much room for its words.
    pub fn text_width(label: &SharedString, window: &Window, cx: &App) -> f32 {
        let run = gpui::TextRun {
            len: label.len(),
            font: Role::Ui.font(weight::MEDIUM),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let size = px(Theme::of(window, cx).scale.caption);
        let line = window
            .text_system()
            .shape_line(label.clone(), size, &[run], None);
        2.0 * TEXT_PAD_X + TEXT_ICON + TEXT_GAP + f32::from(line.width())
    }

    pub fn primary(mut self) -> Self {
        self.variant = Variant::Primary;
        self
    }

    pub fn text(mut self) -> Self {
        self.variant = Variant::Text;
        self
    }

    pub fn danger(mut self) -> Self {
        self.variant = Variant::Danger;
        self
    }

    /// Another service's way in: signing in with Google, with Apple. They
    /// all look alike, so none stands before another, and as Apple asks of
    /// its own (docs/design-system/components.md): white with black words
    /// in both themes, a line round it in the light one, and the mark, if
    /// it has one, as high as the button.
    pub fn way_in(mut self, brand: Option<Brand>) -> Self {
        self.variant = Variant::WayIn;
        self.brand = brand;
        self
    }

    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }

    pub fn small(mut self) -> Self {
        self.size = Size::Small;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Running: the icon becomes the turning loader.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// What a page or a card is for, under a finger: as wide as what it
    /// stands in, 48px high, round at its ends.
    pub fn wide(mut self) -> Self {
        self.wide = true;
        self.full_width = true;
        self
    }

    /// A label that may not fit (a page's title on Project Home): the
    /// button gives way to its row and its words end in 「…」 instead of
    /// running past the row.
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }

    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        if !text.is_empty() {
            self.tooltip = Some(text);
        }
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        let s = shortcut.into();
        if !s.is_empty() {
            self.shortcut = Some(s);
        }
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

/// The loader (缺角圆相) turning once in 0.9s. It turns under reduced
/// motion too: it says something is still under way, so it is not one of
/// the movements 关闭动态效果 stops.
pub fn spinner(size: f32, color: gpui::Hsla, window: &Window) -> gpui::Svg {
    window.request_animation_frame();
    let lap = motion::dwell::LOADING_LAP.as_secs_f32();
    let turn = (anim::now().elapsed_since_start() % lap) / lap;
    sand::icon(Icon::Loader, size, color)
        .with_transformation(Transformation::rotate(percentage(turn)))
}

/// Seconds since the process first asked, for looping animations.
trait SinceStart {
    fn elapsed_since_start(self) -> f32;
}

impl SinceStart for std::time::Instant {
    fn elapsed_since_start(self) -> f32 {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        self.saturating_duration_since(*START.get_or_init(std::time::Instant::now))
            .as_secs_f32()
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let height = match (self.variant, self.size) {
            _ if self.wide => WIDE,
            (Variant::Text, Size::Small) => (s.control_height - 6.0).max(24.0),
            (_, Size::Small) => s.control_height - 4.0,
            (_, Size::Regular) => s.control_height,
        };
        let ink = match (self.variant, self.disabled) {
            (Variant::WayIn, _) => gpui::black(),
            (_, true) => p.muted().alpha(0.7),
            (Variant::Primary, _) => p.accent.solid(),
            (Variant::Danger, _) => p.danger.solid(),
            (Variant::Secondary, _) => p.ink(2).solid(),
            (Variant::Text, _) => p.ink(3).solid(),
        };
        // Under a finger a button is a pill (the phone prototype's).
        let round = if self.wide || theme.touch() {
            height / 2.0
        } else {
            radius::SM
        };
        let interactive = !self.disabled;
        let text_small = self.variant == Variant::Text && self.size == Size::Small;
        let text_group = (self.variant == Variant::Text && interactive)
            .then(|| SharedString::from(format!("text-btn-{:?}", self.id)));
        let deeper = p.ink(1).solid();
        let wash = p.ink(1).alpha(0.05);
        let content = |el: gpui::Stateful<gpui::Div>, window: &Window| {
            let icon_size = if text_small { TEXT_ICON } else { 14.0 };
            let (font_px, line_px) = if text_small {
                (s.caption, s.line_caption)
            } else if self.wide {
                (s.body, s.line_body)
            } else {
                (s.secondary, s.line_body)
            };
            el.h(px(height))
                .px(px(if self.variant == Variant::Text {
                    TEXT_PAD_X
                } else {
                    12.0
                }))
                .flex()
                .flex_row()
                .when(!self.truncate, |el| el.flex_none())
                .when(self.truncate, |el| el.flex_shrink_1().min_w_0())
                .items_center()
                .justify_center()
                .gap(px(if text_small { TEXT_GAP } else { 6.0 }))
                .rounded(px(round))
                .font_role(Role::Ui)
                .type_px(font_px, line_px)
                .weight(weight::MEDIUM)
                .text_color(ink)
                .when(self.full_width, |el| el.w_full())
                .when(self.busy, |el| el.child(spinner(icon_size, ink, window)))
                .when_some(self.brand.filter(|_| !self.busy), |el, brand| {
                    let (width, before) = brand.measure(height);
                    // The room after the mark parts it from the words; the
                    // room before it is given again after them, so what is
                    // seen stands in the middle.
                    el.gap_0().pr(px(12.0 + before)).child(
                        gpui::svg()
                            .path(brand.path())
                            .w(px(width))
                            .h(px(height))
                            .flex_none()
                            .text_color(ink),
                    )
                })
                .when_some(self.icon.filter(|_| !self.busy), |el, icon| {
                    let ic = sand::icon(icon, icon_size, ink);
                    match &text_group {
                        Some(group) => {
                            el.child(ic.group_hover(group.clone(), move |st| st.text_color(deeper)))
                        }
                        None => el.child(ic),
                    }
                })
                .map(|el| {
                    if self.truncate {
                        el.child(div().min_w_0().truncate().child(self.label.clone()))
                    } else {
                        el.child(self.label.clone())
                    }
                })
        };
        let el = if self.variant == Variant::Text {
            content(div().id(self.id.clone()), window).when_some(text_group, |el, group| {
                el.group(group)
                    .hover(move |st| st.bg(wash).text_color(deeper))
            })
        } else if self.variant == Variant::WayIn {
            content(div().id(self.id.clone()), window)
                .bg(gpui::white())
                .when(!p.dark, |el| {
                    el.border(px(surface::HAIRLINE))
                        .border_color(p.ink(1).alpha(0.45))
                })
                .when(self.disabled && !self.busy, |el| el.opacity(0.5))
                .when(interactive && !theme.touch(), |el| {
                    el.hover(|st| st.opacity(0.86))
                })
                .when(interactive, |el| el.active(|st| st.opacity(0.7)))
        } else {
            let tone = match (self.variant, self.disabled) {
                (_, true) => Tone::Clear,
                (Variant::Primary, _) => Tone::Accent,
                (Variant::Danger, _) => Tone::Danger,
                _ => Tone::Clear,
            };
            let mode = Mode {
                primary: self.variant == Variant::Primary,
                disabled: self.disabled,
                ..Mode::default()
            };
            let el = glass::glass_box(
                self.id.clone(),
                Kind::Rest,
                mode,
                false,
                Spec::new(tone, round),
                window,
                cx,
            );
            content(el, window)
        };
        let selector = self.id.clone();
        let tip = self.tooltip;
        let tip_shortcut = self.shortcut;
        let el = if interactive {
            let lit = self.variant == Variant::Primary;
            crate::walk::stop(el, &self.id, round, lit, window, cx)
        } else {
            el
        };
        el.role(gpui::Role::Button)
            // Where it was drawn, by its id, for tests (as the select's).
            .debug_selector(move || selector.to_string())
            .aria_label(self.label.clone())
            .when_some(tip, |el, text| match tip_shortcut {
                Some(shortcut) => el.tooltip(super::tooltip::tooltip_with_shortcut(text, shortcut)),
                None => el.tooltip(super::tooltip::tooltip(text)),
            })
            .when(interactive, |el| el.cursor_pointer())
            .when(interactive && theme.touch(), |el| {
                el.child(crate::touch::reach())
            })
            .when_some(self.on_click.filter(|_| interactive), |el, f| {
                el.on_click(move |e, w, cx| f(e, w, cx))
            })
    }
}

/// How a round button sits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Seat {
    /// On its own on the desk or a panel: a resting line.
    #[default]
    Alone,
    /// Inside a long pill (the paper's toolbar): nothing at rest.
    Tray,
    /// Floating over the page (a collapsed sidebar's toggle): an opaque
    /// paper fill under a resting line.
    Floating,
}

#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: Icon,
    seat: Seat,
    selected: bool,
    disabled: bool,
    tone: Tone,
    label: Option<SharedString>,
    tooltip: Option<SharedString>,
    shortcut: Option<SharedString>,
    suppress_tooltip: bool,
    across: Option<f32>,
    on_click: Option<OnClick>,
}

impl IconButton {
    /// As wide as `px` instead of the round buttons' own size: under a
    /// finger, beside a field as high.
    pub fn across(mut self, px: f32) -> Self {
        self.across = Some(px);
        self
    }

    pub fn new(id: impl Into<ElementId>, icon: Icon) -> IconButton {
        IconButton {
            id: id.into(),
            icon,
            seat: Seat::Alone,
            selected: false,
            disabled: false,
            tone: Tone::Clear,
            label: None,
            tooltip: None,
            shortcut: None,
            suppress_tooltip: false,
            across: None,
            on_click: None,
        }
    }

    /// What the button does, in words, for screen readers and hover tooltips
    /// (unless overridden by [`Self::tooltip`] or disabled via
    /// [`Self::no_tooltip`]).
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Suppress the automatic hover tooltip (e.g. when wrapped in a [`super::HoverCard`]).
    pub fn no_tooltip(mut self) -> Self {
        self.suppress_tooltip = true;
        self
    }

    pub fn seat(mut self, seat: Seat) -> Self {
        self.seat = seat;
        self
    }

    pub fn in_tray(self) -> Self {
        self.seat(Seat::Tray)
    }

    pub fn floating(self) -> Self {
        self.seat(Seat::Floating)
    }

    /// Open, locked, on: the selected glass, still.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The Agent composer's send and add are primary round buttons.
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        if !text.is_empty() {
            self.tooltip = Some(text);
        }
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        let s = shortcut.into();
        if !s.is_empty() {
            self.shortcut = Some(s);
        }
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

/// A round button's glass: always drawn as `Ground::Uneven` (`paint_flat`) so
/// circular controls never paint square cover corners over any surface.
fn round_spec(_seat: Seat, tone: Tone, round: f32) -> Spec {
    Spec::new(tone, round / 2.0).ground(glass::Ground::Uneven)
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let kind = match self.seat {
            Seat::Tray => Kind::Hidden,
            _ => Kind::Rest,
        };
        let mode = Mode {
            disabled: self.disabled,
            primary: self.tone == Tone::Accent,
            ..Mode::default()
        };
        let mut size = theme.density.controls();
        size.round = self.across.unwrap_or(size.round);
        let spec = round_spec(self.seat, self.tone, size.round);
        let ink = if self.disabled {
            p.ink(4).solid()
        } else if self.tone == Tone::Accent {
            p.accent.solid()
        } else if self.selected {
            p.ink(2).solid()
        } else {
            p.ink(3).solid()
        };
        let interactive = !self.disabled;
        let selector = self.id.clone();
        let tip = if self.suppress_tooltip {
            None
        } else {
            self.tooltip
                .or_else(|| self.label.clone())
                .filter(|s| !s.is_empty())
        };
        let tip_shortcut = self.shortcut;
        let id = self.id.clone();
        let el = glass::glass_box(self.id, kind, mode, self.selected, spec, window, cx);
        let el = if interactive {
            let lit = self.selected || self.tone == Tone::Accent;
            crate::walk::stop(el, &id, size.round / 2.0, lit, window, cx)
        } else {
            el
        };
        el.debug_selector(move || selector.to_string())
            .size(px(size.round))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded_full()
            .when(self.seat == Seat::Floating, |el| el.bg(p.page.solid()))
            .child(sand::icon(self.icon, size.round_icon, ink))
            .when_some(self.label, |el, label| {
                el.role(gpui::Role::Button).aria_label(label)
            })
            .when_some(tip, |el, text| match tip_shortcut {
                Some(shortcut) => el.tooltip(super::tooltip::tooltip_with_shortcut(text, shortcut)),
                None => el.tooltip(super::tooltip::tooltip(text)),
            })
            .when(interactive, |el| el.cursor_pointer())
            .when(interactive && theme.touch(), |el| {
                el.child(crate::touch::reach())
            })
            .when_some(self.on_click.filter(|_| interactive), |el, f| {
                el.on_click(move |e, w, cx| f(e, w, cx))
            })
    }
}

#[derive(IntoElement)]
pub struct PanelIconButton {
    id: ElementId,
    icon: Icon,
    accent: bool,
    danger: bool,
    disabled: bool,
    label: Option<SharedString>,
    tooltip: Option<SharedString>,
    shortcut: Option<SharedString>,
    suppress_tooltip: bool,
    on_click: Option<OnClick>,
}

impl PanelIconButton {
    pub fn new(id: impl Into<ElementId>, icon: Icon) -> PanelIconButton {
        PanelIconButton {
            id: id.into(),
            icon,
            accent: false,
            danger: false,
            disabled: false,
            label: None,
            tooltip: None,
            shortcut: None,
            suppress_tooltip: false,
            on_click: None,
        }
    }

    /// What the button does, for screen readers and hover tooltips.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn no_tooltip(mut self) -> Self {
        self.suppress_tooltip = true;
        self
    }

    /// A panel header's “new” keeps the accent's ink.
    pub fn accent(mut self) -> Self {
        self.accent = true;
        self
    }

    /// Something that cannot be taken back (a book card's trash): at rest
    /// like the others, the danger's ink and a wash of it under the pointer.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        if !text.is_empty() {
            self.tooltip = Some(text);
        }
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        let s = shortcut.into();
        if !s.is_empty() {
            self.shortcut = Some(s);
        }
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for PanelIconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let rest = if self.disabled {
            p.ink(4)
        } else if self.accent {
            p.accent
        } else {
            p.ink(3)
        };
        let (deep, wash) = if self.danger {
            (p.danger, p.danger.alpha(0.1))
        } else if self.accent {
            (p.accent, p.ink(1).alpha(0.05))
        } else {
            (p.ink(1), p.ink(1).alpha(0.05))
        };
        let icon = self.icon;
        let size = theme.density.controls();
        let id = self.id.clone();
        let group = SharedString::from(format!("panel-icon-{id:?}"));
        let tip = if self.suppress_tooltip {
            None
        } else {
            self.tooltip
                .or_else(|| self.label.clone())
                .filter(|s| !s.is_empty())
        };
        let tip_shortcut = self.shortcut;
        let el = div().id(self.id);
        let el = if self.disabled {
            el
        } else {
            crate::walk::stop(el, &id, radius::SM, false, window, cx)
        };
        el.size(px(size.panel))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(radius::SM))
            .when(!self.disabled, |el| {
                el.cursor_pointer()
                    .hover(move |st| st.bg(wash))
                    .group(group.clone())
            })
            .child(
                // The icon's colour is settled when it paints, so the
                // pointer's deepening reaches it (an icon built in the
                // parent's colour would keep the colour it was built with).
                sand::icon(icon, size.panel_icon, rest.solid())
                    .group_hover(group, move |st| st.text_color(deep.solid())),
            )
            .when_some(self.label, |el, label| {
                el.role(gpui::Role::Button).aria_label(label)
            })
            .when_some(tip, |el, text| match tip_shortcut {
                Some(shortcut) => el.tooltip(super::tooltip::tooltip_with_shortcut(text, shortcut)),
                None => el.tooltip(super::tooltip::tooltip(text)),
            })
            .when(!self.disabled && theme.touch(), |el| {
                el.child(crate::touch::reach())
            })
            .when_some(self.on_click.filter(|_| !self.disabled), |el, f| {
                el.on_click(move |e, w, cx| f(e, w, cx))
            })
    }
}

#[cfg(test)]
mod round_tests {
    use super::*;
    use crate::tokens::Palette;

    #[test]
    fn round_buttons_paint_nothing_round_their_corners() {
        for palette in [&Palette::LIGHT, &Palette::DARK] {
            for seat in [Seat::Alone, Seat::Tray, Seat::Floating] {
                assert_eq!(
                    round_spec(seat, Tone::Clear, crate::tokens::glass::ROUND)
                        .resolve_ground(palette),
                    glass::Ground::Uneven,
                    "a round button ({seat:?}) painted square cover corners"
                );
            }
        }
    }
}
