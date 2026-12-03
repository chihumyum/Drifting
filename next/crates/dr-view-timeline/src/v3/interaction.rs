use super::*;
use dr_workspace::{
    Actor, WritePreconditions, WsError,
    commands::{
        BookIn,
        v3::{
            timeline,
            types::{TimelinePin, TimelinePlacement},
        },
    },
};

#[derive(Clone)]
pub(super) struct Resizing {
    pub book: String,
    pub view: String,
    /// The guard of the snapshot the drag started from.
    pub guard: WritePreconditions,
    pub entry: String,
    pub at: f64,
    pub end: f64,
}
pub(super) struct ClipSpringDrag {
    pub entry: String,
    pub source_lane: String,
    pub title: SharedString,
    pub color: dr_ui::tokens::Rgb,
    pub width: f32,
    pub height: f32,
    pub grab: (f32, f32),
    pub start_y: f32,
    pub started: std::time::Instant,
    pub spring: crate::spring::SlabSpring,
    pub target_lane: Option<usize>,
}
#[derive(Clone)]
pub(super) struct PinDrag {
    pub book: String,
    pub view: String,
    pub pin: String,
    pub title: SharedString,
    pub grab: Rc<Cell<f32>>,
}
pub(super) struct Pending {
    pub view: String,
    pub place: TimelinePlacement,
    pub lane: Option<String>,
    pub detach_from: Option<String>,
    pub base: String,
    pub settled: bool,
}
pub enum PinEdit {
    Label(String),
    Color(Option<String>),
    Bind(Option<String>),
    At(f64),
}

