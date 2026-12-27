//! A row of pills on its way sideways, to where the one just chosen shows
//! (the author, 2026-12-27: 「移动端药丸选中之后，横向Overflow的自动位置调节
//! 也需要补一点过渡」). It takes as long as a pill takes to open, on the same
//! curve, and gives way to a hand that scrolls the row meanwhile.

use std::time::Instant;

use gpui::{ScrollHandle, point, px};

use crate::{anim, tokens::motion};

/// Further than this from where it was put, a hand has moved the row.
const MOVED: f32 = 1.0;

#[derive(Default)]
pub struct RowGlide(Option<Way>);

struct Way {
    from: f32,
    to: f32,
    start: Instant,
    last: f32,
}

impl RowGlide {
    /// Sets off from where the row is for `to`.
    pub fn go(&mut self, scroll: &ScrollHandle, to: f32) {
        let from = f32::from(scroll.offset().x);
        self.0 = Some(Way {
            from,
            to,
            start: anim::now(),
            last: from,
        });
    }

    /// Where it is going is somewhere else now: the pills grow on the way.
    pub fn aim(&mut self, to: f32) {
        if let Some(way) = &mut self.0 {
            way.to = to;
        }
    }

    pub fn stop(&mut self) {
        self.0 = None;
    }

    /// Whether the row is on its way.
    pub fn going(&self) -> bool {
        self.0.is_some()
    }

    /// One frame on, in a row that scrolls `most` at most; whether there are
    /// more to come. Asked before the row is drawn.
    pub fn step(&mut self, scroll: &ScrollHandle, most: f32) -> bool {
        let Some(way) = &mut self.0 else {
            return false;
        };
        let offset = scroll.offset();
        if (f32::from(offset.x) - way.last).abs() > MOVED {
            self.0 = None;
            return false;
        }
        let gone = anim::now().saturating_duration_since(way.start);
        let t = (gone.as_secs_f32() / motion::DOCK_PILL.duration.as_secs_f32()).min(1.0);
        let along = way.from + (way.to - way.from) * motion::DOCK_PILL.easing.at(t);
        way.last = along.clamp(-most.max(0.0), 0.0);
        scroll.set_offset(point(px(way.last), offset.y));
        if t >= 1.0 {
            self.0 = None;
        }
        t < 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn it_goes_all_the_way_unless_a_hand_takes_the_row() {
        let start = Instant::now();
        let at = |ms: u64| anim::freeze(Some(start + Duration::from_millis(ms)));
        let scroll = ScrollHandle::new();
        let x = || f32::from(scroll.offset().x);
        let mut glide = RowGlide::default();
        at(0);
        glide.go(&scroll, -200.0);
        assert!(glide.step(&scroll, 500.0));
        assert_eq!(x(), 0.0, "from where it was");
        at(100);
        assert!(glide.step(&scroll, 500.0));
        let part = x();
        assert!(part < -20.0 && part > -200.0, "{part}");
        // The pills grew.
        glide.aim(-240.0);
        at(400);
        assert!(!glide.step(&scroll, 500.0));
        assert_eq!(x(), -240.0);
        // A hand scrolls it on.
        glide.go(&scroll, 0.0);
        at(450);
        glide.step(&scroll, 500.0);
        scroll.set_offset(point(px(-300.0), px(0.0)));
        at(500);
        assert!(!glide.step(&scroll, 500.0) && !glide.going());
        assert_eq!(x(), -300.0);
        anim::freeze(None);
    }
}
