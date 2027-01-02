//! Sync status state machine (`docs/hosted-sync/sync-status.md`).
//!
//! Computes the paper-corner state, typing-settle visibility, action buttons
//! and notification-bell problems without depending on GPUI.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A round that is not known to carry anything (the look every half minute)
/// must run for 3 seconds before the breathing cloud appears on the paper
/// corner. One that carries something shows it at once
/// ([`SyncHealthTracker::carries`]).
pub const SYNC_MARK_SHOW_AFTER_MS: u64 = 3_000;

/// A round that carries something shows the cloud for at least this long
/// (2026-12-30: an edit goes up in well under a second, so with the 3 seconds
/// above alone the author never saw the cloud).
pub const SYNC_MARK_LEAST_MS: u64 = 3_000;

/// Once shown, the breathing cloud lingers for 1.5 seconds after work finishes,
/// and gaps shorter than 1.5 seconds continue the same busy run.
pub const SYNC_MARK_LINGER_MS: u64 = 1_500;

/// Typing in the editor fades out the `Syncing` cloud; it returns 2 seconds
/// after the last keystroke if sync is still busy.
pub const SYNC_MARK_TYPING_SETTLE_MS: u64 = 2_000;

/// Silent automatic retries stay invisible until failing for 30 seconds, when
/// the slow-blinking `Retrying` cloud appears.
pub const SYNC_RETRY_SHOW_AFTER_MS: u64 = 30_000;

/// Consecutive failed cycles before escalating from `Retrying` to
/// `SyncProblem::Failing`.
pub const SYNC_FAILING_CYCLES: u32 = 3;

/// Continuous failing duration (5 minutes) before escalating to
/// `SyncProblem::Failing`.
pub const SYNC_FAILING_FOR_MS: u64 = 5 * 60_000;

/// Severe sync problems that show the danger `!` seal on the paper corner and
/// pin a notice in the notification bell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncProblem {
    /// Hosted sync failed to initialize on startup.
    NotStarted,
    /// Session token expired or was revoked (`401`); user must sign in again.
    Reauth,
    /// Cloud storage reached the soft/hard quota (`413 QUOTA_EXCEEDED`).
    Quota,
    /// Sync failed for >= 3 consecutive cycles or >= 5 minutes.
    Failing,
}

/// State of the lower-left paper corner sync mark.
///
/// When synced, or in a local library, the corner state is `None` (nothing is
/// rendered).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "problem", rename_all = "snake_case")]
pub enum SyncCornerState {
    /// Actively uploading or downloading for at least 3 seconds (or within the
    /// 1.5-second completion linger window).
    Syncing,
    /// Retrying in the background for >= 30 seconds (before escalating to
    /// [`SyncProblem::Failing`]).
    Retrying,
    /// Network is offline while Hosted Sync is enabled.
    Offline,
    /// The author paused sync: nothing goes up or comes down until they go on.
    Paused,
    /// A severe problem requiring attention (`!`).
    Problem(SyncProblem),
}

/// Visual treatment of the paper-corner mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncStatusVisual {
    /// Nothing is rendered.
    Hidden,
    /// Whole cloud icon breathes (`Syncing`, upload and download alike).
    BreathingCloud,
    /// Cloud icon blinks slowly (`Retrying`).
    BlinkingCloud,
    /// Loose-sand cloud (`Offline`).
    LooseSandCloud,
    /// A cloud that does not move (`Paused`).
    StillCloud,
    /// Danger-colored `!` seal (`Problem`).
    DangerExclamation,
}

/// Action buttons offered in the hover card and notification bell entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncStatusAction {
    Retry,
    SignIn,
    OpenSettings,
}

/// Return the hover-card / bell actions for a given [`SyncCornerState`].
pub fn sync_status_actions_for(state: SyncCornerState) -> Vec<SyncStatusAction> {
    match state {
        SyncCornerState::Syncing | SyncCornerState::Paused => Vec::new(),
        SyncCornerState::Problem(SyncProblem::Reauth) => vec![SyncStatusAction::SignIn],
        SyncCornerState::Problem(SyncProblem::Quota) => {
            vec![SyncStatusAction::OpenSettings, SyncStatusAction::Retry]
        }
        SyncCornerState::Problem(SyncProblem::NotStarted | SyncProblem::Failing)
        | SyncCornerState::Retrying
        | SyncCornerState::Offline => vec![SyncStatusAction::Retry],
    }
}

