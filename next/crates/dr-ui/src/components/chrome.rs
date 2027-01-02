//! Shared structural chrome primitives: bar headers, section headers, and
//! inline-rename edit controllers.

use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Subscription, Window, div, px,
};

use crate::{
    fonts::{Role, weight},
    input::{FieldEvent, TextField},
    style::DrStyled as _,
    theme::Theme,
    tokens::{radius, space, surface},
};

/// Shared horizontal bar header for sidebars, bottom docks, and standalone
/// pages: uniform height, `pad_x` inset, optional hairline bottom border, and
/// leading / title / trailing slots.
#[derive(IntoElement)]
pub struct BarHeader {
    id: ElementId,
    selector: Option<&'static str>,
    height: Option<f32>,
    pad_x: Option<f32>,
    border_bottom: bool,
    leading: Option<AnyElement>,
    title: Option<AnyElement>,
    trailing: Option<AnyElement>,
}

impl BarHeader {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            selector: None,
            height: None,
            pad_x: None,
            border_bottom: false,
            leading: None,
            title: None,
            trailing: None,
        }
    }

    pub fn debug_selector(mut self, selector: &'static str) -> Self {
        self.selector = Some(selector);
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    pub fn pad_x(mut self, pad_x: f32) -> Self {
        self.pad_x = Some(pad_x);
        self
    }

    pub fn border_bottom(mut self, border: bool) -> Self {
        self.border_bottom = border;
        self
    }

    pub fn leading(mut self, el: impl IntoElement) -> Self {
        self.leading = Some(el.into_any_element());
        self
    }

    pub fn title(mut self, el: impl IntoElement) -> Self {
        self.title = Some(el.into_any_element());
        self
    }

    pub fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing = Some(el.into_any_element());
        self
    }
}

impl RenderOnce for BarHeader {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let dock = theme.density.dock();
        let rail = theme.density.rail();
        let height = self.height.unwrap_or(dock.head_height);
        let pad_x = self.pad_x.unwrap_or(rail.pad_x);

        let mut left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(dock.gap));
        if let Some(el) = self.leading {
            left = left.child(div().flex_shrink_0().child(el));
        }
        if let Some(el) = self.title {
            left = left.child(div().flex_1().min_w_0().child(el));
        }

        let mut row = div()
            .id(self.id)
            .w_full()
            .h(px(height))
            .flex_shrink_0()
            .px(px(pad_x))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(dock.gap))
            .child(left);
        if let Some(sel) = self.selector {
            row = row.debug_selector(move || sel.into());
        }
        if let Some(el) = self.trailing {
            row = row.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(dock.gap))
                    .child(el),
            );
        }
        if self.border_bottom {
            row = row
                .border_b(px(surface::HAIRLINE))
                .border_color(p.hairline());
        }
        row
    }
}

/// Visual tone for [`SectionHeader`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SectionStyle {
    /// Quiet UI label for rail subsections and settings groups.
    #[default]
    Caption,
    /// Bold structure face for primary content groups (review, library, board).
    Structure,
}

/// Shared section heading row with optional leading mark/chevron, tabular
/// count badge, and trailing action slot.
#[derive(IntoElement)]
pub struct SectionHeader {
    label: SharedString,
    style: SectionStyle,
    count: Option<SharedString>,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
    pad_x: Option<f32>,
}

impl SectionHeader {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            style: SectionStyle::Caption,
            count: None,
            leading: None,
            trailing: None,
            pad_x: None,
        }
    }

    pub fn structure(mut self) -> Self {
        self.style = SectionStyle::Structure;
        self
    }

    pub fn count(mut self, count: impl Into<SharedString>) -> Self {
        self.count = Some(count.into());
        self
    }

    pub fn leading(mut self, el: impl IntoElement) -> Self {
        self.leading = Some(el.into_any_element());
        self
    }

    pub fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing = Some(el.into_any_element());
        self
    }

    pub fn pad_x(mut self, pad_x: f32) -> Self {
        self.pad_x = Some(pad_x);
        self
    }
}

