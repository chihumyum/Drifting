//! Right-side temporary editor sheet for filled Review.
//!
//! Review comments do not have a standalone workspace tab or editor; clicking a
//! card or task row in filled Review opens this temporary sheet (Floating or
//! Docked beside the reflowing grid) for viewing context, editing the comment
//! body, resolving, handing to Agent, or deleting.

use std::rc::Rc;

use dr_editor::decor::Original;
use dr_i18n::keys;
use dr_ui::Theme;
use dr_ui::components::{
    Button, OnSheetResize, REVIEW_SHEET_MIN_WIDTH, SheetPlacement, SheetResizeDrag,
    docked_sheet_wrap, floating_sheet_area, sheet_placement, side_sheet_frame, side_sheet_header,
};
use dr_ui::fonts::{Role, weight};
use dr_ui::input::TextField;
use dr_ui::linked::LinkedArea;
use dr_ui::sand::{self, Icon, KindMark};
use dr_ui::style::DrStyled;
use dr_ui::tokens::{Rgb, radius, surface};
use gpui::{
    AnyElement, ClickEvent, Context, DragMoveEvent, ElementId, Entity, InteractiveElement,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Window, div, prelude::FluentBuilder, px,
};

use crate::panel::{ReviewView, Source};

pub(crate) struct SheetDraft {
    pub(crate) id: String,
    pub(crate) area: Option<Entity<LinkedArea>>,
    pub(crate) original_text: String,
    pub(crate) dirty: bool,
    pub(crate) saving: bool,
    pub(crate) agent_note: Entity<TextField>,
    pub(crate) show_snapshots: bool,
    pub(crate) _subs: Vec<Subscription>,
}

/// Formats a Unix timestamp (seconds, or ms defensively) as `YYYY-MM-DD HH:MM` UTC.
pub(crate) fn format_timestamp(raw: i64) -> String {
    let secs = if raw.abs() > 10_000_000_000 {
        raw / 1000
    } else {
        raw
    };
    let days = secs.div_euclid(86_400);
    let day_secs = secs.rem_euclid(86_400);
    let hour = day_secs / 3_600;
    let minute = (day_secs % 3_600) / 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01 -> Y/M/D).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

struct SheetContext<'a> {
    item: &'a dr_workspace::dto::CommentInfo,
    source: Source,
    mark_color: Option<Rgb>,
    is_task: bool,
    is_marker: bool,
    done: bool,
    writing: bool,
    target_missing: bool,
    can_jump: bool,
    quote_text: Option<String>,
    snapshots: Vec<dr_model::shared::BlockSnapshot>,
    original: Option<Original>,
    draft: Option<&'a SheetDraft>,
}

impl ReviewView {
    pub(crate) fn render_side_sheet(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<(f32, AnyElement, OnSheetResize)>, Option<AnyElement>) {
        if !self.is_filled {
            return (None, None);
        }
        let Some(cid) = self.sheet_id.clone() else {
            return (None, None);
        };
        let Some(item) = self.items.iter().find(|i| i.id == cid).cloned() else {
            return (None, None);
        };
        let docked = sheet_placement(cx) == SheetPlacement::Docked;
        let frame = self.build_sheet_frame(&item, docked, window, cx);
        if docked {
            let resize_view = cx.entity();
            let on_drag: OnSheetResize =
                Rc::new(move |event: &DragMoveEvent<SheetResizeDrag>, _, cx| {
                    resize_view.update(cx, |this, cx| this.resize_sheet(event, cx));
                });
            (
                Some((self.sheet_width_ratio, docked_sheet_wrap(frame), on_drag)),
                None,
            )
        } else {
            let floating = floating_sheet_area(
                cx.listener(|this, event: &DragMoveEvent<SheetResizeDrag>, _, cx| {
                    this.resize_sheet(event, cx);
                }),
                frame,
            );
            (None, Some(floating))
        }
    }

