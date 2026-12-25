//! The card and the sheet. Both take the pointer (`occlude`): hover, clicks
//! and the scroll wheel over them stay with them and never reach the canvas
//! below. Text keeps the sizes the islands' card always had.

use std::rc::Rc;

use dr_i18n::keys::relation_graph as k_relation;
use dr_i18n::keys::super_element::isles::detail as k_detail;
use dr_i18n::keys::super_element::isles::island as k_island;
use dr_model::id::EntryId;
use dr_shell::nav::Target;
use dr_shell::pages::{CardRows, PageMenuHost};
use dr_shell::strings::{t, tf};
use dr_ui::Theme;
use dr_ui::components::{
    Button, SideSheet, paper, scroll_y, side_sheet_frame, side_sheet_header, side_sheet_page,
    with_side_sheet,
};
use dr_ui::fonts::{Role, weight};
use dr_ui::sand::{self, Icon, KindMark};
use dr_ui::style::DrStyled;
use dr_ui::tokens::{radius, surface};
use dr_ui::touch;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, DragMoveEvent, ElementId, Entity, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
    div, px,
};

use crate::{EntryPeek, Facts, PeekEvent, PeekMode, SHEET_MIN_WIDTH, SheetResizeDrag};

/// Lays out a filled canvas's `main` area with its optional [`EntryPeek`]:
/// the sheet beside it with a draggable edge between them, the small card
/// over its top right corner.
pub fn with_sheet(main: AnyElement, peek: Option<Entity<EntryPeek>>, cx: &App) -> AnyElement {
    let Some(peek) = peek else {
        return with_side_sheet(main, None);
    };
    if !peek.read(cx).is_beside() {
        let main = div().relative().size_full().child(main).child(peek);
        return with_side_sheet(main.into_any_element(), None);
    }
    let ratio = peek.read(cx).width_ratio();
    let resize_peek = peek.clone();
    let sheet = SideSheet {
        ratio,
        floor: SHEET_MIN_WIDTH,
        sheet: peek.into_any_element(),
        on_drag: Rc::new(move |event: &DragMoveEvent<SheetResizeDrag>, _, cx| {
            resize_peek.update(cx, |p, cx| p.resize_from_container(event, cx));
        }),
    };
    with_side_sheet(main, Some(sheet))
}

impl Render for EntryPeek {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(facts) = self.facts.clone() else {
            return div().into_any_element();
        };
        if self.at_foot(cx) {
            return self.foot_card(&facts, window, cx);
        }
        match self.mode {
            PeekMode::Peek if facts.card => self.card(&facts, window, cx),
            PeekMode::Peek => div().into_any_element(),
            PeekMode::Sheet => self.sheet(&facts, window, cx),
        }
    }
}