/// Per-book sync status snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncBookHealthSnapshot {
    pub busy: bool,
    pub busy_since_ms: Option<u64>,
    pub busy_until_ms: Option<u64>,
    pub failing_since_ms: Option<u64>,
    pub consecutive_failed_cycles: u32,
    pub last_error: Option<String>,
    pub problem: Option<SyncProblem>,
}

/// Snapshot of library-wide and per-book sync health.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncHealthSnapshot {
    pub hosted_enabled: bool,
    pub paused: bool,
    pub offline: bool,
    pub init_failed: bool,
    pub reauth_required: bool,
    pub quota_exceeded: bool,
    /// Sync has ended for good until the App or the account changes: the App
    /// is too old for the service, or an operator reset the account.
    #[serde(default)]
    pub stopped: bool,
    pub library_busy: bool,
    pub library_busy_since_ms: Option<u64>,
    pub library_busy_until_ms: Option<u64>,
    /// When the round under way, or just done, was found to carry something
    /// up or down.
    #[serde(default)]
    pub library_carrying_since_ms: Option<u64>,
    pub library_failing_since_ms: Option<u64>,
    pub library_failed_cycles: u32,
    pub last_error: Option<String>,
    /// The kind of the last failure ([`SyncError::code`]); set and cleared
    /// with `last_error`, which is text and never leaves the device.
    ///
    /// [`SyncError::code`]: crate::protocol::SyncError::code
    #[serde(default)]
    pub last_error_code: Option<String>,
    pub books: BTreeMap<String, SyncBookHealthSnapshot>,
}

impl SyncHealthSnapshot {
    /// The service answers again: what failed for want of a network says
    /// nothing against it, and is not counted on.
    pub(crate) fn reached(&mut self) {
        if std::mem::take(&mut self.offline) {
            self.library_failing_since_ms = None;
            self.library_failed_cycles = 0;
        }
    }
}

pub(crate) fn failing_escalated(
    consecutive_failed_cycles: u32,
    failing_since_ms: Option<u64>,
    now_ms: u64,
) -> bool {
    if consecutive_failed_cycles >= SYNC_FAILING_CYCLES {
        return true;
    }
    if let Some(since) = failing_since_ms
        && now_ms.saturating_sub(since) >= SYNC_FAILING_FOR_MS
    {
        return true;
    }
    false
}

fn retrying_visible(
    consecutive_failed_cycles: u32,
    failing_since_ms: Option<u64>,
    now_ms: u64,
) -> bool {
    if consecutive_failed_cycles == 0 {
        return false;
    }
    let Some(since) = failing_since_ms else {
        return false;
    };
    let elapsed = now_ms.saturating_sub(since);
    elapsed >= SYNC_RETRY_SHOW_AFTER_MS
        && !failing_escalated(consecutive_failed_cycles, failing_since_ms, now_ms)
}

fn busy_visible(
    busy: bool,
    busy_since_ms: Option<u64>,
    busy_until_ms: Option<u64>,
    carrying: bool,
    now_ms: u64,
) -> bool {
    let Some(since) = busy_since_ms else {
        return false;
    };
    if busy {
        carrying || now_ms.saturating_sub(since) >= SYNC_MARK_SHOW_AFTER_MS
    } else if let Some(until) = busy_until_ms {
        now_ms < until
    } else {
        false
    }
}

/// Everything wrong with the library as a whole, the most pressing first. An
/// expired session does not hide a full quota.
fn library_level_problems(snapshot: &SyncHealthSnapshot, now_ms: u64) -> Vec<SyncProblem> {
    if !snapshot.hosted_enabled || snapshot.paused {
        return Vec::new();
    }
    let failing = !snapshot.offline
        && failing_escalated(
            snapshot.library_failed_cycles,
            snapshot.library_failing_since_ms,
            now_ms,
        );
    [
        (
            snapshot.init_failed || snapshot.stopped,
            SyncProblem::NotStarted,
        ),
        (snapshot.reauth_required, SyncProblem::Reauth),
        (snapshot.quota_exceeded, SyncProblem::Quota),
        (failing, SyncProblem::Failing),
    ]
    .into_iter()
    .filter_map(|(there, problem)| there.then_some(problem))
    .collect()
}

