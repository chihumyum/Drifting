//! Where everything of the phone's timeline is drawn: plain arithmetic with
//! no window in it. The story runs one way and the lanes the other, and
//! which way is which is the only thing that differs between the two
//! timelines: across the drawer at its half ([`Run::Across`]: a lane a row),
//! down the filled one ([`Run::Down`]: a lane a column). Both read the same
//! placements and pins, in the same units of the view's scale.

use super::super::model;

/// The lanes' names beside the lanes at the drawer's half, and above them
/// filled.
pub const NAMES_ACROSS: f32 = 96.0;
pub const NAMES_DOWN: f32 = 44.0;
/// The pins' strip, one layer of it: above the lanes at the half, left of
/// them filled.
const PINS_ACROSS: f32 = 30.0;
const PINS_DOWN: f32 = 50.0;
/// Every layer after the first, filled: the lanes need the room.
const PINS_DOWN_MORE: f32 = 40.0;
/// The desk left of (or above) a card in its lane.
pub const CARD_INSET: f32 = 4.0;
/// Filled, the lanes share the width while each keeps this much …
const COLUMN_FITS: f32 = 80.0;
/// … and past that they are this wide, so the one at the edge is cut and
/// says there is more.
const COLUMN: f32 = 92.0;
/// What is kept free after the last lane.
const LANES_END: f32 = 10.0;
/// How much of the window is free after the last card, scrolled to the end:
/// room to put one there, with the last still in sight however hard the
/// sheet was flung.
const STORY_END: f32 = 0.6;
/// The narrowest a card is drawn along the story, however far the scale is
/// drawn together: a finger still finds it.
pub const CARD_MIN: f32 = 24.0;

/// Which way the story runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    /// Left to right, a lane a row.
    Across,
    /// Top to bottom, a lane a column.
    Down,
}

impl Run {
    /// (along the story, across the lanes) of a point or a size, and back:
    /// the turn undoes itself.
    pub fn turn(self, (x, y): (f32, f32)) -> (f32, f32) {
        match self {
            Run::Across => (x, y),
            Run::Down => (y, x),
        }
    }
}

/// A box, in the scrolled content's own px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slab {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

/// The timeline laid out for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    pub run: Run,
    /// The scale's first unit, and how many there are up to the end of the
    /// last thing on it.
    pub min: f64,
    pub units: f64,
    /// Px for one unit along the story, and for one lane.
    pub unit: f32,
    pub lane: f32,
    pub lanes: usize,
    pub layers: usize,
}

impl Sheet {
    /// How wide the lanes' columns are in `room` px, where the widest name
    /// over one takes `name`. They scroll, so a name stays on one row unless
    /// two columns would no longer show.
    pub fn column(lanes: usize, room: f32, name: f32) -> f32 {
        let room = room - LANES_END;
        let (even, name) = (room / lanes.max(1) as f32, name.min(room / 2.0));
        if even >= name.max(COLUMN_FITS) {
            even
        } else {
            name.max(COLUMN)
        }
    }

    /// The strip the pins stand in, across its layers.
    pub fn pins_width(run: Run, layers: usize) -> f32 {
        let more = layers.max(1) as f32 - 1.0;
        match run {
            Run::Across => model::ruler_height(layers),
            Run::Down => PINS_DOWN + more * PINS_DOWN_MORE,
        }
    }

    /// The corner both strips leave: (its width, its height).
    pub fn corner(&self) -> (f32, f32) {
        let pins = Self::pins_width(self.run, self.layers);
        match self.run {
            Run::Across => (NAMES_ACROSS, pins),
            Run::Down => (pins, NAMES_DOWN),
        }
    }

    /// How far along the story `at` is, px.
    pub fn along(&self, at: f64) -> f32 {
        (at - self.min) as f32 * self.unit
    }

    /// What of the scale is `along` px along the story.
    pub fn at(&self, along: f32) -> f64 {
        self.min + f64::from(along / self.unit)
    }

    /// The lane `across` px across the lanes.
    pub fn lane_at(&self, across: f32) -> Option<usize> {
        let lane = (across / self.lane).floor();
        (lane >= 0.0 && (lane as usize) < self.lanes).then_some(lane as usize)
    }

    /// The whole scrolled content, (its width, its height), in a window of
    /// `room`: along the story up to its last card and [`STORY_END`] past it, so
    /// a card can be put after the last one; across it the lanes, and the last
    /// one clear of the edge.
    pub fn content(&self, room: (f32, f32)) -> (f32, f32) {
        let (along, across) = self.run.turn(room);
        let along = (self.units as f32 * self.unit + along * STORY_END).max(along);
        self.run.turn((
            along,
            (self.lanes as f32 * self.lane + LANES_END).max(across),
        ))
    }

