use super::*;
use dr_model::v3::{PLACEMENT_GAP, timeline_span_width};
use dr_workspace::{
    Actor, WritePreconditions, WsError,
    commands::{
        BookIn,
        v3::{timeline, types::TimelinePin},
    },
};

/// A card being made longer or shorter by one of its edges: the right one
/// moves where it ends, the left one where it starts, the other edge
/// staying put (2026-12-06, the author: 「底栏里面的node左侧不能resize了，
/// 补回去。」).
#[derive(Clone)]
pub(super) struct Resizing {
    /// The snapshot the drag started from: its guard is the write's.
    pub book: Rc<Book>,
    pub view: String,
    pub entry: String,
    /// Which edge the hand has, and how far from it the hand is.
    pub side: PinEnd,
    pub grab: f64,
    /// Where the hand came down, until it moves: a press alone changes
    /// nothing.
    pub pressed: Option<Pixels>,
    pub at: f64,
    pub end: f64,
    /// Where the card before it ends: its start goes no further left.
    pub floor: f64,
}

/// The shortest a card is made by either of its edges, in units.
pub(super) const MIN_SPAN: f64 = 0.25;

impl Resizing {
    /// Where the card starts and ends with the hand at `x`.
    pub fn moved_to(&self, x: f64) -> (f64, f64) {
        let x = x - self.grab;
        match self.side {
            PinEnd::Start => (x.max(self.floor).min(self.end - MIN_SPAN), self.end),
            PinEnd::End => (self.at, x.max(self.at + MIN_SPAN)),
        }
    }

