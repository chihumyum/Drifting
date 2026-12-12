//! Paper-and-sand charts and analytical cards for `dr-view-stats`.
//!
//! All charts render directly with GPUI primitives (`canvas`, `paint_quad`,
//! `PathBuilder`) and `dr_ui` tokens (`surface::HAIRLINE`, `radius::{SM, MD}`,
//! `theme.scale.*`, `sand::Readout`, `components::Segmented`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dr_i18n::keys;
use dr_ui::{
    Theme,
    components::Segmented,
    fonts::{Role, weight},
    glass::{self, Ground},
    style::DrStyled as _,
    tokens::{radius, surface},
};
use gpui::{
    AnyElement, Bounds, Context, Corners, ElementId, Hsla, InteractiveElement as _,
    IntoElement as _, MouseMoveEvent, ParentElement as _, PathBuilder, Pixels,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, point,
    prelude::FluentBuilder as _, px, relative, size,
};

use crate::{
    analytics::{
        self, CumulativeSeries, DailyTrend, HeatmapGrid, LengthDistribution, ProjectedEta,
        ReadingTime, TrendRange, WeekdayStats,
    },
    model::Live,
    sections::Ui,
    v3::{ChapterBar, Document, GroupRhythm, StructureSummary, TemplateBreakdown},
    v3_panel::{Open, View},
};

/// Paper-slip card container matching Drifting's desk-and-paper surface grammar.
/// Wraps content in `Ground::flat(p.paper)` so glass controls (like `Segmented`)
/// rim accurately against the card surface.
pub(crate) fn slip_card(
    id: ElementId,
    selector: &'static str,
    theme: &Theme,
    title: Option<SharedTitle>,
    right: Option<AnyElement>,
    children: Vec<AnyElement>,
) -> AnyElement {
    let p = theme.palette;
    let s = theme.scale;
    let mut inner = div()
        .id(id)
        .debug_selector(move || selector.into())
        .w_full()
        .min_w_0()
        .bg(p.paper.solid())
        .border(px(surface::HAIRLINE))
        .border_color(p.hairline())
        .rounded(px(radius::SM))
        .px(px(18.0))
        .py(px(16.0))
        .flex()
        .flex_col()
        .gap(px(12.0));

    if title.is_some() || right.is_some() {
        inner = inner.child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .children(title.map(|t| {
                    div()
                        .min_w_0()
                        .font_role(Role::Structure)
                        .weight(weight::BOLD)
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(1).solid())
                        .child(t.0)
                }))
                .children(right),
        );
    }

    inner = inner.children(children);
    glass::surface(Ground::flat(p.paper), inner).into_any_element()
}

pub(crate) struct SharedTitle(pub gpui::SharedString);

