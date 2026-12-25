//! Where the phone's paper stands, and where a finger sends it: plain rules
//! with no window in them (the prototype's `logic.js`, which the author
//! approved on 2026-12-25).
//!
//! Nothing is over the paper, or one thing is: the left panel, the right
//! panel or the timeline from the foot, each at its half or filled.

use super::super::sidebar::Side;

/// How much of the paper stays in the window beside an open side panel.
pub const STRIP: f32 = 52.0;
/// How far a finger goes before a pan has a direction.
pub const SLOP: f32 = 9.0;
/// A pan this far opens or shuts a panel.
const TURN: f32 = 56.0;
/// A pan this far fills a panel that is open, or takes it back to its half.
pub const NUDGE: f32 = 30.0;
/// A pan this far over the pills goes to the paper beside.
const NEXT_PAPER: f32 = 34.0;
/// The paper's share of the window over the timeline's half.
pub const PAPER_SHARE: f32 = 0.46;

/// What lies over (or beside) the paper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stand {
    /// The paper alone.
    Paper,
    /// A side panel, the paper pushed aside but for [`STRIP`].
    Side(Side),
    /// A side panel over the whole window.
    SideFull(Side),
    /// The timeline from the foot, the paper above it.
    Foot,
    /// The timeline over the whole window.
    FootFull,
}

fn sign(side: Side) -> f32 {
    match side {
        Side::Left => 1.0,
        Side::Right => -1.0,
    }
}

impl Stand {
    pub fn side(self) -> Option<Side> {
        match self {
            Stand::Side(side) | Stand::SideFull(side) => Some(side),
            _ => None,
        }
    }

    /// How far right of its place the paper rests in a window `w` wide.
    pub fn paper_x(self, w: f32) -> f32 {
        match self {
            Stand::Side(side) => sign(side) * (w - STRIP),
            Stand::SideFull(side) => sign(side) * w,
            _ => 0.0,
        }
    }

    /// Where the timeline's top rests, as a share of the window's height.
    pub fn foot_top(self) -> f32 {
        match self {
            Stand::Foot => PAPER_SHARE,
            Stand::FootFull => 0.0,
            _ => 1.0,
        }
    }

    /// Where the paper is while a finger has moved `dx` sideways. `fills`:
    /// whether the open panel can fill.
    pub fn follow_x(self, dx: f32, w: f32, fills: bool) -> f32 {
        let half = w - STRIP;
        match self {
            Stand::Paper => dx.clamp(-half, half),
            Stand::Side(side) => {
                let s = sign(side);
                s * (half + (dx * s).clamp(-half, if fills { STRIP } else { 0.0 }))
            }
            Stand::SideFull(side) => {
                let s = sign(side);
                s * (w + (dx * s).clamp(-STRIP, 0.0))
            }
            _ => 0.0,
        }
    }

    /// Where a sideways pan of `dx` leaves things.
    pub fn after_x(self, dx: f32, fills: bool) -> Stand {
        match self {
            Stand::Paper if dx > TURN => Stand::Side(Side::Left),
            Stand::Paper if dx < -TURN => Stand::Side(Side::Right),
            Stand::Side(side) => {
                let d = dx * sign(side);
                if d < -TURN {
                    Stand::Paper
                } else if d > NUDGE && fills {
                    Stand::SideFull(side)
                } else {
                    self
                }
            }
            Stand::SideFull(side) if dx * sign(side) < -NUDGE => Stand::Side(side),
            _ => self,
        }
    }

    /// Where the timeline's top is while a finger that began at the foot has
    /// moved `dy` down, as a share of a window `h` high.
    pub fn follow_y(self, dy: f32, h: f32) -> f32 {
        let d = dy / h.max(1.0);
        match self {
            Stand::Paper => (1.0 + d).clamp(PAPER_SHARE, 1.0),
            Stand::Foot => (PAPER_SHARE + d).clamp(0.0, 1.0),
            Stand::FootFull => d.clamp(0.0, PAPER_SHARE),
            _ => 1.0,
        }
    }

    /// Where a pan of `dy` begun at the foot leaves things: up opens the
    /// timeline, then fills what is open; down goes back the same way.
    pub fn after_y(self, dy: f32, fills: bool) -> Stand {
        if dy < -NUDGE {
            match self {
                Stand::Paper => Stand::Foot,
                Stand::Foot => Stand::FootFull,
                Stand::Side(side) if fills => Stand::SideFull(side),
                _ => self,
            }
        } else if dy > NUDGE {
            match self {
                Stand::FootFull => Stand::Foot,
                Stand::SideFull(side) => Stand::Side(side),
                _ => Stand::Paper,
            }
        } else {
            self
        }
    }
}

