//! How often the window is asked for a frame.
//!
//! GPUI's window says nothing when it has something to draw; it is asked at
//! every vsync. A page nobody touches would so wake the processor 60 to 120
//! times a second to be told there is nothing. After [`QUIET_FRAMES`] such
//! answers it is asked every [`QUIET_WAIT`] instead, until anything else wakes
//! the main loop: a touch, a key, a timer, a task. What GPUI has to draw comes
//! of one of these, so the next frame is as soon as it was.

use std::cell::Cell;
use std::time::Duration;

/// Answers of "nothing" in a row before the window counts as quiet.
const QUIET_FRAMES: u32 = 8;
/// Slow enough to cost nothing, soon enough that what is asked for from
/// within a frame (GPUI's `on_next_frame`) still comes.
pub const QUIET_WAIT: Duration = Duration::from_millis(100);

/// A frame callback that is posted and has not fired.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Posted {
    #[default]
    No,
    /// After [`QUIET_WAIT`].
    Later,
    /// For the next vsync.
    Next,
}

#[derive(Debug, Default)]
pub struct Pace {
    posted: Cell<Posted>,
    /// Frames in a row that drew nothing.
    quiet: Cell<u32>,
}

impl Pace {
    /// A posted callback has fired.
    pub fn fired(&self) {
        self.posted.set(Posted::No);
    }

    /// The window was asked for a frame, and drew one or not.
    pub fn asked(&self, drew: bool) {
        self.quiet.set(if drew {
            0
        } else {
            self.quiet.get().saturating_add(1)
        });
    }

    /// Something other than a frame callback woke the loop.
    pub fn woken(&self) {
        self.quiet.set(0);
    }

    /// The callback to post now, if one is wanted that is not posted: after
    /// how long. One that was to fire later stays posted beside the sooner
    /// one, and only asks once more.
    pub fn post(&self) -> Option<Duration> {
        let wanted = if self.quiet.get() < QUIET_FRAMES {
            Posted::Next
        } else {
            Posted::Later
        };
        if self.posted.get() == Posted::Next || self.posted.get() == wanted {
            return None;
        }
        self.posted.set(wanted);
        Some(if wanted == Posted::Next {
            Duration::ZERO
        } else {
            QUIET_WAIT
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One vsync: the callback fires, the window answers, the next is posted.
    fn frame(pace: &Pace, drew: bool) -> Option<Duration> {
        pace.fired();
        pace.asked(drew);
        pace.post()
    }

    #[test]
    fn a_window_that_draws_is_asked_at_every_vsync() {
        let pace = Pace::default();
        assert_eq!(pace.post(), Some(Duration::ZERO));
        assert_eq!(pace.post(), None);
        for _ in 0..100 {
            assert_eq!(frame(&pace, true), Some(Duration::ZERO));
        }
    }

    #[test]
    fn a_quiet_window_is_asked_less_often() {
        let pace = Pace::default();
        for _ in 1..QUIET_FRAMES {
            assert_eq!(frame(&pace, false), Some(Duration::ZERO));
        }
        assert_eq!(frame(&pace, false), Some(QUIET_WAIT));
        assert_eq!(frame(&pace, false), Some(QUIET_WAIT));
        // What it draws then brings the pace back.
        assert_eq!(frame(&pace, true), Some(Duration::ZERO));
    }

    #[test]
    fn a_touch_or_a_task_brings_the_next_vsync_at_once() {
        let pace = Pace::default();
        while frame(&pace, false) != Some(QUIET_WAIT) {}
        pace.woken();
        assert_eq!(pace.post(), Some(Duration::ZERO));
        pace.woken();
        assert_eq!(pace.post(), None);
    }
}
