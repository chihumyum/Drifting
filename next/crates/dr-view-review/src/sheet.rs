//! Detail view for Review comments (right-side temporary editor sheet in
//! filled Review, and in-place vertically expanded card body in unfilled Review).
//!
//! Review comments do not have a standalone workspace tab or editor; opening a
//! comment shows its context, quoted passage, auto-saving rich body editor
//! (or read-only checklist note), status/retarget/Agent actions, and metadata.

use std::rc::Rc;

use dr_editor::CommentEditor;
use dr_i18n::keys;
use dr_model::id::CommentId;
use dr_model::v3::RichText;
use dr_ui::Theme;
use dr_ui::components::{
    Button, REVIEW_SHEET_MIN_WIDTH, SheetResizeDrag, SideSheet, scroll_y, side_sheet_frame,
    side_sheet_header,
};
use dr_ui::fonts::{Role, weight};
use dr_ui::input::TextField;
use dr_ui::sand::{self, Icon, KindMark};
use dr_ui::style::DrStyled;
use dr_ui::tokens::{Palette, Rgb, radius, surface};
use dr_ui::wheel::SharesWheel as _;
use dr_workspace::RecordPrecondition;
use dr_workspace::dto::CommentInfo;
use gpui::{
    AnyElement, ClickEvent, Context, Div, DragMoveEvent, ElementId, Entity, InteractiveElement,
    IntoElement, MouseButton, ParentElement, SharedString, Stateful, StatefulInteractiveElement,
    Styled, Subscription, Task, Window, canvas, div, prelude::FluentBuilder, px,
};

use crate::panel::{InlineCardMetrics, PAPER_PAD_X, PAPER_PAD_Y, ReviewView, Source, passage};

/// How much of the desk is over the paper behind the words a sheet is about.
const QUOTE_WASH: f32 = 0.28;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SheetSaveError {
    Conflict(String),
    Failed(String),
    /// The comment was deleted elsewhere while it was written in: no write
    /// of it can go through. Its words can be saved as a comment of their
    /// own, under this id.
    Gone(CommentId),
}

impl SheetSaveError {
    pub(crate) fn message(&self) -> &str {
        match self {
            Self::Conflict(msg) | Self::Failed(msg) => msg,
            Self::Gone(_) => "the comment was deleted",
        }
    }
}

pub(crate) struct SheetDraft {
    pub(crate) id: String,
    pub(crate) draft_gen: u64,
    pub(crate) area: Option<Entity<CommentEditor>>,
    pub(crate) acked_rich: RichText,
    pub(crate) in_flight_rich: Option<RichText>,
    pub(crate) desired_rich: RichText,
    pub(crate) dirty: bool,
    pub(crate) base_precondition: Option<RecordPrecondition>,
    pub(crate) base_server_rich: RichText,
    pub(crate) debounce: Option<Task<()>>,
    pub(crate) error: Option<SheetSaveError>,
    /// A save the disk refused is in the open book, and goes to the disk with
    /// the next write there: `acked_rich` is not what the comment will be.
    pub(crate) left_in_book: bool,
    /// The comment as last loaded, kept once a load no longer has it: where
    /// its words go if they are saved as a new comment.
    pub(crate) last: Option<Box<crate::v3::Item>>,
    pub(crate) agent_note: Entity<TextField>,
    pub(crate) _subs: Vec<Subscription>,
}

impl SheetDraft {
    pub(crate) fn has_unsaved_work(&self) -> bool {
        self.dirty || self.in_flight_rich.is_some() || self.error.is_some()
    }

    /// Whether the author has to say what becomes of the words: nothing is
    /// saved by itself until then.
    pub(crate) fn is_held(&self) -> bool {
        matches!(
            self.error,
            Some(SheetSaveError::Conflict(_) | SheetSaveError::Gone(_))
        )
    }
}

/// Formats a Unix timestamp (seconds, or ms defensively) as
/// `YYYY-MM-DD HH:MM` in this computer's time.
pub(crate) fn format_timestamp(raw: i64) -> String {
    timestamp_in(raw, &chrono::Local)
}

