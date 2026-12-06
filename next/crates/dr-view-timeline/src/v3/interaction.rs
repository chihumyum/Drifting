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

/// A card being made longer or shorter by one of its edges: the right one
/// moves where it ends, the left one where it starts, the other edge
/// staying put (2026-12-06, the author: 「底栏里面的node左侧不能resize了，
/// 补回去。」).
#[derive(Clone)]
pub(super) struct Resizing {
    pub book: String,
    pub view: String,
    /// The guard of the snapshot the drag started from.
    pub guard: WritePreconditions,
    pub entry: String,
    /// Which edge the hand has.
    pub side: PinEnd,
    pub at: f64,
    pub end: f64,
}

/// The shortest a card is made by either of its edges, in units.
pub(super) const MIN_SPAN: f64 = 0.25;

impl Resizing {
    /// Where the card starts and ends with the edge in the hand at `x`.
    pub fn moved_to(&self, x: f64) -> (f64, f64) {
        match self.side {
            PinEnd::Start => (x.min(self.end - MIN_SPAN), self.end),
            PinEnd::End => (self.at, x.max(self.at + MIN_SPAN)),
        }
    }
}

/// The lane-name column's right edge in the hand (2026-12-06, the author:
/// 「底栏lane开头的lane Label应该也允许左右调宽度。」): where the pointer
/// went down and how wide the column was then.
#[derive(Clone, Copy)]
pub(super) struct RailResizing {
    pub from_x: f32,
    pub from_w: f32,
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
/// A stretch being drawn on the ruler with the hand (2026-12-04 作者定：
/// 幕变成标尺钉): press on the ruler and pull sideways.
#[derive(Clone)]
pub(super) struct PinDraw {
    pub book: String,
    pub view: String,
    pub from: f64,
    pub to: f64,
}

impl PinDraw {
    /// The stretch as it stands, from its lower end.
    pub fn stretch(&self) -> (f64, f64) {
        (self.from.min(self.to), (self.to - self.from).abs())
    }
}

/// Which end of a stretch pin (2026-12-04) or of a card (2026-12-06) the
/// hand has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PinEnd {
    Start,
    End,
}