fn library_level_problem(snapshot: &SyncHealthSnapshot, now_ms: u64) -> Option<SyncProblem> {
    library_level_problems(snapshot, now_ms).first().copied()
}

/// Compute the corner state for `book_id` at `now_ms`.
///
/// Precedence: `Paused` > `Problem` > `Offline` > `Retrying` > `Syncing` >
/// `None`.
pub fn sync_corner_for(
    snapshot: &SyncHealthSnapshot,
    book_id: Option<&str>,
    now_ms: u64,
) -> Option<SyncCornerState> {
    if !snapshot.hosted_enabled {
        return None;
    }
    if snapshot.paused {
        return Some(SyncCornerState::Paused);
    }
    if let Some(problem) = library_level_problem(snapshot, now_ms) {
        return Some(SyncCornerState::Problem(problem));
    }
    let book = book_id.and_then(|id| snapshot.books.get(id));
    if let Some(b) = book {
        if let Some(problem) = b.problem {
            return Some(SyncCornerState::Problem(problem));
        }
        if !snapshot.offline
            && failing_escalated(b.consecutive_failed_cycles, b.failing_since_ms, now_ms)
        {
            return Some(SyncCornerState::Problem(SyncProblem::Failing));
        }
    }
    if snapshot.offline {
        return Some(SyncCornerState::Offline);
    }
    if retrying_visible(
        snapshot.library_failed_cycles,
        snapshot.library_failing_since_ms,
        now_ms,
    ) || book
        .is_some_and(|b| retrying_visible(b.consecutive_failed_cycles, b.failing_since_ms, now_ms))
    {
        return Some(SyncCornerState::Retrying);
    }
    if busy_visible(
        snapshot.library_busy,
        snapshot.library_busy_since_ms,
        snapshot.library_busy_until_ms,
        snapshot.library_carrying_since_ms.is_some(),
        now_ms,
    ) || book
        .is_some_and(|b| busy_visible(b.busy, b.busy_since_ms, b.busy_until_ms, false, now_ms))
    {
        return Some(SyncCornerState::Syncing);
    }
    None
}

/// Compute the library-wide corner state (used when no single book is focused).
pub fn sync_library_corner_for(
    snapshot: &SyncHealthSnapshot,
    now_ms: u64,
) -> Option<SyncCornerState> {
    if !snapshot.hosted_enabled {
        return None;
    }
    if snapshot.paused {
        return Some(SyncCornerState::Paused);
    }
    if let Some(problem) = library_level_problem(snapshot, now_ms) {
        return Some(SyncCornerState::Problem(problem));
    }
    for b in snapshot.books.values() {
        if let Some(problem) = b.problem {
            return Some(SyncCornerState::Problem(problem));
        }
        if !snapshot.offline
            && failing_escalated(b.consecutive_failed_cycles, b.failing_since_ms, now_ms)
        {
            return Some(SyncCornerState::Problem(SyncProblem::Failing));
        }
    }
    if snapshot.offline {
        return Some(SyncCornerState::Offline);
    }
    if retrying_visible(
        snapshot.library_failed_cycles,
        snapshot.library_failing_since_ms,
        now_ms,
    ) || snapshot
        .books
        .values()
        .any(|b| retrying_visible(b.consecutive_failed_cycles, b.failing_since_ms, now_ms))
    {
        return Some(SyncCornerState::Retrying);
    }
    if busy_visible(
        snapshot.library_busy,
        snapshot.library_busy_since_ms,
        snapshot.library_busy_until_ms,
        snapshot.library_carrying_since_ms.is_some(),
        now_ms,
    ) || snapshot
        .books
        .values()
        .any(|b| busy_visible(b.busy, b.busy_since_ms, b.busy_until_ms, false, now_ms))
    {
        return Some(SyncCornerState::Syncing);
    }
    None
}

