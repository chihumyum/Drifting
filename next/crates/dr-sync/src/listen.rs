//! Hears of other devices' changes as they are committed: one request to the
//! docs channel that the service holds open, on a thread of its own, while
//! the App is in front and signed in.
//!
//! It only listens. News wake the runtime, whose cycle reads and applies
//! them; the request is given up at once when the App quits, signs out or
//! goes to the background.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::backoff::Backoff;
use crate::client::{CancelToken, SyncHttpClient};
use crate::engine::ListenFrom;
use crate::protocol::{Channel, MAX_WAIT_SECONDS, SyncError};

/// How long news may stay unread before they are announced once more.
const UNREAD: Duration = Duration::from_secs(10);

/// Whose news to listen for.
#[derive(Clone)]
pub(crate) struct Line {
    pub client: SyncHttpClient,
    pub token: String,
    pub from: ListenFrom,
}

#[derive(Default)]
struct State {
    line: Option<Line>,
    /// A cycle is running: news may be its own uploads.
    busy: bool,
    /// Counts the changes of `line` and `busy`.
    changes: u64,
    shutdown: bool,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    cancel: CancelToken,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits for a change after `seen`, at most `limit`.
    fn wait(&self, seen: u64, limit: Duration) {
        let _ = self
            .changed
            .wait_timeout_while(self.state(), limit, |s| s.changes == seen && !s.shutdown)
            .unwrap_or_else(|e| e.into_inner());
    }
}

pub(crate) struct Listener {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    /// `news` is called on the listening thread.
    pub fn start(news: impl Fn() + Send + 'static, backoff: Backoff) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
            cancel: CancelToken::default(),
        });
        let listening = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("dr-sync:listen".into())
            .spawn(move || listen(&listening, &news, backoff))
            .map_err(|e| log::warn!("sync: news arrive by polling only: {e}"))
            .ok();
        Self { shared, thread }
    }

    /// Listen on `line` from now on, or not at all. A held request goes on
    /// when only the cursor moved: it still hears whatever is newer. The
    /// same line once more is no change: the news it told of are still
    /// unread, and asking for them again brings nothing.
    pub fn set_line(&self, line: Option<Line>) {
        let mut state = self.shared.state();
        if let (Some(old), Some(new)) = (&state.line, &line)
            && old.token == new.token
            && old.from == new.from
            && old.client.base_url() == new.client.base_url()
        {
            return;
        }
        let same_account = match (&state.line, &line) {
            (Some(old), Some(new)) => {
                old.token == new.token
                    && old.from.stream == new.from.stream
                    && old.client.base_url() == new.client.base_url()
            }
            (None, None) => return,
            _ => false,
        };
        if !same_account {
            self.shared.cancel.cancel();
        }
        state.line = line.map(|line| Line {
            client: line.client.with_cancel(self.shared.cancel.clone()),
            ..line
        });
        state.changes += 1;
        self.shared.changed.notify_all();
    }

    pub fn set_busy(&self, busy: bool) {
        let mut state = self.shared.state();
        state.busy = busy;
        state.changes += 1;
        self.shared.changed.notify_all();
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        {
            let mut state = self.shared.state();
            state.shutdown = true;
            self.shared.cancel.cancel();
        }
        self.shared.changed.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn listen(shared: &Shared, news: &dyn Fn(), mut backoff: Backoff) {
    loop {
        let line = {
            let mut state = shared.state();
            loop {
                if state.shutdown {
                    return;
                }
                if let Some(line) = &state.line
                    && !state.busy
                {
                    shared.cancel.reset();
                    break line.clone();
                }
                state = shared
                    .changed
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner());
            }
        };
        let heard = line.client.changes(
            &line.token,
            Channel::Docs,
            Some(&line.from.cursor),
            1,
            MAX_WAIT_SECONDS,
        );
        match heard {
            Ok(page) => {
                backoff.reset();
                if page.records.is_empty() && page.wanted.is_empty() {
                    continue;
                }
                let (seen, own) = {
                    let state = shared
                        .changed
                        .wait_while(shared.state(), |s| s.busy && !s.shutdown)
                        .unwrap_or_else(|e| e.into_inner());
                    let moved = state.line.as_ref().is_none_or(|now| now.from != line.from);
                    (state.changes, moved)
                };
                if !own {
                    news();
                    shared.wait(seen, UNREAD);
                }
            }
            Err(SyncError::Cancelled) => {}
            Err(e) => {
                let seen = shared.state().changes;
                // The next cycle meets the same and says so; nothing is
                // worth asking again before the account changes.
                if e.is_unauthorized() || e.stops_sync() || is_restored(&e) {
                    news();
                    shared.wait(seen, Duration::from_secs(10 * 60));
                } else {
                    shared.wait(seen, backoff.next(e.retry_after()));
                }
            }
        }
    }
}

fn is_restored(e: &SyncError) -> bool {
    matches!(e, SyncError::StreamRestored { .. })
}
