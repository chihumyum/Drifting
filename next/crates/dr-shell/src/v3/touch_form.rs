//! Settings on a page of a phone's (`dr_ui::touch::Page`): cards of rows.
//!
//! A row is a name with what it is set to at its right, or a switch. One
//! that opens something, chooses among a few or turns over takes the finger
//! over its whole width. What there is to choose from comes up in a card at
//! the window's foot ([`choices`]).

use std::rc::Rc;

use dr_ui::{
    Theme,
    components::{MenuItem, Switch, menu::RowIcon, paper, scroll_y},
    fonts::{Role, weight},
    glass::{self, Ground, Kind, Mode, Spec, Tone},
    sand::{self, Icon},
    style::DrStyled as _,
    tokens::{Rgb, menu as m, radius, surface},
    touch,
};
use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Toggled, Window, div,
    prelude::FluentBuilder as _, px,
};

/// A page's text stands this far from the window's sides.
pub const PAGE_PAD: f32 = 16.0;
/// A row's name from its card's edge.
const CARD_PAD: f32 = 16.0;
/// How far a row's glass reaches past its words.
const ROW_REACH: f32 = 8.0;
const ROW_H: f32 = 54.0;
const CARD_GAP: f32 = 14.0;
/// The round-ended button at a page's foot.
const FOOT_H: f32 = 48.0;

type Press = Rc<dyn Fn(&mut Window, &mut App)>;

enum Tail {
    /// Nothing to press.
    Still,
    Opens(Press),
    Chooses(Press),
    Switch(bool, Press),
}

/// One row of a card.
pub struct Row {
    id: SharedString,
    name: SharedString,
    note: Option<SharedString>,
    value: Option<SharedString>,
    mark: Option<(sand::Kind, Option<Rgb>)>,
    held: Option<Press>,
    tail: Tail,
}

impl Row {
    pub fn new(id: impl Into<SharedString>, name: impl Into<SharedString>) -> Row {
        Row {
            id: id.into(),
            name: name.into(),
            note: None,
            value: None,
            mark: None,
            held: None,
            tail: Tail::Still,
        }
    }

    /// A smaller line under the name.
    pub fn note(mut self, note: impl Into<SharedString>) -> Row {
        self.note = Some(note.into()).filter(|n: &SharedString| !n.is_empty());
        self
    }

    /// What it is set to.
    pub fn value(mut self, value: impl Into<SharedString>) -> Row {
        self.value = Some(value.into()).filter(|v: &SharedString| !v.is_empty());
        self
    }

    /// The sand mark it is set to.
    pub fn mark(mut self, kind: sand::Kind, color: Option<Rgb>) -> Row {
        self.mark = Some((kind, color));
        self
    }

