//! A queue from the activity's Java threads to the main loop.
//!
//! The natives run on the Java UI thread. They post a message and wake the
//! main loop, which takes the messages in the order they were posted and
//! applies them there. The queue is the only state that the two threads share.

use android_activity::AndroidAppWaker;
use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard, PoisonError},
};

/// Messages posted from other threads, waiting for the main loop.
pub(super) struct Mailbox<T> {
    messages: Mutex<VecDeque<T>>,
    /// Wakes the main loop's event poll when a message is posted.
    waker: Mutex<Option<AndroidAppWaker>>,
}

impl<T> Mailbox<T> {
    pub(super) const fn new() -> Self {
        Self {
            messages: Mutex::new(VecDeque::new()),
            waker: Mutex::new(None),
        }
    }

    /// Sets the waker that [`Self::post`] uses. The main loop sets it once the
    /// callers that post are registered.
    pub(super) fn set_waker(&self, waker: AndroidAppWaker) {
        *lock(&self.waker) = Some(waker);
    }

    /// Queues `message` and wakes the main loop. Any thread may call it.
    pub(super) fn post(&self, message: T) {
        lock(&self.messages).push_back(message);
        if let Some(waker) = lock(&self.waker).as_ref() {
            waker.wake();
        }
    }

    /// Takes every queued message, the oldest first. Only the main loop calls it.
    pub(super) fn take_all(&self) -> VecDeque<T> {
        std::mem::take(&mut *lock(&self.messages))
    }
}

/// Locks `mutex`. A thread that panicked while it held the lock leaves a queue
/// that is still usable, so the poison is ignored.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_taken_in_the_order_they_were_posted() {
        let mailbox = Mailbox::new();
        mailbox.post(1);
        mailbox.post(2);
        mailbox.post(3);
        assert_eq!(
            mailbox.take_all().into_iter().collect::<Vec<_>>(),
            [1, 2, 3]
        );
    }

    #[test]
    fn taking_empties_the_mailbox() {
        let mailbox = Mailbox::new();
        mailbox.post("first");
        assert_eq!(mailbox.take_all().len(), 1);
        assert!(mailbox.take_all().is_empty());
        mailbox.post("second");
        assert_eq!(
            mailbox.take_all().into_iter().collect::<Vec<_>>(),
            ["second"]
        );
    }

    #[test]
    fn an_empty_mailbox_takes_nothing() {
        let mailbox: Mailbox<u32> = Mailbox::new();
        assert!(mailbox.take_all().is_empty());
    }
}
