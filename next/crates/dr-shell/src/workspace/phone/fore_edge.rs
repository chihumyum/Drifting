//! The book's fore-edge on the paper's right: one line for each chapter.
//! A finger that rests on it is told the chapter there; one that slides along
//! it goes through them by name, and lifted opens the one under it. Lifted
//! where it rested it opens nothing: a thumb often lies on the window's edge.
//! A finger that goes sideways from it pushes the paper, as anywhere else.

use std::time::Duration;

use dr_ui::{
    Theme,
    components::{menu::float_shadow, paper::PHONE_INSET},
    fonts::Role,
    style::DrStyled,
};
use gpui::{
    AnyElement, Bounds, Context, DispatchPhase, HitboxBehavior, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Pixels, SharedString, Styled as _, TouchDragEvent,
    TouchPhase, Window, canvas, div, fill, point, px, size,
};

use super::super::Workspace;
use super::stand;
use super::{Pan, Panning};
use crate::nav::{Open, Target};

/// How far in from the paper's edge the finger is the fore-edge's: up to
/// the text.
const WIDTH: f32 = PHONE_INSET;
/// A finger that rests on it this long is told the chapter there.
const RESTS: Duration = Duration::from_millis(160);
/// The room over it (the page's head) and under it (⋯ and the foot row).
const HEAD: f32 = 57.0;
const TAIL: f32 = 60.0;
/// Lines stand no closer than this, and no further.
const LEAST_PITCH: f32 = 4.0;
const MOST_PITCH: f32 = 22.0;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ForeEdge {
    /// The touch came down on it. A drag another view took is dispatched to
    /// every listener as well, and is not the fore-edge's to follow.
    taken: bool,
    /// Where the finger is on it, from the zone's top.
    at: Option<f32>,
    /// It went along the chapters, and does not only rest there.
    slid: bool,
    /// The touch went sideways, and pushes the paper.
    pub(super) pushing: bool,
}

impl ForeEdge {
    /// Whether a touch in this phase is the fore-edge's; `on_it` says whether
    /// it came down there, with nothing over it.
    fn takes(&mut self, phase: TouchPhase, on_it: bool) -> bool {
        if phase == TouchPhase::Started {
            *self = ForeEdge {
                taken: on_it,
                ..ForeEdge::default()
            };
        }
        self.taken
    }
}

/// The chapters, in the book's order: each entry with prose in it once.
fn chapters(ws: &Workspace) -> Vec<(String, SharedString)> {
    let Some(book) = ws.book.v3() else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    book.manuscript
        .iter()
        .filter(|body| seen.insert(body.entry.as_str()))
        .map(|body| (body.entry.clone(), body.title.clone().into()))
        .collect()
}

/// Where `n` lines stand in a zone `height` tall: the first line's place and
/// the distance between two.
fn pitch(n: usize, height: f32) -> (f32, f32) {
    let pitch = (height / n.max(1) as f32).clamp(LEAST_PITCH, MOST_PITCH);
    let used = (pitch * n as f32).min(height);
    ((height - used) / 2.0, used / n.max(1) as f32)
}

/// The chapter at `y` of a zone `height` tall holding `n`.
fn at(y: f32, n: usize, height: f32) -> usize {
    let (first, step) = pitch(n, height);
    (((y - first) / step).floor().max(0.0) as usize).min(n.saturating_sub(1))
}

