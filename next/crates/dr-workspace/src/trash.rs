//! When a book in Recently Deleted goes for good by itself.
//!
//! The clock alone does not decide: a computer whose date jumps ahead, or one
//! that slept for a month while another device restored the book, would
//! delete what the author still has. A book goes once
//!
//! - its 30 days are over by the clock, and
//! - this device has seen 30 days pass with the book in Recently Deleted
//!   ([`Clock`]), and
//! - in an account's library, everything other devices did is here and the
//!   service's clock agrees with this one's ([`crate::sync::Settled`]).
//!
//! Whatever is missing, the book stays and the next run asks again.

use dr_model::id::BookId;
use serde::{Deserialize, Serialize};

use crate::commands::book::{BOOK_TRASH_DAYS, DAY_SECS, purge_due};
use crate::error::{Result, WsError};
use crate::workspace::Workspace;

/// Scope of the rows in `local_state`.
const SCOPE: &str = "ws";
const CLOCK: &str = "trash-clock";
const SEEN: &str = "trash-seen/";
/// The most a single step ahead counts for: a week with the App closed, not
/// a date that jumped.
const LONGEST_STEP: i64 = 7 * DAY_SECS;
/// How far the service's clock and this one's may be apart.
const CLOCKS_AGREE: i64 = DAY_SECS;

/// The time this device has seen pass, in Unix seconds. It only counts
/// forward from the latest time ever seen, so a clock that goes back and
/// forth counts nothing twice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Clock {
    /// The latest time seen.
    latest: i64,
    /// The seconds seen to pass.
    passed: i64,
}

/// A book first noticed in Recently Deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Noticed {
    /// Its deletion then: deleted again, it counts afresh.
    deleted_at: i64,
    /// [`Clock::passed`] then.
    passed: i64,
}

/// What [`Workspace::purge_expired`] did.
#[derive(Clone, Debug, Default)]
pub struct Expired {
    /// The books deleted for good, with their names.
    pub purged: Vec<(BookId, String)>,
    /// Books whose 30 days are over that stay for now.
    pub waiting: Vec<BookId>,
}

fn seconds(ms: u64) -> i64 {
    i64::try_from(ms / 1000).unwrap_or(i64::MAX)
}

impl Workspace {
    /// Deletes for good the books whose time in Recently Deleted is over at
    /// `now` (Unix seconds); `book.purge_expired` runs it with the clock.
    pub fn purge_expired(&self, now: i64) -> Result<Expired> {
        let clock = self.trash_clock_step(now)?;
        let mut out = Expired::default();
        let mut due = Vec::new();
        for book in self.stored_books()? {
            let deleted_at = match self.trashed_at(&book) {
                Ok(Some((deleted_at, _))) => deleted_at,
                Ok(None) => continue,
                Err(e) => {
                    log::warn!("book {book} could not be read: {e}");
                    continue;
                }
            };
            let noticed = self.trash_notice(&book, deleted_at, clock)?;
            if purge_due(deleted_at, now).0 > now {
                continue;
            }
            if clock.passed - noticed.passed < BOOK_TRASH_DAYS * DAY_SECS {
                log::info!("book {book} stays: its days in Recently Deleted were not all seen");
                out.waiting.push(book);
                continue;
            }
            due.push(book);
        }
        if due.is_empty() {
            return Ok(out);
        }
        let account =
            crate::sync::belongs_to_account(self.library())? || self.sync_status().hosted_enabled;
        if account && !self.trash_settled(now)? {
            out.waiting.append(&mut due);
            return Ok(out);
        }
        for book in due {
            let gate = self.book_gate(&book);
            let _lease = gate.enter();
            // Restored meanwhile, here or by what sync just brought.
            let Some((deleted_at, name)) = self.trashed_at(&book)? else {
                continue;
            };
            if purge_due(deleted_at, now).0 > now {
                continue;
            }
            if account && self.has_set_aside(&book)? {
                log::info!("book {book} stays: something of it from the account waits here");
                out.waiting.push(book);
                continue;
            }
            match self.purge_book(&book) {
                Ok(_) => out.purged.push((book, name)),
                Err(WsError::Conflict(_)) => out.waiting.push(book),
                Err(e) => return Err(e),
            }
        }
        if account && !out.purged.is_empty() {
            // Other devices learn of it now, not when they may have restored
            // the book.
            self.sync_settle();
        }
        Ok(out)
    }