/// Return all active severe [`SyncProblem`]s that should be pinned in the
/// notification bell (`dr_shell::notifications::Source::Sync`).
///
/// Ordinary uploads/downloads (`Syncing`), silent retries (`Retrying`) and
/// `Offline` do not post to the notification bell.
pub fn sync_problems_of(snapshot: &SyncHealthSnapshot, now_ms: u64) -> Vec<SyncProblem> {
    if !snapshot.hosted_enabled || snapshot.paused {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut push_unique = |p: SyncProblem| {
        if !out.contains(&p) {
            out.push(p);
        }
    };
    for problem in library_level_problems(snapshot, now_ms) {
        push_unique(problem);
    }
    for b in snapshot.books.values() {
        if let Some(p) = b.problem {
            push_unique(p);
        } else if !snapshot.offline
            && failing_escalated(b.consecutive_failed_cycles, b.failing_since_ms, now_ms)
        {
            push_unique(SyncProblem::Failing);
        }
    }
    out
}

/// Complete presentation state for the lower-left paper sync mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaperSyncMarkPresentation {
    pub corner: Option<SyncCornerState>,
    pub visual: SyncStatusVisual,
    pub faded_for_typing: bool,
    pub actions: Vec<SyncStatusAction>,
}

/// Evaluate how the paper corner sync mark should render on a paper pane:
/// - In split view, the trailing (right) pane never shows the mark.
/// - Local libraries (`!hosted_enabled`) never show the mark.
/// - While typing (`now_ms - last_typing_ms < 2_000`), `Syncing` fades out,
///   whereas `Problem`, `Offline`, `Paused` and `Retrying` remain visible.
pub fn evaluate_paper_sync_mark(
    snapshot: &SyncHealthSnapshot,
    book_id: Option<&str>,
    is_trailing_pane: bool,
    last_typing_ms: Option<u64>,
    now_ms: u64,
) -> PaperSyncMarkPresentation {
    if is_trailing_pane || !snapshot.hosted_enabled {
        return PaperSyncMarkPresentation {
            corner: None,
            visual: SyncStatusVisual::Hidden,
            faded_for_typing: false,
            actions: Vec::new(),
        };
    }
    let corner = sync_corner_for(snapshot, book_id, now_ms);
    let Some(state) = corner else {
        return PaperSyncMarkPresentation {
            corner: None,
            visual: SyncStatusVisual::Hidden,
            faded_for_typing: false,
            actions: Vec::new(),
        };
    };
    let typing_active =
        last_typing_ms.is_some_and(|t| now_ms.saturating_sub(t) < SYNC_MARK_TYPING_SETTLE_MS);
    let faded_for_typing = matches!(state, SyncCornerState::Syncing) && typing_active;
    let visual = match state {
        SyncCornerState::Syncing => SyncStatusVisual::BreathingCloud,
        SyncCornerState::Retrying => SyncStatusVisual::BlinkingCloud,
        SyncCornerState::Offline => SyncStatusVisual::LooseSandCloud,
        SyncCornerState::Paused => SyncStatusVisual::StillCloud,
        SyncCornerState::Problem(_) => SyncStatusVisual::DangerExclamation,
    };
    let actions = sync_status_actions_for(state);
    PaperSyncMarkPresentation {
        corner: Some(state),
        visual,
        faded_for_typing,
        actions,
    }
}

/// Stateful tracker that updates [`SyncHealthSnapshot`] over time as transfers,
/// keystrokes and sync cycles occur.
#[derive(Clone, Debug, Default)]
pub struct SyncHealthTracker {
    snapshot: SyncHealthSnapshot,
    last_typing_ms: Option<u64>,
}

impl SyncHealthTracker {
    pub fn new(hosted_enabled: bool) -> Self {
        Self {
            snapshot: SyncHealthSnapshot {
                hosted_enabled,
                ..SyncHealthSnapshot::default()
            },
            last_typing_ms: None,
        }
    }

    pub fn snapshot(&self) -> &SyncHealthSnapshot {
        &self.snapshot
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.snapshot.paused = paused;
    }

    pub fn set_offline(&mut self, offline: bool) {
        self.snapshot.offline = offline;
    }

    pub fn set_reauth_required(&mut self, required: bool) {
        self.snapshot.reauth_required = required;
    }

