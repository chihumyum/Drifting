//! The row of ticks under an old version on a phone, without GPUI: one tick
//! for each snapshot, the newest at the right end, and which tick a finger
//! is on.
//!
//! Every snapshot has a tick of its own, however many there are. As many as
//! the row has room for share it; past that ([`LEAST_PITCH`]) the row is
//! longer than the window, and a finger held near one of its ends draws the
//! rest in ([`Strip::creep`]).

use chrono::{DateTime, Datelike, NaiveDate, TimeZone};

/// Ticks stand no closer than this (3 px and the 3 px between two), and no
/// further.
pub const LEAST_PITCH: f32 = 6.0;
pub const MOST_PITCH: f32 = 14.0;
/// The room between two ticks.
const GAP: f32 = 3.0;
/// How near an end of the row the finger draws in what lies past it.
const END: f32 = 40.0;
/// How fast, in ticks a second, at the very end.
const CREEP: f32 = 45.0;

/// `n` ticks in a row `width` wide, moved by `scroll` px to show older ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub n: usize,
    pub width: f32,
    pub scroll: f32,
}

impl Strip {
    pub fn new(n: usize, width: f32, scroll: f32) -> Strip {
        let mut strip = Strip {
            n,
            width: width.max(1.0),
            scroll: 0.0,
        };
        strip.scroll = scroll.clamp(0.0, strip.hidden());
        strip
    }

    /// The room one tick and the gap after it take.
    pub fn pitch(&self) -> f32 {
        (self.width / self.n.max(1) as f32).clamp(LEAST_PITCH, MOST_PITCH)
    }

    /// How wide a tick is drawn.
    pub fn tick_width(&self) -> f32 {
        self.pitch() - GAP
    }

    /// How much of the row does not fit: 0 while every tick shows.
    pub fn hidden(&self) -> f32 {
        (self.pitch() * self.n as f32 - self.width).max(0.0)
    }

    /// Where tick `i` (0 is the oldest) begins, from the row's left.
    pub fn x(&self, i: usize) -> f32 {
        self.width - (self.n - i) as f32 * self.pitch() + GAP + self.scroll
    }

    /// The tick a finger at `x` is on: past an end, the last there.
    pub fn tick_at(&self, x: f32) -> Option<usize> {
        let last = self.n.checked_sub(1)?;
        let from_right = (self.width + self.scroll - x) / self.pitch();
        let i = self.n as f32 - 1.0 - from_right.floor();
        Some((i.max(0.0) as usize).min(last))
    }

    /// The row moved just far enough that tick `i` shows, clear of the ends
    /// where more lies past them.
    pub fn showing(self, i: usize) -> Strip {
        let x = self.x(i);
        let (left, right) = (END, self.width - END - self.tick_width());
        let by = if x < left {
            left - x
        } else if x > right {
            right - x
        } else {
            0.0
        };
        Strip::new(self.n, self.width, self.scroll + by)
    }

    /// How far the row moves in `dt` seconds under a finger held at `x`:
    /// nothing in its middle, faster the nearer an end.
    pub fn creep(&self, x: f32, dt: f32) -> f32 {
        let depth = if x < END {
            (END - x) / END
        } else if x > self.width - END {
            (self.width - END - x) / END
        } else {
            0.0
        };
        let to = self.scroll + depth.clamp(-1.0, 1.0) * CREEP * self.pitch() * dt;
        to.clamp(0.0, self.hidden()) - self.scroll
    }
}

/// The day a moment belongs to.
fn day<Tz: TimeZone>(tz: &Tz, ts_ms: i64) -> Option<NaiveDate> {
    let at: DateTime<Tz> = tz.timestamp_millis_opt(ts_ms).single()?;
    Some(at.date_naive())
}

/// Which day, as its label says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Day {
    Today,
    Yesterday,
    /// `MM/DD`, with the year in front outside this one.
    Date(String),
}

pub fn day_of<Tz: TimeZone>(tz: &Tz, ts_ms: i64, now_ms: i64) -> Day {
    let (Some(d), Some(now)) = (day(tz, ts_ms), day(tz, now_ms)) else {
        return Day::Date(String::new());
    };
    match (now - d).num_days() {
        0 => Day::Today,
        1 => Day::Yesterday,
        _ if d.year() == now.year() => Day::Date(d.format("%m/%d").to_string()),
        _ => Day::Date(d.format("%Y/%m/%d").to_string()),
    }
}

