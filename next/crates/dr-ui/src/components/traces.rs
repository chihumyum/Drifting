//! Field controls drawn as sand traces (r1204, the entry page's 「砂笔」
//! controls): a toggle, one of a few, several of a few, a date, an entry
//! picked from the book, a picture and a checklist item.
//!
//! None of them has a box round it at rest. Each lies on its paper as a
//! trace of the brush; the glass ring comes up only under the pointer
//! ([`Kind::Hidden`]), to say it can be pressed. What is chosen shows as a
//! shape, never as a colour:
//!
//! - [`Seal`]: a toggle. Off, a hollow square seal at 40%; on, the seal
//!   stamped solid.
//! - [`Choices`]: one of a few. The chosen word is circled by an ensō, in
//!   ink; pressing it again clears the choice.
//! - [`Ticks`]: several of a few. A chosen word carries a tick before it
//!   and darkens; the others are faint.
//! - [`Leaf`]: a date, a calendar leaf: year · month above a dotted rule,
//!   the day large, the weekday under it.
//! - [`Traced`]: an entry picked from the book: its mark, its title, a dry
//!   stroke under the title.
//! - [`Mount`]: a picture's mount, a brushed frame; empty, the picture
//!   icon in it.
//! - [`TaskBox`]: a checklist item's box, ticked when done.
//! - [`AddMark`]: a lone plus where a list has nothing yet.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled, TransformationMatrix, Window, canvas,
    div, prelude::FluentBuilder as _, px,
};

use crate::{
    fonts::Role,
    glass::{self, Kind, Mode, Spec, Tone},
    sand::{self, Icon, KindMark, SandMask},
    style::{DrStyled as _, child_id},
    theme::Theme,
    tokens::{Rgb, radius, surface},
};

/// How far the pointer's glass reaches round a trace that has no padding
/// of its own (a word, a seal): the ring sits this far outside the ink and
/// the layout does not move.
const REACH: f32 = 4.0;

/// The seal's size, and its strengths off and on.
pub const SEAL_SIZE: f32 = 20.0;
pub const SEAL_OFF: f32 = 0.4;
pub const SEAL_ON: f32 = 0.9;

/// The ensō round a chosen word: its reach past the word's box on each side
/// (top, right, bottom, left) and its strength.
pub const ENSO_REACH: [f32; 4] = [5.0, 5.0, 6.0, 6.0];
pub const ENSO_STRENGTH: f32 = 0.85;

/// The calendar leaf's width.
pub const LEAF_WIDTH: f32 = 92.0;

/// The mount's size.
pub const MOUNT_W: f32 = 112.0;
pub const MOUNT_H: f32 = 140.0;
const MOUNT_STRENGTH: f32 = 0.55;

/// The dry stroke under a picked entry's title, and its strength.
const TRACE_UL_STRENGTH: f32 = 0.7;

/// What [`Choices`] calls with the word pressed (`None`: the circled one,
/// cleared).
type OnPick = Rc<dyn Fn(Option<usize>, &mut Window, &mut App)>;

/// What [`Ticks`] calls with the word pressed and whether it is ticked now.
type OnToggle = Rc<dyn Fn(usize, bool, &mut Window, &mut App)>;

