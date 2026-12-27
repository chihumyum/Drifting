//! A finger on the phone's timeline: a tap opens the card of what it is on
//! (the drawing does that), a pan scrolls the whole sheet
//! ([`Timeline::wheel`]), and a finger held on a card or a pin takes it. What
//! was taken follows the finger the way a dragged card always has (the same
//! weighted slab, turned with the story), scrolls the sheet at its edges,
//! and is put where it was let go; let go without having moved, it goes back
//! where it was and nothing is written.

use super::super::{
    interaction::{ClipSpringDrag, PinEdit, edge_push},
    *,
};
use super::sheet::{Run, Sheet, Slab};
use crate::spring::{Row, SlabSpring};
use dr_ui::touch;

/// How far a finger that holds something goes before it is moving it.
const SLOP: f64 = 6.0;
/// What an edge scrolls in a second, against one drag move of a pointer
/// ([`edge_push`]): it goes on while the finger rests there.
const EDGE_RATE: f32 = 30.0;
/// The longest one frame scrolls for, s.
const EDGE_FRAME: f32 = 0.05;

/// What a held finger took.
pub(in super::super) enum Thing {
    /// A card, as it is dragged between lanes.
    Card(Box<EntryDrag>),
    /// A pin and the layer it stood on.
    Pin { id: String, layer: usize },
}

pub(in super::super) struct Held {
    pub thing: Thing,
    from: Point<Pixels>,
    at: Point<Pixels>,
    /// From the thing's start to the finger, along the story.
    grab: f32,
    pub moved: bool,
    /// When the edges last scrolled the sheet, while they do.
    pushed: Option<std::time::Instant>,
}

impl Timeline {
    /// The sheet as last drawn, and where its scrolled content starts in
    /// the window (the lanes' first corner).
    pub(in super::super) fn sheet_origin(&self) -> Option<(Sheet, (f32, f32))> {
        let (sheet, body) = (self.sheet?, self.bounds.get()?);
        let corner = sheet.corner();
        Some((
            sheet,
            (
                f32::from(body.origin.x + self.scroll.offset().x) + corner.0,
                f32::from(body.origin.y + self.v_scroll.offset().y) + corner.1,
            ),
        ))
    }

    /// (Along the story, across the lanes) of a point in the window.
    pub(in super::super) fn sheet_point(&self, at: Point<Pixels>) -> Option<(Sheet, (f32, f32))> {
        let (sheet, origin) = self.sheet_origin()?;
        let at = (f32::from(at.x) - origin.0, f32::from(at.y) - origin.1);
        Some((sheet, sheet.run.turn(at)))
    }

    /// The scale under a point in the window.
    pub(in super::super) fn sheet_at(&self, at: Point<Pixels>) -> Option<f64> {
        let (sheet, (along, _)) = self.sheet_point(at)?;
        Some(sheet.at(along))
    }

    /// How far the sheet has gone by: (along the story, across the lanes).
    pub(in super::super) fn gone_by(&self, run: Run) -> (f32, f32) {
        run.turn((
            -f32::from(self.scroll.offset().x),
            -f32::from(self.v_scroll.offset().y),
        ))
    }

    /// What of the sheet shows, (along, across); the window's own size
    /// before the first frame.
    pub(in super::super) fn sheet_room(&self, run: Run) -> (f32, f32) {
        run.turn((
            f32::from(self.scroll.bounds().size.width),
            f32::from(self.v_scroll.bounds().size.height),
        ))
    }

    pub(in super::super) fn scroll_sheet_to(&self, run: Run, along: f32, across: f32) {
        let (x, y) = run.turn((along.max(0.0), across.max(0.0)));
        self.scroll.set_offset(point(px(-x), px(0.0)));
        self.v_scroll.set_offset(point(px(0.0), px(-y)));
        self.rail_scroll.set_offset(point(px(0.0), px(-y)));
    }

    /// Scrolls along the story so `at` stands a third into the window.
    pub(in super::super) fn show_at(&mut self, at: f64) {
        let Some(sheet) = self.sheet else {
            return;
        };
        let (_, across) = self.gone_by(sheet.run);
        let (room, _) = self.sheet_room(sheet.run);
        self.scroll_sheet_to(sheet.run, sheet.along(at) - room * 0.35, across);
    }