/// A stretch pin being made longer or shorter by one of its ends.
#[derive(Clone)]
pub(super) struct PinResizing {
    pub book: String,
    pub view: String,
    pub pin: String,
    pub end: PinEnd,
    /// Where the stretch starts and ends now.
    pub at: f64,
    pub to: f64,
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
    /// Where the stretch starts and how long it is (2026-12-04).
    Stretch(f64, Option<f64>),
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
        self.new_pin_spanning(at, None, window, cx);
    }
    /// A 标尺钉 marking one point of the scale, or with `span` a stretch of
    /// it (2026-12-04 作者定：幕变成标尺钉).
    pub fn new_pin_spanning(
        &mut self,
        at: f64,
        span: Option<f64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = write::fresh_id("pin");
        let label = t(cx, keys::common::UNTITLED).to_string();
        self.put_pin(
            TimelinePin {
                id: id.clone(),
                at,
                span,
                label: label.clone(),
                color: None,
                entry: None,
            },
            cx,
        );
        self.start_edit(id, EditKind::PinLabel, label, window, cx);
    }
    /// The hand went down on the ruler: a stretch starts there, and is
    /// drawn while it is pulled sideways ([`PinDraw`]).
    pub(super) fn start_pin_draw(&mut self, at: f64, cx: &mut Context<Self>) {
        let Some(view) = self.view().map(|v| v.id.clone()) else {
            return;
        };
        self.pin_draw = Some(PinDraw {
            book: self.book.id.clone(),
            view,
            from: at,
            to: at,
        });
        cx.notify();
    }
    pub(super) fn pin_draw_moved(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.auto_scroll_edge(position.x, cx);
        let Some(to) = self.order_at(position.x) else {
            return;
        };
        if let Some(draw) = &mut self.pin_draw {
            draw.to = to;
            cx.notify();
        }
    }
    /// The hand let go: a stretch long enough on screen makes a 标尺钉 with
    /// a length; a shorter pull is a press, and the ruler's double-click
    /// makes a point pin instead.
    pub(super) fn pin_draw_ended(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let to = self.order_at(position.x);
        if let Some(draw) = self.pin_draw.take()
            && draw.book == self.book.id
            && self.view().is_some_and(|v| v.id == draw.view)
            && let Some(to) = to
        {
            let (at, span) = PinDraw { to, ..draw }.stretch();
            if span * f64::from(self.scale().unit()) >= f64::from(PIN_DRAW_MIN) {
                self.new_pin_spanning(at, Some(span), window, cx);
            }
        }
        cx.notify();
    }
    /// The hand took one end of a stretch pin.
    pub(super) fn start_pin_resize(
        &mut self,
        pin: &TimelinePin,
        end: PinEnd,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.view().map(|v| v.id.clone()) else {
            return;
        };
        self.pin_draw = None;
        self.pin_resize = Some(PinResizing {
            book: self.book.id.clone(),
            view,
            pin: pin.id.clone(),
            end,
            at: pin.at,
            to: pin.at
                + pin
                    .span
                    .filter(|s| s.is_finite() && *s > 0.0)
                    .unwrap_or(0.0),
        });
        cx.notify();
    }
    pub(super) fn pin_resize_moved(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.auto_scroll_edge(position.x, cx);
        let Some(x) = self.order_at(position.x) else {
            return;
        };
        if let Some(resize) = &mut self.pin_resize {
            match resize.end {
                PinEnd::Start => resize.at = x.min(resize.to - MIN_STRETCH),
                PinEnd::End => resize.to = x.max(resize.at + MIN_STRETCH),
            }
            cx.notify();
        }
    }
    pub(super) fn pin_resize_ended(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let x = self.order_at(position.x);
        if let Some(resize) = self.pin_resize.take()
            && resize.book == self.book.id
            && self.view().is_some_and(|v| v.id == resize.view)
            && let Some(x) = x
        {
            let (at, to) = match resize.end {
                PinEnd::Start => (x.min(resize.to - MIN_STRETCH), resize.to),
                PinEnd::End => (resize.at, x.max(resize.at + MIN_STRETCH)),
            };
            self.edit_pin(resize.pin, PinEdit::Stretch(at, Some(to - at)), cx);
        }
        cx.notify();
    }
    /// The stretch of `pin` as it is drawn now: the hand's while one of its
    /// ends is being dragged.
    pub(super) fn shown_stretch(&self, pin: &TimelinePin) -> Option<(f64, f64)> {
        let length = pin.span.filter(|s| s.is_finite() && *s > 0.0)?;
        Some(match &self.pin_resize {
            Some(r) if r.pin == pin.id => (r.at, r.to - r.at),
            _ => (pin.at, length),
        })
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
                PinEdit::Stretch(at, span) => {
                    pin.at = at;
                    pin.span = span;
                }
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
        let Some(x) = self.order_at(position.x) else {
            return;
        };
        if let Some(resize) = &mut self.resize {
            (resize.at, resize.end) = resize.moved_to(x);
            cx.notify();
        }
    }
    pub(super) fn resize_ended(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let x = self.order_at(position.x);
        if let Some(resize) = self.resize.take()
            && resize.book == self.book.id
            && self.view().is_some_and(|v| v.id == resize.view)
            && self.bounds.get().is_some_and(|b| b.contains(&position))
            && let Some(x) = x
        {
            let (at, end) = resize.moved_to(x);
            self.place_at(
                resize.entry,
                None,
                None,
                at,
                Some((end - at).max(MIN_SPAN)),
                resize.guard,
                cx,
            );
        }
        cx.notify();
    }
    /// The hand took the lane-name column's right edge.
    pub(super) fn start_rail_resize(&mut self, x: Pixels, cx: &mut Context<Self>) {
        self.rail_resize = Some(RailResizing {
            from_x: f32::from(x),
            from_w: self.rail_width(),
        });
        cx.notify();
    }
    /// The column follows the hand, kept between its narrowest and its
    /// widest ([`Self::rail_bounds`]); the bar and the filled panel each
    /// keep their own width.
    pub(super) fn rail_resize_moved(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(resize) = self.rail_resize else {
            return;
        };
        let (least, most) = self.rail_bounds();
        let w = (resize.from_w + f32::from(x) - resize.from_x)
            .clamp(least, most)
            .round();
        if self.filled {
            self.fill_rail = w;
        } else {
            self.bar_rail = w;
        }
        cx.notify();
    }
    pub(super) fn rail_resize_ended(&mut self, cx: &mut Context<Self>) {
        if self.rail_resize.take().is_some() {
            self.remember(cx);
        }
        cx.notify();
    }
    /// The narrowest and the widest the lane-name column may be: room for
    /// the mark and two or three characters; at most [`model::RAIL_MAX`],
    /// and never so wide that less than [`model::TRACKS_MIN`] of the scale
    /// is left beside it.
    pub(super) fn rail_bounds(&self) -> (f32, f32) {
        let panel = self
            .bounds
            .get()
            .map_or(f32::MAX, |b| f32::from(b.size.width));
        let most = model::RAIL_MAX
            .min(panel - model::TRACKS_MIN)
            .max(model::RAIL_MIN);
        (model::RAIL_MIN, most)
    }
    /// The wheel anywhere over the panel's body. ⌘ or Ctrl over the tracks
    /// zooms (and scrolls nothing). Otherwise one gesture scrolls one way
    /// ([`WheelLock`], 2026-12-04, the author: 「底栏上下滚动时会触发左右滚
    /// 动。」): sideways over the tracks (the ruler and the lanes), up and
    /// down over the lanes and their names, which go together. The panel's
    /// three scroll boxes clip without taking the wheel themselves
    /// (`overflow_*_hidden`): GPUI's own handling scrolled the sideways box
    /// with a vertical wheel when it had nothing else to do with it, and
    /// each box by whatever its axis of a slanting gesture said.
    pub(super) fn wheel(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = e.delta.pixel_delta(window.line_height());
        if (e.modifiers.platform || e.modifiers.control)
            && let Some(bounds) = self.bounds.get()
            && self.scroll.bounds().contains(&e.position)
        {
            let delta = f32::from(delta.y);
            if e.modifiers.alt || e.modifiers.shift {
                self.zoom_lanes(1. + delta * 0.002);
            } else {
                let x = f32::from(e.position.x - bounds.origin.x) - self.rail_width();
                self.zoom_scale(1. + delta * 0.002, x);
            }
            cx.stop_propagation();
            self.remember(cx);
            cx.notify();
            return;
        }
        let now = cx.background_executor().now();
        let delta = self
            .wheel_lock
            .filter(delta, e.touch_phase, e.modifiers.shift, now);
        if self.scroll_by(e.position, delta) {
            self.remember(cx);
            cx.notify();
        }
    }
    /// Scrolls by a wheel's `delta` (already kept to one way) at `at`: the
    /// whole panel moves as one sheet, so the ruler takes an up-and-down
    /// wheel and the lane-name column a sideways one (2026-12-04 作者定),
    /// never past either end. Whether anything moved.
    fn scroll_by(&mut self, at: Point<Pixels>, delta: Point<Pixels>) -> bool {
        let Some(sheet) = self.bounds.get() else {
            return false;
        };
        let over_sheet = sheet.contains(&at);
        let mut moved = false;
        if !delta.x.is_zero() && over_sheet {
            let end = self.scroll.max_offset().x.max(px(0.0));
            let old = self.scroll.offset();
            let x = (old.x + delta.x).clamp(-end, px(0.0));
            if x != old.x {
                self.scroll.set_offset(point(x, old.y));
                moved = true;
            }
        }
        if !delta.y.is_zero() && over_sheet {
            let end = self.v_scroll.max_offset().y.max(px(0.0));
            let old = self.v_scroll.offset();
            let y = (old.y + delta.y).clamp(-end, px(0.0));
            if y != old.y {
                self.v_scroll.set_offset(point(old.x, y));
                self.rail_scroll.set_offset(point(px(0.0), y));
                moved = true;
            }
        }
        moved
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

/// Which way the wheel gesture going on scrolls the bottom panel: the way
/// its first movement mostly went, until the gesture ends (2026-12-04).
/// A trackpad's vertical swipe drifts sideways a little, and a mouse's
/// vertical wheel was turned sideways where only the sideways box took it;
/// now neither scrolls the tracks while the lanes are being scrolled, nor
/// the other way round. The momentum after the fingers lift is the same
/// gesture. A mouse without a sideways wheel scrolls sideways with Shift:
/// macOS and GPUI's Windows backend turn the wheel's turn sideways
/// themselves, and pressing or letting go of Shift starts a new gesture.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct WheelLock {
    axis: Option<Axis>,
    last: Option<std::time::Instant>,
    shift: bool,
}