impl Timeline {
    pub(super) fn page_host(&self) -> Option<PageViewHost> {
        Some(PageViewHost {
            workspace: self.ws.clone(),
            library: self.lib.clone()?,
            book_id: self.book.id.clone(),
            book: self.book.clone(),
        })
    }
    pub fn place(
        &mut self,
        entry: String,
        lane: Option<String>,
        at: f64,
        span: Option<f64>,
        cx: &mut Context<Self>,
    ) {
        let Some(book) = self.book.v3() else {
            return;
        };
        self.place_at(entry, lane, None, at, span, book.guard(), cx);
    }
    #[allow(clippy::too_many_arguments)]
    fn place_at(
        &mut self,
        entry: String,
        lane: Option<String>,
        detach_from: Option<String>,
        at: f64,
        span: Option<f64>,
        guard: WritePreconditions,
        cx: &mut Context<Self>,
    ) {
        if !at.is_finite() || span.is_some_and(|n| !n.is_finite() || n < 0.) {
            return;
        }
        let Some(view) = self.view().map(|v| v.id.clone()) else {
            return;
        };
        self.pending.insert(
            entry.clone(),
            Pending {
                view: view.clone(),
                place: TimelinePlacement {
                    entry: entry.clone(),
                    at,
                    span,
                },
                lane: lane.clone(),
                detach_from: detach_from.clone(),
                base: self
                    .book
                    .v3()
                    .map(|b| b.revision.clone())
                    .unwrap_or_default(),
                settled: false,
            },
        );
        self.popup = None;
        let receipt = self
            .pending
            .get(&entry)
            .map(|p| (p.view.clone(), p.place.clone()));
        self.write_tag(cx, receipt, move |lib, book| {
            lib.call_guarded(
                &Actor::User,
                "timeline_view.place",
                serde_json::json!({"book":book,"view":view,"entry":entry,"lane":lane,"from_host":detach_from,"at":at,"span":span}),
                guard,
            )?;
            Ok(())
        });
        cx.notify();
    }
    pub fn remove_entry(&mut self, entry: String, lane: String, cx: &mut Context<Self>) {
        let Some(view) = self.view().map(|v| v.id.clone()) else {
            return;
        };
        self.popup = None;
        self.pending.remove(&entry);
        cx.notify();
        self.write(cx, move |lib, book| {
            lib.run::<timeline::Remove>(
                &Actor::User,
                timeline::RemoveIn {
                    book,
                    view,
                    entry,
                    lane,
                },
            )?;
            Ok(())
        });
    }
    /// Create a pin. Existing pins must use `edit_pin`, which verifies the
    /// complete preimage before merging one field from an author action.
    pub fn put_pin(&mut self, pin: TimelinePin, cx: &mut Context<Self>) {
        let Some(view) = self.view().map(|v| v.id.clone()) else {
            return;
        };
        self.write(cx, move |lib, book| {
            // Held to this pin not being stored: one made under the same id
            // meanwhile is not replaced.
            let stored = write::observe_pin(&lib, &book, &view, &pin.id)?;
            if !stored.value.is_null() {
                return Err(WsError::Conflict("scale pin already exists".into()));
            }
            write::replace(
                &lib,
                "timeline_view.put_pin",
                serde_json::json!({"book":book,"view":view,"pin":pin}),
                stored,
            )
        });
    }
    pub fn new_pin(&mut self, at: f64, window: &mut Window, cx: &mut Context<Self>) {
        let id = write::fresh_id("pin");
        let label = t(cx, keys::common::UNTITLED).to_string();
        self.put_pin(
            TimelinePin {
                id: id.clone(),
                at,
                label: label.clone(),
                color: None,
                entry: None,
            },
            cx,
        );
        self.start_edit(id, EditKind::PinLabel, label, window, cx);
    }
    pub fn rename_pin(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(label) = self
            .view()
            .and_then(|v| v.pins.iter().find(|p| p.id == id))
            .map(|p| p.label.clone())
        {
            self.start_edit(id, EditKind::PinLabel, label, window, cx);
        }
    }
    pub(super) fn custom_pin_color(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pin) = self.view().and_then(|v| v.pins.iter().find(|p| p.id == id)) {
            self.start_edit(
                id,
                EditKind::PinColor,
                pin.color.clone().unwrap_or_else(|| "#738f9a".into()),
                window,
                cx,
            );
        }
    }
    pub fn edit_pin(&mut self, id: String, edit: PinEdit, cx: &mut Context<Self>) {
        let Some(view) = self.view().map(|v| v.id.clone()) else {
            return;
        };
        self.popup = None;
        self.write(cx, move |lib, book| {
            // Merge one field into the latest pin, so rename/colour/binding
            // and dragging cannot clobber one another while a snapshot lags.
            // Observe the stored pin before reading the list: the replacement
            // is held to exactly that pin.
            let stored = write::observe_pin(&lib, &book, &view, &id)?;
            let mut pin = lib
                .run::<timeline::ViewList>(&Actor::User, BookIn { book: book.clone() })?
                .output
                .into_iter()
                .find(|v| v.id == view && v.deleted_at.is_none())
                .and_then(|v| v.pins.into_iter().find(|p| p.id == id))
                .ok_or_else(|| WsError::NotFound {
                    what: "scale pin",
                    id: id.clone(),
                })?;
            write::complete_pin(Some(&stored.value).filter(|pin| !pin.is_null()), &pin)?;
            match edit {
                PinEdit::Label(s) => pin.label = s,
                PinEdit::Color(s) => pin.color = s,
                PinEdit::Bind(s) => pin.entry = s,
                PinEdit::At(at) => pin.at = at,
            }
            write::replace(
                &lib,
                "timeline_view.put_pin",
                serde_json::json!({"book":book,"view":view,"pin":pin}),
                stored,
            )
        });
    }
    pub fn delete_pin(&mut self, pin: String, cx: &mut Context<Self>) {
        let Some(view) = self.view().map(|v| v.id.clone()) else {
            return;
        };
        self.popup = None;
        self.write(cx, move |lib, book| {
            lib.run::<timeline::PinRemove>(
                &Actor::User,
                timeline::PinRemoveIn { book, view, pin },
            )?;
            Ok(())
        });
    }
    pub fn order_at(&self, x: Pixels) -> Option<f64> {
        let bounds = self.bounds.get()?;
        let view = self.view()?;
        let min = model::extent(view).0;
        Some(
            min + f64::from(
                (f32::from(x - bounds.origin.x)
                    - self.rail_width()
                    - f32::from(self.scroll.offset().x))
                    / self.scale().unit(),
            ),
        )
    }
    pub(super) fn dropped_lane(&mut self, drag: &EntryDrag, cx: &mut Context<Self>) {
        let Some(page) = self.page_host() else {
            return;
        };
        if !drag.matches(&page) || !drag.is_current(cx) {
            return;
        }
        let Some(book) = drag.page().book.v3() else {
            return;
        };
        let Some(view) = self.view() else {
            return;
        };
        // Only an entry that takes entries from elsewhere goes into a view
        // (DV, 2026-11-16).
        if !book.accepts_members(&drag.entry) || view.lanes.iter().any(|l| l.entry == drag.entry) {
            return;
        }
        if let Some(mut shown) = self.view_scope() {
            shown.guard = book.guard();
            self.edit_view_at(shown, write::ViewEdit::AddLane(drag.entry.clone()), cx);
        }
    }
    pub(super) fn dropped_entry(
        &mut self,
        drag: &EntryDrag,
        lane: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clip_drag = None;
        let Some(page) = self.page_host() else {
            return;
        };
        if !drag.matches(&page) || !drag.is_current(cx) || drag.entry == lane {
            return;
        }
        if let Some(book) = drag.page().book.v3()
            && !book.accepts_members(&lane)
        {
            return;
        }
        if let Some(at) = self.order_at(window.mouse_position().x - px(drag.grab())) {
            let span = drag
                .span
                .or_else(|| {
                    self.pending
                        .get(&drag.entry)
                        .filter(|p| self.view().is_some_and(|v| v.id == p.view))
                        .and_then(|p| p.place.span)
                })
                .or_else(|| {
                    self.view()
                        .and_then(|v| v.placements.iter().find(|p| p.entry == drag.entry))
                        .and_then(|p| p.span)
                });
            let source = drag
                .timeline_clip
                .as_ref()
                .map(|clip| &clip.lane)
                .or(drag.hung_host.as_ref());
            let detach_from = source
                .filter(|host| *host != &lane && !window.modifiers().alt)
                .cloned();
            let guard = drag.page().book.v3().unwrap().guard();
            self.place_at(
                drag.entry.clone(),
                Some(lane),
                detach_from,
                at,
                span,
                guard,
                cx,
            );
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn start_clip_spring_drag(
        &mut self,
        entry: String,
        source_lane: String,
        title: SharedString,
        color: dr_ui::tokens::Rgb,
        width: f32,
        height: f32,
        grab: (f32, f32),
        pointer: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let px_x = f32::from(pointer.x);
        let px_y = f32::from(pointer.y);
        self.clip_drag = Some(ClipSpringDrag {
            entry,
            source_lane,
            title,
            color,
            width,
            height,
            grab,
            start_y: px_y,
            started: std::time::Instant::now(),
            spring: crate::spring::SlabSpring::new(px_x - grab.0, px_y - grab.1),
            target_lane: None,
        });
        cx.notify();
    }
    pub(super) fn clip_drag_moved(
        &mut self,
        event: &DragMoveEvent<EntryDrag>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.auto_scroll_edge(event.event.position.x, cx);
        let taken = self
            .page_host()
            .is_some_and(|page| event.drag(cx).matches(&page))
            && event.drag(cx).is_current(cx);
        if taken {
            self.auto_scroll_lanes(event.event.position, cx);
        }
        let rows: Vec<crate::spring::Row> = self
            .lane_rows
            .borrow()
            .iter()
            .map(|(_, top, height)| crate::spring::Row {
                top: *top,
                height: *height,
            })
            .collect();
        let Some(drag) = &mut self.clip_drag else {
            return;
        };
        let now = drag.started.elapsed().as_secs_f32();
        let ptr = (
            f32::from(event.event.position.x),
            f32::from(event.event.position.y),
        );
        drag.target_lane = drag.spring.aim(ptr, drag.grab, &rows, drag.start_y, now);
        drag.spring.step(now);
        cx.notify();
    }
    pub(super) fn pin_drag_moved(
        &mut self,
        event: &DragMoveEvent<PinDrag>,
        cx: &mut Context<Self>,
    ) {
        self.auto_scroll_edge(event.event.position.x, cx);
        if let Some(bounds) = self.bounds.get() {
            let drag = event.drag(cx);
            let track_x = f32::from(event.event.position.x - bounds.origin.x)
                - self.rail_width()
                - drag.grab.get()
                - f32::from(self.scroll.offset().x);
            self.pin_drag_x = Some(track_x.max(0.0));
            cx.notify();
        }
    }
    pub(super) fn auto_scroll_edge(&mut self, pointer_x: Pixels, cx: &mut Context<Self>) {
        let Some(bounds) = self.bounds.get() else {
            return;
        };
        let track_left = f32::from(bounds.origin.x) + self.rail_width();
        let track_right = f32::from(bounds.right());
        let push = edge_push(f32::from(pointer_x), track_left, track_right);
        if push == 0.0 {
            return;
        }
        let cur = -f32::from(self.scroll.offset().x);
        let next = (cur + push).max(0.0);
        if (next - cur).abs() > 0.5 {
            self.scroll.set_offset(point(px(-next), px(0.0)));
            cx.notify();
        }
    }
    /// The lanes scroll down while something they take is dragged near
    /// their bottom, and up near their top (the bar shows two lanes; the
    /// third, and the room under the last one, sit below: 2026-12-03). The
    /// same band, step and slack as the sideways edge ([`edge_push`]), on
    /// each drag move; the name column and the lanes go together, and stop
    /// at either end. Over the bottom panel only, from side to side.
    pub(super) fn auto_scroll_lanes(&mut self, pointer: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(body) = self.bounds.get() else {
            return;
        };
        if pointer.x < body.left() || pointer.x > body.right() {
            return;
        }
        // The lanes' own window: under the ruler, to the panel's bottom.
        let lanes = self.v_scroll.bounds();
        if lanes.size.height <= px(0.0) {
            return;
        }
        let push = edge_push(
            f32::from(pointer.y),
            f32::from(lanes.top()),
            f32::from(lanes.bottom()),
        );
        if push == 0.0 {
            return;
        }
        let end = f32::from(self.v_scroll.max_offset().y).max(0.0);
        let cur = -f32::from(self.v_scroll.offset().y);
        let next = (cur + push).clamp(0.0, end);
        if (next - cur).abs() > 0.5 {
            self.v_scroll.set_offset(point(px(0.0), px(-next)));
            self.rail_scroll.set_offset(point(px(0.0), px(-next)));
            cx.notify();
        }
    }
    pub(super) fn nudge_span(&mut self, entry: String, at: f64, span: f64, cx: &mut Context<Self>) {
        let Some(book) = self.book.v3() else {
            return;
        };
        let guard = book.guard();
        self.place_at(entry, None, None, at, Some(span.max(0.25)), guard, cx);
    }
    pub(super) fn resize_moved(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.auto_scroll_edge(position.x, cx);
        let Some(end) = self.order_at(position.x) else {
            return;
        };
        if let Some(resize) = &mut self.resize {
            resize.end = end.max(resize.at + 0.25);
            cx.notify();
        }
    }
    pub(super) fn resize_ended(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let end = self.order_at(position.x);
        if let Some(resize) = self.resize.take()
            && resize.book == self.book.id
            && self.view().is_some_and(|v| v.id == resize.view)
            && self.bounds.get().is_some_and(|b| b.contains(&position))
            && let Some(end) = end
        {
            self.place_at(
                resize.entry,
                None,
                None,
                resize.at,
                Some((end - resize.at).max(0.25)),
                resize.guard,
                cx,
            );
        }
        cx.notify();
    }
    pub(super) fn sync_vertical_scroll(&mut self, from_rail: bool, cx: &mut Context<Self>) {
        if from_rail {
            let y = self.rail_scroll.offset().y;
            if (f32::from(self.v_scroll.offset().y - y)).abs() > 0.5 {
                self.v_scroll.set_offset(point(px(0.0), y));
                cx.notify();
            }
        } else {
            let y = self.v_scroll.offset().y;
            if (f32::from(self.rail_scroll.offset().y - y)).abs() > 0.5 {
                self.rail_scroll.set_offset(point(px(0.0), y));
                cx.notify();
            }
        }
    }
    pub(super) fn wheel(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        if (e.modifiers.platform || e.modifiers.control)
            && let Some(bounds) = self.bounds.get()
        {
            let delta = f32::from(e.delta.pixel_delta(window.line_height()).y);
            if e.modifiers.alt || e.modifiers.shift {
                self.zoom_lanes(1. + delta * 0.002);
            } else {
                let x = f32::from(e.position.x - bounds.origin.x) - self.rail_width();
                self.zoom_scale(1. + delta * 0.002, x);
            }
            cx.stop_propagation();
        }
        self.sync_vertical_scroll(false, cx);
        self.remember(cx);
        cx.notify();
    }
    pub(super) fn pinch(&mut self, e: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(bounds) = self.bounds.get() else {
            return;
        };
        let x = f32::from(e.position.x - bounds.origin.x) - self.rail_width();
        if e.modifiers.alt || e.modifiers.shift || x < 0.0 {
            self.zoom_lanes(1. + e.delta);
        } else {
            self.zoom_scale(1. + e.delta, x);
        }
        cx.stop_propagation();
        self.remember(cx);
        cx.notify();
    }
    /// The shown state's lane height times `by` (the other state keeps its
    /// own).
    fn zoom_lanes(&mut self, by: f32) {
        let scale = self.active_mut();
        *scale = model::Scale {
            band: scale.band * by,
            ..*scale
        }
        .clamped();
    }
    /// The shown state's scale times `by`, the point `x` px into the tracks
    /// staying under the pointer.
    fn zoom_scale(&mut self, by: f32, x: f32) {
        let before = self.scale().unit();
        let anchor = (x - f32::from(self.scroll.offset().x)) / before;
        let scale = self.active_mut();
        *scale = model::Scale {
            step: scale.step * by,
            ..*scale
        }
        .clamped();
        let after = self.scale().unit();
        self.scroll
            .set_offset(point(px(-(anchor * after - x).max(0.)), px(0.)));
    }
}

/// How near an end a drag starts scrolling that way, inside it.
const EDGE: f32 = 36.0;
/// How far past an end the drag still scrolls (outside the tracks).
const EDGE_SLACK: f32 = 24.0;
/// The most one drag move scrolls, right at the end.
const EDGE_STEP: f32 = 16.0;

/// How far one drag move at `at` scrolls a run from `start` to `end`:
/// toward the start (negative) within [`EDGE`] of it, toward the end
/// (positive) within [`EDGE`] of that, nearer the end faster (a fifth of
/// [`EDGE_STEP`] at the band's inner side, all of it at the end and up to
/// [`EDGE_SLACK`] past it); 0 elsewhere. The sideways edge since M14's
/// third round, the lanes' top and bottom since 2026-12-03.
fn edge_push(at: f32, start: f32, end: f32) -> f32 {
    if at < start + EDGE && at >= start - EDGE_SLACK {
        -EDGE_STEP * ((start + EDGE - at) / EDGE).clamp(0.2, 1.0)
    } else if at > end - EDGE && at <= end + EDGE_SLACK {
        EDGE_STEP * ((at - (end - EDGE)) / EDGE).clamp(0.2, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::edge_push;

    /// A run from 100 to 400 (the tracks sideways, the lanes up and down).
    #[test]
    fn an_end_pushes_harder_nearer_it_and_nothing_in_between() {
        let push = |at: f32| edge_push(at, 100.0, 400.0);
        for between in [136.0, 250.0, 364.0] {
            assert_eq!(push(between), 0.0, "{between}");
        }
        assert_eq!(push(400.0), 16.0);
        assert_eq!(push(382.0), 8.0, "half way into the band, half a step");
        assert_eq!(push(365.0), 16.0 * 0.2, "never under a fifth");
        assert_eq!(push(424.0), 16.0, "a little past the end");
        assert_eq!(push(425.0), 0.0);
        assert_eq!(push(100.0), -16.0);
        assert_eq!(push(118.0), -8.0);
        assert_eq!(push(76.0), -16.0);
        assert_eq!(push(75.0), 0.0);
    }
}