/// Compact KPI tile on a paper slip with optional caption and sand `Readout` progress bar.
pub(crate) fn kpi_tile(
    id: ElementId,
    ui: &Ui<'_>,
    label: impl Into<gpui::SharedString>,
    value: impl Into<gpui::SharedString>,
    sub: Option<gpui::SharedString>,
    progress: Option<(String, f32)>,
) -> AnyElement {
    let p = ui.theme.palette;
    let s = ui.theme.scale;
    let mut tile = div()
        .id(id)
        .flex_1()
        .min_w(px(148.0))
        .bg(p.paper.solid())
        .border(px(surface::HAIRLINE))
        .border_color(p.hairline())
        .rounded(px(radius::SM))
        .px(px(14.0))
        .py(px(12.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .font_role(Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(p.muted().solid())
                .child(label.into()),
        )
        .child(
            div()
                .font_role(Role::Structure)
                .weight(weight::BOLD)
                .tabular_nums()
                .type_px(s.heading, s.heading * 1.3)
                .text_color(p.ink(1).solid())
                .child(value.into()),
        );
    if let Some(sub_text) = sub {
        tile = tile.child(
            div()
                .font_role(Role::Index)
                .tabular_nums()
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(3).solid())
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(sub_text),
        );
    }
    if let Some((stroke_name, frac)) = progress {
        tile = tile.child(
            div()
                .pt(px(2.0))
                .child(ui.stroke(&stroke_name, frac, Some(p.accent))),
        );
    }
    tile.into_any_element()
}

pub(crate) fn format_reading_time(ui: &Ui<'_>, rt: ReadingTime) -> gpui::SharedString {
    use keys::v5_stats;
    if rt.total_minutes == 0 {
        "—".into()
    } else if rt.hours == 0 {
        ui.fmt(v5_stats::READING_MINUTES, &[("minutes", &rt.total_minutes)])
    } else {
        ui.fmt(
            v5_stats::READING_HOURS_MINUTES,
            &[("hours", &rt.hours), ("minutes", &rt.minutes)],
        )
    }
}

/// Paints a crisp horizontal dashed reference line across `[x0, x1]` at `y`.
fn paint_dashed_hline(window: &mut Window, x0: f32, x1: f32, y: f32, color: Hsla) {
    let dash = 4.0f32;
    let gap = 3.0f32;
    let mut x = x0;
    while x < x1 {
        let seg = (x1 - x).min(dash);
        if seg > 0.25 {
            window.paint_quad(gpui::fill(
                Bounds::new(point(px(x), px(y)), size(px(seg), px(1.0))),
                color,
            ));
        }
        x += dash + gap;
    }
}

/// Interactive Length Rhythm bar chart — shared by compact rail mode and wide filled mode.
///
/// Every bar sits inside a full-height (`h_full()`) interactive hit column so even
/// 0-word or tiny bars trigger hover reliably. Includes a dashed horizontal average
/// reference line, sibling dimming on hover, click-to-open, and a zero-jitter
/// reserved 2-line detail readout strip.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_length_rhythm(
    ui: &Ui<'_>,
    bars: &[ChapterBar],
    docs: &[Document],
    live: &Live,
    group_rhythm: &[GroupRhythm],
    hovered_idx: Option<usize>,
    active_entry_id: Option<&str>,
    wide: bool,
    open: Option<Open>,
    status_label: impl Fn(&str) -> gpui::SharedString,
    readout_sink: &Rc<RefCell<String>>,
    cx: &mut Context<View>,
) -> AnyElement {
    use keys::v5_stats;
    let p = ui.theme.palette;
    let s = ui.theme.scale;

    let effective_words: Vec<u64> = bars.iter().map(|b| b.effective_words(live, docs)).collect();
    let stats = analytics::compute_rhythm_stats(&effective_words);
    let max_words = stats.max_words.max(1);
    let plot_h = if wide { 132.0f32 } else { 68.0f32 };
    let avg_ratio = (stats.avg_words / max_words as f64).clamp(0.0, 1.0) as f32;
    let any_hovered = hovered_idx.is_some();

    // Dashed horizontal average reference line across the plot area.
    let avg_line_color = p.accent.alpha(0.55);
    let avg_overlay = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let x0 = f32::from(bounds.origin.x);
            let x1 = x0 + f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let y =
                f32::from(bounds.origin.y) + (h * (1.0 - avg_ratio)).clamp(1.0, (h - 2.0).max(1.0));
            paint_dashed_hline(window, x0, x1, y, avg_line_color);
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();

    // Full-height interactive bar columns.
    let mut cols = div()
        .relative()
        .size_full()
        .flex()
        .flex_row()
        .items_stretch()
        .gap(px(if wide { 3.0 } else { 2.0 }));

    for (i, (bar, &words)) in bars.iter().zip(&effective_words).enumerate() {
        let ratio = if words == 0 {
            0.0
        } else {
            (words as f32 / max_words as f32).clamp(0.0, 1.0)
        };
        let bar_h = if words == 0 {
            3.0
        } else {
            (plot_h * ratio).max(4.0)
        };
        let is_hovered = hovered_idx == Some(i);
        let is_active = active_entry_id == Some(bar.entry_id.as_str());

        let bar_color = if is_hovered {
            p.accent.solid()
        } else if is_active {
            p.accent.alpha(0.85)
        } else if words == 0 {
            p.ink(4).alpha(0.35)
        } else {
            match bar.status.as_deref() {
                Some("finished") => p.accent.alpha(0.75),
                Some("discarded") => p.ink(4).alpha(0.30),
                _ => p.ink(2).alpha(0.55),
            }
        };

        let dim_sibling = any_hovered && !is_hovered;
        let open_click = open.clone();
        let eid = bar.entry_id.clone();

        let inner_bar = div()
            .w_full()
            .h(px(bar_h))
            .rounded_t(px(radius::SM))
            .bg(bar_color)
            .when(dim_sibling, |el| el.opacity(0.32));

        let col = div()
            .id(ui.id(&format!("rhythm-bar-{i}-{}", bar.entry_id)))
            .debug_selector(move || format!("rhythm-bar-{i}"))
            .flex_1()
            .min_w(px(3.0))
            .h_full()
            .flex()
            .flex_col()
            .justify_end()
            .rounded_t(px(radius::SM))
            .when(is_hovered, |el| el.bg(p.accent.alpha(0.09)))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.set_hovered_rhythm(i, *hovered, cx);
            }))
            .when_some(open_click, move |el, open| {
                el.cursor_pointer().on_click(move |_, window, cx| {
                    open(
                        crate::v3::Scope::Entry {
                            id: eid.clone(),
                            module: None,
                        },
                        window,
                        cx,
                    )
                })
            })
            .child(inner_bar);

        cols = cols.child(col);
    }

    let plot = div()
        .relative()
        .w_full()
        .h(px(plot_h))
        .border_b(px(surface::HAIRLINE))
        .border_color(p.hairline())
        .child(avg_overlay)
        .child(cols);

    // Zero-jitter reserved 2-line hover readout strip.
    let active_idx = active_entry_id.and_then(|aid| bars.iter().position(|b| b.entry_id == aid));
    let focus_idx = hovered_idx.or(active_idx);

    let readout = if let Some(idx) = focus_idx.filter(|&i| i < bars.len()) {
        let bar = &bars[idx];
        let words = effective_words[idx];
        let info = analytics::rhythm_item_info(words, stats);
        let raw_title = if bar.title.trim().is_empty() {
            ui.t(keys::k4_book::UNTITLED_ENTRY).to_string()
        } else {
            bar.title.clone()
        };
        let heading_text = match bar.group_title.as_deref().filter(|g| !g.trim().is_empty()) {
            Some(g) => format!("#{} · {} · {}", idx + 1, raw_title, g),
            None => format!("#{} · {}", idx + 1, raw_title),
        };
        let share_str = ui.fmt(
            v5_stats::SHARE_OF_TOTAL,
            &[("pct", &analytics::format_share_pct(info.share_pct))],
        );
        let delta_raw = analytics::format_delta_pct(info.vs_avg_pct);
        let vs_avg_str = ui.fmt(v5_stats::VS_AVG, &[("delta", &delta_raw)]);
        let status_badge = bar.status.as_deref().map(status_label);

        let delta_color = if info.vs_avg_pct.round() > 0.0 {
            p.accent.solid()
        } else {
            p.muted().solid()
        };

        let words_text = ui.words(words);
        let full_readout = format!("{heading_text} · {words_text} · {share_str} · {vs_avg_str}");
        *readout_sink.borrow_mut() = full_readout.clone();
        let aria_summary: gpui::SharedString = full_readout.into();

        div()
            .id(ui.id("rhythm-readout"))
            .debug_selector(|| "rhythm-readout".into())
            .role(gpui::Role::Status)
            .aria_label(aria_summary)
            .w_full()
            .min_w_0()
            .rounded(px(radius::SM))
            .bg(p
                .ink(1)
                .alpha(if hovered_idx.is_some() { 0.04 } else { 0.025 }))
            .px(px(8.0))
            .py(px(6.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_role(Role::Ui)
                            .weight(weight::MEDIUM)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(1).solid())
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(heading_text),
                    )
                    .children(status_badge.map(|st| {
                        div()
                            .flex_none()
                            .font_role(Role::Index)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(3).solid())
                            .child(st)
                    })),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_baseline()
                    .gap(px(8.0))
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.caption, s.line_caption)
                    .child(div().text_color(p.ink(1).solid()).child(words_text))
                    .child(div().text_color(p.muted().solid()).child(share_str))
                    .child(div().text_color(delta_color).child(vs_avg_str)),
            )
    } else {
        let avg_rounded = stats.avg_words.round() as u64;
        let med_rounded = stats.median_words.round() as u64;
        let entries_str = ui.fmt(v5_stats::ENTRIES_COUNT, &[("count", &stats.count)]);
        let line1 = format!(
            "{}: {} · {}: {}",
            ui.t(v5_stats::AVERAGE_LINE),
            ui.words(avg_rounded),
            ui.t(v5_stats::MEDIAN_WORDS),
            ui.words(med_rounded),
        );
        let min_nonzero = effective_words
            .iter()
            .copied()
            .filter(|&w| w > 0)
            .min()
            .unwrap_or(0);
        let line2 = format!(
            "{} · {} – {}",
            entries_str,
            ui.n(min_nonzero as i64),
            ui.words(stats.max_words),
        );
        *readout_sink.borrow_mut() = format!("{line1} · {line2}");
        div()
            .id(ui.id("rhythm-readout"))
            .debug_selector(|| "rhythm-readout".into())
            .w_full()
            .min_w_0()
            .rounded(px(radius::SM))
            .bg(p.ink(1).alpha(0.025))
            .px(px(8.0))
            .py(px(6.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(2).solid())
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(line1),
            )
            .child(
                div()
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.muted().solid())
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(line2),
            )
    };

    if !wide {
        let avg_chip = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(s.caption, s.line_caption)
            .text_color(p.muted().solid())
            .child(div().w(px(10.0)).h(px(1.5)).bg(p.accent.alpha(0.65)))
            .child(format!(
                "{} {}",
                ui.t(v5_stats::AVERAGE_LINE),
                ui.n(stats.avg_words.round() as i64)
            ));

        return ui
            .section(None)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .font_role(Role::Structure)
                            .weight(weight::BOLD)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.ink(2).solid())
                            .child(ui.t(v5_stats::LENGTH_DISTRIBUTION)),
                    )
                    .child(avg_chip),
            )
            .child(plot)
            .child(readout)
            .into_any_element();
    }

    // Wide filled card: header with dashed average legend + plot + readout + optional group breakdown.
    let avg_legend = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .font_role(Role::Index)
        .tabular_nums()
        .type_px(s.caption, s.line_caption)
        .text_color(p.muted().solid())
        .child(div().w(px(12.0)).h(px(1.5)).bg(p.accent.alpha(0.70)))
        .child(format!(
            "{}: {}",
            ui.t(v5_stats::AVERAGE_LINE),
            ui.words(stats.avg_words.round() as u64)
        ));

    let mut body_children: Vec<AnyElement> =
        vec![plot.into_any_element(), readout.into_any_element()];

    if !group_rhythm.is_empty() {
        let total_gw: u64 = group_rhythm.iter().map(|g| g.words).sum();
        let mut grp_box = div()
            .pt(px(8.0))
            .border_t(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(ui.small(ui.t(v5_stats::GROUP_RHYTHM)));
        for (idx, g) in group_rhythm.iter().enumerate() {
            let frac = if total_gw > 0 {
                g.words as f32 / total_gw as f32
            } else {
                0.0
            };
            let pct = (frac * 100.0).round() as u32;
            let gname = if g.title.trim().is_empty() {
                ui.t(keys::k4_book::UNTITLED_ENTRY).to_string()
            } else {
                g.title.clone()
            };
            let g_open = open.clone();
            let gid = g.id.clone();
            grp_box = grp_box.child(
                div()
                    .id(ui.id(&format!("dash-group-{idx}-{}", g.id)))
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .when_some(g_open, move |el, open| {
                        el.cursor_pointer().on_click(move |_, window, cx| {
                            open(
                                crate::v3::Scope::Entry {
                                    id: gid.clone(),
                                    module: None,
                                },
                                window,
                                cx,
                            )
                        })
                    })
                    .child(ui.row(
                        gname,
                        format!(
                            "{} · {} · {pct}%",
                            ui.fmt(v5_stats::ENTRIES_COUNT, &[("count", &g.count)]),
                            ui.words(g.words)
                        ),
                    ))
                    .child(ui.stroke(&format!("dash-grp-bar-{idx}"), frac, Some(p.accent))),
            );
        }
        body_children.push(grp_box.into_any_element());
    }

    slip_card(
        ui.id("dash-length-rhythm"),
        "dash-length-rhythm",
        &ui.theme,
        Some(SharedTitle(ui.t(v5_stats::LENGTH_DISTRIBUTION))),
        Some(avg_legend.into_any_element()),
        body_children,
    )
}