    fn slab(&self, (along, across): (f32, f32), (length, width): (f32, f32)) -> Slab {
        let (left, top) = self.run.turn((along, across));
        let (w, h) = self.run.turn((length, width));
        Slab {
            left,
            top,
            width: w,
            height: h,
        }
    }

    /// Lane `index` from one end of `content` to the other.
    pub fn band(&self, index: usize, content: (f32, f32)) -> Slab {
        let (length, _) = self.run.turn(content);
        let gap = match self.run {
            Run::Across => 0.0,
            Run::Down => 2.0,
        };
        self.slab(
            (0.0, index as f32 * self.lane + gap),
            (length, self.lane - 2.0 * gap),
        )
    }

    /// A card on lane `index`, from `at` for `span` units; the `next` card
    /// in its lane starts there, and this one ends short of it.
    pub fn card(&self, index: usize, at: f64, span: f64, next: Option<f64>) -> Slab {
        let length = model::drawn_length(
            (span as f32 * self.unit).max(CARD_MIN),
            next.map(|next| (next - at) as f32 * self.unit),
        );
        self.slab(
            (
                self.along(at),
                index as f32 * self.lane + CARD_INSET + self.lean(),
            ),
            (length, self.lane - 2.0 * (CARD_INSET + self.lean())),
        )
    }

    /// A column's own edges stand 2 px in from the lane's; its cards keep
    /// clear of them.
    fn lean(&self) -> f32 {
        match self.run {
            Run::Across => 0.0,
            Run::Down => 1.0,
        }
    }

    /// The line a pin draws over the lanes.
    pub fn line(&self, at: f64, content: (f32, f32)) -> Slab {
        let (_, across) = self.run.turn(content);
        self.slab((self.along(at), 0.0), (1.0, across))
    }

    /// Layer `layer` of the pins' strip, `length` px along the story.
    pub fn layer(&self, layer: usize, length: f32) -> Slab {
        let (across, width) = match self.run {
            Run::Across => (model::ruler_layer_top(layer), PINS_ACROSS),
            Run::Down if layer == 0 => (0.0, PINS_DOWN),
            Run::Down => (
                PINS_DOWN + (layer as f32 - 1.0) * PINS_DOWN_MORE,
                PINS_DOWN_MORE,
            ),
        };
        self.slab((0.0, across), (length, width))
    }

    /// The layer `across` px into the pins' strip.
    pub fn layer_at(&self, across: f32) -> Option<usize> {
        match self.run {
            Run::Across => model::ruler_layer_at(across, self.layers),
            Run::Down => {
                let layer = if across < PINS_DOWN {
                    0
                } else {
                    1 + ((across - PINS_DOWN) / PINS_DOWN_MORE) as usize
                };
                (across >= 0.0 && layer < self.layers.max(1)).then_some(layer)
            }
        }
    }

    /// How long a pin's name may be along the story: up to the next pin on
    /// its layer (`next`), `most` at most.
    pub fn pin_room(&self, at: f64, next: Option<f64>, most: f32) -> f32 {
        next.map_or(most, |next| {
            (self.along(next) - self.along(at) - model::PIN_PILL_GAP).clamp(CARD_MIN, most)
        })
    }