    pub fn set_quota_exceeded(&mut self, exceeded: bool) {
        self.snapshot.quota_exceeded = exceeded;
    }

    pub fn set_stopped(&mut self, stopped: bool) {
        self.snapshot.stopped = stopped;
    }

    pub fn set_init_failed(&mut self, failed: bool, message: Option<String>) {
        self.snapshot.init_failed = failed;
        if failed {
            self.snapshot.last_error = message;
        }
    }

    /// Hosted sync could not start for `err` (the engine could not be made).
    pub fn record_init_failure(&mut self, err: &crate::protocol::SyncError) {
        self.set_init_failed(true, Some(err.to_string()));
        self.snapshot.last_error_code = Some(err.code());
    }

    /// Record an editor keystroke at `now_ms`.
    pub fn record_typing(&mut self, now_ms: u64) {
        self.last_typing_ms = Some(now_ms);
    }

    pub fn last_typing_ms(&self) -> Option<u64> {
        self.last_typing_ms
    }

    /// Mark library or book sync work as started at `now_ms`.
    ///
    /// If work resumes within [`SYNC_MARK_LINGER_MS`] of a previous run that had
    /// already become visible (or was accumulating), it continues the same
    /// `busy_since_ms` timestamp so short gaps between uploads/downloads do not
    /// reset the 3-second timer or flicker the cloud.
    pub fn begin_cycle(&mut self, book_id: Option<&str>, now_ms: u64) {
        if let Some(id) = book_id {
            let entry = self.snapshot.books.entry(id.to_string()).or_default();
            let keep_since = entry.busy_until_ms.is_some_and(|until| now_ms <= until)
                || (entry.busy && entry.busy_since_ms.is_some());
            if !keep_since || entry.busy_since_ms.is_none() {
                entry.busy_since_ms = Some(now_ms);
            }
            entry.busy = true;
            entry.busy_until_ms = None;
        } else {
            let keep_since = self
                .snapshot
                .library_busy_until_ms
                .is_some_and(|until| now_ms <= until)
                || (self.snapshot.library_busy && self.snapshot.library_busy_since_ms.is_some());
            if !keep_since || self.snapshot.library_busy_since_ms.is_none() {
                self.snapshot.library_busy_since_ms = Some(now_ms);
                self.snapshot.library_carrying_since_ms = None;
            }
            self.snapshot.library_busy = true;
            self.snapshot.library_busy_until_ms = None;
        }
    }

    /// The library's round under way carries something up or down: the cloud
    /// shows at once, for [`SYNC_MARK_LEAST_MS`] at the least.
    pub fn carries(&mut self, now_ms: u64) {
        if self.snapshot.library_busy {
            self.snapshot
                .library_carrying_since_ms
                .get_or_insert(now_ms);
        }
    }

    /// The cycle under way got an answer ([`SyncHealthSnapshot::reached`]).
    pub(crate) fn reached(&mut self) {
        self.snapshot.reached();
    }

    /// Mark a sync cycle as succeeded at `now_ms`.
    pub fn finish_cycle_ok(&mut self, book_id: Option<&str>, now_ms: u64) {
        self.snapshot.reauth_required = false;
        self.snapshot.quota_exceeded = false;
        self.snapshot.init_failed = false;
        self.snapshot.stopped = false;
        self.snapshot.offline = false;
        self.snapshot.last_error = None;
        self.snapshot.last_error_code = None;

        if let Some(id) = book_id {
            let entry = self.snapshot.books.entry(id.to_string()).or_default();
            let was_shown = entry
                .busy_since_ms
                .is_some_and(|since| now_ms.saturating_sub(since) >= SYNC_MARK_SHOW_AFTER_MS);
            entry.busy = false;
            if was_shown {
                entry.busy_until_ms = Some(now_ms + SYNC_MARK_LINGER_MS);
            } else {
                entry.busy_since_ms = None;
                entry.busy_until_ms = None;
            }
            entry.failing_since_ms = None;
            entry.consecutive_failed_cycles = 0;
            entry.last_error = None;
            entry.problem = None;
        } else {
            let carried = self.snapshot.library_carrying_since_ms;
            let was_shown = carried.is_some()
                || self
                    .snapshot
                    .library_busy_since_ms
                    .is_some_and(|since| now_ms.saturating_sub(since) >= SYNC_MARK_SHOW_AFTER_MS);
            self.snapshot.library_busy = false;
            if was_shown {
                let least = carried.map_or(0, |since| since + SYNC_MARK_LEAST_MS);
                self.snapshot.library_busy_until_ms =
                    Some((now_ms + SYNC_MARK_LINGER_MS).max(least));
            } else {
                self.snapshot.library_busy_since_ms = None;
                self.snapshot.library_busy_until_ms = None;
            }
            self.snapshot.library_failing_since_ms = None;
            self.snapshot.library_failed_cycles = 0;
        }
    }