impl RenderOnce for SectionHeader {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);

        let title = match self.style {
            SectionStyle::Caption => div()
                .min_w_0()
                .truncate()
                .font_role(Role::Ui)
                .weight(weight::MEDIUM)
                .type_px(s.micro, s.line_micro)
                .text_color(p.ink(3).solid())
                .child(self.label),
            SectionStyle::Structure => div()
                .min_w_0()
                .truncate()
                .font_role(Role::Structure)
                .weight(weight::BOLD)
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(1).solid())
                .child(self.label),
        };

        let mut left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(space::S2));
        if let Some(el) = self.leading {
            left = left.child(div().flex_shrink_0().child(el));
        }
        left = left.child(title);
        if let Some(count) = self.count {
            left = left.child(
                div()
                    .flex_shrink_0()
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.micro, s.line_micro)
                    .text_color(p.ink(3).solid())
                    .child(count),
            );
        }

        let mut row = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(space::S2))
            .child(left);
        if let Some(px_val) = self.pad_x {
            row = row.px(px(px_val));
        }
        if let Some(el) = self.trailing {
            row = row.child(div().flex_shrink_0().child(el));
        }
        row
    }
}

/// Events emitted by [`InlineEdit`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineEditEvent {
    Commit(String),
    Cancel,
}

/// Reusable inline-rename controller wrapping a single-line [`TextField`] with
/// Enter/blur commit and Esc cancel. Pair with [`Self::wrap_outside_blur`] on
/// an enclosing container when sibling widgets stop mouse-down propagation.
pub struct InlineEdit {
    id: SharedString,
    field: Option<Entity<TextField>>,
    _sub: Option<Subscription>,
}

impl EventEmitter<InlineEditEvent> for InlineEdit {}

impl InlineEdit {
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            field: None,
            _sub: None,
        }
    }

    pub fn is_editing(&self) -> bool {
        self.field.is_some()
    }

    pub fn field(&self) -> Option<&Entity<TextField>> {
        self.field.as_ref()
    }

    pub fn start(
        &mut self,
        initial: impl Into<String>,
        placeholder: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = initial.into();
        let field_id = self.id.clone();
        let field = cx.new(|cx| {
            let mut f = TextField::new(field_id, window, cx)
                .small()
                .with_text(initial);
            if let Some(ph) = placeholder {
                f = f.placeholder(ph);
            }
            f
        });
        let sub = cx.subscribe_in(&field, window, |this, field, ev, _, cx| match ev {
            FieldEvent::Submitted(_) | FieldEvent::Blurred => {
                if this.field.is_none() {
                    return;
                }
                let text = field.read(cx).text().to_owned();
                this.field = None;
                this._sub = None;
                cx.emit(InlineEditEvent::Commit(text));
                cx.notify();
            }
            FieldEvent::Cancelled => {
                if this.field.is_none() {
                    return;
                }
                this.field = None;
                this._sub = None;
                cx.emit(InlineEditEvent::Cancel);
                cx.notify();
            }
            FieldEvent::Changed(_) => {}
        });
        field.update(cx, |f, cx| f.select_all_text(cx));
        let handle = field.focus_handle(cx);
        window.focus(&handle, cx);
        self.field = Some(field);
        self._sub = Some(sub);
        cx.notify();
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.field.take().is_some() {
            self._sub = None;
            cx.emit(InlineEditEvent::Cancel);
            cx.notify();
        }
    }

    /// Blurs `focus` during GPUI's capture phase on any left mouse-down inside
    /// `el`. Clicks inside the active `TextField` re-focus it in bubble phase,
    /// while clicks on sibling widgets that call `stop_propagation` commit the
    /// rename cleanly. The further presses of a double click are no new press
    /// outside: what the first one opened keeps the keyboard.
    pub fn wrap_outside_blur<E: InteractiveElement>(el: E, focus: Option<FocusHandle>) -> E {
        let Some(focus) = focus else {
            return el;
        };
        el.capture_any_mouse_down(move |ev: &MouseDownEvent, window, cx| {
            if ev.button == MouseButton::Left && ev.click_count < 2 && focus.is_focused(window) {
                window.blur(cx);
                cx.refresh_windows();
            }
        })
    }

    /// Standard clickable display pill for an inline-editable title.
    pub fn display_trigger(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        theme: &Theme,
        role: Role,
        bold: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let (p, s) = (theme.palette, theme.scale);
        let wash = p.wash_hover();
        div()
            .id(id.into())
            .min_w_0()
            .truncate()
            .px(px(space::S1))
            .py(px(space::S0))
            .rounded(px(radius::SM))
            .cursor_text()
            .hover(move |st| st.bg(wash))
            .font_role(role)
            .weight(if bold { weight::BOLD } else { weight::REGULAR })
            .type_px(s.secondary, s.line_body)
            .text_color(p.ink(1).solid())
            .child(label.into())
    }
}