/// 53×7 Writing Activity Heatmap card (sand-ink 5-level scale, interactive hover readout).
pub(crate) fn render_activity_heatmap(
    ui: &Ui<'_>,
    grid: &HeatmapGrid,
    daily_target: Option<i64>,
    hovered: Option<usize>,
    bounds_slot: Rc<Cell<Option<Bounds<Pixels>>>>,
    cx: &mut Context<View>,
) -> AnyElement {
    use keys::v5_stats;
    let p = ui.theme.palette;
    let s = ui.theme.scale;
    let columns = grid.columns.max(1);
    let cell_count = grid.cells.len();

    let header_right = if let Some(cell) = hovered.and_then(|i| grid.cells.get(i)) {
        let mut text = format!("{} · {}", cell.day, ui.words(cell.words));
        if daily_target.is_some_and(|t| t > 0) && cell.hit_target {
            text.push_str(" · ✓");
        }
        div()
            .id(ui.id("heatmap-readout"))
            .debug_selector(|| "heatmap-readout".into())
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(s.caption, s.line_caption)
            .text_color(p.ink(1).solid())
            .child(text)
    } else {
        let days_unit = ui.t(keys::project_picker::heat::DAYS_UNIT);
        div()
            .id(ui.id("heatmap-readout"))
            .debug_selector(|| "heatmap-readout".into())
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(s.caption, s.line_caption)
            .text_color(p.muted().solid())
            .child(format!(
                "{} {} · {}",
                grid.active_days,
                days_unit,
                ui.words(grid.total_words)
            ))
    };

    // Month labels positioned proportionally across the 53 columns.
    let month_row = div()
        .relative()
        .w_full()
        .h(px(16.0))
        .ml(px(28.0))
        .font_role(Role::Index)
        .type_px(s.caption, s.caption)
        .text_color(p.muted().solid())
        .children(grid.month_labels.iter().map(|(col, label)| {
            div()
                .absolute()
                .top_0()
                .left(relative(*col as f32 / columns as f32))
                .whitespace_nowrap()
                .child(label.clone())
        }));

    let weekday_col = div()
        .flex_none()
        .w(px(24.0))
        .h(px(98.0))
        .flex()
        .flex_col()
        .justify_between()
        .font_role(Role::Index)
        .type_px(s.caption, s.caption)
        .text_color(p.muted().solid())
        .children(
            [
                Some(v5_stats::WEEKDAY_MON),
                None,
                Some(v5_stats::WEEKDAY_WED),
                None,
                Some(v5_stats::WEEKDAY_FRI),
                None,
                None,
            ]
            .into_iter()
            .map(|k| {
                div()
                    .h(px(14.0))
                    .flex()
                    .items_center()
                    .children(k.map(|key| ui.t(key)))
            }),
        );

    let level_colors: [Hsla; 5] = [
        p.ink(5).alpha(if p.dark { 0.35 } else { 0.45 }),
        p.accent.alpha(0.26),
        p.accent.alpha(0.48),
        p.accent.alpha(0.72),
        p.accent.solid(),
    ];
    let ring_color = p.ink(1).alpha(0.75);
    let paint_levels: Vec<u8> = grid.cells.iter().map(|c| c.level).collect();
    let paint_bounds = bounds_slot.clone();

    let grid_canvas = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            paint_bounds.set(Some(bounds));
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let col_step = w / columns as f32;
            let row_step = h / 7.0;
            let cell = (col_step.min(row_step) - 2.5).max(4.0);
            let pad_x = (col_step - cell) * 0.5;
            let pad_y = (row_step - cell) * 0.5;
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);

            for (i, &lvl) in paint_levels.iter().enumerate() {
                let col = i / 7;
                let row = i % 7;
                let x = ox + col as f32 * col_step + pad_x;
                let y = oy + row as f32 * row_step + pad_y;
                let rect = Bounds::new(point(px(x), px(y)), size(px(cell), px(cell)));
                let color = level_colors[usize::from(lvl.min(4))];
                window
                    .paint_quad(gpui::fill(rect, color).corner_radii(Corners::all(px(radius::SM))));

                if hovered == Some(i) {
                    let ring = Bounds::new(
                        point(px(x - 1.0), px(y - 1.0)),
                        size(px(cell + 2.0), px(cell + 2.0)),
                    );
                    window.paint_quad(gpui::quad(
                        ring,
                        px(radius::SM),
                        gpui::transparent_black(),
                        px(1.0),
                        ring_color,
                        gpui::BorderStyle::Solid,
                    ));
                }
            }
        },
    )
    .size_full();

    let move_bounds = bounds_slot;
    let interactive_grid = div()
        .id(ui.id("dash-heatmap-cells"))
        .debug_selector(|| "dash-heatmap-cells".into())
        .flex_1()
        .min_w_0()
        .h(px(98.0))
        .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
            let Some(bounds) = move_bounds.get() else {
                return;
            };
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let local = e.position - bounds.origin;
            let col = ((f32::from(local.x) / w) * columns as f32).floor() as isize;
            let row = ((f32::from(local.y) / h) * 7.0).floor() as isize;
            let idx = if col >= 0 && (col as usize) < columns && (0..7).contains(&row) {
                let i = col as usize * 7 + row as usize;
                (i < cell_count).then_some(i)
            } else {
                None
            };
            this.set_hovered_heatmap(idx, cx);
        }))
        .on_hover(cx.listener(|this, on: &bool, _, cx| {
            if !*on {
                this.set_hovered_heatmap(None, cx);
            }
        }))
        .child(grid_canvas);

    let legend = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(4.0))
        .children(
            level_colors
                .into_iter()
                .map(|c| div().w(px(10.0)).h(px(10.0)).rounded(px(radius::SM)).bg(c)),
        );

    slip_card(
        ui.id("dash-heatmap-card"),
        "dash-heatmap-card",
        &ui.theme,
        Some(SharedTitle(ui.t(v5_stats::ACTIVITY_HEATMAP))),
        Some(header_right.into_any_element()),
        vec![
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(month_row)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .child(weekday_col)
                        .child(interactive_grid),
                )
                .into_any_element(),
            legend.into_any_element(),
        ],
    )
}

