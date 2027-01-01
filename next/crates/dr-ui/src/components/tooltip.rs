//! Compact floating tooltips for icon buttons, controls, and toolbar actions.
//!
//! Styled with Drifting's desk surface, hairline edge, subtle floating shadow,
//! UI body face for the label, and index face for an optional shortcut hint.

use gpui::{
    AnyView, App, AppContext as _, Context, Div, EmptyView, Global, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement, Pixels, Point, Render, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::{fonts::Role, style::DrStyled, theme::Theme, tokens::radius};

use super::menu::float_shadow;

/// A floating tooltip view showing a short label and an optional keyboard
/// shortcut hint.
pub struct Tooltip {
    label: SharedString,
    shortcut: Option<SharedString>,
}

impl Tooltip {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            shortcut: None,
        }
    }

    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        let s = shortcut.into();
        if !s.is_empty() {
            self.shortcut = Some(s);
        }
        self
    }

    /// Builder closure suitable for GPUI's `StatefulInteractiveElement::tooltip`.
    pub fn text(
        label: impl Into<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let label = label.into();
        move |_, cx| cx.new(|_| Tooltip::new(label.clone())).into()
    }

    /// Builder closure showing `label` with a trailing keyboard shortcut hint.
    pub fn with_shortcut(
        label: impl Into<SharedString>,
        shortcut: impl Into<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let label = label.into();
        let shortcut = shortcut.into();
        move |_, cx| {
            cx.new(|_| Tooltip::new(label.clone()).shortcut(shortcut.clone()))
                .into()
        }
    }
}

/// Where a control with a tooltip was last pressed.
struct Pressed(Point<Pixels>);

impl Global for Pressed {}

/// How far the pointer moves before it is no longer where it pressed.
const STILL: f32 = 4.0;

/// A control's tooltip. One that was pressed has said what it does: with the
/// pointer still on it nothing comes up, over the dialog it opened say
/// (FRS-054), until the pointer has been away.
pub(super) fn tip(
    el: Stateful<Div>,
    label: SharedString,
    shortcut: Option<SharedString>,
) -> Stateful<Div> {
    el.on_mouse_down(MouseButton::Left, |e, _, cx| {
        cx.set_global(Pressed(e.position));
    })
    .tooltip(move |window, cx| {
        if let Some(Pressed(at)) = cx.try_global::<Pressed>()
            && (window.mouse_position() - *at).magnitude() <= f64::from(STILL)
        {
            return cx.new(|_| EmptyView).into();
        }
        let mut slip = Tooltip::new(label.clone());
        if let Some(shortcut) = &shortcut {
            slip = slip.shortcut(shortcut.clone());
        }
        cx.new(|_| slip).into()
    })
}

/// Convenience builder for GPUI's `.tooltip(...)`.
pub fn tooltip(
    label: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    Tooltip::text(label)
}

/// Convenience builder for GPUI's `.tooltip(...)` with a shortcut hint.
pub fn tooltip_with_shortcut(
    label: impl Into<SharedString>,
    shortcut: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    Tooltip::with_shortcut(label, shortcut)
}

impl Render for Tooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        div().pl(px(4.0)).pt(px(6.0)).child(
            div()
                .debug_selector(|| "tooltip".into())
                .max_w(px(280.0))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(radius::SM))
                .bg(p.desk.solid())
                .border_1()
                .border_color(p.hairline())
                .shadow(float_shadow(p))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    // As wide as its room, so that a long line goes on below.
                    div()
                        .debug_selector(|| "tooltip-label".into())
                        .min_w_0()
                        .font_role(Role::Ui)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(1).solid())
                        .child(self.label.clone()),
                )
                .when_some(self.shortcut.clone(), |el, shortcut| {
                    el.child(
                        div()
                            .flex_none()
                            .font_role(Role::Code)
                            .type_px(s.caption - 1.0, s.line_caption)
                            .text_color(p.ink(3).solid())
                            .child(shortcut),
                    )
                }),
        )
    }
}