impl EntryPeek {
    /// On a phone: the entry's own card, across the window's foot. A row
    /// that does something takes the card away with it.
    fn foot_card(&self, facts: &Facts, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (Some(host), Ok(id)) = (self.host.as_ref(), facts.id.parse::<EntryId>()) else {
            return div().into_any_element();
        };
        let host = PageMenuHost {
            workspace: host.workspace.clone(),
            library: Some(host.library.clone()),
            book_id: host.book_id.clone(),
            book: host.book.clone(),
        };
        let rows = dr_shell::v3::card::body(
            &format!("peek-foot-{}", facts.id),
            &Target::Entry { id, module: None },
            &host,
            &CardRows::default(),
            window,
            cx,
        );
        let done = cx.weak_entity();
        let close = move |_: &mut Window, cx: &mut App| {
            let _ = done.update(cx, |peek, cx| peek.close_by_author(cx));
        };
        let after = close.clone();
        let content = div()
            .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                window.defer(cx, after.clone());
            })
            .child(rows);
        touch::sheet("peek-foot", content, Rc::new(close), window, cx)
    }

    fn card(&self, facts: &Facts, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let color = facts.color.unwrap_or_else(|| p.ink(2));
        let mentions_label = tf(cx, k_island::MENTIONS, &[("count", &facts.mentions)]);

        let relation_rows: Vec<AnyElement> = facts
            .relations
            .iter()
            .map(|relation| {
                let target = relation.other.clone();
                div()
                    .id(ElementId::Name(
                        format!(
                            "se-peek-relation-{}-{}-{:?}",
                            relation.relation, relation.other, relation.direction
                        )
                        .into(),
                    ))
                    .w_full()
                    .px(px(6.0))
                    .py(px(3.0))
                    .rounded(px(radius::SM))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.wash_hover()))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .type_px(s.label, s.line_caption)
                    .text_color(p.ink(1).solid())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(PeekEvent::Pick(target.clone()));
                    }))
                    .child(SharedString::from(relation.name.clone()))
                    .child(sand::icon(
                        relation.direction.icon(),
                        12.0,
                        p.ink(3).solid(),
                    ))
                    .child(
                        KindMark::new(
                            ElementId::Name(
                                format!("se-peer-mark-{}-{}", relation.relation, relation.other)
                                    .into(),
                            ),
                            relation.other_mark,
                        )
                        .color(p.ink(2))
                        .scale(11.0 / 14.0),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(SharedString::from(relation.other_name.clone())),
                    )
                    .into_any_element()
            })
            .collect();

        let companion_rows: Vec<AnyElement> = facts
            .companions
            .iter()
            .map(|peer| {
                let target = peer.id.clone();
                let times_label = tf(cx, k_detail::TIMES, &[("count", &peer.count)]);
                div()
                    .id(ElementId::Name(format!("se-companion-{}", peer.id).into()))
                    .w_full()
                    .px(px(6.0))
                    .py(px(3.0))
                    .rounded(px(radius::SM))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.wash_hover()))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(PeekEvent::Pick(target.clone()));
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                KindMark::new(
                                    ElementId::Name(format!("se-comp-mark-{}", peer.id).into()),
                                    peer.mark,
                                )
                                .color(peer.color.unwrap_or_else(|| p.ink(2)))
                                .scale(11.0 / 14.0),
                            )
                            .child(
                                div()
                                    .type_px(s.label, s.line_caption)
                                    .text_color(p.ink(1).solid())
                                    .child(SharedString::from(peer.name.clone())),
                            ),
                    )
                    .child(
                        div()
                            .type_px(s.label, s.line_caption)
                            .text_color(p.ink(3).solid())
                            .child(times_label),
                    )
                    .into_any_element()
            })
            .collect();

        let actions: Vec<AnyElement> = self
            .actions
            .iter()
            .map(|action| {
                let run = action.run.clone();
                let id = facts.id.clone();
                Button::new(ElementId::Name(action.id.clone()), action.label.clone())
                    .text()
                    .small()
                    .when_some(action.icon, |b, icon| b.icon(icon))
                    .on_click(move |_, window, cx| run(&id, window, cx))
                    .into_any_element()
            })
            .collect();

        let card = div()
            .id("se-island-peek")
            .debug_selector(|| "peek-card".into())
            .absolute()
            .top(px(16.0))
            .right(px(16.0))
            .w(px(crate::CARD_WIDTH))
            .p(px(12.0))
            .rounded(px(radius::MD))
            .border(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    // A long name gives way to the count and 「关闭」 beside
                    // it instead of running into them (r1206).
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .min_w_0()
                            .flex_shrink_1()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                KindMark::new("se-peek-el-mark", facts.mark)
                                    .color(color)
                                    .scale(13.0 / 14.0),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "peek-name".into())
                                    .truncate()
                                    .type_px(s.secondary, s.line_caption)
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.ink(1).solid())
                                    .child(SharedString::from(facts.name.clone())),
                            ),
                    )
                    .child(
                        div().flex_none().child(
                            Button::new("se-peek-close", t(cx, k_detail::CLOSE))
                                .text()
                                .small()
                                .icon(Icon::Close)
                                .on_click(cx.listener(|this, _, _, cx| this.close_by_author(cx))),
                        ),
                    ),
            )
            // The count goes on the line under the name, beside where the
            // entry lives, so the name has the whole first row (r1206: a
            // name like 「Charles Darwin」 showed as 「Charles…」).
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .min_w_0()
                            .flex_shrink_1()
                            .items_center()
                            .gap(px(6.0))
                            .when_some(facts.home.clone(), |d, home| {
                                d.child(
                                    KindMark::new("se-peek-cat-mark", sand::Kind::Category)
                                        .color(color)
                                        .scale(10.0 / 14.0),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .type_px(s.label, s.line_caption)
                                        .text_color(p.ink(2).solid())
                                        .child(SharedString::from(home)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .debug_selector(|| "peek-mentions".into())
                            .flex_none()
                            .type_px(s.label, s.line_caption)
                            .text_color(p.ink(3).solid())
                            .child(mentions_label),
                    ),
            )
            .when(!facts.summary.trim().is_empty(), |d| {
                d.child(
                    div()
                        .type_px(s.label, s.line_caption)
                        .text_color(p.ink(2).solid())
                        .child(SharedString::from(facts.summary.clone())),
                )
            })
            .when(!relation_rows.is_empty(), |d| {
                d.child(
                    div()
                        .pt(px(6.0))
                        .border_t(px(surface::HAIRLINE))
                        .border_color(p.hairline())
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .type_px(s.label, s.line_caption)
                                .text_color(p.ink(3).solid())
                                .child(t(cx, k_relation::RELATIONS)),
                        )
                        .child(
                            scroll_y("se-peek-relations")
                                .debug_selector(|| "se-peek-relations".into())
                                .max_h(px(180.0))
                                .flex()
                                .flex_col()
                                .children(relation_rows),
                        ),
                )
            })
            .when(!companion_rows.is_empty(), |d| {
                d.child(
                    div()
                        .pt(px(6.0))
                        .border_t(px(surface::HAIRLINE))
                        .border_color(p.hairline())
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .type_px(s.label, s.line_caption)
                                .text_color(p.ink(3).solid())
                                .child(t(cx, k_detail::COMPANIONS)),
                        )
                        .children(companion_rows),
                )
            })
            .child(
                div()
                    .pt(px(6.0))
                    .border_t(px(surface::HAIRLINE))
                    .border_color(p.hairline())
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(actions)
                    .child(
                        Button::new("se-detail-open-tab", t(cx, k_island::OPEN_IN_TAB))
                            .text()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.open_in_tab(cx))),
                    )
                    .child(
                        Button::new("se-detail-edit", t(cx, k_detail::EDIT))
                            .text()
                            .small()
                            .icon(Icon::Edit)
                            .on_click(cx.listener(|this, _, _, cx| this.grow(cx))),
                    ),
            );
        paper::flat_surface(p.paper, card).into_any_element()
    }

    fn sheet(&self, facts: &Facts, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let color = facts.color.unwrap_or_else(|| p.ink(2));
        let actions: Vec<AnyElement> = self
            .actions
            .iter()
            .map(|action| {
                let run = action.run.clone();
                let id = facts.id.clone();
                Button::new(ElementId::Name(action.id.clone()), action.label.clone())
                    .text()
                    .small()
                    .when_some(action.icon, |b, icon| b.icon(icon))
                    .on_click(move |_, window, cx| run(&id, window, cx))
                    .into_any_element()
            })
            .collect();
        let chips: Vec<AnyElement> = facts
            .switch
            .iter()
            .map(|peer| {
                let c = peer.color.unwrap_or_else(|| p.ink(2));
                let target = peer.id.clone();
                div()
                    .id(ElementId::Name(
                        format!("se-sheet-switch-{}", peer.id).into(),
                    ))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(radius::SM))
                    .border(px(surface::HAIRLINE))
                    .border_color(c.alpha(0.28))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.wash_hover()))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(PeekEvent::Pick(target.clone()));
                    }))
                    .child(
                        KindMark::new(
                            ElementId::Name(format!("se-sheet-sw-m-{}", peer.id).into()),
                            peer.mark,
                        )
                        .color(c)
                        .scale(9.0 / 14.0),
                    )
                    .child(
                        div()
                            .type_px(s.label, s.line_caption)
                            .text_color(p.ink(2).solid())
                            .child(SharedString::from(peer.name.clone())),
                    )
                    .into_any_element()
            })
            .collect();

        let editor = self
            .sheet
            .as_ref()
            .map(|sheet| {
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .child(sheet.page.clone())
                    .into_any_element()
            })
            .unwrap_or_else(|| div().into_any_element());

        let leading = div()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                KindMark::new("se-sheet-head-mark", facts.mark)
                    .color(color)
                    .scale(13.0 / 14.0),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_shrink_1()
                    .truncate()
                    .font_role(Role::Structure)
                    .type_px(s.secondary, s.line_caption)
                    .weight(weight::BOLD)
                    .text_color(p.ink(1).solid())
                    .child(SharedString::from(facts.name.clone())),
            )
            .into_any_element();
        let mut head_actions: Vec<AnyElement> = actions;
        head_actions.push(
            Button::new("se-sheet-open-tab", t(cx, k_island::OPEN_IN_TAB))
                .text()
                .small()
                .on_click(cx.listener(|this, _, _, cx| this.open_in_tab(cx)))
                .into_any_element(),
        );
        if !self.direct_sheet {
            head_actions.push(
                Button::new("se-sheet-collapse", t(cx, k_island::COLLAPSE))
                    .text()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.collapse(cx)))
                    .into_any_element(),
            );
        }
        if !self.in_tab {
            head_actions.push(
                Button::new("se-sheet-close", t(cx, k_detail::CLOSE))
                    .text()
                    .small()
                    .icon(Icon::Close)
                    .on_click(cx.listener(|this, _, _, cx| this.close_by_author(cx)))
                    .into_any_element(),
            );
        }
        let header = side_sheet_header(leading, head_actions, window, cx);
        let body = div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .when(!chips.is_empty(), |col| {
                col.child(
                    div()
                        .px(px(12.0))
                        .py(px(6.0))
                        .border_b(px(surface::HAIRLINE))
                        .border_color(p.hairline())
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(4.0))
                        .children(chips),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(editor),
            )
            .into_any_element();
        if self.in_tab {
            return side_sheet_page("se-island-sheet", header, body, window, cx);
        }
        side_sheet_frame(
            "se-island-sheet",
            t(cx, k_island::RESIZE),
            header,
            body,
            window,
            cx,
        )
    }
}