pub(crate) fn render_daily_trend(
    ui: &Ui<'_>,
    trend: &DailyTrend,
    range: TrendRange,
    daily_target: Option<i64>,
    hovered: Option<usize>,
    bounds_slot: Rc<Cell<Option<Bounds<Pixels>>>>,
    cx: &mut Context<View>,
) -> AnyElement {
    use keys::v5_stats;
    let p = ui.theme.palette;
    let s = ui.theme.scale;

    let view_entity = cx.entity().downgrade();
    let switcher = Segmented::new(
        ui.id("dash-trend-range"),
        [
            ui.t(v5_stats::RANGE30D),
            ui.t(v5_stats::RANGE90D),
            ui.t(v5_stats::RANGE365D),
        ],
        range.index(),
    )
    .text_size(s.caption)
    .pad_x(8.0)
    .shorter(4.0)
    .on_change(move |idx, _, cx| {
        if let Some(v) = view_entity.upgrade() {
            v.update(cx, |this, cx| {
                this.set_trend_range(TrendRange::from_index(idx), cx);
            });
        }
    });

    // Sub-header readout / legend (zero-jitter).
    let readout = if let Some(pt) = hovered.and_then(|i| trend.points.get(i)) {
        let mut summary = format!(
            "{} · {} · {}: {}",
            pt.day,
            ui.words(pt.words),
            ui.t(v5_stats::ROLLING_AVG7),
            ui.n(pt.rolling_avg_7.round() as i64)
        );
        if daily_target.is_some_and(|t| t > 0) && pt.hit_target {
            summary.push_str(" · ✓");
        }
        div()
            .id(ui.id("daily-trend-readout"))
            .debug_selector(|| "daily-trend-readout".into())
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(s.caption, s.line_caption)
            .text_color(p.ink(1).solid())
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(summary)
    } else {
        let mut strip = div()
            .id(ui.id("daily-trend-readout"))
            .debug_selector(|| "daily-trend-readout".into())
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(s.caption, s.line_caption)
            .text_color(p.muted().solid())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .child(div().w(px(10.0)).h(px(2.0)).bg(p.ink(1).alpha(0.85)))
                            .child(ui.t(v5_stats::ROLLING_AVG7)),
                    )
                    .when(daily_target.is_some_and(|t| t > 0), |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .child(div().w(px(10.0)).h(px(1.5)).bg(p.warning.alpha(0.85)))
                                .child(ui.t(v5_stats::DAILY_TARGET_LINE)),
                        )
                    }),
            );
        if daily_target.is_some_and(|t| t > 0) {
            let hit_badge = format!(
                "{}: {}",
                ui.t(v5_stats::TARGET_HIT_RATE),
                ui.fmt(
                    v5_stats::DAYS_HIT,
                    &[("hit", &trend.hit_days), ("total", &trend.total_days)],
                )
            );
            strip = strip.child(div().text_color(p.ink(2).solid()).child(hit_badge));
        }
        strip
    };

    let points = trend.points.clone();
    let count = points.len();
    let max_val = trend.max_value.max(1.0);
    let target_val = daily_target.filter(|&t| t > 0).map(|t| t as f64);
    let paint_bounds = bounds_slot.clone();

    let bar_hit_color = p.accent.alpha(0.76);
    let bar_reg_color = p.ink(2).alpha(0.45);
    let bar_hot_color = p.accent.solid();
    let line_color = p.ink(1).alpha(0.85);
    let target_color = p.warning.alpha(0.82);
    let grid_color = p.subtle_hairline();
    let hover_wash = p.accent.alpha(0.08);

    let chart_canvas = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            paint_bounds.set(Some(bounds));
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w <= 0.0 || h <= 0.0 || points.is_empty() {
                return;
            }
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);
            let top_pad = 6.0f32;
            let bot_pad = 2.0f32;
            let plot_h = (h - top_pad - bot_pad).max(1.0);
            let base_y = oy + top_pad + plot_h;

            // Subtle horizontal gridlines at mid and top.
            for frac in [0.5f32, 1.0f32] {
                let gy = base_y - plot_h * frac;
                window.paint_quad(gpui::fill(
                    Bounds::new(point(px(ox), px(gy)), size(px(w), px(surface::HAIRLINE))),
                    grid_color,
                ));
            }

            let n = points.len();
            let slot_w = w / n as f32;
            let gap = if n > 120 {
                0.5
            } else if n > 45 {
                1.0
            } else {
                2.0
            };
            let bar_w = (slot_w - gap).max(1.0);
            let any_hot = hovered.is_some();

            for (i, pt) in points.iter().enumerate() {
                let x = ox + i as f32 * slot_w + (slot_w - bar_w) * 0.5;
                if hovered == Some(i) {
                    window.paint_quad(gpui::fill(
                        Bounds::new(
                            point(px(ox + i as f32 * slot_w), px(oy)),
                            size(px(slot_w), px(h)),
                        ),
                        hover_wash,
                    ));
                }
                if pt.words > 0 {
                    let frac = (pt.words as f64 / max_val).clamp(0.0, 1.0) as f32;
                    let bh = (plot_h * frac).max(2.0);
                    let mut color = if hovered == Some(i) {
                        bar_hot_color
                    } else if pt.hit_target {
                        bar_hit_color
                    } else {
                        bar_reg_color
                    };
                    if any_hot && hovered != Some(i) {
                        color.a *= 0.38;
                    }
                    window.paint_quad(
                        gpui::fill(
                            Bounds::new(point(px(x), px(base_y - bh)), size(px(bar_w), px(bh))),
                            color,
                        )
                        .corner_radii(Corners {
                            top_left: px(radius::XS),
                            top_right: px(radius::XS),
                            bottom_left: px(0.0),
                            bottom_right: px(0.0),
                        }),
                    );
                }
            }

            // Dashed daily target line.
            if let Some(t) = target_val {
                let frac = (t / max_val).clamp(0.0, 1.0) as f32;
                let ty = base_y - plot_h * frac;
                paint_dashed_hline(window, ox, ox + w, ty, target_color);
            }

            // 7-day rolling average polyline.
            if n >= 2 {
                let mut stroke = PathBuilder::stroke(px(1.75));
                for (i, pt) in points.iter().enumerate() {
                    let cx_pt = ox + (i as f32 + 0.5) * slot_w;
                    let frac = (pt.rolling_avg_7 / max_val).clamp(0.0, 1.0) as f32;
                    let cy_pt = base_y - plot_h * frac;
                    let p_pt = point(px(cx_pt), px(cy_pt));
                    if i == 0 {
                        stroke.move_to(p_pt);
                    } else {
                        stroke.line_to(p_pt);
                    }
                }
                if let Ok(built) = stroke.build() {
                    window.paint_path(built, line_color);
                }
            }
        },
    )
    .size_full();

    let move_bounds = bounds_slot;
    let plot_box = div()
        .id(ui.id("dash-daily-plot"))
        .debug_selector(|| "dash-daily-plot".into())
        .w_full()
        .h(px(156.0))
        .border_b(px(surface::HAIRLINE))
        .border_color(p.hairline())
        .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
            let Some(bounds) = move_bounds.get() else {
                return;
            };
            let w = f32::from(bounds.size.width);
            if w <= 0.0 || count == 0 {
                return;
            }
            let local_x = f32::from(e.position.x - bounds.origin.x);
            let idx = ((local_x / w) * count as f32).floor() as isize;
            let hit = (idx >= 0 && (idx as usize) < count).then_some(idx as usize);
            this.set_hovered_daily(hit, cx);
        }))
        .on_hover(cx.listener(|this, on: &bool, _, cx| {
            if !*on {
                this.set_hovered_daily(None, cx);
            }
        }))
        .child(chart_canvas);

    let axis_row = axis_dates_row(
        ui,
        trend.points.first().map(|p| p.day.as_str()),
        trend.points.get(count / 2).map(|p| p.day.as_str()),
        trend.points.last().map(|p| p.day.as_str()),
    );

    slip_card(
        ui.id("dash-daily-trend-card"),
        "dash-daily-trend-card",
        &ui.theme,
        Some(SharedTitle(ui.t(v5_stats::DAILY_TREND))),
        Some(switcher.into_any_element()),
        vec![
            readout.into_any_element(),
            plot_box.into_any_element(),
            axis_row.into_any_element(),
        ],
    )
}