    fn sheet_context<'a>(&'a self, item: &'a dr_workspace::dto::CommentInfo) -> SheetContext<'a> {
        let cid = &item.id;
        let is_task = item.origin == "task";
        let is_marker = item.origin == "marker";
        let v3_item = self.v3.as_ref().and_then(|st| st.snapshot.item(cid));
        let source = self.source_of_id(cid, item.quote.as_deref());
        let mark_color = v3_item.and_then(|vi| {
            let target = match &vi.place {
                crate::v3::Place::On(t) => Some(t),
                _ => vi.target.as_ref(),
            }?;
            self.v3
                .as_ref()
                .and_then(|st| st.mark_colors.as_ref())
                .and_then(|f| f(target))
        });
        let target_missing =
            v3_item.is_some_and(|i| i.target_missing && i.place != crate::v3::Place::Gone);
        let can_jump = v3_item
            .map(|i| matches!(i.place, crate::v3::Place::On(_)) && i.target.is_some())
            .unwrap_or(item.target.is_some() && !item.unlocated);
        let snapshots = v3_item
            .map(|i| i.comment.snapshots.clone())
            .unwrap_or_default();
        let original = (!is_marker)
            .then(|| self.original_of(cid).cloned())
            .flatten();
        let quote_text = (!is_marker)
            .then(|| {
                source
                    .quote
                    .as_deref()
                    .map(str::trim)
                    .filter(|q| !q.is_empty())
                    .map(str::to_owned)
            })
            .flatten();
        SheetContext {
            item,
            source,
            mark_color,
            is_task,
            is_marker,
            done: item.status == "resolved",
            writing: self.writing.contains(cid),
            target_missing,
            can_jump,
            quote_text,
            snapshots,
            original,
            draft: self.sheet_draft.as_ref().filter(|d| d.id == *cid),
        }
    }

    fn build_sheet_frame(
        &self,
        item: &dr_workspace::dto::CommentInfo,
        docked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let rail = theme.density.rail();
        let ctx = self.sheet_context(item);
        let header = self.sheet_header(&ctx, docked, &theme, window, cx);
        let entity = cx.entity();

        let body = div()
            .id(ElementId::Name(format!("{}-sheet-scroll", self.id).into()))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(rail.pad_x))
            .py(px(rail.pad_y))
            .flex()
            .flex_col()
            .gap(px(rail.section_gap))
            .child(self.sheet_context_section(&ctx, &entity, &theme))
            .children(self.sheet_quote_section(&ctx, &entity, &theme))
            .child(self.sheet_body_section(&ctx, &entity, &theme, cx))
            .child(self.sheet_actions_section(&ctx, &entity, &theme))
            .child(self.sheet_footer_section(&ctx, &theme))
            .into_any_element();

