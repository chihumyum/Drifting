//! The card and the sheet. Both take the pointer (`occlude`): hover, clicks
//! and the scroll wheel over them stay with them and never reach the canvas
//! below. Text keeps the sizes the islands' card always had.

use dr_i18n::keys::relation_graph as k_relation;
use dr_i18n::keys::super_element::isles::detail as k_detail;
use dr_i18n::keys::super_element::isles::island as k_island;
use dr_i18n::keys::v3_shell as k_shell;
use dr_shell::strings::{t, tf};
use dr_ui::Theme;
use dr_ui::components::Button;
use dr_ui::sand::{self, Icon, KindMark};
use dr_ui::tokens::radius;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, DragMoveEvent, ElementId, Entity,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px, relative,
};

use crate::{EntryPeek, Facts, PeekEvent, PeekMode, SheetPlacement};

/// Lays out a filled canvas's `main` area together with its optional
/// [`EntryPeek`]: floating over the right edge in [`SheetPlacement::Floating`],
/// or side by side with a draggable split edge in [`SheetPlacement::Docked`]
/// (2026-12-09).
pub fn with_sheet(main: AnyElement, peek: Option<Entity<EntryPeek>>, cx: &App) -> AnyElement {
    let docked = peek
        .as_ref()
        .filter(|p| p.read(cx).is_docked())
        .map(|p| (p.clone(), p.read(cx).width_ratio()));
    if let Some((peek, ratio)) = docked {
        let resize_peek = peek.clone();
        div()
            .id("peek-split-row")
            .debug_selector(|| "peek-split-row".into())
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_row()
            .on_drag_move(move |event: &DragMoveEvent<SheetResizeDrag>, _, cx| {
                resize_peek.update(cx, |p, cx| p.resize_from_container(event, cx));
            })
            .child(
                div()
                    .debug_selector(|| "peek-split-main".into())
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .overflow_hidden()
                    .child(main),
            )
            .child(
                div()
                    .flex_none()
                    .h_full()
                    .w(relative(ratio))
                    .min_w(px(280.0))
                    .child(peek),
            )
            .into_any_element()
    } else {
        div()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .child(main)
            .children(peek)
            .into_any_element()
    }
}

/// Dragging the sheet's left edge.
#[derive(Clone, Copy)]
pub struct SheetResizeDrag;

impl Render for SheetResizeDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().w(px(1.0)).h(px(1.0))
    }
}

impl Render for EntryPeek {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(facts) = self.facts.clone() else {
            return div().into_any_element();
        };
        match self.mode {
            PeekMode::Peek if facts.card => self.card(&facts, window, cx),
            PeekMode::Peek => div().into_any_element(),
            PeekMode::Sheet if self.placement == SheetPlacement::Docked => div()
                .id("peek-sheet-docked")
                .debug_selector(|| "peek-sheet-docked".into())
                .size_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_row()
                .child(self.sheet(&facts, true, window, cx))
                .into_any_element(),
            // The floating sheet sits at the area's right, 12 in from its
            // edges. Its width is its share of the area, never under
            // `SHEET_MIN_WIDTH`, and that floor gives way where the area is
            // too narrow for it and `SHEET_ROOM_LEFT` beside it.
            PeekMode::Sheet => div()
                .id("peek-sheet-area")
                .absolute()
                .inset_0()
                .flex()
                .flex_row()
                .justify_end()
                .py(px(12.0))
                .on_drag_move(
                    cx.listener(|this, event: &DragMoveEvent<SheetResizeDrag>, _, cx| {
                        this.resize_from_container(event, cx);
                    }),
                )
                .child(self.sheet(&facts, false, window, cx))
                .into_any_element(),
        }
    }
}