pub(crate) fn render_cumulative_growth(
    ui: &Ui<'_>,
    series: &CumulativeSeries,
    range: TrendRange,
    word_target: Option<i64>,
    hovered: Option<usize>,
    bounds_slot: Rc<Cell<Option<Bounds<Pixels>>>>,
    cx: &mut Context<View>,
) -> AnyElement {
    use keys::v5_stats;
    let p = ui.theme.palette;
    let s = ui.theme.scale;

    let range_badge = ui.small(match range {
        TrendRange::D30 => ui.t(v5_stats::RANGE30D),
        TrendRange::D90 => ui.t(v5_stats::RANGE90D),
        TrendRange::D365 => ui.t(v5_stats::RANGE365D),
    });

    let readout = if let Some(pt) = hovered.and_then(|i| series.points.get(i)) {
        div()
            .id(ui.id("cumulative-readout"))
            .debug_selector(|| "cumulative-readout".into())
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(s.caption, s.line_caption)
            .text_color(p.ink(1).solid())
            .child(format!("{} · {}", pt.day, ui.words(pt.total_words)))
    } else if let Some(eta) = &series.eta {
        let eta_text = match eta {
            ProjectedEta::TargetReached => ui.t(v5_stats::ETA_TARGET_REACHED),
            ProjectedEta::NoPace => ui.t(v5_stats::ETA_NO_PACE),
            ProjectedEta::Days { days, date, .. } => {
                ui.fmt(v5_stats::ETA_DAYS, &[("days", days), ("date", date)])
            }
        };
        div()
            .id(ui.id("cumulative-readout"))
            .debug_selector(|| "cumulative-readout".into())
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(s.caption, s.line_caption)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .text_color(p.muted().solid())
                    .child(div().w(px(10.0)).h(px(1.5)).bg(p.warning.alpha(0.85)))
                    .child(ui.t(v5_stats::WORD_TARGET_LINE)),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(p.ink(2).solid())
                    .child(format!("{}: {}", ui.t(v5_stats::PROJECTED_ETA), eta_text)),
            )
    } else {
        div()
            .id(ui.id("cumulative-readout"))
            .debug_selector(|| "cumulative-readout".into())
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(s.caption, s.line_caption)
            .text_color(p.muted().solid())
            .child(format!("+{}", ui.words(series.net_gain)))
    };

    let points = series.points.clone();
    let count = points.len();
    let max_words = series.max_words.max(1) as f64;
    let target_val = word_target.filter(|&t| t > 0).map(|t| t as f64);
    let paint_bounds = bounds_slot.clone();

    let fill_color = p.accent.alpha(0.13);
    let stroke_color = p.accent.solid();
    let target_color = p.warning.alpha(0.82);
    let grid_color = p.subtle_hairline();
    let guide_color = p.ink(3).alpha(0.45);

    let chart_canvas = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            paint_bounds.set(Some(bounds));
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w <= 0.0 || h <= 0.0 || points.is_empty() {
                return;
            }
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);
            let top_pad = 8.0f32;
            let bot_pad = 2.0f32;
            let plot_h = (h - top_pad - bot_pad).max(1.0);
            let base_y = oy + top_pad + plot_h;

            for frac in [0.5f32, 1.0f32] {
                let gy = base_y - plot_h * frac;
                window.paint_quad(gpui::fill(
                    Bounds::new(point(px(ox), px(gy)), size(px(w), px(surface::HAIRLINE))),
                    grid_color,
                ));
            }

            let n = points.len();
            let coords: Vec<(f32, f32)> = points
                .iter()
                .enumerate()
                .map(|(i, pt)| {
                    let t = if n > 1 {
                        i as f32 / (n - 1) as f32
                    } else {
                        0.5
                    };
                    let x = ox + t * w;
                    let frac = (pt.total_words as f64 / max_words).clamp(0.0, 1.0) as f32;
                    let y = base_y - plot_h * frac;
                    (x, y)
                })
                .collect();

            if coords.len() >= 2 {
                // Soft filled area under curve.
                let mut area = PathBuilder::fill();
                area.move_to(point(px(coords[0].0), px(base_y)));
                for &(x, y) in &coords {
                    area.line_to(point(px(x), px(y)));
                }
                area.line_to(point(px(coords[coords.len() - 1].0), px(base_y)));
                area.close();
                if let Ok(built) = area.build() {
                    window.paint_path(built, fill_color);
                }

                // Crisp curve stroke.
                let mut stroke = PathBuilder::stroke(px(2.0));
                for (i, &(x, y)) in coords.iter().enumerate() {
                    let pt = point(px(x), px(y));
                    if i == 0 {
                        stroke.move_to(pt);
                    } else {
                        stroke.line_to(pt);
                    }
                }
                if let Ok(built) = stroke.build() {
                    window.paint_path(built, stroke_color);
                }
            }

            // Word target dashed line.
            if let Some(t) = target_val {
                let frac = (t / max_words).clamp(0.0, 1.0) as f32;
                let ty = base_y - plot_h * frac;
                paint_dashed_hline(window, ox, ox + w, ty, target_color);
            }

            // Hover vertical hairline + active dot.
            if let Some(&(hx, hy)) = hovered.and_then(|i| coords.get(i)) {
                window.paint_quad(gpui::fill(
                    Bounds::new(point(px(hx), px(oy)), size(px(1.0), px(h))),
                    guide_color,
                ));
                window.paint_quad(
                    gpui::fill(
                        Bounds::new(point(px(hx - 3.5), px(hy - 3.5)), size(px(7.0), px(7.0))),
                        stroke_color,
                    )
                    .corner_radii(Corners::all(px(3.5))),
                );
            }
        },
    )
    .size_full();

    let move_bounds = bounds_slot;
    let plot_box = div()
        .id(ui.id("dash-cumulative-plot"))
        .debug_selector(|| "dash-cumulative-plot".into())
        .w_full()
        .h(px(156.0))
        .border_b(px(surface::HAIRLINE))
        .border_color(p.hairline())
        .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
            let Some(bounds) = move_bounds.get() else {
                return;
            };
            let w = f32::from(bounds.size.width);
            if w <= 0.0 || count == 0 {
                return;
            }
            let local_x = f32::from(e.position.x - bounds.origin.x);
            let idx = ((local_x / w) * count as f32).floor() as isize;
            let hit = (idx >= 0 && (idx as usize) < count).then_some(idx as usize);
            this.set_hovered_cumulative(hit, cx);
        }))
        .on_hover(cx.listener(|this, on: &bool, _, cx| {
            if !*on {
                this.set_hovered_cumulative(None, cx);
            }
        }))
        .child(chart_canvas);

    let axis_row = axis_dates_row(
        ui,
        series.points.first().map(|p| p.day.as_str()),
        series.points.get(count / 2).map(|p| p.day.as_str()),
        series.points.last().map(|p| p.day.as_str()),
    );

    slip_card(
        ui.id("dash-cumulative-card"),
        "dash-cumulative-card",
        &ui.theme,
        Some(SharedTitle(ui.t(v5_stats::CUMULATIVE_GROWTH))),
        Some(range_badge.into_any_element()),
        vec![
            readout.into_any_element(),
            plot_box.into_any_element(),
            axis_row.into_any_element(),
        ],
    )
}