    /// A new lane, after the others: on a phone they often leave no room
    /// for it, so it is scrolled to.
    pub(super) fn new_phone_lane(&mut self, cx: &mut Context<Self>) {
        let lanes = self.lanes().len();
        self.lane_due = self.view().map(|view| (view.id.clone(), lanes));
        self.create_lane_entry(cx);
    }

    /// Scrolls to the end of the lanes when the one asked for is there.
    pub(super) fn follow_new_lane(&mut self, lanes: usize) {
        let Some((view, had)) = &self.lane_due else {
            return;
        };
        if self.view().is_none_or(|now| now.id != *view) {
            self.lane_due = None;
            return;
        }
        let Some(sheet) = self.sheet.filter(|_| lanes > *had) else {
            return;
        };
        self.lane_due = None;
        let room = self.sheet_room(sheet.run);
        let (_, end) = sheet.run.turn(sheet.content(sheet.run.turn(room)));
        let (along, _) = self.gone_by(sheet.run);
        self.scroll_sheet_to(sheet.run, along, end - room.1);
    }

    /// The scale times `by`, what is `anchor` px into the window along the
    /// story staying there, and then `pushed` px further along and across.
    fn scale_sheet(&mut self, by: f32, anchor: f32, pushed: (f32, f32)) {
        let Some(sheet) = self.sheet else {
            return;
        };
        let (along, across) = self.gone_by(sheet.run);
        let before = self.active().unit();
        let scale = self.active_mut();
        *scale = model::Scale {
            step: scale.step * by,
            ..*scale
        }
        .clamped();
        let after = self.active().unit();
        // No further than the sheet goes at the new scale: what is drawn is
        // chosen by where it stands, before the window holds it back itself.
        let room = self.sheet_room(sheet.run);
        let whole = Sheet {
            unit: after,
            ..sheet
        }
        .content(sheet.run.turn(room));
        let end = sheet.run.turn(whole);
        let to = (along + anchor) / before * after - anchor - pushed.0;
        self.scroll_sheet_to(
            sheet.run,
            to.min(end.0 - room.0),
            (across - pushed.1).min(end.1 - room.1),
        );
    }

    /// The scale times `by` round what is `anchor` px into the window.
    pub(in super::super) fn zoom_sheet(&mut self, by: f32, anchor: f32) {
        self.scale_sheet(by, anchor, (0.0, 0.0));
    }

    /// The scale times `by`, what is under `at` in the window staying there.
    pub(in super::super) fn zoom_under(
        &mut self,
        at: Point<Pixels>,
        by: f32,
        cx: &mut Context<Self>,
    ) {
        if let Some((sheet, (along, _))) = self.sheet_point(at) {
            self.zoom_sheet(by, along - self.gone_by(sheet.run).0);
            self.remember(cx);
            cx.notify();
        }
    }

    /// Two fingers on the sheet: the story closer together or further apart
    /// round what is between them, which goes along with them. Kept once they
    /// are off.
    pub(super) fn pinched(&mut self, e: touch::Pinch, cx: &mut Context<Self>) {
        let Some((sheet, (along, _))) = self.sheet_point(e.from) else {
            return;
        };
        // Over the lanes' names it is the story's edge beside them.
        let anchor = (along - self.gone_by(sheet.run).0).max(0.0);
        let went = e.to - e.from;
        let went = sheet.run.turn((f32::from(went.x), f32::from(went.y)));
        self.scale_sheet(e.by, anchor, went);
        if e.over {
            self.remember(cx);
        }
        cx.notify();
    }