pub(super) fn strip(
    ws: &mut Workspace,
    paper_h: f32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let chapters = chapters(ws);
    let current = match ws.nav.current() {
        Some(Target::Entry { id, .. }) => chapters.iter().position(|(c, _)| c == id.as_str())?,
        _ => return None,
    };
    let n = chapters.len();
    if n < 2 {
        return None;
    }
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let top = ws.phone.room.top + HEAD;
    let height = paper_h - top - ws.phone.room.foot_height() - TAIL;
    if height < 120.0 {
        return None;
    }
    let under = ws.phone.fore_edge.at.map(|y| at(y, n, height));
    let entity = cx.entity();
    let (quiet, here, held) = (p.ink(4).solid(), p.ink(1).solid(), p.ink(1).solid());
    let lines = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds: Bounds<Pixels>, hitbox, window, _| {
            let (first, step) = pitch(n, height);
            // More chapters than lines have room for: one line for a few.
            let shown = ((height / LEAST_PITCH) as usize).min(n);
            let mark = |i: usize, length: f32, color, window: &mut Window| {
                let y = first + step * (i as f32 + 0.5);
                window.paint_quad(fill(
                    Bounds::new(
                        point(
                            bounds.right() - px(length),
                            bounds.top() + px((y - 0.75).round()),
                        ),
                        size(px(length), px(1.5)),
                    ),
                    color,
                ));
            };
            for line in 0..shown {
                mark(line * n / shown, 7.0, quiet, window);
            }
            mark(current, 11.0, here, window);
            if let Some(under) = under {
                mark(under, 16.0, held, window);
            }
            window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let on_it = hitbox.is_hovered(window);
                entity.update(cx, |ws, cx| {
                    if !ws.phone.fore_edge.takes(e.phase, on_it) {
                        return;
                    }
                    if e.phase == TouchPhase::Started {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                    ws.fore_edge_touch(e, bounds, window, cx);
                });
            });
        },
    )
    .size_full();
    let label = under.and_then(|i| {
        let (_, name) = chapters.get(i)?;
        let (first, step) = pitch(n, height);
        let y = (first + step * (i as f32 + 0.5)).clamp(18.0, height - 18.0);
        Some(
            div()
                .debug_selector(|| "phone-fore-edge-name".into())
                .absolute()
                .right(px(34.0))
                .top(px(y - 18.0))
                .h(px(36.0))
                .max_w(px(220.0))
                .px(px(14.0))
                .rounded_full()
                .bg(p.desk.solid())
                .shadow(float_shadow(p))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .font_role(Role::Structure)
                .type_px(s.body, s.line_body)
                .text_color(p.ink(1).solid())
                .child(div().truncate().child(name.clone())),
        )
    });
    Some(
        div()
            .absolute()
            .top(px(top))
            .right_0()
            .w(px(WIDTH))
            .h(px(height))
            .debug_selector(|| "phone-fore-edge".into())
            .child(lines)
            .children(label)
            .into_any_element(),
    )
}

impl Workspace {
    fn fore_edge_touch(
        &mut self,
        e: &TouchDragEvent,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let moved = e.position - e.start_position;
        let (dx, dy) = (f32::from(moved.x), f32::from(moved.y));
        let y = f32::from(e.position.y - bounds.top());
        let pan = Panning {
            kind: Pan::Paper,
            moved: (dx, dy),
        };
        match e.phase {
            TouchPhase::Started => {
                self.phone.fore_edge_rest = Some(cx.spawn(async move |ws, cx| {
                    cx.background_executor().timer(RESTS).await;
                    ws.update(cx, |ws, cx| {
                        let edge = &mut ws.phone.fore_edge;
                        if edge.taken && !edge.pushing && edge.at.is_none() {
                            edge.at = Some(y);
                            cx.notify();
                        }
                    })
                    .ok();
                }));
            }
            TouchPhase::Moved => {
                let edge = &mut self.phone.fore_edge;
                if edge.pushing {
                    self.phone.pan = Some(pan);
                    self.pan_moved(pan, window, cx);
                } else if edge.slid {
                    edge.at = Some(y);
                } else if dx.hypot(dy) > stand::SLOP {
                    edge.pushing = dx.abs() > dy.abs();
                    edge.slid = !edge.pushing;
                    edge.at = edge.slid.then_some(y);
                }
            }
            TouchPhase::Ended => {
                self.phone.fore_edge_rest = None;
                let edge = std::mem::take(&mut self.phone.fore_edge);
                if edge.pushing {
                    self.phone.pan = None;
                    self.pan_ended(pan, window, cx);
                } else if edge.slid {
                    let chapters = chapters(self);
                    let i = at(y, chapters.len(), f32::from(bounds.size.height));
                    if let Some(target) = chapters
                        .get(i)
                        .and_then(|(id, _)| crate::v3::entry_target(id))
                    {
                        self.open(target, Open::PREVIEW, cx);
                    }
                }
            }
            TouchPhase::Cancelled => {
                self.phone.fore_edge_rest = None;
                self.phone.fore_edge = ForeEdge::default();
                self.phone.pan = None;
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_touch_that_came_down_elsewhere_is_not_followed() {
        let mut edge = ForeEdge::default();
        assert!(!edge.takes(TouchPhase::Started, false));
        assert!(!edge.takes(TouchPhase::Moved, true));
        assert!(!edge.takes(TouchPhase::Ended, true));
        assert!(edge.takes(TouchPhase::Started, true));
        assert!(edge.takes(TouchPhase::Moved, false), "and slid off it");
        // Lifted: the next one is its own again.
        edge = ForeEdge::default();
        assert!(!edge.takes(TouchPhase::Moved, true));
    }

    #[test]
    fn each_line_answers_for_its_own_chapter() {
        for n in [2, 24, 90, 400] {
            let height = 540.0;
            let (first, step) = pitch(n, height);
            for i in 0..n {
                assert_eq!(at(first + step * (i as f32 + 0.5), n, height), i, "{n}");
            }
            // Above the first line and under the last, the ends.
            assert_eq!(at(-20.0, n, height), 0);
            assert_eq!(at(height + 20.0, n, height), n - 1);
            assert!(first >= 0.0 && first + step * n as f32 <= height + 0.5);
        }
    }
}