/// A wheel event this long after the one before starts a new gesture:
/// platforms without touch phases (Windows) end one only by pausing, and
/// on macOS the momentum after the fingers lift goes on from where they
/// left off, a frame or two later.
const WHEEL_GAP: std::time::Duration = std::time::Duration::from_millis(100);

impl WheelLock {
    /// `delta` kept to the gesture's way, the other way zeroed. A gesture
    /// starts when the fingers touch (`TouchPhase::Started`), after a
    /// pause of [`WHEEL_GAP`], or when Shift goes down or up; its way is
    /// that of its first movement (up and down when even). The lift
    /// (`Ended`) does not end it: the momentum that follows keeps its way.
    pub(super) fn filter(
        &mut self,
        delta: Point<Pixels>,
        phase: TouchPhase,
        shift: bool,
        now: std::time::Instant,
    ) -> Point<Pixels> {
        let paused = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= WHEEL_GAP);
        if phase == TouchPhase::Started || paused || shift != self.shift {
            self.axis = None;
        }
        self.last = Some(now);
        self.shift = shift;
        if self.axis.is_none() && !(delta.x.is_zero() && delta.y.is_zero()) {
            self.axis = Some(if delta.x.abs() > delta.y.abs() {
                Axis::Horizontal
            } else {
                Axis::Vertical
            });
        }
        match self.axis {
            Some(Axis::Horizontal) => point(delta.x, px(0.0)),
            Some(Axis::Vertical) => point(px(0.0), delta.y),
            None => point(px(0.0), px(0.0)),
        }
    }
}