    /// A finger held on it: what else can be done to it.
    pub fn held(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Row {
        self.held = Some(Rc::new(f));
        self
    }

    /// Opens a page of its own.
    pub fn opens(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Row {
        self.tail = Tail::Opens(Rc::new(f));
        self
    }

    /// Opens what there is to choose from.
    pub fn chooses(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Row {
        self.tail = Tail::Chooses(Rc::new(f));
        self
    }

    /// Is on or off; `f` turns it over.
    pub fn switch(mut self, on: bool, f: impl Fn(&mut Window, &mut App) + 'static) -> Row {
        self.tail = Tail::Switch(on, Rc::new(f));
        self
    }

    fn render(self, window: &mut Window, cx: &mut App) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let selector = self.id.clone();
        let (press, icon, on) = match self.tail {
            Tail::Still => (None, None, None),
            Tail::Opens(f) => (Some(f), Some(Icon::ChevronRight), None),
            Tail::Chooses(f) => (Some(f), Some(Icon::ChevronDown), None),
            Tail::Switch(on, f) => (Some(f), None, Some(on)),
        };
        let mut label = self.name.clone();
        if let Some(value) = &self.value {
            label = format!("{label} {value}").into();
        }
        pressed(self.id.clone(), press, window, cx)
            .debug_selector(move || selector.to_string())
            .role(match on {
                Some(_) => gpui::Role::CheckBox,
                None => gpui::Role::Button,
            })
            .aria_label(label)
            .when_some(on, |el, on| {
                el.aria_toggled(if on { Toggled::True } else { Toggled::False })
            })
            .min_h(px(ROW_H))
            .py(px(9.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .type_px(s.body, s.line_body)
                            .text_color(p.ink(1).solid())
                            .child(self.name),
                    )
                    .children(self.note.map(|note| {
                        div()
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(4).solid())
                            .child(note)
                    })),
            )
            .children(self.value.map(|value| {
                div()
                    .max_w(gpui::relative(0.56))
                    .min_w_0()
                    .truncate()
                    .type_px(s.label, s.line_caption)
                    .text_color(p.ink(3).solid())
                    .child(value)
            }))
            .children(self.mark.map(|(kind, color)| {
                sand::KindMark::new(SharedString::from(format!("{}-mark", self.id)), kind)
                    .when_some(color, |mark, color| mark.color(color))
            }))
            .children(icon.map(|icon| sand::icon(icon, 14.0, p.ink(4).solid())))
            .children(
                on.map(|on| Switch::new(SharedString::from(format!("{}-switch", self.id)), on)),
            )
            .children(
                self.held
                    .map(|held| touch::on_hold(move |_, window, cx| held(window, cx))),
            )
            .into_any_element()
    }
}

/// A line of a card the finger presses over its whole width: clear glass
/// under it, a little past its words.
pub fn pressed(
    id: impl Into<ElementId>,
    press: Option<Press>,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let mode = Mode {
        disabled: press.is_none(),
        ..Mode::default()
    };
    glass::glass_box(
        id,
        Kind::Hidden,
        mode,
        false,
        Spec::new(Tone::Clear, radius::MENU_ROW),
        window,
        cx,
    )
    .mx(px(-ROW_REACH))
    .px(px(ROW_REACH))
    .rounded(px(radius::MENU_ROW))
    .font_role(Role::Ui)
    .when_some(press, |el, press| {
        el.cursor_pointer()
            .on_click(move |_, window, cx| press(window, cx))
    })
}

/// A slip of paper holding `lines`, a hairline between one and the next.
pub fn card(
    id: impl Into<ElementId>,
    lines: impl IntoIterator<Item = AnyElement>,
    theme: &Theme,
) -> AnyElement {
    let p = theme.palette;
    let mut slip = paper::slip_box(id, p)
        .px(px(CARD_PAD))
        .py(px(2.0))
        .gap(px(0.0));
    for (index, line) in lines.into_iter().enumerate() {
        if index > 0 {
            slip = slip.child(div().h(px(surface::HAIRLINE)).bg(p.hairline()));
        }
        slip = slip.child(line);
    }
    glass::surface(Ground::flat(p.paper), slip).into_any_element()
}

/// One [`Row`] among a card's other lines.
pub fn row(row: Row, window: &mut Window, cx: &mut App) -> AnyElement {
    row.render(window, cx)
}

/// A card of [`Row`]s.
pub fn rows(
    id: impl Into<ElementId>,
    rows: impl IntoIterator<Item = Row>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let rows: Vec<_> = rows.into_iter().map(|row| row.render(window, cx)).collect();
    card(id, rows, &theme)
}

/// A line written in on the page itself: its name, then `input`.
pub fn line(name: impl Into<SharedString>, input: AnyElement, theme: &Theme) -> AnyElement {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .min_h(px(ROW_H))
        .py(px(9.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .font_role(Role::Ui)
        .type_px(s.body, s.line_body)
        .text_color(p.ink(1).solid())
        .child(div().flex_none().min_w(px(80.0)).child(name.into()))
        .child(input)
        .into_any_element()
}

/// Text of more than a line written in on the page: its name (and a smaller
/// line under it), then `input` under them.
pub fn text(
    name: impl Into<SharedString>,
    note: Option<SharedString>,
    input: AnyElement,
    theme: &Theme,
) -> AnyElement {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .py(px(12.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .font_role(Role::Ui)
        .type_px(s.body, s.line_body)
        .text_color(p.ink(1).solid())
        .child(name.into())
        .children(note.map(|note| {
            div()
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(4).solid())
                .child(note)
        }))
        .child(input)
        .into_any_element()
}

/// What the cards under it are, with something to do at its right.
pub fn head(name: impl Into<SharedString>, act: Option<AnyElement>, theme: &Theme) -> Div {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .mt(px(6.0))
        .mb(px(-6.0))
        .px(px(2.0))
        .min_h(px(28.0))
        .flex()
        .flex_row()
        .items_center()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_role(Role::Structure)
                .type_px(s.label, s.line_caption)
                .text_color(p.ink(3).solid())
                .child(name.into()),
        )
        .children(act)
}

/// What a page's body scrolls: its cards, clear of the window's sides and
/// foot. `button` leaves the room of a [`foot_button`] over its end.
pub fn body(
    id: impl Into<ElementId>,
    button: bool,
    parts: impl IntoIterator<Item = AnyElement>,
    cx: &App,
) -> touch::InSight {
    let under = if button { FOOT_H + 48.0 } else { 28.0 };
    let scroller = scroll_y(id)
        .size_full()
        .pt(px(6.0))
        .px(px(PAGE_PAD))
        .pb(px(touch::edge(cx) + under))
        .flex()
        .flex_col()
        .gap(px(CARD_GAP))
        .children(parts.into_iter().map(|part| div().flex_none().child(part)));
    touch::in_sight(scroller).covered(if button { FOOT_H + 8.0 } else { 0.0 })
}

/// The one thing to do on a page, at its foot, over what scrolls there.
pub fn foot_button(
    id: &'static str,
    icon: Icon,
    label: SharedString,
    press: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .pt(px(26.0))
        .px(px(PAGE_PAD))
        .pb(px(touch::edge(cx) + 8.0))
        .bg(gpui::linear_gradient(
            180.0,
            gpui::linear_color_stop(p.desk.alpha(0.0), 0.0),
            gpui::linear_color_stop(p.desk.solid(), 0.5),
        ))
        .child(
            glass::glass_box(
                id,
                Kind::Rest,
                Mode::default(),
                false,
                Spec::new(Tone::Clear, FOOT_H / 2.0).filled(p.desk),
                window,
                cx,
            )
            .debug_selector(move || id.into())
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .cursor_pointer()
            .h(px(FOOT_H))
            .w_full()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .font_role(Role::Ui)
            .weight(weight::MEDIUM)
            .type_px(s.body, s.line_body)
            .text_color(p.ink(1).solid())
            .on_click(move |_, window, cx| press(window, cx))
            .child(sand::icon(icon, 16.0, p.ink(2).solid()))
            .child(label)
            .child(touch::fixed()),
        )
        .into_any_element()
}

/// One of the things to choose from.
pub struct Choice {
    pub icon: RowIcon,
    pub label: SharedString,
    pub checked: bool,
    pub pick: Press,
}

impl Choice {
    pub fn new(
        icon: impl Into<RowIcon>,
        label: impl Into<SharedString>,
        checked: bool,
        pick: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Choice {
        Choice {
            icon: icon.into(),
            label: label.into(),
            checked,
            pick: Rc::new(pick),
        }
    }
}

/// The card of what there is to choose from: what is chosen, then the
/// choices. `after` stands under a line of its own (going back to what the
/// template says). Picking one closes the card.
pub fn choices(
    id: &'static str,
    title: impl Into<SharedString>,
    choices: Vec<Choice>,
    after: Vec<Choice>,
    close: touch::Close,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let item = |index: usize, choice: Choice| {
        let close = close.clone();
        MenuItem::new(
            SharedString::from(format!("{id}-{index}")),
            choice.icon,
            choice.label,
        )
        .checked(choice.checked)
        .on_click(move |_, window, cx| {
            close(window, cx);
            (choice.pick)(window, cx);
        })
    };
    let first = choices.len();
    let mut content = sheet_body(title, &theme).children(
        choices
            .into_iter()
            .enumerate()
            .map(|(index, choice)| item(index, choice)),
    );
    if !after.is_empty() {
        content = content
            .child(
                div()
                    .mx(px(m::SEPARATOR_INSET))
                    .my(px(m::SEPARATOR_MARGIN))
                    .h(px(surface::HAIRLINE))
                    .bg(theme.palette.local_hairline()),
            )
            .children(
                after
                    .into_iter()
                    .enumerate()
                    .map(|(index, choice)| item(first + index, choice)),
            );
    }
    touch::sheet(id, content, close.clone(), window, cx)
}

/// A card's name, for what goes under it.
pub fn sheet_body(title: impl Into<SharedString>, theme: &Theme) -> Div {
    div().px(px(8.0)).pb(px(8.0)).flex().flex_col().child(
        div()
            .px(px(12.0))
            .pt(px(16.0))
            .pb(px(8.0))
            .truncate()
            .font_role(Role::Structure)
            .type_px(theme.scale.title, theme.scale.line_title)
            .text_color(theme.palette.ink(1).solid())
            .child(title.into()),
    )
}

/// The way back's name.
pub fn back_label(cx: &App) -> SharedString {
    crate::strings::t(cx, dr_i18n::keys::shell_ui::BACK_PLAIN)
}
