//! Relation curves between island cards and their shared legend.

use std::collections::HashMap;
use std::rc::Rc;

use dr_i18n::keys::edge_kind_manager as k_ekm;
use dr_i18n::keys::story_graph::edge as k_edge;
use dr_i18n::keys::super_element::isles as k_isles;
use dr_shell::strings::{t, tf};
use dr_ui::{Theme, tokens::Rgb};
use dr_view_peek::PeekMode;
use dr_view_relations::legend::{Legend, Row as LegendRow, render as render_shared_legend};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString,
    Styled, Window, div, px,
};

use super::ElementOverview;
use crate::isles::WorldPoint;

/// One relation pair drawn between two island cards: a quadratic curve from
/// the card whose id sorts first, bent apart from the other pairs between
/// the same two cards.
#[derive(Clone, Debug)]
pub struct RelationCurve {
    pub id: String,
    pub relation_type_id: String,
    pub from_id: String,
    pub to_id: String,
    pub color: Rgb,
    pub p0: WorldPoint,
    pub ctrl: WorldPoint,
    pub p2: WorldPoint,
}

/// How far the `index`-th of `count` curves between one pair of cards bends.
pub fn curve_bend(index: usize, count: usize) -> f64 {
    if count > 1 {
        ((index as f64) - ((count - 1) as f64) / 2.0) * 0.16
    } else {
        0.07
    }
}

impl ElementOverview {
    pub(crate) fn build_relation_curves(&self, ink: Rgb) -> Vec<RelationCurve> {
        let present = self.present_element_ids();
        let shown = |r: &dr_view_peek::GraphRelation| {
            present.contains(&r.from)
                && present.contains(&r.to)
                && !self.hidden_relation_type_ids.contains(&r.relation_type)
                && self.element_centers.contains_key(&r.from)
                && self.element_centers.contains_key(&r.to)
        };
        let pair = |r: &dr_view_peek::GraphRelation| {
            if r.from <= r.to {
                (r.from.clone(), r.to.clone())
            } else {
                (r.to.clone(), r.from.clone())
            }
        };
        let mut pair_totals: HashMap<(String, String), usize> = HashMap::new();
        for r in self.relations.iter().filter(|r| shown(r)) {
            *pair_totals.entry(pair(r)).or_insert(0) += 1;
        }
        let mut pair_seen: HashMap<(String, String), usize> = HashMap::new();
        let mut out = Vec::new();
        for r in self.relations.iter().filter(|r| shown(r)) {
            let key = pair(r);
            let total = pair_totals.get(&key).copied().unwrap_or(1);
            let idx = *pair_seen
                .entry(key)
                .and_modify(|v| *v += 1)
                .or_insert(0usize);
            let bend = curve_bend(idx, total);
            let at = |id: &str| {
                let c = &self.element_centers[id];
                WorldPoint::new(f64::from(c.x), f64::from(c.y))
            };
            let (p0, p2) = if r.from < r.to {
                (at(&r.from), at(&r.to))
            } else {
                (at(&r.to), at(&r.from))
            };
            let (dx, dy) = (p2.x - p0.x, p2.y - p0.y);
            out.push(RelationCurve {
                id: r.id.clone(),
                relation_type_id: r.relation_type.clone(),
                from_id: r.from.clone(),
                to_id: r.to.clone(),
                color: ink,
                p0,
                ctrl: WorldPoint::new(
                    (p0.x + p2.x) * 0.5 - dy * bend,
                    (p0.y + p2.y) * 0.5 + dx * bend,
                ),
                p2,
            });
        }
        out
    }

    pub(crate) fn render_legend(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = Theme::of(window, cx).palette;
        let present = self.present_element_ids();
        let sand_count = self.threshold_sand_pairs().len();

        let mut counts_by_type: HashMap<&str, usize> = HashMap::new();
        for r in &self.relations {
            if present.contains(&r.from) && present.contains(&r.to) {
                *counts_by_type.entry(r.relation_type.as_str()).or_insert(0) += 1;
            }
        }

        let mut rows = Vec::with_capacity(1 + self.relation_types.len());
        rows.push(LegendRow {
            id: "se-legend-sand-lines".to_owned(),
            label: t(cx, k_isles::LINES),
            count: sand_count,
            color: p.ink(3),
            visible: self.lines_on,
            hint: t(cx, k_isles::LINES_TITLE),
            sand: true,
        });

        for rt in &self.relation_types {
            let count = counts_by_type.get(rt.id.as_str()).copied().unwrap_or(0);
            if count == 0 && self.relation_types.len() > 6 {
                continue;
            }
            let hidden = self.hidden_relation_type_ids.contains(&rt.id);
            let rt_name = rt.name.as_str();
            let hint = if hidden {
                tf(cx, k_edge::SHOW_KIND, &[("label", &rt_name)])
            } else {
                tf(cx, k_edge::HIDE_KIND, &[("label", &rt_name)])
            };
            rows.push(LegendRow {
                id: format!("se-legend-type-{}", rt.id),
                label: SharedString::from(rt.name.clone()),
                count,
                color: p.ink(2),
                visible: !hidden,
                hint,
                sand: false,
            });
        }

        let weak_toggle = cx.entity().downgrade();
        let shared = render_shared_legend(
            Legend {
                id: "se-relation-legend",
                rows,
                empty: t(cx, k_ekm::EMPTY),
                toggle: Rc::new(move |row_id, _window, cx| {
                    if let Some(ov) = weak_toggle.upgrade() {
                        ov.update(cx, |this, cx| {
                            if row_id == "se-legend-sand-lines" {
                                this.toggle_sand_lines(cx);
                            } else if let Some(tid) = row_id.strip_prefix("se-legend-type-") {
                                this.toggle_relation_type(tid, cx);
                            }
                        });
                    }
                }),
            },
            window,
            cx,
        );

        // Beside the small card, never under it: the card stands 16 from the
        // right edge and the legend keeps 12 more. The sheet stands beside the
        // canvas, not over it.
        let carded = self.island_subject().is_some() && self.peek.read(cx).mode() == PeekMode::Peek;
        let right_offset = if carded {
            px(dr_view_peek::CARD_WIDTH + 28.0)
        } else {
            px(16.0)
        };

        let phone = dr_ui::touch::is_phone(cx);
        div()
            .id("se-relation-legend-wrap")
            .debug_selector(|| "islands-legend".into())
            .absolute()
            .flex()
            .flex_col()
            // On a phone beside the buttons, off the first island's name. A
            // finger or two put down on it move nothing under it.
            .when(phone, |el| {
                el.bottom(px(12.0))
                    .left(px(12.0))
                    .items_start()
                    .occlude()
                    .child(dr_ui::touch::pans_sideways())
            })
            .when(!phone, |el| {
                el.top(px(16.0)).right(right_offset).items_end()
            })
            .gap(px(6.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(shared)
            .into_any_element()
    }
}