impl EntryPeek {
    fn card(&self, facts: &Facts, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = Theme::of(window, cx).palette;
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
                            "se-peek-relation-{}-{}-{}",
                            relation.relation,
                            relation.other,
                            relation.direction.glyph()
                        )
                        .into(),
                    ))
                    .w_full()
                    .px(px(6.0))
                    .py(px(3.0))
                    .rounded(px(radius::SM))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.ink(4).alpha(0.12)))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .text_size(px(11.5))
                    .text_color(p.ink(1).solid())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(PeekEvent::Pick(target.clone()));
                    }))
                    .child(SharedString::from(relation.name.clone()))
                    .child(relation.direction.glyph())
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
                    .hover(|s| s.bg(p.ink(4).alpha(0.12)))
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
                                    .text_size(px(11.5))
                                    .text_color(p.ink(1).solid())
                                    .child(SharedString::from(peer.name.clone())),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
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

        div()
            .id("se-island-peek")
            .debug_selector(|| "peek-card".into())
            .absolute()
            .top(px(16.0))
            .right(px(16.0))
            .w(px(crate::CARD_WIDTH))
            .p(px(12.0))
            .rounded(px(radius::MD))
            .bg(p.paper.solid())
            .border_1()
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
                                    .text_size(px(13.5))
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
                                        .text_size(px(11.0))
                                        .text_color(p.ink(2).solid())
                                        .child(SharedString::from(home)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .debug_selector(|| "peek-mentions".into())
                            .flex_none()
                            .text_size(px(11.0))
                            .text_color(p.ink(3).solid())
                            .child(mentions_label),
                    ),
            )
            .when(!facts.summary.trim().is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.ink(2).solid())
                        .child(SharedString::from(facts.summary.clone())),
                )
            })
            .when(!relation_rows.is_empty(), |d| {
                d.child(
                    div()
                        .pt(px(6.0))
                        .border_t_1()
                        .border_color(p.hairline())
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(p.ink(3).solid())
                                .child(t(cx, k_relation::RELATIONS)),
                        )
                        .child(
                            div()
                                .id("se-peek-relations")
                                .debug_selector(|| "se-peek-relations".into())
                                .max_h(px(180.0))
                                .overflow_y_scroll()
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
                        .border_t_1()
                        .border_color(p.hairline())
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(p.ink(3).solid())
                                .child(t(cx, k_detail::COMPANIONS)),
                        )
                        .children(companion_rows),
                )
            })
            .child(
                div()
                    .pt(px(6.0))
                    .border_t_1()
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
            )
            .into_any_element()
    }

    fn sheet(
        &self,
        facts: &Facts,
        docked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Theme::of(window, cx).palette;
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
        let (dock_label, dock_icon) = if docked {
            (t(cx, k_shell::SHEET_FLOAT), Icon::WindowRestore)
        } else {
            (t(cx, k_shell::SHEET_DOCK), Icon::Split)
        };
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
                    .border_1()
                    .border_color(c.alpha(0.28))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.ink(4).alpha(0.12)))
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
                            .text_size(px(11.0))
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

        div()
            .id("se-island-sheet")
            .debug_selector(|| "peek-sheet".into())
            .h_full()
            .when(docked, |el| {
                el.w_full()
                    .min_w_0()
                    .bg(p.paper.solid())
                    .border_l_1()
                    .border_color(p.hairline())
            })
            .when(!docked, |el| {
                el.flex_basis(px(crate::SHEET_MIN_WIDTH))
                    .flex_shrink_1()
                    .min_w(relative(self.width_ratio))
                    .ml(px(crate::SHEET_ROOM_LEFT))
                    .mr(px(12.0))
                    .rounded(px(radius::MD))
                    .bg(p.paper.solid())
                    .border_1()
                    .border_color(p.hairline())
            })
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_row()
            .overflow_hidden()
            .child(
                div()
                    .id("se-sheet-resize-handle")
                    .role(gpui::Role::Button)
                    .aria_label(t(cx, k_island::RESIZE))
                    .w(px(6.0))
                    .h_full()
                    .cursor_col_resize()
                    .hover(|s| s.bg(p.rule.alpha(0.32)))
                    .on_drag(SheetResizeDrag, |drag, _, _, cx| cx.new(|_| *drag)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(8.0))
                            .border_b_1()
                            .border_color(p.hairline())
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            // The mark and the name, then the buttons. The
                            // name gives way when it must; the buttons stay
                            // whole and inside (r1206: 「返回卡片」 was cut
                            // off in the relation graph's sheet). No
                            // category here: the page right below shows the
                            // name large with its category under it.
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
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
                                            .text_size(px(13.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(p.ink(1).solid())
                                            .child(SharedString::from(facts.name.clone())),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .children(actions)
                                    .child(
                                        div().debug_selector(|| "se-sheet-dock".into()).child(
                                            Button::new("se-sheet-dock", dock_label)
                                                .text()
                                                .small()
                                                .icon(dock_icon)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.toggle_placement(cx)
                                                })),
                                        ),
                                    )
                                    .child(
                                        Button::new(
                                            "se-sheet-open-tab",
                                            t(cx, k_island::OPEN_IN_TAB),
                                        )
                                        .text()
                                        .small()
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.open_in_tab(cx)),
                                        ),
                                    )
                                    .when(!self.direct_sheet, |el| {
                                        el.child(
                                            Button::new(
                                                "se-sheet-collapse",
                                                t(cx, k_island::COLLAPSE),
                                            )
                                            .text()
                                            .small()
                                            .on_click(
                                                cx.listener(|this, _, _, cx| this.collapse(cx)),
                                            ),
                                        )
                                    })
                                    .child(
                                        Button::new("se-sheet-close", t(cx, k_detail::CLOSE))
                                            .text()
                                            .small()
                                            .icon(Icon::Close)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.close_by_author(cx)
                                            })),
                                    ),
                            ),
                    )
                    .when(!chips.is_empty(), |col| {
                        col.child(
                            div()
                                .px(px(12.0))
                                .py(px(6.0))
                                .border_b_1()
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
                            .id("se-sheet-editor-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(editor),
                    ),
            )
            .into_any_element()
    }
}