    /// A cycle that says nothing about what failed before: it gave way to
    /// something else, or left out what waits its time after a failure.
    pub fn finish_cycle_in_part(&mut self, now_ms: u64) {
        let failing = (
            self.snapshot.library_failing_since_ms,
            self.snapshot.library_failed_cycles,
            self.snapshot.last_error.take(),
            self.snapshot.last_error_code.take(),
            self.snapshot.quota_exceeded,
            self.snapshot.reauth_required,
            self.snapshot.stopped,
            self.snapshot.offline,
        );
        self.finish_cycle_ok(None, now_ms);
        (
            self.snapshot.library_failing_since_ms,
            self.snapshot.library_failed_cycles,
            self.snapshot.last_error,
            self.snapshot.last_error_code,
            self.snapshot.quota_exceeded,
            self.snapshot.reauth_required,
            self.snapshot.stopped,
            self.snapshot.offline,
        ) = failing;
    }

    /// Record a failed sync cycle at `now_ms`.
    pub fn finish_cycle_err(
        &mut self,
        book_id: Option<&str>,
        err: &crate::protocol::SyncError,
        now_ms: u64,
    ) {
        if let Some(id) = book_id {
            let entry = self.snapshot.books.entry(id.to_string()).or_default();
            entry.busy = false;
            entry.busy_since_ms = None;
            entry.busy_until_ms = None;
        } else {
            self.snapshot.library_busy = false;
            self.snapshot.library_busy_since_ms = None;
            self.snapshot.library_busy_until_ms = None;
            self.snapshot.library_carrying_since_ms = None;
        }

        self.snapshot.last_error = Some(err.to_string());
        self.snapshot.last_error_code = Some(err.code());
        self.snapshot.offline = err.is_offline();
        if err.is_unauthorized() {
            self.snapshot.reauth_required = true;
            return;
        }
        if err.stops_sync() {
            self.snapshot.stopped = true;
            return;
        }
        if err.is_quota_exceeded() {
            // Everything but what did not fit went through.
            self.snapshot.quota_exceeded = true;
            self.snapshot.reauth_required = false;
            self.snapshot.library_failing_since_ms = None;
            self.snapshot.library_failed_cycles = 0;
            return;
        }

        if let Some(id) = book_id {
            let entry = self.snapshot.books.entry(id.to_string()).or_default();
            if entry.failing_since_ms.is_none() {
                entry.failing_since_ms = Some(now_ms);
            }
            entry.consecutive_failed_cycles = entry.consecutive_failed_cycles.saturating_add(1);
            entry.last_error = Some(err.to_string());
            if failing_escalated(
                entry.consecutive_failed_cycles,
                entry.failing_since_ms,
                now_ms,
            ) {
                entry.problem = Some(SyncProblem::Failing);
            }
        } else {
            if self.snapshot.library_failing_since_ms.is_none() {
                self.snapshot.library_failing_since_ms = Some(now_ms);
            }
            self.snapshot.library_failed_cycles =
                self.snapshot.library_failed_cycles.saturating_add(1);
        }
    }

    /// Evaluate the paper-corner presentation for `book_id` at `now_ms`.
    pub fn presentation_for(
        &self,
        book_id: Option<&str>,
        is_trailing_pane: bool,
        now_ms: u64,
    ) -> PaperSyncMarkPresentation {
        evaluate_paper_sync_mark(
            &self.snapshot,
            book_id,
            is_trailing_pane,
            self.last_typing_ms,
            now_ms,
        )
    }
}
