//! A form on a page under a finger ([`crate::touch::Page`]).
//!
//! The fields stand at the head, each under its name; what the form does and
//! the ways on from it follow them. The keyboard takes the page's foot
//! ([`crate::touch::edge`]): the fields then scroll in what is left, and the
//! button keeps standing over the keyboard ([`body`]).

use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use crate::{Theme, fonts::Role, style::DrStyled as _, touch};

/// How high a field is ([`crate::input::field::TextField::tall`]).
pub const FIELD: f32 = 48.0;
/// How far a form stands from the window's sides.
pub const INSET: f32 = 16.0;
/// Between a field and the next, and the button after the last.
pub const GAP: f32 = 14.0;
/// How high a way on is ([`link`]).
const LINK: f32 = 44.0;

/// A field under its name.
pub fn field(name: impl Into<SharedString>, field: impl IntoElement, theme: &Theme) -> Div {
    let p = theme.palette;
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .px(px(2.0))
                .font_role(Role::Ui)
                .type_px(14.0, 20.0)
                .text_color(p.ink(3).solid())
                .child(name.into()),
        )
        .child(field)
}

/// A line over the fields: what the step is.
pub fn line(text: impl Into<SharedString>, theme: &Theme) -> Div {
    let s = theme.scale;
    div()
        .flex_none()
        .px(px(2.0))
        .font_role(Role::Ui)
        .type_px(s.secondary, s.secondary + 8.0)
        .text_color(theme.palette.ink(3).solid())
        .child(crate::text::wrapped(text.into()))
}

/// A way on from the form, in words.
pub fn link(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    disabled: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    theme: &Theme,
) -> AnyElement {
    let p = theme.palette;
    let id: ElementId = id.into();
    let label: SharedString = label.into();
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector)
        .min_h(px(LINK))
        .px(px(2.0))
        .flex()
        .items_center()
        .font_role(Role::Ui)
        .type_px(theme.scale.secondary, 22.0)
        .text_color(if disabled {
            p.muted().alpha(0.7)
        } else {
            p.accent.solid()
        })
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .when(!disabled, |el| {
            el.cursor_pointer()
                .on_click(move |_, window, cx| on_click(window, cx))
        })
        .child(label)
        .into_any_element()
}

/// The ways on, across the form.
pub fn links(links: impl IntoIterator<Item = AnyElement>) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .justify_between()
        .gap_x(px(12.0))
        .children(links)
}

/// The page's body: `fields` scrolled by `scroll` in what the keyboard
/// leaves, and `foot` right after them. A field's place among `fields` is
/// its place for [`ScrollHandle::scroll_to_item`].
pub fn body(
    id: impl Into<ElementId>,
    scroll: &ScrollHandle,
    fields: impl IntoIterator<Item = AnyElement>,
    foot: impl IntoElement,
    cx: &App,
) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .pb(px(touch::edge(cx) + 10.0))
        .child(
            div()
                .id(id.into())
                .track_scroll(scroll)
                .flex_initial()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(INSET))
                .pt(px(8.0))
                .pb(px(GAP))
                .flex()
                .flex_col()
                .gap(px(GAP))
                .children(fields),
        )
        .child(div().flex_none().px(px(INSET)).child(foot))
}

/// A page's body that fills it and scrolls, over a foot that stays where it
/// is: what the page does, clear of the keyboard.
pub fn over_foot(
    id: impl Into<ElementId>,
    content: impl IntoElement,
    foot: impl IntoElement,
    cx: &App,
) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .pb(px(touch::edge(cx) + 10.0))
        .child(touch::in_sight(
            div()
                .id(id.into())
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(INSET))
                .pt(px(8.0))
                .pb(px(24.0))
                .child(content),
        ))
        .child(div().flex_none().px(px(INSET)).pt(px(8.0)).child(foot))
}

/// What a page says about how it went, over its button.
pub fn said(text: impl Into<SharedString>, color: gpui::Hsla, theme: &Theme) -> Div {
    div()
        .px(px(2.0))
        .pb(px(10.0))
        .font_role(Role::Ui)
        .type_px(theme.scale.secondary, 22.0)
        .text_color(color)
        .child(crate::text::wrapped(text.into()))
}

/// `focused`'s field (its place among a [`body`]'s fields) is kept in sight:
/// scrolled to when it takes the keys, and when the keyboard's room changes.
#[derive(Clone, Debug, Default)]
pub struct Sight {
    pub scroll: ScrollHandle,
    at: Option<(usize, i32)>,
}

impl Sight {
    pub fn keep(&mut self, focused: Option<usize>, cx: &App) {
        let at = focused.map(|i| (i, touch::edge(cx) as i32));
        if at != self.at {
            self.at = at;
            if let Some((i, _)) = at {
                self.scroll.scroll_to_item(i);
            }
        }
    }
}

/// Buttons ([`crate::components::Button::wide`]) side by side, each as wide
/// as the others; a word too long for its share takes a row of its own.
pub fn choices(buttons: impl IntoIterator<Item = AnyElement>) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(10.0))
        .children(buttons.into_iter().map(|button| {
            div()
                .flex_grow_1()
                .flex_basis(gpui::relative(0.4))
                .child(button)
        }))
}

/// A question on a card at the foot (the phone prototype's `sheet`): its
/// name, what it is about, the answers. A press off it runs `close`.
pub fn question(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    about: impl IntoElement,
    answers: impl IntoIterator<Item = AnyElement>,
    close: touch::Close,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let content = div()
        .px(px(20.0))
        .pt(px(18.0))
        .pb(px(16.0))
        .flex()
        .flex_col()
        .child(
            div()
                .font_role(Role::Structure)
                .type_px(19.0, 27.0)
                .text_color(p.ink(1).solid())
                .child(title.into()),
        )
        .child(
            div()
                .pt(px(6.0))
                .font_role(Role::Ui)
                .type_px(theme.scale.body, 25.0)
                .text_color(p.ink(2).solid())
                .child(about),
        )
        .child(choices(answers).pt(px(18.0)));
    touch::sheet(id, content, close, window, cx)
}
