//! The relation graph under a finger (docs/rust-rewrite/phone.md): over the
//! whole window, as the filled islands are.
//!
//! One finger moves it every way at once and never out of sight, two look
//! nearer or farther where they are, a tap on a name brings its card up at
//! the foot. A name held lights with its links, as under a resting pointer,
//! and goes where the finger takes it. The relations stand in a list at the
//! lower left and three buttons (smaller, larger, back to the start) at the
//! lower right, where the islands have theirs.

use dr_i18n::keys::{material_editor as k_zoom, story_graph::edge as k_edge, super_element};
use dr_shell::strings::{t, tf};
use dr_ui::{
    components::IconButton,
    sand::Icon,
    touch::{self, Pinch},
};
use gpui::{
    AnyElement, App, Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Point, SharedString, Styled as _, Window, div, px,
};

use std::rc::Rc;

use crate::graph_fill::{RelationGraph, ZOOM_MAX, ZOOM_MIN};
use crate::legend::{self, Legend, Row};

/// How large the graph opens: all of it in sight as long as its names are
/// read at arm's length, and no larger than the islands.
pub(crate) const OPENS: (f32, f32) = (0.9, 1.15);
/// What is kept free at the foot for the buttons.
pub(crate) const FOOT: f32 = 56.0;
/// One press of a button.
const STEP: f32 = 1.25;
/// How much of a name stays in sight however far the graph is pushed.
const IN_SIGHT: f32 = 72.0;
/// What a finger needs to hit a name.
const HIT: f32 = 44.0;

/// Between `low` and `high`, the middle of the two when there is no such
/// place.
fn within(at: f32, low: f32, high: f32) -> f32 {
    if low > high {
        (low + high) * 0.5
    } else {
        at.clamp(low, high)
    }
}

impl RelationGraph {
    /// One way of the view's middle over the graph (world pixels), for names
    /// that lie from `low` to `high` round `among` in a room of `room`: the
    /// middle of them all when they fit, else where most of them are.
    pub(crate) fn opens_at((low, high): (f32, f32), among: f32, room: f32) -> f32 {
        if high - low <= room {
            return (low + high) * 0.5;
        }
        within(among, low + room * 0.5, high - room * 0.5)
    }