/// The shortest stretch a 标尺钉 keeps while its end is dragged.
const MIN_STRETCH: f64 = 0.25;
/// How far the hand must pull on the ruler, in px, before it is a stretch
/// and not a press (2026-12-04).
const PIN_DRAW_MIN: f32 = 4.0;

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
    use super::{WHEEL_GAP, WheelLock, edge_push};
    use gpui::{Pixels, Point, TouchPhase, point, px};
    use std::time::{Duration, Instant};

    fn d(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    /// 「底栏上下滚动时会触发左右滚动。」(2026-12-04): a gesture goes the
    /// way its first movement mostly went, whatever it drifts into, until
    /// it ends; the momentum after the lift is part of it.
    #[test]
    fn a_wheel_gesture_keeps_the_way_it_started() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut lock = WheelLock::default();
        // A trackpad's vertical swipe, drifting sideways, even mostly so.
        assert_eq!(
            lock.filter(d(2.0, -10.0), TouchPhase::Started, false, at(0)),
            d(0.0, -10.0)
        );
        assert_eq!(
            lock.filter(d(-30.0, -4.0), TouchPhase::Moved, false, at(8)),
            d(0.0, -4.0)
        );
        assert_eq!(
            lock.filter(d(0.0, 0.0), TouchPhase::Ended, false, at(16)),
            d(0.0, 0.0)
        );
        // The momentum after the lift.
        assert_eq!(
            lock.filter(d(-9.0, -3.0), TouchPhase::Moved, false, at(30)),
            d(0.0, -3.0)
        );
        // The fingers touch again, going sideways: a new gesture.
        assert_eq!(
            lock.filter(d(0.0, 0.0), TouchPhase::Started, false, at(40)),
            d(0.0, 0.0),
            "a touch with no movement decides nothing"
        );
        assert_eq!(
            lock.filter(d(-12.0, 5.0), TouchPhase::Started, false, at(48)),
            d(-12.0, 0.0)
        );
        assert_eq!(
            lock.filter(d(3.0, 20.0), TouchPhase::Moved, false, at(56)),
            d(3.0, 0.0)
        );
        // As even as can be: up and down.
        assert_eq!(
            lock.filter(d(5.0, -5.0), TouchPhase::Started, false, at(64)),
            d(0.0, -5.0)
        );
    }

    /// Without touch phases (Windows, a mouse's wheel) a pause ends the
    /// gesture; Shift going down or up ends it at once, so Shift and the
    /// wheel scroll sideways straight after scrolling up and down.
    #[test]
    fn a_pause_or_shift_starts_another_wheel_gesture() {
        let t0 = Instant::now();
        let gap = WHEEL_GAP.as_millis() as u64;
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut lock = WheelLock::default();
        assert_eq!(
            lock.filter(d(0.0, -40.0), TouchPhase::Moved, false, at(0)),
            d(0.0, -40.0)
        );
        // A sideways turn soon after: still up and down.
        assert_eq!(
            lock.filter(d(-40.0, 0.0), TouchPhase::Moved, false, at(gap - 1)),
            d(0.0, 0.0)
        );
        // Each event keeps the gesture going from where it is.
        assert_eq!(
            lock.filter(d(-40.0, 0.0), TouchPhase::Moved, false, at(2 * gap - 2)),
            d(0.0, 0.0)
        );
        // After a pause: a new one.
        assert_eq!(
            lock.filter(d(-40.0, 0.0), TouchPhase::Moved, false, at(3 * gap - 2)),
            d(-40.0, 0.0)
        );
        assert_eq!(
            lock.filter(d(0.0, -40.0), TouchPhase::Moved, false, at(3 * gap)),
            d(0.0, 0.0)
        );
        // Shift down, at once: sideways (macOS and Windows turn the wheel
        // sideways themselves).
        let mut lock = WheelLock::default();
        assert_eq!(
            lock.filter(d(0.0, -40.0), TouchPhase::Moved, false, at(0)),
            d(0.0, -40.0)
        );
        assert_eq!(
            lock.filter(d(-40.0, 0.0), TouchPhase::Moved, true, at(10)),
            d(-40.0, 0.0)
        );
        // Shift up, at once: up and down again.
        assert_eq!(
            lock.filter(d(0.0, -40.0), TouchPhase::Moved, false, at(20)),
            d(0.0, -40.0)
        );
    }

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