fn axis_dates_row(
    ui: &Ui<'_>,
    start: Option<&str>,
    mid: Option<&str>,
    end: Option<&str>,
) -> gpui::Div {
    let p = ui.theme.palette;
    let s = ui.theme.scale;
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .font_role(Role::Index)
        .tabular_nums()
        .type_px(s.caption, s.caption)
        .text_color(p.muted().solid())
        .child(start.map(analytics::short_date).unwrap_or("").to_owned())
        .child(mid.map(analytics::short_date).unwrap_or("").to_owned())
        .child(end.map(analytics::short_date).unwrap_or("").to_owned())
}

/// 7-column Weekday Distribution (Mon–Sun) bar chart highlighting the strongest writing day.
pub(crate) fn render_weekday_distribution(
    ui: &Ui<'_>,
    stats: &WeekdayStats,
    hovered: Option<usize>,
    cx: &mut Context<View>,
) -> AnyElement {
    use keys::v5_stats;
    let p = ui.theme.palette;
    let s = ui.theme.scale;
    let labels = [
        ui.t(v5_stats::WEEKDAY_MON),
        ui.t(v5_stats::WEEKDAY_TUE),
        ui.t(v5_stats::WEEKDAY_WED),
        ui.t(v5_stats::WEEKDAY_THU),
        ui.t(v5_stats::WEEKDAY_FRI),
        ui.t(v5_stats::WEEKDAY_SAT),
        ui.t(v5_stats::WEEKDAY_SUN),
    ];
    let plot_h = 112.0f32;
    let any_hot = hovered.is_some();

    let header_right = if let Some(idx) = hovered.filter(|&i| i < 7) {
        let bin = &stats.bins[idx];
        div()
            .id(ui.id("weekday-readout"))
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(s.caption, s.line_caption)
            .text_color(p.ink(1).solid())
            .child(format!(
                "{} · {}: {} · {} {}",
                labels[idx],
                ui.t(v5_stats::AVERAGE_LINE),
                ui.words(bin.avg_words.round() as u64),
                bin.active_days,
                ui.t(keys::project_picker::heat::DAYS_UNIT),
            ))
    } else if let Some(best) = stats.strongest {
        let bin = &stats.bins[best];
        div()
            .id(ui.id("weekday-readout"))
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(s.caption, s.line_caption)
            .text_color(p.muted().solid())
            .child(format!(
                "{} · {}",
                labels[best],
                ui.words(bin.avg_words.round() as u64)
            ))
    } else {
        div().id(ui.id("weekday-readout")).child(ui.small("—"))
    };

    let mut cols = div()
        .w_full()
        .h(px(plot_h + 24.0))
        .flex()
        .flex_row()
        .items_stretch()
        .gap(px(8.0));

    for (i, bin) in stats.bins.iter().enumerate() {
        let frac = (bin.avg_words / stats.max_avg).clamp(0.0, 1.0) as f32;
        let bh = if bin.avg_words <= 0.0 {
            3.0
        } else {
            (plot_h * frac).max(5.0)
        };
        let is_hot = hovered == Some(i);
        let is_strongest = stats.strongest == Some(i);
        let color = if is_hot || is_strongest {
            p.accent.solid()
        } else if bin.avg_words <= 0.0 {
            p.ink(5).alpha(0.45)
        } else {
            p.ink(2).alpha(0.50)
        };

        cols = cols.child(
            div()
                .id(ui.id(&format!("dash-weekday-{i}")))
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_end()
                .gap(px(4.0))
                .rounded(px(radius::SM))
                .when(is_hot, |el| el.bg(p.accent.alpha(0.08)))
                .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                    this.set_hovered_weekday(i, *on, cx);
                }))
                .child(
                    div()
                        .w_full()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .justify_end()
                        .items_center()
                        .px(px(4.0))
                        .child(
                            div()
                                .w_full()
                                .h(px(bh))
                                .rounded_t(px(radius::SM))
                                .bg(color)
                                .when(any_hot && !is_hot, |el| el.opacity(0.32)),
                        ),
                )
                .child(
                    div()
                        .font_role(Role::Index)
                        .type_px(s.caption, s.line_caption)
                        .text_color(if is_hot || is_strongest {
                            p.ink(1).solid()
                        } else {
                            p.muted().solid()
                        })
                        .child(labels[i].clone()),
                ),
        );
    }

    slip_card(
        ui.id("dash-weekday-card"),
        "dash-weekday-card",
        &ui.theme,
        Some(SharedTitle(ui.t(v5_stats::WEEKDAY_DISTRIBUTION))),
        Some(header_right.into_any_element()),
        vec![cols.into_any_element()],
    )
}