    /// The name under a finger: the one it is on, else the nearest one it
    /// would have hit were it as high as a finger.
    pub(crate) fn name_by(&self, at: Point<Pixels>) -> Option<String> {
        let near = |b: &Bounds<Pixels>| {
            let off = |at: Pixels, low: Pixels, high: Pixels| {
                f32::from(low - at).max(f32::from(at - high)).max(0.0)
            };
            (
                off(at.x, b.left(), b.right()),
                off(at.y, b.top(), b.bottom()),
            )
        };
        self.names_drawn()
            .filter_map(|(id, b)| {
                let (x, y) = near(b);
                let more = ((HIT - f32::from(b.size.height)) * 0.5).max(0.0);
                (x <= more && y <= more).then(|| (x.hypot(y), id))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id.to_owned())
    }

    /// One finger on the paper pushed it by `by`.
    pub(crate) fn pushed(&mut self, by: Point<Pixels>, cx: &mut Context<Self>) {
        self.let_go_of_view();
        self.move_by(by);
        self.keep_in_sight();
        cx.notify();
    }

    /// Two fingers: nearer or farther about what is between them, which goes
    /// along with them.
    pub(crate) fn pinched(&mut self, e: Pinch, cx: &mut Context<Self>) {
        self.let_go_of_view();
        self.scale_about(e.by, e.from);
        self.move_by(e.to - e.from);
        self.keep_in_sight();
        cx.notify();
    }

    fn zoom_press(&mut self, by: f32, cx: &mut Context<Self>) {
        self.let_go_of_view();
        self.scale_about(by, self.viewport_middle());
        self.keep_in_sight();
        cx.notify();
    }

    /// However far a finger pushes, some of the nearest name stays in sight.
    fn keep_in_sight(&mut self) {
        let view = self.viewport_bounds();
        let room = (
            f32::from(view.size.width),
            f32::from(view.size.height) - FOOT,
        );
        let back = |at: f32, long: f32, room: f32| {
            let seen = IN_SIGHT.min(long);
            within(at, seen - long, room - seen) - at
        };
        let names: Vec<String> = self.names_drawn().map(|(id, _)| id.to_owned()).collect();
        let near = names
            .iter()
            .filter_map(|id| {
                let b = self.name_box(id)?;
                let at = b.origin - view.origin;
                let by = (
                    back(at.x.into(), b.size.width.into(), room.0),
                    back(at.y.into(), b.size.height.into(), room.1),
                );
                Some((by.0.hypot(by.1), by))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, (x, y))) = near {
            self.move_by(gpui::point(px(x), px(y)));
        }
    }

    /// Laid under everything on the paper: what one finger and two do.
    pub(crate) fn under_fingers(cx: &mut Context<Self>) -> [AnyElement; 3] {
        let (one, two, held) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        [
            touch::moves_freely(move |by, _, _, cx| {
                one.update(cx, |graph, cx| graph.pushed(by, cx)).ok();
            })
            .into_any_element(),
            touch::pinches("relations-graph", move |e, _, cx| {
                two.update(cx, |graph, cx| graph.pinched(e, cx)).ok();
            })
            .into_any_element(),
            touch::carried_if(move |at, cx: &App| {
                held.upgrade()
                    .is_some_and(|graph| graph.read(cx).name_by(at).is_some())
            })
            .into_any_element(),
        ]
    }

    /// What stands over the paper at its foot: the relations, each shown or
    /// hidden, and how near the graph is looked at.
    pub(crate) fn over_paper(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let rows = self
            .kinds()
            .iter()
            .map(|kind| {
                let hidden = self.hidden_kinds().contains(&kind.id);
                let says = if hidden {
                    k_edge::SHOW_KIND
                } else {
                    k_edge::HIDE_KIND
                };
                Row {
                    id: format!("relations-graph-type-{}", kind.id),
                    label: kind.name.clone(),
                    count: kind.pairs,
                    color: kind.color,
                    visible: !hidden,
                    hint: tf(cx, says, &[("label", &kind.name)]),
                    sand: false,
                }
            })
            .collect();
        let graph = cx.weak_entity();
        let list = legend::render(
            Legend {
                id: "relations-graph-legend",
                rows,
                empty: SharedString::default(),
                toggle: Rc::new(move |row, _, cx| {
                    if let Some(id) = row.strip_prefix("relations-graph-type-") {
                        graph.update(cx, |graph, cx| graph.toggle_kind(id, cx)).ok();
                    }
                }),
            },
            window,
            cx,
        );
        let button = |id: &'static str, icon, label, f: fn(&mut Self, &mut Context<Self>)| {
            IconButton::new(id, icon)
                .floating()
                .no_tooltip()
                .label(label)
                .on_click(cx.listener(move |graph, _, _, cx| f(graph, cx)))
        };
        let buttons = div()
            .debug_selector(|| "relations-graph-zoom".into())
            .relative()
            .flex_none()
            .occlude()
            .flex()
            .flex_row()
            .gap(px(4.0))
            .child(button(
                "relations-graph-zoom-out",
                Icon::Minus,
                t(cx, k_zoom::ZOOM_OUT),
                |graph, cx| graph.zoom_press(1.0 / STEP, cx),
            ))
            .child(button(
                "relations-graph-zoom-in",
                Icon::Plus,
                t(cx, k_zoom::ZOOM_IN),
                |graph, cx| graph.zoom_press(STEP, cx),
            ))
            .child(button(
                "relations-graph-zoom-reset",
                Icon::Locate,
                t(cx, super_element::RESET),
                |graph, cx| graph.fit_view(cx),
            ));
        div()
            .absolute()
            .left(px(12.0))
            .right(px(12.0))
            .bottom(px(12.0))
            .flex()
            .flex_row()
            .items_end()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .debug_selector(|| "relations-graph-legend".into())
                    .relative()
                    .min_w_0()
                    .occlude()
                    .child(touch::pans_sideways())
                    .child(list),
            )
            .child(buttons)
            .into_any_element()
    }
}

/// The range a phone zooms over is the desktop's.
const _: () = assert!(OPENS.0 > ZOOM_MIN && OPENS.1 < ZOOM_MAX);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_graph_that_fits_opens_in_the_middle_and_a_larger_one_where_most_names_are() {
        assert_eq!(RelationGraph::opens_at((-100.0, 60.0), 40.0, 200.0), -20.0);
        // Too wide: over the crowd, and no further out than its sides.
        assert_eq!(RelationGraph::opens_at((-400.0, 200.0), 20.0, 200.0), 20.0);
        assert_eq!(
            RelationGraph::opens_at((-400.0, 200.0), 190.0, 200.0),
            100.0
        );
    }
}