/// A glass box whose ring shows only under the pointer.
fn pressable(
    id: impl Into<ElementId>,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<gpui::Div> {
    glass::glass_box(
        id,
        Kind::Hidden,
        Mode {
            disabled,
            ..Mode::default()
        },
        false,
        Spec::new(Tone::Clear, radius::SM),
        window,
        cx,
    )
}

/// `mask` laid over the whole of the element it is put in, in `color` at
/// `strength`, in the sand colour of the ground being painted.
fn mask_layer(mask: SandMask, color: Rgb, strength: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let p = Theme::of(window, cx).palette;
            let tint = sand::sand_color(p, color).alpha(strength);
            sand::paint_mask(mask, bounds, tint, window, cx);
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A brush icon stretched over the whole of the element it is put in.
fn icon_layer(icon: Icon, color: Rgb, strength: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let p = Theme::of(window, cx).palette;
            let tint = sand::sand_color(p, color).alpha(strength);
            let _ = window.paint_svg(
                bounds,
                icon.shared_path(),
                None,
                TransformationMatrix::unit(),
                tint,
                cx,
            );
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A toggle drawn as a seal.
#[derive(IntoElement)]
pub struct Seal {
    id: ElementId,
    on: bool,
    name: SharedString,
    text: Option<SharedString>,
    disabled: bool,
    on_change: Option<super::OnToggle>,
}

impl Seal {
    /// `name` is what a screen reader says it is.
    pub fn new(id: impl Into<ElementId>, on: bool, name: impl Into<SharedString>) -> Seal {
        Seal {
            id: id.into(),
            on,
            name: name.into(),
            text: None,
            disabled: false,
            on_change: None,
        }
    }

    /// Words written after the seal (a custom module's toggle carries its
    /// name; a field row has its key on the left and needs none).
    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        if !text.is_empty() {
            self.text = Some(text);
        }
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Called with the new value when the author presses it.
    pub fn on_change(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Seal {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let on = self.on;
        let state_selector = format!("{}-{}", self.id, if on { "on" } else { "off" });
        let (mask, strength) = if on {
            (SandMask::MarkSquare, SEAL_ON)
        } else {
            (SandMask::MarkSquareHollow, SEAL_OFF)
        };
        let f = self.on_change.filter(|_| !self.disabled);
        pressable(self.id, self.disabled, window, cx)
            .debug_selector(move || state_selector)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(9.0))
            .p(px(REACH))
            .m(px(-REACH))
            .role(gpui::Role::CheckBox)
            .aria_label(self.name)
            .aria_toggled(if on {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .child(
                div()
                    .relative()
                    .flex_none()
                    .size(px(SEAL_SIZE))
                    .child(mask_layer(mask, p.ink(2), strength)),
            )
            .when_some(self.text, |el, text| {
                el.child(
                    div()
                        .font_role(Role::Ui)
                        .type_px(s.secondary, 24.0)
                        .text_color(if on { p.ink(1) } else { p.ink(3) }.solid())
                        .child(text),
                )
            })
            .when(f.is_some(), |el| el.cursor_pointer())
            .when_some(f, |el, f| {
                let a11y = f.clone();
                el.on_click(move |_, w, cx| f(!on, w, cx))
                    .on_a11y_action(gpui::AccessibleAction::Click, move |_, w, cx| {
                        a11y(!on, w, cx)
                    })
            })
    }
}

/// One of a few words, the chosen one circled.
#[derive(IntoElement)]
pub struct Choices {
    id: ElementId,
    options: Vec<SharedString>,
    chosen: Option<usize>,
    name: SharedString,
    disabled: bool,
    on_pick: Option<OnPick>,
}

impl Choices {
    pub fn new(
        id: impl Into<ElementId>,
        options: Vec<SharedString>,
        chosen: Option<usize>,
    ) -> Choices {
        Choices {
            id: id.into(),
            options,
            chosen,
            name: SharedString::default(),
            disabled: false,
            on_pick: None,
        }
    }

    /// What a screen reader calls the group.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = name.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Called with the word pressed, or `None` when the chosen word is
    /// pressed again (the choice is cleared).
    pub fn on_pick(mut self, f: impl Fn(Option<usize>, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
}

/// The id of option `ix` of a [`Choices`] or [`Ticks`] row (tests press it).
pub fn option_id(row: &ElementId, ix: usize) -> ElementId {
    child_id(row, SharedString::from(format!("option-{ix}")))
}

impl RenderOnce for Choices {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let f = self.on_pick.filter(|_| !self.disabled);
        let mut row = div()
            .id(self.id.clone())
            .role(gpui::Role::RadioGroup)
            .when(!self.name.is_empty(), |el| el.aria_label(self.name.clone()))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_x(px(6.0))
            .gap_y(px(4.0))
            .font_role(Role::Ui)
            .type_px(s.secondary, 24.0);
        for (ix, label) in self.options.into_iter().enumerate() {
            let on = self.chosen == Some(ix);
            let id = option_id(&self.id, ix);
            let selector = format!("{id}{}", if on { "-chosen" } else { "" });
            let pick = f.clone();
            let hover = p.ink(1).solid();
            let [top, right, bottom, left] = ENSO_REACH;
            row = row.child(
                pressable(id, self.disabled, window, cx)
                    .debug_selector(move || selector)
                    .px(px(9.0))
                    .py(px(1.0))
                    .text_color(if on { p.ink(1) } else { p.ink(3) }.solid())
                    .hover(move |st| st.text_color(hover))
                    .role(gpui::Role::RadioButton)
                    .aria_label(label.clone())
                    .aria_selected(on)
                    .when(on, |el| {
                        el.child(
                            div()
                                .absolute()
                                .top(px(-top))
                                .right(px(-right))
                                .bottom(px(-bottom))
                                .left(px(-left))
                                .child(icon_layer(Icon::Enso, p.ink(3), ENSO_STRENGTH)),
                        )
                    })
                    .child(div().relative().child(label))
                    .when_some(pick, |el, f| {
                        el.cursor_pointer()
                            .on_click(move |_, w, cx| f(if on { None } else { Some(ix) }, w, cx))
                    }),
            );
        }
        row
    }
}

/// Several of a few words, each chosen one ticked.
#[derive(IntoElement)]
pub struct Ticks {
    id: ElementId,
    options: Vec<(SharedString, bool)>,
    disabled: bool,
    on_toggle: Option<OnToggle>,
}

impl Ticks {
    /// `options`: each word and whether it is chosen.
    pub fn new(id: impl Into<ElementId>, options: Vec<(SharedString, bool)>) -> Ticks {
        Ticks {
            id: id.into(),
            options,
            disabled: false,
            on_toggle: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Called with the word pressed and whether it is now chosen.
    pub fn on_toggle(mut self, f: impl Fn(usize, bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Ticks {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let f = self.on_toggle.filter(|_| !self.disabled);
        let mut row = div()
            .id(self.id.clone())
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_x(px(6.0))
            .gap_y(px(4.0))
            .font_role(Role::Ui)
            .type_px(s.secondary, 24.0);
        for (ix, (label, on)) in self.options.into_iter().enumerate() {
            let id = option_id(&self.id, ix);
            let selector = format!("{id}{}", if on { "-ticked" } else { "" });
            let toggle = f.clone();
            let hover = if on { p.ink(1) } else { p.ink(2) }.solid();
            row = row.child(
                pressable(id, self.disabled, window, cx)
                    .debug_selector(move || selector)
                    .flex()
                    .items_center()
                    .gap(px(3.0))
                    .pl(px(2.0))
                    .pr(px(6.0))
                    .py(px(1.0))
                    .text_color(if on { p.ink(1) } else { p.ink(4) }.solid())
                    .hover(move |st| st.text_color(hover))
                    .role(gpui::Role::CheckBox)
                    .aria_label(label.clone())
                    .aria_toggled(if on {
                        gpui::Toggled::True
                    } else {
                        gpui::Toggled::False
                    })
                    .child(
                        div()
                            .flex_none()
                            .size(px(13.0))
                            .when(!on, |el| el.invisible())
                            .child(sand::icon(Icon::Check, 13.0, p.ink(2).solid())),
                    )
                    .child(label)
                    .when_some(toggle, |el, f| {
                        el.cursor_pointer()
                            .on_click(move |_, w, cx| f(ix, !on, w, cx))
                    }),
            );
        }
        row
    }
}

/// A day on a calendar leaf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeafDay {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// The weekday's name, in the interface's language.
    pub weekday: SharedString,
}

/// A date drawn as a calendar leaf.
#[derive(IntoElement)]
pub struct Leaf {
    id: ElementId,
    day: Option<LeafDay>,
    name: SharedString,
    disabled: bool,
    on_press: Option<super::Handler>,
}

impl Leaf {
    /// An empty leaf when `day` is `None`.
    pub fn new(id: impl Into<ElementId>, day: Option<LeafDay>) -> Leaf {
        Leaf {
            id: id.into(),
            day,
            name: SharedString::default(),
            disabled: false,
            on_press: None,
        }
    }

    /// What a screen reader calls it.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = name.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_press(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_press = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Leaf {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let blank = || SharedString::new_static("\u{a0}");
        let (top, big, under) = match &self.day {
            Some(d) => (
                SharedString::from(format!("{} · {}", d.year, d.month)),
                SharedString::from(d.day.to_string()),
                d.weekday.clone(),
            ),
            None => (blank(), blank(), blank()),
        };
        let filled = self.day.is_some();
        let f = self.on_press.filter(|_| !self.disabled);
        let selector = format!("{}-{}", self.id, if filled { "day" } else { "blank" });
        pressable(self.id, self.disabled, window, cx)
            .debug_selector(move || selector)
            .w(px(LEAF_WIDTH))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .bg(p.page.solid())
            .border(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .rounded(px(radius::SM))
            .role(gpui::Role::Button)
            .when(!self.name.is_empty(), |el| el.aria_label(self.name))
            .child(
                div()
                    .w_full()
                    .pt(px(5.0))
                    .pb(px(4.0))
                    .flex()
                    .justify_center()
                    .border_b_1()
                    .border_dashed()
                    .border_color(p.ink(5).solid())
                    .font_role(Role::Index)
                    .type_px(12.0, 16.0)
                    .text_color(p.ink(3).solid())
                    .child(top),
            )
            .child(
                div()
                    .font_role(Role::Structure)
                    .type_px(36.0, 44.0)
                    .text_color(p.ink(1).solid())
                    .child(big),
            )
            .child(
                div()
                    .pb(px(6.0))
                    .font_role(Role::Index)
                    .type_px(12.0, 16.0)
                    .text_color(p.ink(4).solid())
                    .child(under),
            )
            .when_some(f, |el, f| {
                el.cursor_pointer().on_click(move |_, w, cx| f(w, cx))
            })
    }
}

/// An entry picked from the book: its mark, its title, a dry stroke under
/// the title.
#[derive(IntoElement)]
pub struct Traced {
    id: ElementId,
    mark: Option<sand::Kind>,
    mark_color: Option<Rgb>,
    title: SharedString,
    bare: bool,
    on_press: Option<super::Handler>,
}

impl Traced {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Traced {
        Traced {
            id: id.into(),
            mark: None,
            mark_color: None,
            title: title.into(),
            bare: false,
            on_press: None,
        }
    }

    /// The entry's kind mark before the title.
    pub fn mark(mut self, kind: sand::Kind, color: Option<Rgb>) -> Self {
        self.mark = Some(kind);
        self.mark_color = color;
        self
    }

    /// No stroke under the title.
    pub fn bare(mut self, bare: bool) -> Self {
        self.bare = bare;
        self
    }

    pub fn on_press(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_press = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Traced {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let f = self.on_press;
        let mark_id = child_id(&self.id, "mark");
        let stroke_left = if self.mark.is_some() { 18.0 } else { 0.0 };
        pressable(self.id, false, window, cx)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.0))
            .font_role(Role::Structure)
            .type_px(s.body, 26.0)
            .text_color(p.ink(1).solid())
            .aria_label(self.title.clone())
            .when_some(self.mark, |el, kind| {
                let mut mark = KindMark::new(mark_id, kind).scale(0.85);
                if let Some(c) = self.mark_color {
                    mark = mark.color(c);
                }
                el.child(mark)
            })
            .child(self.title)
            .when(!self.bare, |el| {
                el.child(
                    div()
                        .absolute()
                        .left(px(stroke_left))
                        .right(px(-2.0))
                        .bottom_0()
                        .h(px(4.0))
                        .child(mask_layer(SandMask::Ul, p.ink(3), TRACE_UL_STRENGTH)),
                )
            })
            .when_some(f, |el, f| {
                el.role(gpui::Role::Button)
                    .cursor_pointer()
                    .on_click(move |_, w, cx| f(w, cx))
            })
    }
}

/// A picture's mount: a brushed frame; empty, the picture icon in it.
#[derive(IntoElement)]
pub struct Mount {
    id: ElementId,
    picture: Option<AnyElement>,
    name: SharedString,
    disabled: bool,
    on_press: Option<super::Handler>,
}

impl Mount {
    pub fn new(id: impl Into<ElementId>) -> Mount {
        Mount {
            id: id.into(),
            picture: None,
            name: SharedString::default(),
            disabled: false,
            on_press: None,
        }
    }

    /// The picture inside the frame.
    pub fn picture(mut self, picture: impl IntoElement) -> Self {
        self.picture = Some(picture.into_any_element());
        self
    }

    /// What a screen reader calls it.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = name.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_press(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_press = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Mount {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Theme::of(window, cx).palette;
        let f = self.on_press.filter(|_| !self.disabled);
        let selector = format!(
            "{}-{}",
            self.id,
            if self.picture.is_some() {
                "picture"
            } else {
                "empty"
            }
        );
        pressable(self.id, self.disabled, window, cx)
            .debug_selector(move || selector)
            .w(px(MOUNT_W))
            .h(px(MOUNT_H))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .role(gpui::Role::Button)
            .when(!self.name.is_empty(), |el| el.aria_label(self.name))
            .child(mask_layer(SandMask::FrameBox, p.ink(3), MOUNT_STRENGTH))
            .map(|el| match self.picture {
                Some(picture) => el.child(
                    div()
                        .absolute()
                        .top(px(10.0))
                        .left(px(10.0))
                        .right(px(10.0))
                        .bottom(px(10.0))
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(picture),
                ),
                None => el.child(sand::icon(Icon::Image, 22.0, p.ink(5).solid())),
            })
            .when_some(f, |el, f| {
                el.cursor_pointer().on_click(move |_, w, cx| f(w, cx))
            })
    }
}

/// A checklist item's box.
#[derive(IntoElement)]
pub struct TaskBox {
    id: ElementId,
    done: bool,
    name: SharedString,
    disabled: bool,
    on_change: Option<super::OnToggle>,
}

impl TaskBox {
    pub fn new(id: impl Into<ElementId>, done: bool, name: impl Into<SharedString>) -> TaskBox {
        TaskBox {
            id: id.into(),
            done,
            name: name.into(),
            disabled: false,
            on_change: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for TaskBox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Theme::of(window, cx).palette;
        let done = self.done;
        let selector = format!("{}-{}", self.id, if done { "done" } else { "todo" });
        let f = self.on_change.filter(|_| !self.disabled);
        let (icon, ink) = if done {
            (Icon::TaskDone, p.ink(2))
        } else {
            (Icon::TaskTodo, p.ink(3))
        };
        pressable(self.id, self.disabled, window, cx)
            .debug_selector(move || selector)
            .flex_none()
            .p(px(2.0))
            .m(px(-2.0))
            .role(gpui::Role::CheckBox)
            .aria_label(self.name)
            .aria_toggled(if done {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .child(sand::icon(icon, 17.0, ink.solid()))
            .when_some(f, |el, f| {
                el.cursor_pointer()
                    .on_click(move |_, w, cx| f(!done, w, cx))
            })
    }
}

/// A lone plus where there is nothing yet.
#[derive(IntoElement)]
pub struct AddMark {
    id: ElementId,
    name: SharedString,
    on_press: Option<super::Handler>,
}

impl AddMark {
    /// `name` is what a screen reader says it does.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> AddMark {
        AddMark {
            id: id.into(),
            name: name.into(),
            on_press: None,
        }
    }

    pub fn on_press(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_press = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for AddMark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Theme::of(window, cx).palette;
        let f = self.on_press;
        pressable(self.id, false, window, cx)
            .flex_none()
            .flex()
            .items_center()
            .p(px(REACH))
            .m(px(-REACH))
            .role(gpui::Role::Button)
            .aria_label(self.name)
            .child(sand::icon(Icon::Plus, 11.0, p.ink(4).solid()))
            .when_some(f, |el, f| {
                el.cursor_pointer().on_click(move |_, w, cx| f(w, cx))
            })
    }
}