/// `HH:mm`.
pub fn clock<Tz: TimeZone>(tz: &Tz, ts_ms: i64) -> String
where
    Tz::Offset: std::fmt::Display,
{
    match tz.timestamp_millis_opt(ts_ms).single() {
        Some(at) => at.format("%H:%M").to_string(),
        None => String::new(),
    }
}

/// The ticks that begin a day, of snapshots oldest first.
pub fn day_starts<Tz: TimeZone>(tz: &Tz, ts: &[i64]) -> Vec<usize> {
    let mut before = None;
    let mut out = Vec::new();
    for (i, &ts) in ts.iter().enumerate() {
        let d = day(tz, ts);
        if d != before {
            out.push(i);
            before = d;
        }
    }
    out
}

/// Where the days' names stand: `wanted` is each name's place and width,
/// left to right, in a row `end` long. A name begins under its tick, moves
/// back from the row's end if it must, and is left out where the next day's
/// has no room beside it. The day that is under way where the row begins is
/// named there.
pub fn labels(wanted: &[(f32, f32)], end: f32) -> Vec<Option<f32>> {
    const BETWEEN: f32 = 8.0;
    let mut out = vec![None; wanted.len()];
    let mut limit = end;
    let under_way = wanted.iter().rposition(|&(x, _)| x < 0.0);
    for (i, (slot, &(x, width))) in out.iter_mut().zip(wanted).enumerate().rev() {
        let x = if under_way == Some(i) { 0.0 } else { x };
        // Only the last name may move back: another would leave its tick.
        let at = if limit == end { x.min(end - width) } else { x };
        if at + width <= limit {
            *slot = Some(at);
            limit = at - BETWEEN;
        }
    }
    out
}

/// Which version the paper shows while the finger is on `chosen`: the
/// nearest that is ready (of two as near, the one already shown), so that
/// the paper follows a quick finger and is never empty.
pub fn nearest(ready: &[bool], chosen: usize, shown: Option<usize>) -> Option<usize> {
    (0..ready.len())
        .filter(|&i| ready[i])
        .min_by_key(|&i| (i.abs_diff(chosen), Some(i) != shown))
}