    /// Whether every device's changes are here and the clocks agree.
    fn trash_settled(&self, now: i64) -> Result<bool> {
        let Some(settled) = self.sync_settle() else {
            log::info!("expired books stay: the account could not be asked");
            return Ok(false);
        };
        let Some(service) = settled.service_ms.map(seconds) else {
            log::info!("expired books stay: the service did not say what time it is");
            return Ok(false);
        };
        if (service - now).abs() > CLOCKS_AGREE {
            log::warn!("expired books stay: this clock and the service's are far apart");
            return Ok(false);
        }
        Ok(true)
    }

    fn stored_books(&self) -> Result<Vec<BookId>> {
        let mut out = Vec::new();
        for d in self.library().docs(None, Some("book"))? {
            if let Some(id) = d.doc_id.strip_prefix("book:") {
                out.push(crate::commands::pid("book", id)?);
            }
        }
        Ok(out)
    }

    /// When the book was moved to Recently Deleted, if it is there, and its
    /// name. Read from what is stored, without opening and repairing it.
    fn trashed_at(&self, book: &BookId) -> Result<Option<(i64, String)>> {
        let raw = self.library().load_copy(&format!("book:{book}"))?;
        if !dr_doc::v3::is_book_doc(&raw) {
            return Ok(None);
        }
        let reader = dr_doc::v3::BookReaderV3::from_loro(book.clone(), &raw)?;
        let meta = reader.view().meta();
        Ok(meta.deleted_at.map(|at| (at.0, meta.name)))
    }

    /// Whether something the account has of the book could not be used here.
    fn has_set_aside(&self, book: &BookId) -> Result<bool> {
        let doc = format!("book:{book}");
        Ok(self.library().quarantined()?.iter().any(|aside| {
            aside.book_id.as_deref() == Some(book.as_str())
                || aside.subject.as_deref() == Some(doc.as_str())
                || aside.subject.as_deref() == Some(book.as_str())
        }))
    }

    fn trash_clock(&self) -> Result<Clock> {
        Ok(self
            .library()
            .local_get(SCOPE, CLOCK)?
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default())
    }

    /// Counts the time since the last run.
    fn trash_clock_step(&self, now: i64) -> Result<Clock> {
        let before = self.trash_clock()?;
        let clock = if before.latest == 0 {
            Clock {
                latest: now,
                ..before
            }
        } else {
            Clock {
                latest: before.latest.max(now),
                passed: before.passed + (now - before.latest).clamp(0, LONGEST_STEP),
            }
        };
        self.library()
            .local_set(SCOPE, CLOCK, &stored(&clock)?, None)?;
        Ok(clock)
    }

    fn trash_noticed(&self, book: &BookId, deleted_at: i64) -> Result<Option<Noticed>> {
        Ok(self
            .library()
            .local_get(SCOPE, &format!("{SEEN}{book}"))?
            .and_then(|json| serde_json::from_str::<Noticed>(&json).ok())
            .filter(|noticed| noticed.deleted_at == deleted_at))
    }

    fn trash_notice(&self, book: &BookId, deleted_at: i64, clock: Clock) -> Result<Noticed> {
        if let Some(noticed) = self.trash_noticed(book, deleted_at)? {
            return Ok(noticed);
        }
        let noticed = Noticed {
            deleted_at,
            passed: clock.passed,
        };
        self.library().local_set(
            SCOPE,
            &format!("{SEEN}{book}"),
            &stored(&noticed)?,
            Some(book.as_str()),
        )?;
        Ok(noticed)
    }

    /// The whole days a book deleted at `deleted_at` still has at `now`,
    /// rounded up: what the clock says, or what this device has yet to see
    /// if that is longer.
    pub(crate) fn trash_days_left(&self, book: &BookId, deleted_at: i64, now: i64) -> Result<i64> {
        let by_clock = purge_due(deleted_at, now).1;
        let Some(noticed) = self.trash_noticed(book, deleted_at)? else {
            return Ok(by_clock);
        };
        let clock = self.trash_clock()?;
        let since = (now - clock.latest).clamp(0, LONGEST_STEP);
        let seen = clock.passed + since - noticed.passed;
        let left = (BOOK_TRASH_DAYS * DAY_SECS - seen).max(0);
        Ok(by_clock.max((left + DAY_SECS - 1) / DAY_SECS))
    }
}

fn stored(value: &impl Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|e| WsError::Internal(e.to_string()))
}