        side_sheet_frame(
            ElementId::Name(format!("{}-sheet", self.id).into()),
            docked,
            self.sheet_width_ratio,
            REVIEW_SHEET_MIN_WIDTH,
            self.i18n
                .t(keys::super_element::isles::island::RESIZE)
                .to_owned()
                .into(),
            header,
            body,
            window,
            cx,
        )
    }

    fn sheet_header(
        &self,
        ctx: &SheetContext<'_>,
        docked: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let (dock_label, dock_icon) = if docked {
            (
                SharedString::from(self.i18n.t(keys::v3_shell::SHEET_FLOAT).to_owned()),
                Icon::WindowRestore,
            )
        } else {
            (
                SharedString::from(self.i18n.t(keys::v3_shell::SHEET_DOCK).to_owned()),
                Icon::Split,
            )
        };
        let leading = div()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .when_some(ctx.source.mark, |el, kind| {
                let km = KindMark::new("se-sheet-head-mark", kind).scale(13.0 / 14.0);
                el.child(match ctx.mark_color {
                    Some(c) => km.color(c),
                    None => km.color(p.ink(2)),
                })
            })
            .child(
                div()
                    .min_w_0()
                    .flex_shrink_1()
                    .truncate()
                    .font_role(Role::Structure)
                    .type_px(s.secondary, s.line_caption)
                    .weight(weight::BOLD)
                    .text_color(p.ink(1).solid())
                    .child(ctx.source.title.clone()),
            )
            .when_some(self.origin_word(ctx.item), |el, word| {
                el.child(
                    div()
                        .flex_none()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded_full()
                        .bg(p.comment.alpha(0.12))
                        .font_role(Role::Index)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.comment.solid())
                        .child(word),
                )
            })
            .into_any_element();

        let head_actions = vec![
            div()
                .debug_selector(|| "se-sheet-dock".into())
                .child(
                    Button::new("se-sheet-dock", dock_label)
                        .text()
                        .small()
                        .icon(dock_icon)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_sheet_placement(cx);
                        })),
                )
                .into_any_element(),
            Button::new(
                "se-sheet-close",
                self.i18n
                    .t(keys::super_element::isles::detail::CLOSE)
                    .to_owned(),
            )
            .text()
            .small()
            .icon(Icon::Close)
            .on_click(cx.listener(|this, _, _, cx| {
                this.dismiss_sheet(cx);
            }))
            .into_any_element(),
        ];
        side_sheet_header(leading, head_actions, window, cx)
    }

    fn sheet_context_section(
        &self,
        ctx: &SheetContext<'_>,
        entity: &Entity<Self>,
        theme: &Theme,
    ) -> impl IntoElement {
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let cid = &ctx.item.id;
        let strike_where = ctx.target_missing && ctx.quote_text.is_none();
        let mut context_actions: Vec<AnyElement> = Vec::new();
        if ctx.can_jump {
            let (e_jump, cid_jump) = (entity.clone(), cid.clone());
            context_actions.push(
                Button::new(
                    "review-sheet-jump",
                    self.i18n.t(keys::v3_review::JUMP_TO_PLACE).to_owned(),
                )
                .text()
                .small()
                .icon(Icon::ArrowForward)
                .on_click(move |_, window, cx| {
                    e_jump.update(cx, |this, cx| this.jump(&cid_jump, window, cx));
                })
                .into_any_element(),
            );
        }
        if !ctx.is_task {
            let (e_ret, cid_ret) = (entity.clone(), cid.clone());
            context_actions.push(
                Button::new(
                    "review-sheet-retarget",
                    self.i18n.t(keys::v3_review::RETARGET).to_owned(),
                )
                .text()
                .small()
                .icon(Icon::KnotLinks)
                .disabled(ctx.writing)
                .on_click(move |_, _, cx| {
                    e_ret.update(cx, |this, cx| {
                        this.retarget_for = Some(cid_ret.clone());
                        cx.notify();
                    });
                })
                .into_any_element(),
            );
            if ctx.item.target.is_some() {
                let (e_unb, cid_unb) = (entity.clone(), cid.clone());
                context_actions.push(
                    Button::new(
                        "review-sheet-unbind",
                        self.i18n.t(keys::v3_review::UNBIND_TARGET).to_owned(),
                    )
                    .text()
                    .small()
                    .icon(Icon::Close)
                    .disabled(ctx.writing)
                    .on_click(move |_, _, cx| {
                        e_unb.update(cx, |this, cx| {
                            this.retarget_comment(&cid_unb, None, cx);
                        });
                    })
                    .into_any_element(),
                );
            }
        }

        div()
            .px(px(rail.card_pad_x))
            .py(px(rail.card_pad_y))
            .rounded(px(radius::SM))
            .bg(p.desk.alpha(0.35))
            .border(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .flex()
            .flex_col()
            .gap(px(rail.item_gap))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_wrap()
                    .gap(px(rail.item_gap))
                    .when_some(ctx.source.mark, |el, kind| {
                        let km = KindMark::new("review-sheet-ctx-mark", kind).scale(12.0 / 14.0);
                        el.child(match ctx.mark_color {
                            Some(c) => km.color(c),
                            None => km.color(p.ink(3)),
                        })
                    })
                    .child(
                        div()
                            .font_role(Role::Structure)
                            .type_px(s.secondary, s.line_body)
                            .weight(weight::BOLD)
                            .text_color(p.ink(1).solid())
                            .child(ctx.source.title.clone()),
                    )
                    .when_some(ctx.source.where_label.clone(), |el, where_lbl| {
                        el.child(
                            div()
                                .font_role(Role::Index)
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.ink(3).solid())
                                .when(strike_where, |d| d.line_through())
                                .child(where_lbl),
                        )
                    }),
            )
            .when(ctx.target_missing, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .font_role(Role::Index)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.danger.solid())
                        .child(sand::icon(Icon::StatusWarning, 12.0, p.danger.solid()))
                        .child(self.i18n.t(keys::v3_review::UNLOCATED).to_owned()),
                )
            })
            .when(!context_actions.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(rail.row_gap))
                        .children(context_actions),
                )
            })
    }

    fn sheet_quote_section(
        &self,
        ctx: &SheetContext<'_>,
        entity: &Entity<Self>,
        theme: &Theme,
    ) -> Option<impl IntoElement> {
        let has_snap_content = !ctx.snapshots.is_empty() || ctx.original.is_some();
        if ctx.is_marker || (ctx.quote_text.is_none() && !has_snap_content) {
            return None;
        }
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let orig_changed = ctx
            .original
            .as_ref()
            .is_some_and(|o| o.changed == Some(true));
        let show_snaps = ctx.draft.is_some_and(|d| d.show_snapshots);
        let toggle_label: SharedString = if orig_changed {
            self.i18n.t(keys::comment_rail::original::CHANGED).into()
        } else {
            self.i18n.t(keys::v3_review::VIEW_ORIGINAL).into()
        };
        let empty_blk = self
            .i18n
            .t(keys::comment_rail::snapshot::EMPTY_BLOCK)
            .to_owned();
        let changed_tag = self
            .i18n
            .t(keys::comment_rail::snapshot::CHANGED)
            .to_owned();
        let (e_toggle, cid_toggle) = (entity.clone(), ctx.item.id.clone());

        Some(
            div()
                .px(px(rail.card_pad_x))
                .py(px(rail.card_pad_y))
                .rounded(px(radius::SM))
                .bg(p.desk.alpha(0.28))
                .border(px(surface::HAIRLINE))
                .border_color(p.hairline())
                .flex()
                .flex_col()
                .gap(px(rail.item_gap))
                .when_some(ctx.quote_text.clone(), |el, q| {
                    el.child(
                        div()
                            .font_role(Role::Prose)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.ink(2).solid())
                            .when(ctx.target_missing, |d| d.line_through())
                            .child(dr_ui::text::wrapped(q)),
                    )
                })
                .when(has_snap_content, |el| {
                    el.child(
                        div()
                            .id("review-sheet-snapshots-toggle")
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .font_role(Role::Index)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.accent.solid())
                            .child(sand::icon(
                                if show_snaps {
                                    Icon::ChevronDown
                                } else {
                                    Icon::ChevronRight
                                },
                                11.0,
                                p.accent.solid(),
                            ))
                            .child(toggle_label)
                            .on_click(move |_: &ClickEvent, _, cx| {
                                e_toggle.update(cx, |this, cx| {
                                    if let Some(d) = &mut this.sheet_draft
                                        && d.id == cid_toggle
                                    {
                                        d.show_snapshots = !d.show_snapshots;
                                        if d.show_snapshots {
                                            this.want_original(&cid_toggle, cx);
                                        }
                                        cx.notify();
                                    }
                                });
                            }),
                    )
                    .when(show_snaps, |el| {
                        let mut col = div().flex().flex_col().gap(px(rail.item_gap));
                        if orig_changed {
                            col = col.child(
                                div()
                                    .font_role(Role::Index)
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.comment.solid())
                                    .child(changed_tag.clone()),
                            );
                        }
                        if ctx.snapshots.is_empty() {
                            if let Some(orig) = &ctx.original {
                                col = col.child(
                                    div()
                                        .p(px(rail.card_pad_y))
                                        .rounded(px(radius::SM))
                                        .bg(p.page.solid())
                                        .border(px(surface::HAIRLINE))
                                        .border_color(p.hairline())
                                        .font_role(Role::Prose)
                                        .type_px(s.secondary, s.line_body)
                                        .text_color(p.ink(2).solid())
                                        .child(dr_ui::text::wrapped(orig.text.clone())),
                                );
                            }
                        } else {
                            for snap in &ctx.snapshots {
                                let txt = if snap.text.trim().is_empty() {
                                    empty_blk.clone()
                                } else {
                                    snap.text.clone()
                                };
                                col = col.child(
                                    div()
                                        .p(px(rail.card_pad_y))
                                        .rounded(px(radius::SM))
                                        .bg(p.page.solid())
                                        .border(px(surface::HAIRLINE))
                                        .border_color(p.hairline())
                                        .font_role(Role::Prose)
                                        .type_px(s.secondary, s.line_body)
                                        .text_color(p.ink(2).solid())
                                        .child(dr_ui::text::wrapped(txt)),
                                );
                            }
                        }
                        el.child(col)
                    })
                }),
        )
    }

    fn sheet_body_section(
        &self,
        ctx: &SheetContext<'_>,
        entity: &Entity<Self>,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let cid = &ctx.item.id;
        if ctx.is_task {
            let text: SharedString = if ctx.item.body.text.trim().is_empty() {
                self.i18n.t(keys::comment_rail::card::EMPTY_COMMENT).into()
            } else {
                ctx.item.body.text.clone().into()
            };
            return div()
                .flex()
                .flex_col()
                .gap(px(rail.item_gap))
                .child(
                    div()
                        .debug_selector(|| "review-sheet-task-body".into())
                        .px(px(rail.card_pad_x))
                        .py(px(rail.card_pad_y))
                        .rounded(px(radius::SM))
                        .bg(p.desk.alpha(0.28))
                        .border(px(surface::HAIRLINE))
                        .border_color(p.hairline())
                        .font_role(Role::Ui)
                        .type_px(s.secondary, s.line_body)
                        .text_color(if ctx.done { p.ink(3) } else { p.ink(1) }.solid())
                        .when(ctx.done, |d| d.line_through())
                        .child(self.linked_body(
                            ctx.item,
                            ElementId::Name(format!("{}-sheet-task-body-{cid}", self.id).into()),
                            text,
                        )),
                )
                .child(
                    div()
                        .debug_selector(|| "review-sheet-task-note".into())
                        .font_role(Role::Index)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.muted().solid())
                        .child(self.i18n.t(keys::v3_review::TASK_EDIT_IN_PROSE).to_owned()),
                );
        }

        let Some(area) = ctx.draft.and_then(|d| d.area.clone()) else {
            return div();
        };
        let dirty = ctx.draft.is_some_and(|d| d.dirty);
        let saving = ctx.draft.is_some_and(|d| d.saving) || ctx.writing;
        let text_empty = area.read(cx).text().trim().is_empty();
        let has_error = self.write_errors.contains_key(cid);
        let (e_save, e_revert) = (entity.clone(), entity.clone());

        div()
            .flex()
            .flex_col()
            .gap(px(rail.item_gap))
            .child(
                div()
                    .debug_selector(|| "review-sheet-editor".into())
                    .w_full()
                    .min_h(px(104.0))
                    .px(px(rail.card_pad_x))
                    .py(px(rail.card_pad_y))
                    .rounded(px(radius::SM))
                    .bg(p.page.solid())
                    .border(px(surface::HAIRLINE))
                    .border_color(if has_error {
                        p.danger.alpha(0.6)
                    } else {
                        p.hairline()
                    })
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(1).solid())
                    .child(area),
            )
            .when(has_error, |el| {
                el.child(
                    div()
                        .font_role(Role::Index)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.danger.solid())
                        .child(self.i18n.t(keys::common::SAVE_FAILED).to_owned()),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(rail.item_gap))
                    .child(
                        div()
                            .font_role(Role::Index)
                            .type_px(s.caption, s.line_caption)
                            .text_color(if saving { p.muted() } else { p.comment }.solid())
                            .when(saving, |d| {
                                d.child(self.i18n.t(keys::common::SAVING).to_owned())
                            })
                            .when(!saving && dirty, |d| {
                                d.child(self.i18n.t(keys::template_editor::UNSAVED).to_owned())
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(rail.item_gap))
                            .child(
                                Button::new(
                                    "review-sheet-revert",
                                    self.i18n.t(keys::template_editor::RESTORE).to_owned(),
                                )
                                .text()
                                .small()
                                .disabled(!dirty || saving)
                                .on_click(move |_, window, cx| {
                                    e_revert.update(cx, |this, cx| {
                                        this.revert_sheet_edit(window, cx);
                                    });
                                }),
                            )
                            .child(
                                Button::new(
                                    "review-sheet-save",
                                    self.i18n.t(keys::common::SAVE).to_owned(),
                                )
                                .primary()
                                .small()
                                .disabled(!dirty || saving || text_empty)
                                .on_click(move |_, _, cx| {
                                    e_save.update(cx, |this, cx| this.save_sheet_edit(cx));
                                }),
                            ),
                    ),
            )
    }

    fn sheet_actions_section(
        &self,
        ctx: &SheetContext<'_>,
        entity: &Entity<Self>,
        theme: &Theme,
    ) -> impl IntoElement {
        let rail = theme.density.rail();
        let cid = &ctx.item.id;
        let done = ctx.done;
        let status_label = self
            .i18n
            .t(if done {
                keys::comment_rail::actions::REOPEN
            } else {
                keys::comment_rail::actions::RESOLVE
            })
            .to_owned();
        let (e_resolve, cid_resolve) = (entity.clone(), cid.clone());
        let mut action_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(rail.item_gap))
            .child(
                Button::new("review-sheet-resolve", status_label)
                    .small()
                    .icon(if done { Icon::Rotate } else { Icon::Check })
                    .disabled(ctx.writing)
                    .on_click(move |_, _, cx| {
                        e_resolve.update(cx, |this, cx| this.set_done(&cid_resolve, !done, cx));
                    }),
            );
        if ctx.item.agent_conversation.is_some() {
            let (e_conv, cid_conv) = (entity.clone(), cid.clone());
            action_row = action_row.child(
                Button::new(
                    "review-sheet-open-conv",
                    self.i18n.t(keys::v3_review::OPEN_CONVERSATION).to_owned(),
                )
                .text()
                .small()
                .icon(Icon::ArrowOut)
                .on_click(move |_, window, cx| {
                    e_conv.update(cx, |this, cx| {
                        this.open_agent_conversation(&cid_conv, window, cx)
                    });
                }),
            );
        }
        action_row = action_row.child(div().flex_1());
        if !ctx.is_task {
            let (e_del, cid_del) = (entity.clone(), cid.clone());
            action_row = action_row.child(
                Button::new(
                    "review-sheet-delete",
                    self.i18n.t(keys::common::DELETE).to_owned(),
                )
                .text()
                .danger()
                .small()
                .icon(Icon::Trash)
                .disabled(ctx.writing)
                .on_click(move |_, _, cx| {
                    e_del.update(cx, |this, cx| this.delete(&cid_del, cx));
                }),
            );
        }

        let agent_row = ctx.draft.map(|d| {
            let note_field = d.agent_note.clone();
            let note_send = note_field.clone();
            let (e_hand, cid_hand) = (entity.clone(), cid.clone());
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(rail.item_gap))
                .child(div().flex_1().min_w_0().child(note_field))
                .child(
                    Button::new(
                        "review-sheet-hand-agent",
                        self.i18n.t(keys::v3_review::HAND_TO_AGENT).to_owned(),
                    )
                    .small()
                    .icon(Icon::Shikigami)
                    .on_click(move |_, _, cx| {
                        let extra = note_send.read(cx).text();
                        note_send.update(cx, |f, cx| f.set_text("", cx));
                        e_hand.update(cx, |this, cx| this.hand_to_agent(&cid_hand, extra, cx));
                    }),
                )
        });

        div()
            .flex()
            .flex_col()
            .gap(px(rail.card_gap))
            .child(action_row)
            .children(agent_row)
    }

    fn sheet_footer_section(&self, ctx: &SheetContext<'_>, theme: &Theme) -> impl IntoElement {
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let item = ctx.item;
        let status_text = self
            .i18n
            .t(if ctx.done {
                keys::v3_review::STATUS_RESOLVED
            } else {
                keys::v3_review::STATUS_OPEN
            })
            .to_owned();
        let author_extra = (item.origin != "reader")
            .then(|| {
                item.author_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(str::to_owned)
            })
            .flatten();
        let created_str = item.created_at.map(format_timestamp);
        let updated_str = item
            .updated_at
            .filter(|u| item.created_at.is_none_or(|c| (*u - c).abs() >= 60))
            .map(format_timestamp);

        let mut meta_parts: Vec<SharedString> =
            vec![self.sheet_origin_label(item), status_text.into()];
        if let Some(author) = author_extra {
            meta_parts.push(author.into());
        }
        if let Some(created) = created_str {
            meta_parts.push(created.into());
        }
        if let Some(updated) = updated_str {
            meta_parts.push(updated.into());
        }

        div()
            .pt(px(rail.item_gap))
            .border_t(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(rail.item_gap))
            .children(meta_parts.into_iter().enumerate().map(|(ix, part)| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(rail.item_gap))
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.muted().solid())
                    .when(ix > 0, |d| d.child("·"))
                    .child(part)
            }))
    }

    fn sheet_origin_label(&self, item: &dr_workspace::dto::CommentInfo) -> SharedString {
        self.origin_word(item).unwrap_or_else(|| {
            self.i18n
                .t(keys::v3_review::ORIGIN_MANUAL)
                .to_owned()
                .into()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::format_timestamp;

    #[test]
    fn formats_unix_seconds_and_millis() {
        assert_eq!(format_timestamp(0), "1970-01-01 00:00");
        assert_eq!(format_timestamp(1_700_000_000), "2023-11-14 22:13");
        assert_eq!(format_timestamp(1_700_000_000_000), "2023-11-14 22:13");
    }
}