/// The versions to have ready, in order: the chosen one, then its
/// neighbours outwards, `near` to each side.
pub fn wanted(n: usize, chosen: usize, near: usize) -> impl Iterator<Item = usize> {
    let right = move |d: usize| chosen.checked_add(d).filter(|&i| i < n);
    let left = move |d: usize| chosen.checked_sub(d);
    std::iter::once(chosen)
        .filter(move |&i| i < n)
        .chain((1..=near).flat_map(move |d| [left(d), right(d)].into_iter().flatten()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    const WIDTH: f32 = 353.0;

    #[test]
    fn a_tick_is_where_its_finger_is_both_ways() {
        for n in [1, 2, 7, 32, 58, 90, 400] {
            for scroll in [0.0, 77.0, 1e6] {
                let s = Strip::new(n, WIDTH, scroll);
                for i in 0..n {
                    // Anywhere on the tick, and in the room before it.
                    for dx in [-1.0, 0.0, s.tick_width() / 2.0, s.tick_width() - 0.1] {
                        assert_eq!(s.tick_at(s.x(i) + dx), Some(i), "{n} {scroll} {i} {dx}");
                    }
                }
                assert_eq!(s.tick_at(-1e5), Some(0));
                assert_eq!(s.tick_at(1e5), Some(n - 1));
            }
        }
        assert_eq!(Strip::new(0, WIDTH, 0.0).tick_at(10.0), None);
    }

    #[test]
    fn the_newest_stands_at_the_right_end_and_all_show_while_they_fit() {
        let s = Strip::new(58, WIDTH, 0.0);
        assert_eq!(s.hidden(), 0.0);
        assert!(s.x(0) >= 0.0);
        for n in [1, 7, 58, 400] {
            let s = Strip::new(n, WIDTH, 0.0);
            let right = s.x(n - 1) + s.tick_width();
            assert!((right - WIDTH).abs() < 0.01, "{n}: {right}");
            assert!(s.pitch() >= LEAST_PITCH && s.pitch() <= MOST_PITCH);
        }
    }

    #[test]
    fn a_finger_held_at_an_end_reaches_every_snapshot_there_is() {
        let mut s = Strip::new(400, WIDTH, 0.0);
        assert!(s.hidden() > 0.0);
        // In the middle nothing moves.
        assert_eq!(s.creep(WIDTH / 2.0, 0.016), 0.0);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..4000 {
            seen.insert(s.tick_at(4.0).unwrap());
            s = Strip::new(s.n, s.width, s.scroll + s.creep(4.0, 1.0 / 120.0));
        }
        assert_eq!(s.scroll, s.hidden());
        seen.extend((0..=8).filter_map(|x| s.tick_at(x as f32)));
        assert!((0..340).all(|i| seen.contains(&i)), "{seen:?}");
        // And back.
        for _ in 0..4000 {
            s = Strip::new(s.n, s.width, s.scroll + s.creep(WIDTH, 1.0 / 120.0));
        }
        assert_eq!(s.scroll, 0.0);
        // Nothing to draw in where all fit.
        assert_eq!(Strip::new(30, WIDTH, 0.0).creep(0.0, 1.0), 0.0);
    }

    #[test]
    fn the_row_moves_to_show_a_tick() {
        let s = Strip::new(400, WIDTH, 0.0);
        for i in [0, 3, 200, 341, 399] {
            let at = s.showing(i);
            let x = at.x(i);
            assert!(x >= 0.0 && x + at.tick_width() <= WIDTH + 0.01, "{i}: {x}");
        }
        // One that shows already does not move the row.
        assert_eq!(s.showing(370), s);
    }

    #[test]
    fn days_begin_at_midnight_there() {
        let tz = FixedOffset::east_opt(8 * 3600).unwrap();
        let at = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().timestamp_millis();
        let now = at("2026-12-25T13:00:00+08:00");
        let ts = [
            at("2025-12-31T23:59:00+08:00"),
            at("2026-12-23T10:00:00+08:00"),
            at("2026-12-23T23:59:59+08:00"),
            at("2026-12-24T00:00:00+08:00"),
            at("2026-12-25T00:01:00+08:00"),
            at("2026-12-25T12:59:00+08:00"),
        ];
        assert_eq!(day_starts(&tz, &ts), [0, 1, 3, 4]);
        let days: Vec<Day> = ts.iter().map(|&t| day_of(&tz, t, now)).collect();
        assert_eq!(days[0], Day::Date("2025/12/31".into()));
        assert_eq!(days[1], Day::Date("12/23".into()));
        assert_eq!(days[3], Day::Yesterday);
        assert_eq!(days[4], Day::Today);
        assert_eq!(clock(&tz, ts[4]), "00:01");
        assert!(day_starts(&tz, &[]).is_empty());
    }

    #[test]
    fn day_names_never_run_into_each_other() {
        // Room for all; the last moves back from the end.
        assert_eq!(
            labels(&[(0.0, 30.0), (100.0, 30.0), (345.0, 28.0)], WIDTH),
            [Some(0.0), Some(100.0), Some(325.0)]
        );
        // The older of two too close is left out, the one before it stays.
        assert_eq!(
            labels(&[(0.0, 30.0), (300.0, 30.0), (320.0, 28.0)], WIDTH),
            [Some(0.0), None, Some(320.0)]
        );
        // A day whose first tick is past the row's start is named there,
        // until the next day's name reaches it.
        assert_eq!(
            labels(&[(-90.0, 30.0), (-40.0, 30.0), (100.0, 28.0)], WIDTH),
            [Some(-90.0), Some(0.0), Some(100.0)]
        );
        assert_eq!(
            labels(&[(-40.0, 30.0), (20.0, 28.0)], WIDTH),
            [None, Some(20.0)]
        );
    }

    #[test]
    fn the_paper_shows_the_nearest_version_that_is_ready() {
        let ready = |on: &[usize]| (0..10).map(|i| on.contains(&i)).collect::<Vec<_>>();
        assert_eq!(nearest(&ready(&[]), 4, None), None);
        assert_eq!(nearest(&ready(&[9]), 4, None), Some(9));
        // The one before stays until something nearer is there.
        assert_eq!(nearest(&ready(&[2, 9]), 4, Some(2)), Some(2));
        assert_eq!(nearest(&ready(&[2, 6]), 4, Some(6)), Some(6));
        assert_eq!(nearest(&ready(&[2, 5]), 4, Some(2)), Some(5));
        assert_eq!(nearest(&ready(&[2, 4, 5]), 4, Some(5)), Some(4));
    }

    #[test]
    fn the_chosen_version_is_read_first_then_its_neighbours() {
        assert_eq!(wanted(10, 4, 2).collect::<Vec<_>>(), [4, 3, 5, 2, 6]);
        assert_eq!(wanted(3, 2, 5).collect::<Vec<_>>(), [2, 1, 0]);
        assert_eq!(wanted(0, 0, 5).count(), 0);
    }
}