    /// A finger was held on card `drag`, drawn at `slab` on lane `lane`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn take_card(
        &mut self,
        drag: EntryDrag,
        lane: String,
        slab: Slab,
        at: Point<Pixels>,
        color: dr_ui::tokens::Rgb,
        cx: &mut Context<Self>,
    ) {
        let Some((sheet, (along, across))) = self.sheet_point(at) else {
            return;
        };
        let (left, top) = sheet.run.turn((slab.left, slab.top));
        let grab = (along - left, across - top);
        let finger = sheet.run.turn((f32::from(at.x), f32::from(at.y)));
        self.popup = None;
        self.clip_drag = Some(ClipSpringDrag {
            entry: drag.entry.clone(),
            source_lane: lane,
            title: drag.title.clone(),
            color,
            width: slab.width,
            height: slab.height,
            grab,
            start_y: finger.1,
            started: std::time::Instant::now(),
            spring: SlabSpring::new(finger.0 - grab.0, finger.1 - grab.1),
            target_lane: None,
        });
        self.held = Some(Held {
            thing: Thing::Card(Box::new(drag)),
            from: at,
            at,
            grab: grab.0,
            moved: false,
            pushed: None,
        });
        cx.notify();
    }

    /// A finger was held on pin `id`, which stands at `pin_at` on `layer`.
    pub(super) fn take_pin(
        &mut self,
        id: String,
        layer: usize,
        pin_at: f64,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some((sheet, (along, _))) = self.sheet_point(at) else {
            return;
        };
        self.popup = None;
        self.pin_drag_x = Some(sheet.along(pin_at));
        self.held = Some(Held {
            thing: Thing::Pin { id, layer },
            from: at,
            at,
            grab: along - sheet.along(pin_at),
            moved: false,
            pushed: None,
        });
        cx.notify();
    }

    /// The finger that holds something moved, or let go.
    pub(super) fn hand(&mut self, e: &LongPressEvent, cx: &mut Context<Self>) {
        match e.phase {
            TouchPhase::Started => {}
            TouchPhase::Moved => {
                if let Some(held) = &mut self.held {
                    held.at = e.position;
                    held.moved |= (held.at - held.from).magnitude() > SLOP;
                }
                self.follow_hand();
                cx.notify();
            }
            TouchPhase::Ended => {
                if let Some(held) = &mut self.held {
                    held.at = e.position;
                }
                self.follow_hand();
                self.let_go(cx);
            }
            TouchPhase::Cancelled => self.put_back(cx),
        }
    }

    /// What is held goes back where it was: the finger was taken away.
    fn put_back(&mut self, cx: &mut Context<Self>) {
        if self.held.take().is_some() {
            self.clip_drag = None;
            self.dropping = None;
            self.pin_drag_x = None;
            cx.notify();
        }
    }

    /// A step of a finger's pan came, and the sheet `moved` with it or was
    /// at its end. What a pan let go still coasts for at an end is nothing
    /// to see, but until it is over GPUI takes the next tap for stopping it.
    pub(in super::super) fn panned(
        &mut self,
        e: &ScrollEvent,
        moved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(e.source, ScrollSource::Touch) {
            return;
        }
        match e.touch_phase {
            TouchPhase::Started => {
                self.coasting = false;
                // Another finger is on the sheet: whatever was held is not.
                self.put_back(cx);
            }
            TouchPhase::Ended | TouchPhase::Cancelled => self.coasting = true,
            TouchPhase::Moved => {
                let still = dr_ui::touch::pan_delta(e).is_zero();
                if self.coasting && !moved && !still {
                    self.coasting = false;
                    dr_ui::touch::stop_coasting(window, cx);
                }
            }
        }
    }

    /// What is held follows the finger: a card's slab aims at it and at the
    /// lane it is over, a pin's line stands under it. Whether it is still on
    /// its way there.
    fn follow_hand(&mut self) -> bool {
        let Some((at, grab)) = self
            .held
            .as_ref()
            .filter(|held| held.moved)
            .map(|held| (held.at, held.grab))
        else {
            return false;
        };
        let Some((sheet, origin)) = self.sheet_origin() else {
            return false;
        };
        let finger = sheet.run.turn((f32::from(at.x), f32::from(at.y)));
        let origin = sheet.run.turn(origin);
        let mut settling = false;
        if let Some(drag) = &mut self.clip_drag {
            let rows: Vec<Row> = (0..sheet.lanes)
                .map(|lane| Row {
                    top: origin.1 + lane as f32 * sheet.lane,
                    height: sheet.lane,
                })
                .collect();
            let now = drag.started.elapsed().as_secs_f32();
            drag.target_lane = drag.spring.aim(finger, drag.grab, &rows, drag.start_y, now);
            settling = drag.spring.step(now);
        }
        self.dropping = self.carried(sheet.at((finger.0 - origin.0 - grab).max(0.0)));
        if let Some(line) = &mut self.pin_drag_x {
            *line = (finger.0 - origin.0 - grab).max(0.0);
        }
        settling
    }

    /// The card in the hand, let go at `at` on the lane it aims at: it shows
    /// there and the others make way for it already.
    fn carried(&self, at: f64) -> Option<model::Moved> {
        let Thing::Card(drag) = &self.held.as_ref()?.thing else {
            return None;
        };
        let lane = self.aimed_lane()?;
        (lane != drag.entry).then(|| self.moved_onto(drag, lane, at, false))
    }

    /// The lane the card in the hand aims at; none when it is carried clear
    /// of them.
    fn aimed_lane(&self) -> Option<String> {
        let lane = self.clip_drag.as_ref()?.target_lane?;
        self.lanes().get(lane).map(|lane| lane.id.clone())
    }

    /// One frame of a thing in the hand: the sheet scrolls while the finger
    /// is at one of its edges, and the thing goes on after the finger.
    pub(super) fn hand_frame(&mut self, window: &Window) {
        let Some(at) = self
            .held
            .as_ref()
            .filter(|held| held.moved)
            .map(|held| held.at)
        else {
            return;
        };
        let pushed = self.push_edges(at);
        let settling = self.follow_hand();
        dr_ui::anim::keep_going(pushed || settling, window);
    }

    /// Scrolls the sheet while `at` is at one of its edges, as long as there
    /// is more of it that way. Whether it goes on.
    fn push_edges(&mut self, at: Point<Pixels>) -> bool {
        let (Some(sheet), Some(body)) = (self.sheet, self.bounds.get()) else {
            return false;
        };
        let corner = sheet.corner();
        let (mut x, mut y) = (
            edge_push(
                f32::from(at.x),
                f32::from(body.left()) + corner.0,
                f32::from(body.right()),
            ),
            edge_push(
                f32::from(at.y),
                f32::from(body.top()) + corner.1,
                f32::from(body.bottom()),
            ),
        );
        // A pin only goes along the story.
        if self.clip_drag.is_none() {
            match sheet.run {
                Run::Across => y = 0.0,
                Run::Down => x = 0.0,
            }
        }
        let now = std::time::Instant::now();
        let Some(held) = &mut self.held else {
            return false;
        };
        if x == 0.0 && y == 0.0 {
            held.pushed = None;
            return false;
        }
        let since = held.pushed.replace(now).map_or(1.0 / 60.0, |last| {
            now.duration_since(last).as_secs_f32().min(EDGE_FRAME)
        });
        let to = |offset: Pixels, push: f32, end: Pixels| {
            (push * EDGE_RATE * since - f32::from(offset)).clamp(0.0, f32::from(end).max(0.0))
        };
        let from = (self.scroll.offset().x, self.v_scroll.offset().y);
        let x = to(from.0, x, self.scroll.max_offset().x);
        let y = to(from.1, y, self.v_scroll.max_offset().y);
        let (along, across) = sheet.run.turn((x, y));
        self.scroll_sheet_to(sheet.run, along, across);
        from != (self.scroll.offset().x, self.v_scroll.offset().y)
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        let (held, lane) = (self.held.take(), self.aimed_lane());
        self.clip_drag = None;
        self.dropping = None;
        self.pin_drag_x = None;
        cx.notify();
        let Some(held) = held.filter(|held| held.moved) else {
            return;
        };
        let Some((sheet, (along, _))) = self.sheet_point(held.at) else {
            return;
        };
        let at = sheet.at((along - held.grab).max(0.0));
        match held.thing {
            Thing::Card(drag) => {
                // Carried clear of the lanes it goes back where it was.
                if let Some(lane) = lane {
                    self.hang_at(&drag, lane, at, false, cx);
                }
            }
            Thing::Pin { id, layer } => {
                let layer = self.pin_layer_under(held.at).unwrap_or(layer);
                let row = (layer > 0).then_some(layer as u32);
                self.edit_pin(id, PinEdit::Move { at, row }, cx);
            }
        }
    }

    /// The layer of the pins' strip under a point in the window.
    fn pin_layer_under(&self, at: Point<Pixels>) -> Option<usize> {
        let (sheet, body) = (self.sheet?, self.bounds.get()?);
        let (_, across) = sheet.run.turn((
            f32::from(at.x - body.origin.x),
            f32::from(at.y - body.origin.y),
        ));
        sheet.layer_at(across)
    }
}