    /// The card as it is now, in the hand.
    pub fn moved(&self) -> model::Moved {
        model::Moved {
            entry: self.entry.clone(),
            at: self.at,
            span: Some((self.end - self.at).max(MIN_SPAN)),
            lane: None,
            detach_from: None,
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
/// A lane's lower edge in the hand (2026-12-30, the author: 「底栏似乎不能
/// 调节垂直缩放。应该支持下。可以两个维度缩放。」): where the pointer went
/// down, how many lanes end at that edge or above it, and how tall each was.
#[derive(Clone, Copy)]
pub(super) struct LaneResizing {
    pub from_y: f32,
    pub lanes: f32,
    pub from_h: f32,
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
/// Which end of a card (2026-12-06) the hand has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PinEnd {
    Start,
    End,
}

#[derive(Clone)]
pub(super) struct PinDrag {
    pub book: String,
    pub view: String,
    pub pin: String,
    pub title: SharedString,
    pub color: dr_ui::tokens::Rgb,
    pub max_w: f32,
    pub source_layer: usize,
    pub grab: Rc<Cell<f32>>,
}
/// A card put down, drawn there until the book says the same.
pub(super) struct Pending {
    pub view: String,
    pub moved: model::Moved,
    /// Where it stands once put down: right after a card it was let go on
    /// past the middle of ([`Timeline::redraw_views`]).
    pub lands: f64,
    /// Which put-down it was ([`Timeline::put_down`]).
    pub turn: u64,
    pub base: String,
    pub settled: bool,
}
/// A pin as the author's hand left it, drawn like this until the book says
/// the same: without it a pin let go went back to where it was for as long
/// as the write took, and only then to where it was put.
pub(super) struct PendingPin {
    pub view: String,
    pub pin: TimelinePin,
    /// The book's revision it was changed on.
    pub base: String,
    pub settled: bool,
}
/// What a write is waited for by ([`Timeline::write_tag`]).
pub(super) enum Receipt {
    Place(u64, String),
    Pin(String, TimelinePin),
}
#[derive(Clone)]
pub enum PinEdit {
    Label(String),
    Color(Option<String>),
    Bind(Option<String>),
    At(f64),
    Move { at: f64, row: Option<u32> },
}
impl PinEdit {
    fn apply(self, pin: &mut TimelinePin) {
        match self {
            PinEdit::Label(s) => pin.label = s,
            PinEdit::Color(s) => pin.color = s,
            PinEdit::Bind(s) => pin.entry = s,
            PinEdit::At(at) => {
                pin.at = at;
                pin.span = None;
            }
            PinEdit::Move { at, row } => {
                pin.at = at;
                pin.span = None;
                pin.row = row.filter(|&r| r > 0);
            }
        }
    }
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
        let guard = book.guard();
        let moved = model::Moved {
            entry,
            at,
            span,
            lane,
            detach_from: None,
        };
        self.place_at(moved, guard, cx);
    }
    /// An entry picked for `lane` from the plus's list. One not on the
    /// timeline goes after the story's last card. One already on it stays
    /// where it is, its length too, and is hung on this lane as well; on
    /// this lane already, nothing is written.
    pub fn place_picked(&mut self, entry: String, lane: String, cx: &mut Context<Self>) {
        let lanes = self.lanes();
        let here = |lane: &model::Lane| lane.clips.iter().find(|c| c.entry == entry).cloned();
        let on = lanes.iter().find_map(here);
        let at = match on {
            Some(card) => {
                let hung = lanes.iter().any(|l| l.id == lane && here(l).is_some());
                if hung {
                    self.popup = None;
                    cx.notify();
                } else {
                    self.place(entry, Some(lane), card.at, card.span, cx);
                }
                card.at
            }
            None => {
                let end = self
                    .view()
                    .map(|v| {
                        v.placements
                            .iter()
                            .map(|p| p.at + timeline_span_width(p.span))
                            .fold(0., f64::max)
                    })
                    .unwrap_or(0.);
                self.place(entry, Some(lane), end + PLACEMENT_GAP, None, cx);
                end + PLACEMENT_GAP
            }
        };
        if self.phone {
            self.show_at(at);
        }
    }
    fn place_at(&mut self, moved: model::Moved, guard: WritePreconditions, cx: &mut Context<Self>) {
        if !moved.at.is_finite() || moved.span.is_some_and(|n| !n.is_finite() || n < 0.) {
            return;
        }
        let (Some(book), Some(view)) = (self.book.v3(), self.view()) else {
            return;
        };
        let (base, view) = (book.revision.clone(), view.id.clone());
        self.put_down += 1;
        let receipt = Receipt::Place(self.put_down, moved.entry.clone());
        self.pending.insert(
            moved.entry.clone(),
            Pending {
                view: view.clone(),
                moved: moved.clone(),
                lands: moved.at,
                turn: self.put_down,
                base,
                settled: false,
            },
        );
        self.popup = None;
        self.redraw_views();
        self.write_tag(cx, Some(receipt), move |lib, book| {
            lib.call_guarded(
                &Actor::User,
                "timeline_view.place",
                serde_json::json!({"book":book,"view":view,"entry":moved.entry,"lane":moved.lane,"from_host":moved.detach_from,"at":moved.at,"span":moved.span}),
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
        self.redraw_views();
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
    /// Creates a single-point 标尺钉 at `at` on layer 0 and begins inline editing of its label.
    pub fn new_pin(&mut self, at: f64, window: &mut Window, cx: &mut Context<Self>) {
        self.new_pin_on_layer(at, 0, window, cx);
    }
    /// Creates a single-point 标尺钉 at `at` on explicit ruler `layer` and begins inline editing of its label.
    pub fn new_pin_on_layer(
        &mut self,
        at: f64,
        layer: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = write::fresh_id("pin");
        let label = t(cx, keys::common::UNTITLED).to_string();
        let row = (layer > 0).then_some(layer as u32);
        self.put_pin(
            TimelinePin {
                id: id.clone(),
                at,
                span: None,
                label: label.clone(),
                color: None,
                row,
                entry: None,
            },
            cx,
        );
        self.start_edit(
            EditStart::new(id, EditKind::PinLabel, label).fallback(layer, at),
            window,
            cx,
        );
    }
    pub fn rename_pin(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(label) = self
            .view()
            .and_then(|v| v.pins.iter().find(|p| p.id == id))
            .map(|p| p.label.clone())
        {
            self.start_edit(EditStart::new(id, EditKind::PinLabel, label), window, cx);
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
                EditStart::new(
                    id,
                    EditKind::PinColor,
                    pin.color.clone().unwrap_or_else(|| "#738f9a".into()),
                ),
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
        let receipt = self.pin_as(&view, &id, edit.clone());
        cx.notify();
        self.write_tag(cx, receipt, move |lib, book| {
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
            edit.apply(&mut pin);
            write::replace(
                &lib,
                "timeline_view.put_pin",
                serde_json::json!({"book":book,"view":view,"pin":pin}),
                stored,
            )
        });
    }
    /// Draws pin `id` of `view` as `edit` leaves it, from now on (see
    /// [`PendingPin`]).
    fn pin_as(&mut self, view: &str, id: &str, edit: PinEdit) -> Option<Receipt> {
        let mut pin = self
            .view()
            .filter(|v| v.id == view)?
            .pins
            .iter()
            .find(|p| p.id == id)?
            .clone();
        edit.apply(&mut pin);
        let base = self.book.v3()?.revision.clone();
        self.pending_pins.insert(
            id.to_owned(),
            PendingPin {
                view: view.to_owned(),
                pin: pin.clone(),
                base,
                settled: false,
            },
        );
        self.redraw_views();
        Some(Receipt::Pin(view.to_owned(), pin))
    }
    /// The views as they are drawn from here on: the pins and cards the
    /// hand put somewhere the book does not have yet, and the cards of a
    /// lane apart ([`model::cards`]).
    pub(super) fn redraw_views(&mut self) {
        self.redrawn.clear();
        let Some(book) = self.book.v3() else {
            return;
        };
        let mut pending: Vec<&mut Pending> = self.pending.values_mut().collect();
        pending.sort_by_key(|p| p.turn);
        for view in book
            .timeline_views
            .iter()
            .filter(|v| v.deleted_at.is_none())
        {
            let mut view = view.clone();
            for pin in &mut view.pins {
                if let Some(p) = self.pending_pins.get(&pin.id)
                    && p.view == view.id
                {
                    *pin = p.pin.clone();
                }
            }
            let stored = model::cards(book, &view, []);
            let mut cards = stored.clone();
            for p in pending.iter_mut().filter(|p| p.view == view.id) {
                let hung = || model::hung_on(book, &view, &p.moved.entry);
                model::put_down(&mut cards, &p.moved, hung);
                if let Some(card) = cards.iter().find(|c| c.id == p.moved.entry) {
                    p.lands = card.at;
                }
            }
            // Putting down adds to them and moves them, in the same order.
            let displaced = cards
                .iter()
                .zip(&stored)
                .filter(|(card, was)| card.at != was.at)
                .map(|(card, _)| card.id.clone())
                .collect();
            view.placements = model::placements(&cards);
            self.redrawn.push(Drawn {
                view,
                cards,
                displaced,
            });
        }
    }
    /// Whether `entry` made way for a card the book does not have there
    /// yet: it is edited again once the book says where it stands.
    pub(super) fn is_displaced(&self, entry: &str) -> bool {
        self.view().is_some_and(|view| {
            self.redrawn
                .iter()
                .any(|drawn| drawn.view.id == view.id && drawn.displaced.contains(entry))
        })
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
    pub(super) fn ruler_layer_at_y(&self, y: Pixels, layers: usize) -> Option<usize> {
        let bounds = self.bounds.get()?;
        model::ruler_layer_at(f32::from(y - bounds.origin.y), layers)
    }
    pub(super) fn dropped_pin(
        &mut self,
        drag: &PinDrag,
        explicit_layer: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pin_drag_x = None;
        if drag.book != self.book.id {
            return;
        }
        let Some(view) = self.view() else {
            return;
        };
        if view.id != drag.view {
            return;
        }
        let layers = self.ruler_layer_count(view);
        let target_layer = explicit_layer.unwrap_or_else(|| {
            self.ruler_layer_at_y(w.mouse_position().y, layers)
                .unwrap_or(drag.source_layer)
        });
        if let Some(at) = self.order_at(w.mouse_position().x - px(drag.grab.get())) {
            let row = (target_layer > 0).then_some(target_layer as u32);
            self.edit_pin(drag.pin.clone(), PinEdit::Move { at, row }, cx);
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
        self.dropping = None;
        if let Some(at) = self.order_at(window.mouse_position().x - px(drag.grab())) {
            self.hang_at(drag, lane, at, window.modifiers().alt, cx);
        }
    }
    /// Puts what was dragged at `at` on `lane`. A card that came from
    /// another lane leaves it, unless it is to `stay` there too (⌥).
    pub(super) fn hang_at(
        &mut self,
        drag: &EntryDrag,
        lane: String,
        at: f64,
        stay: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.page_host() else {
            return;
        };
        if !drag.matches(&page) || !drag.is_current(cx) || drag.entry == lane {
            return;
        }
        let moved = self.moved_onto(drag, lane, at, stay);
        let guard = drag.page().book.v3().unwrap().guard();
        self.place_at(moved, guard, cx);
    }
    /// What letting go of `drag` at `at` on `lane` does.
    pub(super) fn moved_onto(
        &self,
        drag: &EntryDrag,
        lane: String,
        at: f64,
        stay: bool,
    ) -> model::Moved {
        let span = drag.span.or_else(|| {
            self.view()
                .and_then(|v| v.placements.iter().find(|p| p.entry == drag.entry))
                .and_then(|p| p.span)
        });
        let source = drag
            .timeline_clip
            .as_ref()
            .map(|clip| &clip.lane)
            .or(drag.hung_host.as_ref());
        model::Moved {
            entry: drag.entry.clone(),
            at,
            span,
            detach_from: source.filter(|host| *host != &lane && !stay).cloned(),
            lane: Some(lane),
        }
    }
    /// Where `drag` would land if it were let go at `pointer`: its card
    /// shows there, and the others make way for it already.
    fn landing(
        &self,
        drag: &EntryDrag,
        pointer: Point<Pixels>,
        stay: bool,
    ) -> Option<model::Moved> {
        if !self.scroll.bounds().contains(&pointer) || !self.v_scroll.bounds().contains(&pointer) {
            return None;
        }
        let y = f32::from(pointer.y);
        let lane = {
            let view = self.view()?;
            let rows = self.lane_rows.borrow();
            let (lane, ..) = rows.iter().find(|(lane, top, height)| {
                y >= *top && y < top + height && view.lanes.contains(lane)
            })?;
            lane.clone()
        };
        if lane == drag.entry {
            return None;
        }
        let at = self.order_at(pointer.x - px(drag.grab()))?;
        Some(self.moved_onto(drag, lane, at, stay))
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
        window: &mut Window,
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
        let dropping = taken
            .then(|| self.landing(event.drag(cx), event.event.position, window.modifiers().alt))
            .flatten();
        if self.dropping != dropping {
            self.dropping = dropping;
            cx.notify();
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
    /// An edge of `entry`'s card in the hand, which is `grab` from it.
    fn edge_of(&self, entry: &str, side: PinEnd) -> Option<Resizing> {
        let (book, view) = (self.book.v3()?, self.view()?);
        let cards = self.cards(book, view);
        let card = cards.iter().find(|c| c.id == entry)?;
        Some(Resizing {
            book: self.book.clone(),
            view: view.id.clone(),
            entry: card.id.clone(),
            side,
            grab: 0.0,
            pressed: None,
            at: card.at,
            end: card.end(),
            floor: model::room_before(&cards, entry),
        })
    }
    /// The hand took an edge of `entry`'s card at `x`.
    pub(super) fn start_resize(
        &mut self,
        entry: &str,
        side: PinEnd,
        x: Pixels,
        cx: &mut Context<Self>,
    ) {
        let Some(mut resize) = self.edge_of(entry, side) else {
            return;
        };
        let edge = match side {
            PinEnd::Start => resize.at,
            PinEnd::End => resize.end,
        };
        resize.grab = self.order_at(x).map_or(0.0, |x| x - edge);
        resize.pressed = Some(x);
        self.resize = Some(resize);
        cx.notify();
    }
    /// The edge of `entry`'s card `by` units along.
    pub(super) fn nudge_edge(
        &mut self,
        entry: &str,
        side: PinEnd,
        by: f64,
        cx: &mut Context<Self>,
    ) {
        let (Some(book), Some(mut edge)) = (self.book.v3(), self.edge_of(entry, side)) else {
            return;
        };
        let guard = book.guard();
        let from = match side {
            PinEnd::Start => edge.at,
            PinEnd::End => edge.end,
        };
        (edge.at, edge.end) = edge.moved_to(from + by);
        self.place_at(edge.moved(), guard, cx);
    }
    pub(super) fn resize_moved(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.auto_scroll_edge(position.x, cx);
        let Some(x) = self.order_at(position.x) else {
            return;
        };
        if let Some(resize) = &mut self.resize {
            if resize
                .pressed
                .is_some_and(|x| (position.x - x).abs() < px(1.0))
            {
                return;
            }
            resize.pressed = None;
            (resize.at, resize.end) = resize.moved_to(x);
            cx.notify();
        }
    }
    pub(super) fn resize_ended(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let x = self.order_at(position.x);
        if let Some(mut resize) = self.resize.take()
            && resize.book.id == self.book.id
            && let Some(guard) = resize.book.v3().map(|b| b.guard())
            && self.view().is_some_and(|v| v.id == resize.view)
            && self.bounds.get().is_some_and(|b| b.contains(&position))
            && resize
                .pressed
                .is_none_or(|x| (position.x - x).abs() >= px(1.0))
            && let Some(x) = x
        {
            (resize.at, resize.end) = resize.moved_to(x);
            self.place_at(resize.moved(), guard, cx);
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
    pub(super) fn start_lane_resize(&mut self, y: Pixels, lane: usize, cx: &mut Context<Self>) {
        self.lane_resize = Some(LaneResizing {
            from_y: f32::from(y),
            lanes: (lane + 1) as f32,
            from_h: self.scale().band.round(),
        });
        cx.notify();
    }
    /// Every lane is as tall as the next, so the edge follows the hand by
    /// each lane above it taking its share. The panel and the ruler keep
    /// their heights.
    pub(super) fn lane_resize_moved(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some(resize) = self.lane_resize else {
            return;
        };
        let scale = self.active_mut();
        *scale = model::Scale {
            band: resize.from_h + (f32::from(y) - resize.from_y) / resize.lanes,
            ..*scale
        }
        .clamped();
        cx.notify();
    }
    pub(super) fn lane_resize_ended(&mut self, cx: &mut Context<Self>) {
        if self.lane_resize.take().is_some() {
            self.remember(cx);
        }
        cx.notify();
    }
    /// The pointer moved over the empty part of ruler `layer`: a plus stands
    /// under it, where a click puts a pin. Not over a pin, nor while
    /// something is named, dragged or chosen from a menu.
    pub(super) fn point_at_ruler(
        &mut self,
        layer: usize,
        e: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        let free = e.pressed_button.is_none()
            && self.editing.is_none()
            && self.popup.is_none()
            && !cx.has_active_drag()
            && !self
                .pin_bounds
                .borrow()
                .iter()
                .any(|b| b.contains(&e.position));
        let spot = free.then_some((layer, e.position.x));
        if self.pin_spot != spot {
            self.pin_spot = spot;
            cx.notify();
        }
    }
    pub(super) fn left_ruler(&mut self, layer: usize, cx: &mut Context<Self>) {
        if self.pin_spot.is_some_and(|(at, _)| at == layer) {
            self.pin_spot = None;
            cx.notify();
        }
    }
    pub(super) fn minimap_mouse_down(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(bounds) = self.minimap_bounds.get() else {
            return;
        };
        let Some(metrics) = self.current_minimap_metrics() else {
            return;
        };
        let (lx, ly, inner_w, inner_h) = minimap::inner_coords(bounds, position);
        let vp = metrics.viewport_rect(inner_w, inner_h);
        if vp.contains(lx, ly) {
            self.minimap_drag = Some(minimap::MinimapDrag {
                grab_x: lx - vp.x,
                grab_y: ly - vp.y,
            });
        } else {
            let grab_x = vp.w * 0.5;
            let grab_y = vp.h * 0.5;
            self.minimap_drag = Some(minimap::MinimapDrag { grab_x, grab_y });
            let (sx, sy) =
                metrics.scroll_for_viewport_origin(lx - grab_x, ly - grab_y, inner_w, inner_h);
            self.apply_minimap_scroll(sx, sy);
        }
        cx.notify();
    }
    pub(super) fn minimap_drag_moved(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = self.minimap_drag else {
            return;
        };
        let Some(bounds) = self.minimap_bounds.get() else {
            return;
        };
        let Some(metrics) = self.current_minimap_metrics() else {
            return;
        };
        let (lx, ly, inner_w, inner_h) = minimap::inner_coords(bounds, position);
        let (sx, sy) = metrics.scroll_for_viewport_origin(
            lx - drag.grab_x,
            ly - drag.grab_y,
            inner_w,
            inner_h,
        );
        self.apply_minimap_scroll(sx, sy);
        cx.notify();
    }
    pub(super) fn minimap_drag_ended(&mut self, cx: &mut Context<Self>) {
        if self.minimap_drag.take().is_some() {
            self.remember(cx);
            cx.notify();
        }
    }
    fn apply_minimap_scroll(&self, scroll_x: f32, scroll_y: f32) {
        let end_x = f32::from(self.scroll.max_offset().x).max(0.0);
        let clamped_x = if end_x > 0.0 {
            scroll_x.clamp(0.0, end_x)
        } else {
            0.0
        };
        self.scroll.set_offset(point(px(-clamped_x), px(0.0)));

        let end_y = f32::from(self.v_scroll.max_offset().y).max(0.0);
        let clamped_y = if end_y > 0.0 {
            scroll_y.clamp(0.0, end_y)
        } else {
            0.0
        };
        self.v_scroll.set_offset(point(px(0.0), px(-clamped_y)));
        self.rail_scroll.set_offset(point(px(0.0), px(-clamped_y)));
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
    /// zooms (and scrolls nothing). Otherwise pans freely in 2D across both
    /// tracks (horizontal) and lanes + lane names (vertical), matching the
    /// relations force graph and the header 2D minimap. The panel's three
    /// scroll boxes clip without taking the wheel themselves
    /// (`overflow_*_hidden`), so pure vertical mouse wheels never convert into
    /// sideways scrolling and scroll events never bleed out to outer panes.
    pub(super) fn wheel(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = e.delta.pixel_delta(window.line_height());
        if (e.modifiers.platform || e.modifiers.control)
            && let Some(bounds) = self.bounds.get()
            && bounds.contains(&e.position)
        {
            let delta = f32::from(delta.y);
            if self.phone {
                cx.stop_propagation();
                self.zoom_under(e.position, 1. + delta * 0.002, cx);
                return;
            }
            let x = f32::from(e.position.x - bounds.origin.x) - self.rail_width();
            if e.modifiers.alt || e.modifiers.shift || x < 0.0 {
                self.zoom_lanes(1. + delta * 0.002, e.position.y);
            } else {
                self.zoom_scale(1. + delta * 0.002, x);
            }
            cx.stop_propagation();
            self.remember(cx);
            cx.notify();
            return;
        }
        cx.stop_propagation();
        let moved = self.scroll_by(e.position, delta);
        if moved {
            self.remember(cx);
            cx.notify();
        }
        self.panned(e, moved, window, cx);
    }
    /// Scrolls by `delta` at `at`: the whole panel moves as one 2D sheet, so
    /// horizontal and vertical trackpad deltas apply together across the ruler,
    /// lanes, and lane-name column, clamped at each end. Whether anything moved.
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
            self.zoom_lanes(1. + e.delta, e.position.y);
        } else {
            self.zoom_scale(1. + e.delta, x);
        }
        cx.stop_propagation();
        self.remember(cx);
        cx.notify();
    }
    /// The shown state's lane height times `by` (the other state keeps its
    /// own), the lane at `y` staying under the pointer. Only the lanes: the
    /// panel and the ruler keep their heights.
    fn zoom_lanes(&mut self, by: f32, y: Pixels) {
        let before = self.scale().band.round();
        let scale = self.active_mut();
        *scale = model::Scale {
            band: scale.band * by,
            ..*scale
        }
        .clamped();
        let after = self.scale().band.round();
        let y = f32::from(y - self.v_scroll.bounds().top()).max(0.0);
        let at = (y - f32::from(self.v_scroll.offset().y)) / before;
        let top = px(-(at * after - y).max(0.0));
        self.v_scroll
            .set_offset(point(self.v_scroll.offset().x, top));
        self.rail_scroll.set_offset(point(px(0.0), top));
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
pub(super) fn edge_push(at: f32, start: f32, end: f32) -> f32 {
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