/// Which paper a pan of `dx` over the pills goes to, from the one at `at` of
/// `papers`.
pub fn paper_beside(at: usize, papers: usize, dx: f32) -> Option<usize> {
    if dx < -NEXT_PAPER {
        Some(at + 1).filter(|i| *i < papers)
    } else if dx > NEXT_PAPER {
        at.checked_sub(1)
    } else {
        None
    }
}

/// The pills the foot row has room for beside the front paper's: `room` of
/// them, the nearest first, an even number at each side while there are.
pub fn pills_shown(at: usize, papers: usize, room: usize) -> std::ops::Range<usize> {
    if papers == 0 {
        return 0..0;
    }
    let shown = (room + 1).min(papers);
    let start = at.saturating_sub(room.div_ceil(2)).min(papers - shown);
    start..start + shown
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f32 = 393.0;
    const L: Stand = Stand::Side(Side::Left);
    const R: Stand = Stand::Side(Side::Right);
    const LF: Stand = Stand::SideFull(Side::Left);
    const RF: Stand = Stand::SideFull(Side::Right);

    #[test]
    fn a_sideways_pan_opens_fills_and_shuts_a_panel_step_by_step() {
        assert_eq!(Stand::Paper.after_x(57.0, true), L);
        assert_eq!(Stand::Paper.after_x(-57.0, true), R);
        assert_eq!(Stand::Paper.after_x(40.0, true), Stand::Paper);
        assert_eq!(L.after_x(31.0, true), LF);
        assert_eq!(L.after_x(-57.0, true), Stand::Paper);
        // One pan never takes a filled panel past its half.
        assert_eq!(LF.after_x(-300.0, true), L);
        assert_eq!(R.after_x(-31.0, true), RF);
        assert_eq!(R.after_x(57.0, true), Stand::Paper);
        assert_eq!(RF.after_x(300.0, true), R);
        // A page's own columns never fill.
        assert_eq!(R.after_x(-200.0, false), R);
    }

    #[test]
    fn the_paper_follows_the_finger_and_keeps_a_strip_in_the_window() {
        assert_eq!(Stand::Paper.follow_x(100.0, W, true), 100.0);
        assert_eq!(Stand::Paper.follow_x(900.0, W, true), W - STRIP);
        assert_eq!(Stand::Paper.follow_x(-900.0, W, true), STRIP - W);
        assert_eq!(L.follow_x(0.0, W, true), L.paper_x(W));
        assert_eq!(L.follow_x(20.0, W, true), W - STRIP + 20.0);
        assert_eq!(L.follow_x(90.0, W, true), W);
        assert_eq!(L.follow_x(90.0, W, false), W - STRIP);
        assert_eq!(R.follow_x(-90.0, W, true), -W);
        assert_eq!(R.follow_x(1000.0, W, true), 0.0);
        assert_eq!(LF.follow_x(-900.0, W, true), W - STRIP);
        assert_eq!(RF.follow_x(-20.0, W, true), -W);
    }

    #[test]
    fn a_pan_from_the_foot_lifts_the_timeline_or_fills_what_is_open() {
        assert_eq!(Stand::Paper.after_y(-31.0, true), Stand::Foot);
        assert_eq!(Stand::Foot.after_y(-31.0, true), Stand::FootFull);
        assert_eq!(Stand::FootFull.after_y(31.0, true), Stand::Foot);
        assert_eq!(Stand::Foot.after_y(31.0, true), Stand::Paper);
        assert_eq!(L.after_y(-31.0, true), LF);
        assert_eq!(R.after_y(-31.0, false), R);
        assert_eq!(RF.after_y(31.0, true), R);
        assert_eq!(R.after_y(31.0, true), Stand::Paper);
        assert_eq!(Stand::Paper.after_y(12.0, true), Stand::Paper);
        assert_eq!(Stand::Paper.follow_y(-85.0, 850.0), 0.9);
        assert_eq!(Stand::Foot.follow_y(0.0, 850.0), PAPER_SHARE);
        assert_eq!(Stand::FootFull.follow_y(-90.0, 850.0), 0.0);
    }

    #[test]
    fn a_pan_over_the_pills_goes_one_paper_along() {
        assert_eq!(paper_beside(1, 3, -35.0), Some(2));
        assert_eq!(paper_beside(1, 3, 35.0), Some(0));
        assert_eq!(paper_beside(2, 3, -35.0), None);
        assert_eq!(paper_beside(0, 3, 35.0), None);
        assert_eq!(paper_beside(1, 3, 20.0), None);
    }

    #[test]
    fn the_front_paper_keeps_its_neighbours_beside_it() {
        assert_eq!(pills_shown(0, 1, 2), 0..1);
        assert_eq!(pills_shown(0, 5, 2), 0..3);
        assert_eq!(pills_shown(2, 5, 2), 1..4);
        assert_eq!(pills_shown(4, 5, 2), 2..5);
        assert_eq!(pills_shown(1, 5, 0), 1..2);
        assert_eq!(pills_shown(0, 0, 2), 0..0);
    }
}