/// Auto-binned Document Length Distribution Histogram with Mean & Median readouts.
pub(crate) fn render_length_histogram(
    ui: &Ui<'_>,
    dist: &LengthDistribution,
    hovered: Option<usize>,
    cx: &mut Context<View>,
) -> AnyElement {
    use keys::v5_stats;
    let p = ui.theme.palette;
    let s = ui.theme.scale;
    let plot_h = 112.0f32;
    let max_count = dist.max_count.max(1) as f32;
    let any_hot = hovered.is_some();

    let header_right = if let Some(bin) = hovered.and_then(|i| dist.bins.get(i)) {
        div()
            .id(ui.id("hist-readout"))
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(s.caption, s.line_caption)
            .text_color(p.ink(1).solid())
            .child(format!(
                "{}–{} · {}",
                analytics::compact_bound(bin.min_words),
                analytics::compact_bound(bin.max_words),
                ui.fmt(v5_stats::ENTRIES_COUNT, &[("count", &bin.count)]),
            ))
    } else {
        div()
            .id(ui.id("hist-readout"))
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(s.caption, s.line_caption)
            .text_color(p.muted().solid())
            .child(format!(
                "{}: {} · {}: {}",
                ui.t(v5_stats::MEAN_WORDS),
                ui.n(dist.mean.round() as i64),
                ui.t(v5_stats::MEDIAN_WORDS),
                ui.n(dist.median.round() as i64),
            ))
    };

    let body: AnyElement = if dist.bins.is_empty() {
        div()
            .h(px(plot_h + 24.0))
            .flex()
            .items_center()
            .justify_center()
            .child(ui.small("—"))
            .into_any_element()
    } else {
        let mut cols = div()
            .w_full()
            .h(px(plot_h + 36.0))
            .flex()
            .flex_row()
            .items_stretch()
            .gap(px(8.0));
        for (i, bin) in dist.bins.iter().enumerate() {
            let frac = (bin.count as f32 / max_count).clamp(0.0, 1.0);
            let bh = if bin.count == 0 {
                3.0
            } else {
                (plot_h * frac).max(6.0)
            };
            let is_hot = hovered == Some(i);
            let color = if is_hot {
                p.accent.solid()
            } else if bin.count == 0 {
                p.ink(5).alpha(0.40)
            } else {
                p.ink(2).alpha(0.55)
            };
            let range_lbl = if bin.min_words == bin.max_words {
                analytics::compact_bound(bin.min_words)
            } else {
                format!(
                    "{}–{}",
                    analytics::compact_bound(bin.min_words),
                    analytics::compact_bound(bin.max_words)
                )
            };
            cols = cols.child(
                div()
                    .id(ui.id(&format!("dash-hist-bin-{i}")))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_end()
                    .gap(px(4.0))
                    .rounded(px(radius::SM))
                    .when(is_hot, |el| el.bg(p.accent.alpha(0.08)))
                    .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                        this.set_hovered_hist(i, *on, cx);
                    }))
                    .child(
                        div()
                            .w_full()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .justify_end()
                            .items_center()
                            .gap(px(3.0))
                            .px(px(3.0))
                            .child(
                                div()
                                    .font_role(Role::Index)
                                    .tabular_nums()
                                    .type_px(s.caption, s.caption)
                                    .text_color(if is_hot {
                                        p.ink(1).solid()
                                    } else {
                                        p.muted().solid()
                                    })
                                    .child(if bin.count > 0 {
                                        bin.count.to_string()
                                    } else {
                                        String::new()
                                    }),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(px(bh))
                                    .rounded_t(px(radius::SM))
                                    .bg(color)
                                    .when(any_hot && !is_hot, |el| el.opacity(0.32)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .font_role(Role::Index)
                            .tabular_nums()
                            .type_px(s.caption, s.line_caption)
                            .text_color(if is_hot {
                                p.ink(1).solid()
                            } else {
                                p.muted().solid()
                            })
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(range_lbl),
                    ),
            );
        }
        cols.into_any_element()
    };

    slip_card(
        ui.id("dash-length-hist-card"),
        "dash-length-hist-card",
        &ui.theme,
        Some(SharedTitle(ui.t(v5_stats::LENGTH_DISTRIBUTION))),
        Some(header_right.into_any_element()),
        vec![body],
    )
}

