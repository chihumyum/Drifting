//! The dispatcher's queue of tasks. Not upstream's: there it is GPUI's own
//! `queue`, which GPUI 0.3.0 leaves out of a build for Android.
//!
//! Tasks of one priority come out in the order they went in. Between the
//! priorities the turns are shared 6 to 3 to 1, which are GPUI's weights
//! ([`Priority::weight`]), so that none of them waits for ever.

use std::collections::VecDeque;

use gpui::Priority;
use parking_lot::{Condvar, Mutex};

/// Whose turn it is, of high (0), medium (1) and low (2). When there is none
/// of that priority the turn is the highest one's that is there.
const TURNS: [usize; 10] = [0, 1, 0, 0, 1, 0, 2, 0, 1, 0];

pub(crate) struct Queue<T> {
    waiting: Mutex<Waiting<T>>,
    came: Condvar,
}

struct Waiting<T> {
    lanes: [VecDeque<T>; 3],
    turn: usize,
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self {
            waiting: Mutex::new(Waiting {
                lanes: [VecDeque::new(), VecDeque::new(), VecDeque::new()],
                turn: 0,
            }),
            came: Condvar::new(),
        }
    }
}

impl<T> Queue<T> {
    pub(crate) fn push(&self, priority: Priority, item: T) {
        let lane = match priority {
            // GPUI gives a realtime task a thread of its own; none comes here.
            Priority::RealtimeAudio | Priority::High => 0,
            Priority::Medium => 1,
            Priority::Low => 2,
        };
        self.waiting.lock().lanes[lane].push_back(item);
        self.came.notify_one();
    }

    /// The next one; waits for it when there is none.
    pub(crate) fn pop(&self) -> T {
        let mut waiting = self.waiting.lock();
        loop {
            if let Some(item) = waiting.next() {
                return item;
            }
            self.came.wait(&mut waiting);
        }
    }

    /// All there are now, in the order [`Self::pop`] gives them.
    pub(crate) fn take_all(&self) -> Vec<T> {
        let mut waiting = self.waiting.lock();
        std::iter::from_fn(|| waiting.next()).collect()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.waiting.lock().lanes.iter().all(VecDeque::is_empty)
    }
}

impl<T> Waiting<T> {
    fn next(&mut self) -> Option<T> {
        let own = TURNS[self.turn];
        let lane = Some(own)
            .filter(|lane| !self.lanes[*lane].is_empty())
            .or_else(|| self.lanes.iter().position(|lane| !lane.is_empty()))?;
        self.turn = (self.turn + 1) % TURNS.len();
        self.lanes[lane].pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_priority_comes_out_in_the_order_it_went_in() {
        let queue = Queue::default();
        for n in 0..25 {
            queue.push(Priority::Medium, n);
        }
        assert_eq!(queue.take_all(), (0..25).collect::<Vec<_>>());
        assert!(queue.is_empty());
    }

    #[test]
    fn the_turns_are_gpuis_weights() {
        for (lane, priority) in [Priority::High, Priority::Medium, Priority::Low]
            .into_iter()
            .enumerate()
        {
            let turns = TURNS.iter().filter(|turn| **turn == lane).count();
            assert_eq!(turns as u32 * 10, priority.weight());
        }
    }

    #[test]
    fn a_low_one_gets_its_turn_among_many_high_ones() {
        let queue = Queue::default();
        for _ in 0..100 {
            queue.push(Priority::High, "high");
        }
        queue.push(Priority::Low, "low");
        let at = queue.take_all().iter().position(|item| *item == "low");
        assert!(at.is_some_and(|at| at < TURNS.len()), "{at:?}");
    }

    #[test]
    fn a_waiting_thread_gets_what_comes() {
        let queue = std::sync::Arc::new(Queue::default());
        let waiting = {
            let queue = queue.clone();
            std::thread::spawn(move || queue.pop())
        };
        queue.push(Priority::Low, 7);
        assert_eq!(waiting.join().unwrap(), 7);
    }
}