fn timestamp_in<Z: chrono::TimeZone>(raw: i64, zone: &Z) -> String
where
    Z::Offset: std::fmt::Display,
{
    let secs = if raw.abs() > 10_000_000_000 {
        raw / 1000
    } else {
        raw
    };
    chrono::DateTime::from_timestamp(secs, 0)
        .map(|at| at.with_timezone(zone).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

struct SheetContext<'a> {
    item: &'a CommentInfo,
    source: Source,
    mark_color: Option<Rgb>,
    is_task: bool,
    done: bool,
    writing: bool,
    interactive: bool,
    target_missing: bool,
    can_jump: bool,
    orig_changed: bool,
    quote_text: Option<String>,
    /// What it is on with the prose around it, where there is any.
    passage: Option<crate::v3::Passage>,
    draft: Option<&'a SheetDraft>,
}

impl ReviewView {
    pub(crate) fn render_side_sheet(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<SideSheet> {
        if !self.is_filled {
            return None;
        }
        let cid = self.sheet_id.clone()?;
        let item = self.items.iter().find(|i| i.id == cid).cloned()?;
        let resize_view = cx.entity();
        Some(SideSheet {
            ratio: self.sheet_width_ratio,
            floor: REVIEW_SHEET_MIN_WIDTH,
            sheet: self.build_sheet_frame(&item, window, cx),
            on_drag: Rc::new(move |event: &DragMoveEvent<SheetResizeDrag>, _, cx| {
                resize_view.update(cx, |this, cx| this.resize_sheet(event, cx));
            }),
        })
    }

    fn sheet_context<'a>(
        &'a self,
        item: &'a CommentInfo,
        interactive: bool,
        cx: &mut Context<Self>,
    ) -> SheetContext<'a> {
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
        let orig_changed = !is_marker && self.original_changed(cid, cx);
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
        let passage = (can_jump && !target_missing && !dr_ui::touch::is_phone(cx))
            .then(|| self.passage_around(cid, cx))
            .flatten();
        SheetContext {
            item,
            source,
            mark_color,
            is_task,
            done: item.status == "resolved",
            writing: self.writing.contains(cid) || !interactive,
            interactive,
            target_missing,
            can_jump,
            orig_changed,
            quote_text,
            passage,
            draft: interactive
                .then(|| self.sheet_draft.as_ref().filter(|d| d.id == *cid))
                .flatten(),
        }
    }

    fn inline_divider(
        base_gap: f32,
        pad: f32,
        progress: f32,
        settled: bool,
        palette: &Palette,
        debug_sel: Option<&'static str>,
    ) -> AnyElement {
        if settled {
            return div()
                .when_some(debug_sel, |d, sel| d.debug_selector(move || sel.into()))
                .w_full()
                .flex_none()
                .pt(px(pad))
                .pb(px(pad))
                .child(
                    div()
                        .w_full()
                        .h(px(surface::HAIRLINE))
                        .bg(palette.hairline()),
                )
                .into_any_element();
        }
        let top_gap = (base_gap + (pad - base_gap) * progress).max(0.0);
        let lower_h = ((surface::HAIRLINE + pad) * progress).max(0.0);
        div()
            .when_some(debug_sel, |d, sel| d.debug_selector(move || sel.into()))
            .w_full()
            .flex_none()
            .pt(px(top_gap))
            .child(
                div()
                    .w_full()
                    .overflow_hidden()
                    .h(px(lower_h))
                    .opacity(progress)
                    .child(
                        div()
                            .w_full()
                            .flex_none()
                            .h(px(surface::HAIRLINE))
                            .bg(palette.hairline()),
                    ),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn animated_inline_slot(
        &self,
        item_id: &str,
        measured_h: Option<f32>,
        progress: f32,
        settled: bool,
        interactive: bool,
        debug_sel: &'static str,
        store: fn(&mut InlineCardMetrics, f32) -> Option<f32>,
        content: impl IntoElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        let probe_view = cx.weak_entity();
        let probe_cid = item_id.to_owned();
        let probe = interactive.then(|| {
            canvas(
                move |bounds, _, cx| {
                    let h = f32::from(bounds.size.height);
                    if h > 0.0
                        && let Some(v) = probe_view.upgrade()
                    {
                        let prev = {
                            let rv = v.read(cx);
                            let mut map = rv.inline_metrics.borrow_mut();
                            store(map.entry(probe_cid.clone()).or_default(), h)
                        };
                        if prev.is_none() && !settled {
                            cx.defer(move |cx| {
                                v.update(cx, |_, cx| cx.notify());
                            });
                        }
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full()
        });
        let inner = div()
            .w_full()
            .flex_none()
            .relative()
            .children(probe)
            .child(content);
        if settled {
            div()
                .debug_selector(move || debug_sel.into())
                .w_full()
                .flex_none()
                .child(inner)
                .into_any_element()
        } else {
            let slot_h = measured_h.map_or(0.0, |h| (h * progress).max(0.0));
            div()
                .debug_selector(move || debug_sel.into())
                .w_full()
                .flex_none()
                .overflow_hidden()
                .h(px(slot_h))
                .opacity(progress)
                .child(inner)
                .into_any_element()
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_inline_expand_body(
        &self,
        item: &CommentInfo,
        closing_rich: Option<&RichText>,
        interactive: bool,
        show_retarget: bool,
        is_editing: bool,
        progress: f32,
        settled: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let pad = rail.card_pad_y;
        let ctx = self.sheet_context(item, interactive, cx);
        let entity = cx.entity();
        let metrics = self
            .inline_metrics
            .borrow()
            .get(&item.id)
            .copied()
            .unwrap_or_default();

        let has_collapsed_upper = ctx.quote_text.is_some() || ctx.target_missing || ctx.can_jump;
        let retarget_actions = if show_retarget {
            self.sheet_retarget_actions(&ctx, true, &entity, theme)
        } else {
            Vec::new()
        };
        let (upper_retarget, floating_retarget) = if has_collapsed_upper {
            (retarget_actions, None)
        } else if !retarget_actions.is_empty() {
            (
                Vec::new(),
                Some(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .opacity(progress)
                        .children(retarget_actions)
                        .into_any_element(),
                ),
            )
        } else {
            (Vec::new(), None)
        };

        let upper_section = has_collapsed_upper.then(|| {
            self.inline_quote_and_context_section(
                &ctx,
                upper_retarget,
                metrics,
                progress,
                settled,
                &entity,
                theme,
                cx,
            )
        });

        let body_section = self.inline_body_section(
            &ctx,
            closing_rich,
            is_editing,
            metrics,
            progress,
            settled,
            &entity,
            theme,
            cx,
        );

        let footer_el = self.sheet_footer_section(&ctx, false, floating_retarget, theme);
        let lower_slot = (ctx.is_task || footer_el.is_some()).then(|| {
            let lower_inner = div()
                .w_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .when(interactive, |d| {
                            d.debug_selector(|| "review-card-divider-bottom".into())
                        })
                        .w_full()
                        .pt(px(pad))
                        .pb(px(pad))
                        .child(div().w_full().h(px(surface::HAIRLINE)).bg(p.hairline())),
                )
                .when(ctx.is_task, |d| {
                    d.child(
                        div()
                            .pb(px(rail.item_gap))
                            .when(interactive, |el| {
                                el.debug_selector(|| "review-sheet-task-note".into())
                            })
                            .font_role(Role::Ui)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.muted().solid())
                            .child(self.i18n.t(keys::v3_review::TASK_EDIT_IN_PROSE).to_owned()),
                    )
                })
                .children(footer_el);

            self.animated_inline_slot(
                &item.id,
                metrics.lower_h,
                progress,
                settled,
                interactive,
                if interactive {
                    "review-card-lower-slot"
                } else {
                    "review-card-lower-slot-closing"
                },
                |m, h| m.lower_h.replace(h),
                lower_inner,
                cx,
            )
        });

        div()
            .w_full()
            .flex()
            .flex_col()
            .child(Self::inline_divider(
                4.0,
                pad,
                progress,
                settled,
                p,
                interactive.then_some("review-card-divider-top"),
            ))
            .children(upper_section)
            .when(has_collapsed_upper, |el| {
                el.child(Self::inline_divider(
                    4.0,
                    pad,
                    progress,
                    settled,
                    p,
                    interactive.then_some("review-card-divider-mid"),
                ))
            })
            .child(body_section)
            .children(lower_slot)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn inline_body_section(
        &self,
        ctx: &SheetContext<'_>,
        closing_rich: Option<&RichText>,
        is_editing: bool,
        metrics: InlineCardMetrics,
        progress: f32,
        settled: bool,
        entity: &Entity<Self>,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let cid = &ctx.item.id;
        let core = if is_editing && closing_rich.is_none() && !ctx.is_task {
            let hovered = self.over_the_field(ctx.item, cx);
            div()
                .id(ElementId::Name(
                    format!("{}-inline-edit-body-{cid}", self.id).into(),
                ))
                .w_full()
                .on_hover(hovered)
                .child(self.sheet_body_section(ctx, None, true, entity, theme, cx))
                .into_any_element()
        } else if closing_rich.is_some() || ctx.is_task {
            self.sheet_body_section(ctx, closing_rich, true, entity, theme, cx)
                .into_any_element()
        } else {
            let text: SharedString = if ctx.item.body.text.trim().is_empty() {
                self.i18n.t(keys::comment_rail::card::EMPTY_COMMENT).into()
            } else {
                ctx.item.body.text.clone().into()
            };
            let body_sel = format!("{}-card-body-{cid}", self.id);
            let e_open = entity.clone();
            let cid_open = cid.clone();
            let other_err = self.write_errors.contains_key(cid);
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(rail.item_gap))
                .child(
                    div()
                        .id(ElementId::Name(
                            format!("{}-inline-read-body-{cid}", self.id).into(),
                        ))
                        .debug_selector(move || body_sel.clone())
                        .w_full()
                        .rounded(px(radius::SM))
                        .bg(p.page.solid())
                        .border(px(surface::HAIRLINE))
                        .border_color(p.hairline())
                        .px(px(PAPER_PAD_X))
                        .py(px(PAPER_PAD_Y))
                        .when(ctx.interactive && !ctx.writing, |d| {
                            d.cursor_text()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(move |e: &ClickEvent, window, cx| {
                                    cx.stop_propagation();
                                    let pos = e.position();
                                    e_open.update(cx, |this, cx| {
                                        this.open_sheet_at(&cid_open, Some(pos), window, cx);
                                    });
                                })
                        })
                        .child(
                            div()
                                .when(ctx.interactive, |d| {
                                    d.debug_selector(|| "review-card-inline-body".into())
                                })
                                .id(ElementId::Name(
                                    format!("{}-inline-read-room-{cid}", self.id).into(),
                                ))
                                .w_full()
                                .map(|d| self.in_body_room(d, cid))
                                .text_color(if ctx.done { p.ink(3) } else { p.ink(1) }.solid())
                                .child(self.rich_body(
                                    ctx.item,
                                    ElementId::Name(
                                        format!("{}-inline-rich-{cid}", self.id).into(),
                                    ),
                                    text,
                                    theme,
                                    cx,
                                )),
                        ),
                )
                .when(other_err, |d| {
                    d.child(
                        div()
                            .font_role(Role::Ui)
                            .type_px(s.label, s.line_caption)
                            .text_color(p.danger.solid())
                            .child(self.i18n.t(keys::common::SAVE_FAILED).to_owned()),
                    )
                })
                .into_any_element()
        };

        let probe_view = cx.weak_entity();
        let probe_cid = cid.clone();
        let probe = ctx.interactive.then(|| {
            canvas(
                move |bounds, _, cx| {
                    let h = f32::from(bounds.size.height);
                    if h > 0.0
                        && let Some(v) = probe_view.upgrade()
                    {
                        let prev = v
                            .read(cx)
                            .inline_metrics
                            .borrow_mut()
                            .entry(probe_cid.clone())
                            .or_default()
                            .full_body_h
                            .replace(h);
                        if prev.is_none() && !settled {
                            cx.defer(move |cx| {
                                v.update(cx, |_, cx| cx.notify());
                            });
                        }
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full()
        });
        let inner = div()
            .w_full()
            .flex_none()
            .relative()
            .children(probe)
            .child(core);
        // Not drawn yet at its whole height: as high as it was till it is.
        let full = metrics.full_body_h.or(metrics.collapsed_body_h);
        if !settled
            && let (Some(collapsed_h), Some(full_h)) = (metrics.collapsed_body_h, full)
            && (full_h > collapsed_h + 1.0 || metrics.full_body_h.is_none())
        {
            let anim_h = collapsed_h + (full_h - collapsed_h) * progress;
            return div()
                .w_full()
                .flex_none()
                .overflow_hidden()
                .h(px(anim_h.max(0.0)))
                .child(inner)
                .into_any_element();
        }
        inner.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn inline_quote_and_context_section(
        &self,
        ctx: &SheetContext<'_>,
        retarget_actions: Vec<AnyElement>,
        metrics: InlineCardMetrics,
        progress: f32,
        settled: bool,
        entity: &Entity<Self>,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let link_gap = 2.0 + (rail.row_gap - 2.0).max(0.0) * progress;
        let has_quote = ctx.quote_text.is_some();

        let around = ctx.passage.as_ref().map(|passage| {
            let id = &ctx.item.id;
            let from = if has_quote {
                metrics.collapsed_quote_h.unwrap_or(0.0)
            } else {
                0.0
            };
            div()
                .when(ctx.interactive, |d| {
                    d.debug_selector(|| "review-card-passage".into())
                })
                .w_full()
                .child(passage::opened(
                    ElementId::Name(format!("{}-card-passage-{id}", self.id).into()),
                    passage,
                    passage::Look::beside(theme, p.desk),
                    self.passage_room(),
                    (from, progress),
                    self.passage_height(id, false),
                    theme,
                ))
                .into_any_element()
        });
        let shows_prose = has_quote || around.is_some();
        let quote_el = around.or_else(|| {
            ctx.quote_text.as_ref().map(|quote_text| {
                let is_long = quote_text.chars().count() > 60;
                let probe = (ctx.interactive && is_long).then(|| {
                    let probe_view = cx.weak_entity();
                    let probe_cid = ctx.item.id.clone();
                    canvas(
                        move |bounds, _, cx| {
                            let h = f32::from(bounds.size.height);
                            if h > 0.0
                                && let Some(v) = probe_view.upgrade()
                            {
                                let prev = v
                                    .read(cx)
                                    .inline_metrics
                                    .borrow_mut()
                                    .entry(probe_cid.clone())
                                    .or_default()
                                    .full_quote_h
                                    .replace(h);
                                if prev.is_none() && !settled {
                                    cx.defer(move |cx| {
                                        v.update(cx, |_, cx| cx.notify());
                                    });
                                }
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0()
                    .size_full()
                });
                let quote_inner = div()
                    .w_full()
                    .flex_none()
                    .relative()
                    .font_role(Role::Prose)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(3).solid())
                    .when(ctx.target_missing, |d| d.line_through())
                    .children(probe)
                    .child(dr_ui::text::wrapped(quote_text.clone()));
                if is_long && !settled {
                    let collapsed_h = metrics.collapsed_quote_h.unwrap_or(0.0);
                    let anim_h = match metrics.full_quote_h {
                        Some(full_h) => {
                            let min_h = collapsed_h.min(full_h);
                            min_h + (full_h - min_h) * progress
                        }
                        None => collapsed_h,
                    };
                    div()
                        .w_full()
                        .overflow_hidden()
                        .h(px(anim_h.max(0.0)))
                        .child(quote_inner)
                        .into_any_element()
                } else {
                    quote_inner.into_any_element()
                }
            })
        });

        let (inline_retarget, separate_retarget_slot) = if ctx.can_jump {
            (retarget_actions, None)
        } else if !retarget_actions.is_empty() {
            let row = div()
                .w_full()
                .pt(px(rail.item_gap))
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .children(retarget_actions);
            let slot = self.animated_inline_slot(
                &ctx.item.id,
                metrics.retarget_h,
                progress,
                settled,
                ctx.interactive,
                if ctx.interactive {
                    "review-card-retarget-slot"
                } else {
                    "review-card-retarget-slot-closing"
                },
                |m, h| m.retarget_h.replace(h),
                row,
                cx,
            );
            (Vec::new(), Some(slot))
        } else {
            (Vec::new(), None)
        };

        div()
            .flex_none()
            .flex()
            .flex_col()
            .children(quote_el)
            .when(ctx.target_missing, |el| {
                el.child(
                    div()
                        .when(has_quote, |d| d.pt(px(2.0)))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .font_role(Role::Ui)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(3).solid())
                        .child(sand::icon(Icon::StatusWarning, 12.0, p.ink(3).solid()))
                        .child(self.i18n.t(keys::v3_review::UNLOCATED).to_owned()),
                )
            })
            .when(ctx.can_jump, |el| {
                el.child(
                    div()
                        .when(shows_prose || ctx.target_missing, |d| d.pt(px(link_gap)))
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(self.sheet_view_original_link(ctx, true, entity, theme))
                        .when(!inline_retarget.is_empty(), |d| {
                            d.child(
                                div()
                                    .debug_selector(move || {
                                        if ctx.interactive {
                                            "review-card-retarget-slot".into()
                                        } else {
                                            "review-card-retarget-slot-closing".into()
                                        }
                                    })
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .opacity(progress)
                                    .children(inline_retarget),
                            )
                        }),
                )
            })
            .children(separate_retarget_slot)
            .into_any_element()
    }

    fn build_detail_body(
        &self,
        ctx: &SheetContext<'_>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rail = theme.density.rail();
        let entity = cx.entity();
        scroll_y(ElementId::Name(format!("{}-sheet-scroll", self.id).into()))
            .flex_1()
            .min_h_0()
            .px(px(rail.pad_x))
            .py(px(rail.pad_y))
            .flex()
            .flex_col()
            .gap(px(rail.section_gap))
            .child(self.sheet_context_section(ctx, &entity, theme))
            .children(self.sheet_quote_section(ctx, &entity, theme))
            .child(self.sheet_body_section(ctx, None, false, &entity, theme, cx))
            .child(self.sheet_actions_section(ctx, &entity, theme, true, dr_ui::agent::shown(cx)))
            .children(self.sheet_footer_section(ctx, true, None, theme))
            .into_any_element()
    }

    fn build_sheet_frame(
        &self,
        item: &CommentInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let ctx = self.sheet_context(item, true, cx);
        let header = self.sheet_header(&ctx, &theme, window, cx);
        let body = self.build_detail_body(&ctx, &theme, cx);

        side_sheet_frame(
            ElementId::Name(format!("{}-sheet", self.id).into()),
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
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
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
                        .font_role(Role::Ui)
                        .type_px(s.micro, s.line_micro)
                        .text_color(p.comment.solid())
                        .child(word),
                )
            })
            .into_any_element();

        let head_actions = vec![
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

    fn sheet_view_original_link(
        &self,
        ctx: &SheetContext<'_>,
        inline: bool,
        entity: &Entity<Self>,
        theme: &Theme,
    ) -> gpui::Stateful<gpui::Div> {
        let (p, s) = (theme.palette, theme.scale);
        let text_size = if inline { s.caption } else { s.label };
        let label: SharedString = if ctx.orig_changed {
            self.i18n.t(keys::comment_rail::original::CHANGED).into()
        } else {
            self.i18n.t(keys::v3_review::VIEW_ORIGINAL).into()
        };
        let (e_jump, cid_jump) = (entity.clone(), ctx.item.id.clone());
        let el_id = if ctx.interactive {
            ElementId::Name(format!("{}-sheet-view-orig-{}", self.id, ctx.item.id).into())
        } else {
            ElementId::Name(format!("{}-sheet-view-orig-closing-{}", self.id, ctx.item.id).into())
        };
        div()
            .id(el_id)
            .when(ctx.interactive, |el| {
                el.debug_selector(|| "review-sheet-view-original".into())
            })
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .flex_none()
            .font_role(Role::Ui)
            .type_px(text_size, s.line_caption)
            .weight(weight::REGULAR)
            .text_color(p.accent.solid())
            // A finger's link takes the room over and under its words.
            .when(theme.touch(), |el| el.py(px(12.0)).my(px(-12.0)))
            .when(ctx.interactive, |el| {
                el.cursor_pointer()
                    .hover(|st| st.underline())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        e_jump.update(cx, |this, cx| this.jump(&cid_jump, window, cx));
                    })
            })
            .child(label)
    }

    #[allow(clippy::too_many_arguments)]
    fn sheet_context_action(
        &self,
        id: &'static str,
        icon: Icon,
        label: SharedString,
        inline: bool,
        ctx: &SheetContext<'_>,
        theme: &Theme,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let text_size = if inline { s.caption } else { s.label };
        let interactive = ctx.interactive;
        let inactive = ctx.writing;
        let rest = if inactive {
            p.muted().alpha(0.7)
        } else {
            p.ink(3).solid()
        };
        let deeper = p.ink(1).solid();
        let el_id = if interactive {
            ElementId::Name(format!("{}-{id}-{}", self.id, ctx.item.id).into())
        } else {
            ElementId::Name(format!("{}-{id}-closing-{}", self.id, ctx.item.id).into())
        };
        let group = SharedString::from(format!("sheet-ctx-act-{}-{id}-{}", self.id, ctx.item.id));
        let ic = sand::icon(icon, 12.0, rest);
        div()
            .id(el_id)
            .when(interactive, |el| el.debug_selector(move || id.into()))
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .font_role(Role::Ui)
            .type_px(text_size, s.line_caption)
            .weight(weight::REGULAR)
            .text_color(rest)
            .when(!inactive, |el| {
                el.cursor_pointer()
                    .group(group.clone())
                    .hover(move |st| st.text_color(deeper))
            })
            .child(if inactive {
                ic
            } else {
                ic.group_hover(group, move |st| st.text_color(deeper))
            })
            .child(label)
            .when(!inactive, |el| {
                el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(on_click)
            })
            .into_any_element()
    }

    fn sheet_retarget_actions(
        &self,
        ctx: &SheetContext<'_>,
        inline: bool,
        entity: &Entity<Self>,
        theme: &Theme,
    ) -> Vec<AnyElement> {
        if ctx.is_task {
            return Vec::new();
        }
        let cid = &ctx.item.id;
        let mut actions: Vec<AnyElement> = Vec::new();
        let (e_ret, cid_ret) = (entity.clone(), cid.clone());
        actions.push(self.sheet_context_action(
            "review-sheet-retarget",
            Icon::KnotLinks,
            self.i18n.t(keys::v3_review::RETARGET).to_owned().into(),
            inline,
            ctx,
            theme,
            move |_, _, cx| {
                cx.stop_propagation();
                e_ret.update(cx, |this, cx| {
                    this.flush_sheet_edit(false, cx);
                    this.retarget_for = Some(cid_ret.clone());
                    cx.notify();
                });
            },
        ));
        if ctx.item.target.is_some() {
            let (e_unb, cid_unb) = (entity.clone(), cid.clone());
            actions.push(
                self.sheet_context_action(
                    "review-sheet-unbind",
                    Icon::Close,
                    self.i18n
                        .t(keys::v3_review::UNBIND_TARGET)
                        .to_owned()
                        .into(),
                    inline,
                    ctx,
                    theme,
                    move |_, _, cx| {
                        cx.stop_propagation();
                        e_unb.update(cx, |this, cx| {
                            this.retarget_comment(&cid_unb, None, cx);
                        });
                    },
                ),
            );
        }
        actions
    }

    fn sheet_context_actions(
        &self,
        ctx: &SheetContext<'_>,
        entity: &Entity<Self>,
        theme: &Theme,
    ) -> Vec<AnyElement> {
        let mut context_actions: Vec<AnyElement> = Vec::new();
        if ctx.quote_text.is_none() && ctx.can_jump {
            context_actions.push(
                self.sheet_view_original_link(ctx, false, entity, theme)
                    .into_any_element(),
            );
        }
        context_actions.extend(self.sheet_retarget_actions(ctx, false, entity, theme));
        context_actions
    }

    fn sheet_context_section(
        &self,
        ctx: &SheetContext<'_>,
        entity: &Entity<Self>,
        theme: &Theme,
    ) -> impl IntoElement {
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let strike_where = ctx.target_missing && ctx.quote_text.is_none();
        let context_actions = self.sheet_context_actions(ctx, entity, theme);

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
                                .font_role(Role::Ui)
                                .type_px(s.label, s.line_caption)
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
                        .font_role(Role::Ui)
                        .type_px(s.label, s.line_caption)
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
                        .gap(px(12.0))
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
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let id = &ctx.item.id;
        let words = if let Some(passage) = &ctx.passage {
            div()
                .debug_selector(|| "review-sheet-passage".into())
                .w_full()
                .child(passage::opened(
                    ElementId::Name(format!("{}-sheet-passage-{id}", self.id).into()),
                    passage,
                    passage::Look::beside(theme, p.paper.mix(p.desk, QUOTE_WASH)),
                    self.passage_room(),
                    (0.0, 1.0),
                    self.passage_height(id, true),
                    theme,
                ))
                .into_any_element()
        } else {
            div()
                .font_role(Role::Prose)
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(2).solid())
                .when(ctx.target_missing, |d| d.line_through())
                .child(dr_ui::text::wrapped(ctx.quote_text.clone()?))
                .into_any_element()
        };

        Some(
            div()
                .px(px(rail.card_pad_x))
                .py(px(rail.card_pad_y))
                .rounded(px(radius::SM))
                .bg(p.desk.alpha(QUOTE_WASH))
                .border(px(surface::HAIRLINE))
                .border_color(p.hairline())
                .flex()
                .flex_col()
                .gap(px(rail.item_gap))
                .child(words)
                .when(ctx.can_jump, |el| {
                    el.child(
                        self.sheet_view_original_link(ctx, false, entity, theme)
                            .self_start(),
                    )
                }),
        )
    }

    /// The field comment `item` is written in, on its page on a phone.
    pub(crate) fn page_field(
        &self,
        item: &CommentInfo,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ctx = self.sheet_context(item, true, cx);
        self.sheet_body_section(&ctx, None, true, &cx.entity(), theme, cx)
            .into_any_element()
    }

    /// The words of comment `cid`, read, as high as they are written in and
    /// scrolled to the same place ([`Self::body_room`]).
    fn in_body_room(&self, words: Stateful<Div>, cid: &str) -> Stateful<Div> {
        let (least, most) = self.body_room(cid);
        let words = words.min_h(px(least));
        let Some(most) = most else {
            return words;
        };
        let scroll = self.body_scroll(cid);
        words
            .overflow_y_scroll()
            .max_h(px(most))
            .track_scroll(&scroll)
            .shares_wheel(&scroll)
    }

    fn sheet_body_section(
        &self,
        ctx: &SheetContext<'_>,
        closing_rich: Option<&RichText>,
        inline: bool,
        entity: &Entity<Self>,
        theme: &Theme,
        cx: &gpui::App,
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
                        .when(ctx.interactive, |el| {
                            el.debug_selector(|| "review-sheet-task-body".into())
                        })
                        .w_full()
                        .rounded(px(radius::SM))
                        .border(px(surface::HAIRLINE))
                        .border_color(p.hairline())
                        .when(inline, |el| {
                            el.bg(p.page.solid())
                                .px(px(PAPER_PAD_X))
                                .py(px(PAPER_PAD_Y))
                        })
                        .when(!inline, |el| {
                            el.px(px(rail.card_pad_x))
                                .py(px(rail.card_pad_y))
                                .bg(p.desk.alpha(0.28))
                        })
                        .text_color(if ctx.done { p.ink(3) } else { p.ink(1) }.solid())
                        .when(ctx.done, |d| d.line_through())
                        .child(self.rich_body(
                            ctx.item,
                            ElementId::Name(format!("{}-sheet-task-body-{cid}", self.id).into()),
                            text,
                            theme,
                            cx,
                        )),
                )
                .when(!inline, |el| {
                    el.child(
                        div()
                            .when(ctx.interactive, |el| {
                                el.debug_selector(|| "review-sheet-task-note".into())
                            })
                            .font_role(Role::Ui)
                            .type_px(s.label, s.line_caption)
                            .text_color(p.muted().solid())
                            .child(self.i18n.t(keys::v3_review::TASK_EDIT_IN_PROSE).to_owned()),
                    )
                });
        }

        if let Some(rich) = closing_rich {
            let fallback: SharedString = if ctx.item.body.text.trim().is_empty() {
                self.i18n.t(keys::comment_rail::card::EMPTY_COMMENT).into()
            } else {
                ctx.item.body.text.clone().into()
            };
            let doc = if rich.is_plain_empty() {
                dr_ui::rich_text::RichDoc::plain(fallback)
            } else {
                crate::rich_text::to_ui_rich_doc(rich)
            };
            return div()
                .w_full()
                .rounded(px(radius::SM))
                .bg(p.page.solid())
                .border(px(surface::HAIRLINE))
                .border_color(p.hairline())
                .px(px(PAPER_PAD_X))
                .py(px(PAPER_PAD_Y))
                .child(
                    div()
                        .id(ElementId::Name(
                            format!("{}-closing-room-{cid}", self.id).into(),
                        ))
                        .w_full()
                        .map(|d| self.in_body_room(d, cid))
                        .text_color(p.ink(1).solid())
                        .child(crate::rich_text::comment_rich_text(
                            ElementId::Name(format!("{}-closing-body-{cid}", self.id).into()),
                            doc,
                            theme,
                            cx,
                        )),
                );
        }

        let Some(draft) = ctx.draft else {
            return div();
        };
        let Some(area) = draft.area.clone() else {
            return div();
        };

        let draft_err = draft.error.as_ref();
        let other_err = self.write_errors.contains_key(cid);
        let error_row = (draft_err.is_some() || other_err).then(|| {
            let e_retry = entity.clone();
            let gone = matches!(draft_err, Some(SheetSaveError::Gone(_)));
            let show_retry = draft_err.is_some() && !gone;
            let said = if gone && !other_err {
                keys::v3_review::GONE_ELSEWHERE
            } else {
                keys::common::SAVE_FAILED
            };
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(rail.item_gap))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .font_role(Role::Ui)
                        .type_px(s.label, s.line_caption)
                        .text_color(p.danger.solid())
                        .child(self.i18n.t(said).to_owned()),
                )
                .when(gone, |el| {
                    let (e_new, e_drop) = (entity.clone(), entity.clone());
                    el.child(
                        div()
                            .flex()
                            .flex_row()
                            .child(
                                Button::new(
                                    "review-sheet-save-new",
                                    self.i18n.t(keys::v3_review::SAVE_AS_NEW).to_owned(),
                                )
                                .text()
                                .small()
                                .disabled(ctx.writing)
                                .on_click(move |_, _, cx| {
                                    e_new.update(cx, |this, cx| this.save_gone_as_new(cx));
                                }),
                            )
                            .child(
                                Button::new(
                                    "review-sheet-drop",
                                    self.i18n.t(keys::v3_review::DROP_WORDS).to_owned(),
                                )
                                .text()
                                .small()
                                .disabled(ctx.writing)
                                .on_click(move |_, _, cx| {
                                    e_drop.update(cx, |this, cx| {
                                        this.dismiss_sheet(cx);
                                    });
                                }),
                            ),
                    )
                })
                .when(show_retry, |el| {
                    el.child(
                        Button::new(
                            "review-sheet-retry",
                            self.i18n.t(keys::markdown_share::RETRY).to_owned(),
                        )
                        .text()
                        .small()
                        .on_click(move |_, _, cx| {
                            e_retry.update(cx, |this, cx| this.pump_sheet_save(true, cx));
                        }),
                    )
                })
        });

        let paper_border = if draft_err.is_some() || other_err {
            p.danger.alpha(0.6)
        } else {
            p.hairline()
        };
        let editor_wrap = if inline {
            let area_click = area.clone();
            div()
                .w_full()
                .rounded(px(radius::SM))
                .bg(p.page.solid())
                .border(px(surface::HAIRLINE))
                .border_color(paper_border)
                .px(px(PAPER_PAD_X))
                .py(px(PAPER_PAD_Y))
                .cursor_text()
                .on_mouse_down(MouseButton::Left, move |e, window, cx| {
                    cx.stop_propagation();
                    area_click.update(cx, |ed, cx| {
                        ed.place_caret_at_point(e.position, window, cx);
                    });
                })
                .child(area)
                .into_any_element()
        } else {
            area.into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap(px(rail.item_gap))
            .child(editor_wrap)
            .children(error_row)
    }

    fn sheet_actions_section(
        &self,
        ctx: &SheetContext<'_>,
        entity: &Entity<Self>,
        theme: &Theme,
        include_resolve: bool,
        has_agent: bool,
    ) -> impl IntoElement {
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let cid = &ctx.item.id;
        let done = ctx.done;
        let btn_id = |live: &'static str, closing: &'static str| {
            if ctx.interactive { live } else { closing }
        };
        let linked = has_agent && ctx.item.agent_conversation.is_some();
        let has_action_row = include_resolve || linked || !ctx.is_task;
        let action_row = has_action_row.then(|| {
            let mut row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(rail.item_gap));
            if include_resolve {
                let status_label = self
                    .i18n
                    .t(if done {
                        keys::comment_rail::actions::REOPEN
                    } else {
                        keys::comment_rail::actions::RESOLVE
                    })
                    .to_owned();
                let (e_resolve, cid_resolve) = (entity.clone(), cid.clone());
                let resolve_btn = Button::new("review-sheet-resolve", status_label)
                    .small()
                    .icon(if done { Icon::Rotate } else { Icon::Check })
                    .disabled(ctx.writing)
                    .on_click(move |_, _, cx| {
                        e_resolve.update(cx, |this, cx| this.set_done(&cid_resolve, !done, cx));
                    });
                row = row.child(resolve_btn);
            }
            if linked {
                let (e_conv, cid_conv) = (entity.clone(), cid.clone());
                let mut conv_btn = Button::new(
                    btn_id("review-sheet-open-conv", "review-sheet-open-conv-closing"),
                    self.i18n.t(keys::v3_review::OPEN_CONVERSATION).to_owned(),
                )
                .text()
                .small()
                .icon(Icon::ArrowOut)
                .disabled(ctx.writing);
                if ctx.interactive {
                    conv_btn = conv_btn.on_click(move |_, window, cx| {
                        e_conv.update(cx, |this, cx| {
                            this.open_agent_conversation(&cid_conv, window, cx)
                        });
                    });
                }
                row = row.child(conv_btn);
            }
            row = row.child(div().flex_1());
            if !ctx.is_task {
                let (e_del, cid_del) = (entity.clone(), cid.clone());
                let mut del_btn = Button::new(
                    btn_id("review-sheet-delete", "review-sheet-delete-closing"),
                    self.i18n.t(keys::common::DELETE).to_owned(),
                )
                .text()
                .danger()
                .small()
                .icon(Icon::Trash)
                .disabled(ctx.writing);
                if ctx.interactive {
                    del_btn = del_btn.on_click(move |_, _, cx| {
                        e_del.update(cx, |this, cx| this.delete(&cid_del, cx));
                    });
                }
                row = row.child(
                    div()
                        .when(ctx.interactive, |el| {
                            el.on_mouse_down(MouseButton::Left, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                        })
                        .child(del_btn),
                );
            }
            row
        });

        let agent_row = if !has_agent {
            None
        } else if let Some(d) = ctx.draft {
            let note_field = d.agent_note.clone();
            let note_send = note_field.clone();
            let (e_hand, cid_hand) = (entity.clone(), cid.clone());
            Some(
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
                            e_hand.update(cx, |this, cx| this.hand_to_agent(&cid_hand, extra, cx));
                        }),
                    ),
            )
        } else if !ctx.interactive {
            let field_h = (s.control_height - 6.0).max(24.0);
            Some(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(rail.item_gap))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(field_h))
                            .px(px(8.0))
                            .rounded(px(radius::SM))
                            .bg(p.page.solid())
                            .border(px(surface::HAIRLINE))
                            .border_color(p.hairline())
                            .flex()
                            .items_center()
                            .font_role(Role::Ui)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.muted().solid())
                            .child(self.i18n.t(keys::v3_review::NOTE_FOR_AGENT).to_owned()),
                    )
                    .child(
                        Button::new(
                            "review-sheet-hand-agent-closing",
                            self.i18n.t(keys::v3_review::HAND_TO_AGENT).to_owned(),
                        )
                        .small()
                        .icon(Icon::Shikigami)
                        .disabled(true),
                    ),
            )
        } else {
            None
        };

        div()
            .flex()
            .flex_col()
            .gap(px(rail.item_gap))
            .children(action_row)
            .children(agent_row)
    }

    fn sheet_footer_section(
        &self,
        ctx: &SheetContext<'_>,
        with_top_border: bool,
        extra_right: Option<AnyElement>,
        theme: &Theme,
    ) -> Option<AnyElement> {
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let item = ctx.item;
        let created_str = item.created_at.map(format_timestamp);
        let updated_str = item
            .updated_at
            .filter(|u| item.created_at.is_none_or(|c| (*u - c).abs() >= 60))
            .map(format_timestamp);

        let mut meta_parts: Vec<SharedString> = Vec::new();
        if let Some(created) = created_str {
            meta_parts.push(created.into());
        }
        if let Some(updated) = updated_str {
            meta_parts.push(updated.into());
        }
        if meta_parts.is_empty() && extra_right.is_none() {
            return None;
        }

        Some(
            div()
                .when(ctx.interactive, |d| {
                    d.debug_selector(|| "review-card-footer".into())
                })
                .when(with_top_border, |d| {
                    d.pt(px(rail.item_gap))
                        .border_t(px(surface::HAIRLINE))
                        .border_color(p.hairline())
                })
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
                        .font_role(Role::Ui)
                        .tabular_nums()
                        .type_px(s.micro, s.line_micro)
                        .text_color(p.muted().solid())
                        .when(ix > 0, |d| d.child("·"))
                        .child(part)
                }))
                .when_some(extra_right, |d, right| d.child(div().flex_1()).child(right))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{format_timestamp, timestamp_in};

    /// In the author's own time (X-exp2-3: in UTC, a comment written in the
    /// evening said noon).
    #[test]
    fn formats_unix_seconds_and_millis_in_local_time() {
        let utc = chrono::Utc;
        assert_eq!(timestamp_in(0, &utc), "1970-01-01 00:00");
        assert_eq!(timestamp_in(1_700_000_000, &utc), "2023-11-14 22:13");
        let shanghai = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
        assert_eq!(timestamp_in(1_700_000_000, &shanghai), "2023-11-15 06:13");
        let here = timestamp_in(1_700_000_000, &chrono::Local);
        assert_eq!(format_timestamp(1_700_000_000), here);
        assert_eq!(format_timestamp(1_700_000_000_000), here);
    }
}