    /// Whether a box shows in the window `room` scrolled to `offset` (how
    /// far right and down the content has gone by).
    pub fn shows(&self, slab: Slab, offset: (f32, f32), room: (f32, f32)) -> bool {
        slab.left + slab.width >= offset.0
            && slab.left <= offset.0 + room.0
            && slab.top + slab.height >= offset.1
            && slab.top <= offset.1 + room.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(run: Run) -> Sheet {
        Sheet {
            run,
            min: -5.0,
            units: 100.0,
            unit: 14.0,
            lane: 62.0,
            lanes: 4,
            layers: 1,
        }
    }

    /// The filled timeline is the half's turned on its side: the same card
    /// at the same length along the story, in the same lane.
    #[test]
    fn a_card_lies_at_the_same_place_along_the_story_both_ways() {
        let (across, down) = (sheet(Run::Across), sheet(Run::Down));
        for (lane, at, span) in [(0, 0.0, 4.0), (3, 41.5, 4.0), (2, -5.0, 12.0)] {
            let (a, d) = (
                across.card(lane, at, span, None),
                down.card(lane, at, span, None),
            );
            assert_eq!((a.left, a.width), (d.top, d.height), "along the story");
            assert_eq!(across.lane_at(a.top + a.height / 2.0), Some(lane));
            assert_eq!(down.lane_at(d.left + d.width / 2.0), Some(lane));
            assert_eq!(across.at(a.left), at);
            assert_eq!(down.at(d.top), at);
        }
        let a = across.card(1, 0.0, 4.0, None);
        assert_eq!((a.left, a.top, a.width, a.height), (70.0, 66.0, 56.0, 54.0));
    }

    #[test]
    fn a_card_is_never_too_small_for_a_finger_to_find() {
        let mut far = sheet(Run::Down);
        far.unit = 2.4;
        assert_eq!(far.card(0, 0.0, 4.0, None).height, CARD_MIN);
        assert_eq!(far.card(0, 0.0, 40.0, None).height, 96.0);
    }

    /// Nor does what a finger can find reach over the next card: under one
    /// finger there is one card.
    #[test]
    fn a_card_ends_short_of_the_next_one_in_its_lane() {
        let mut far = sheet(Run::Down);
        far.unit = 2.4;
        for run in [Run::Across, Run::Down] {
            let s = Sheet { run, ..far };
            for (at, next) in [(0.0, 4.0), (4.0, 9.0), (9.0, 30.0)] {
                let card = s.card(0, at, 4.0, Some(next));
                let (along, _) = run.turn((card.left, card.top));
                let (length, _) = run.turn((card.width, card.height));
                assert!(length > 0.0 && along + length < s.along(next), "{at}");
            }
        }
    }

    /// Four lanes share a phone's width; five are wider than it, the fourth
    /// cut at the edge. A longer name makes the columns wider, up to two
    /// of them in sight.
    #[test]
    fn the_columns_share_the_width_until_they_would_be_too_narrow() {
        let room = 393.0 - 50.0;
        assert_eq!(Sheet::column(4, room, 60.0), 83.25);
        assert_eq!(Sheet::column(2, room, 60.0), 166.5);
        assert_eq!(Sheet::column(0, room, 0.0), 333.0);
        let five = Sheet::column(5, room, 60.0);
        assert_eq!(five, COLUMN);
        assert!(five * 3.0 < room && five * 4.0 > room, "the fourth is cut");
        assert_eq!(Sheet::column(4, room, 97.0), 97.0);
        assert_eq!(Sheet::column(3, room, 97.0), 111.0);
        assert_eq!(Sheet::column(4, room, 400.0), 166.5);
    }

    #[test]
    fn the_strips_leave_a_corner_and_the_content_room_to_drop_in() {
        let room = (297.0, 260.0);
        let across = sheet(Run::Across);
        assert_eq!(across.corner(), (NAMES_ACROSS, model::RULER));
        let (width, height) = across.content(room);
        assert_eq!(height, 260.0);
        // Scrolled to its end, the last card's end (at 1400) still shows.
        let shown = 1400.0 - (width - room.0);
        assert!(shown > 56.0 && shown < room.0 / 2.0, "{shown}");
        // Too low for the lanes: the last scrolls clear of the edge.
        assert_eq!(across.content((297.0, 200.0)).1, 4.0 * 62.0 + LANES_END);
        let down = Sheet {
            layers: 2,
            ..sheet(Run::Down)
        };
        assert_eq!(down.corner(), (90.0, NAMES_DOWN));
        let (width, height) = down.content((303.0, 700.0));
        assert_eq!(width, 303.0);
        let shown = 1400.0 - (height - 700.0);
        assert!(shown > 200.0 && shown < 350.0, "{shown}");
        // Never shorter than what shows.
        let short = Sheet {
            units: 10.0,
            ..down
        };
        assert_eq!(short.content((200.0, 700.0)), (258.0, 700.0));
    }

    #[test]
    fn a_finger_on_the_pins_strip_finds_their_layer_both_ways() {
        for run in [Run::Across, Run::Down] {
            let s = Sheet {
                layers: 3,
                ..sheet(run)
            };
            for layer in 0..3 {
                let l = s.layer(layer, 500.0);
                let (_, across) = run.turn((l.left + l.width / 2.0, l.top + l.height / 2.0));
                assert_eq!(s.layer_at(across), Some(layer), "{run:?} {layer}");
            }
            assert_eq!(s.layer_at(-1.0), None);
            assert_eq!(s.layer_at(Sheet::pins_width(run, 3) + 1.0), None);
        }
    }

    #[test]
    fn a_pins_name_stops_before_the_next_pin_on_its_layer() {
        let s = sheet(Run::Down);
        assert_eq!(s.pin_room(0.0, None, 120.0), 120.0);
        assert_eq!(
            s.pin_room(0.0, Some(5.0), 120.0),
            70.0 - model::PIN_PILL_GAP
        );
        assert_eq!(s.pin_room(0.0, Some(0.1), 120.0), CARD_MIN);
    }

    #[test]
    fn what_is_scrolled_out_of_the_window_is_not_drawn() {
        let s = sheet(Run::Across);
        let card = s.card(0, 10.0, 4.0, None);
        assert!(s.shows(card, (0.0, 0.0), (297.0, 260.0)));
        assert!(!s.shows(card, (300.0, 0.0), (297.0, 260.0)));
        assert!(!s.shows(card, (0.0, 80.0), (297.0, 260.0)));
    }
}