pub(crate) fn render_structure_reading(
    ui: &Ui<'_>,
    id_suffix: &str,
    selector: &'static str,
    summary: StructureSummary,
    templates: &[TemplateBreakdown],
) -> AnyElement {
    use keys::{k4_pages, v5_fill, v5_stats};
    let p = ui.theme.palette;
    let rt = analytics::estimate_reading_time(summary.words, summary.chars);
    let h_total = summary.headings.total();
    let h_denom = h_total.max(1) as f32;

    let metrics_block = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(ui.row(
            ui.t(v5_stats::PARAGRAPHS_COUNT),
            ui.n(summary.paragraphs as i64),
        ))
        .child(ui.row(
            ui.t(v5_stats::AVG_PARAGRAPH),
            if summary.paragraphs > 0 {
                ui.words(summary.avg_paragraph_words())
            } else {
                "—".into()
            },
        ))
        .child(ui.row(ui.t(v5_stats::READING_TIME), format_reading_time(ui, rt)))
        .child(ui.row(ui.t(v5_stats::HEADINGS_COUNT), ui.n(h_total as i64)));

    // H1 / H2 / H3 breakdown bars (strictly labeled H1, H2, H3 only).
    let heading_rows = [
        (ui.t(k4_pages::H1), summary.headings.h1, "h1"),
        (ui.t(k4_pages::H2), summary.headings.h2, "h2"),
        (ui.t(k4_pages::H3), summary.headings.h3, "h3"),
    ];
    let mut headings_block = div()
        .w_full()
        .pt(px(8.0))
        .border_t(px(surface::HAIRLINE))
        .border_color(p.hairline())
        .flex()
        .flex_col()
        .gap(px(6.0));
    for (label, count, slug) in heading_rows {
        let frac = if h_total > 0 {
            count as f32 / h_denom
        } else {
            0.0
        };
        headings_block = headings_block.child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(ui.row(label, ui.n(count as i64)))
                .child(ui.stroke(&format!("struct-{id_suffix}-{slug}"), frac, Some(p.accent))),
        );
    }

    let mut children: Vec<AnyElement> = vec![
        metrics_block.into_any_element(),
        headings_block.into_any_element(),
    ];

    if !templates.is_empty() {
        let total_tpl_words: u64 = templates.iter().map(|t| t.words).sum();
        let total_tpl_entries: usize = templates.iter().map(|t| t.entry_count).sum();
        let mut tpl_block = div()
            .w_full()
            .pt(px(8.0))
            .border_t(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(ui.small(ui.t(v5_stats::TEMPLATES_TOTAL)));

        for (i, item) in templates.iter().take(6).enumerate() {
            let name = item
                .name
                .clone()
                .unwrap_or_else(|| ui.t(v5_fill::NO_TEMPLATE_ENTRIES).to_string());
            let frac = if total_tpl_words > 0 {
                item.words as f32 / total_tpl_words as f32
            } else if total_tpl_entries > 0 {
                item.entry_count as f32 / total_tpl_entries as f32
            } else {
                0.0
            };
            let val_text = if item.words > 0 {
                format!(
                    "{} · {}",
                    ui.fmt(v5_stats::ENTRIES_COUNT, &[("count", &item.entry_count)]),
                    ui.words(item.words)
                )
            } else {
                ui.fmt(v5_stats::ENTRIES_COUNT, &[("count", &item.entry_count)])
                    .to_string()
            };
            tpl_block = tpl_block.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(ui.row(name, val_text))
                    .child(ui.stroke(
                        &format!("template-share-{id_suffix}-{i}"),
                        frac,
                        Some(p.ink(2)),
                    )),
            );
        }
        children.push(tpl_block.into_any_element());
    }

    slip_card(
        ui.id(&format!("dash-structure-{id_suffix}")),
        selector,
        &ui.theme,
        Some(SharedTitle(ui.t(v5_stats::STRUCTURE_DENSITY))),
        None,
        children,
    )
}
