//! Once per library: the built-in samples land in a new library, both or
//! neither (see the crate documentation).

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Instant;

use dr_doc::loro_types::VersionVector;
use dr_store::purge::PurgedBook;
use dr_store::{HeldBook, Library, StoreError};
use dr_workspace::Workspace;
use serde::{Deserialize, Serialize};

use crate::v3::{MappingChoices, Pending, SampleBookV3};

/// Interrupted or failed attempts are retried on later launches up to this
/// many attempts in all; then the library is `skipped`.
pub const MAX_ATTEMPTS: u32 = 3;

/// The recipe a library received, recorded in the marker (the 0.1 client's
/// name for the same two books).
pub const RECIPE: &str = "pride-and-prejudice-v1+a-q-zhengzhuan-v1";

/// Where the marker lives: dr-store's device-local state, under this scope
/// and key, tied to no book (purging a sample must not forget it).
pub const MARKER_SCOPE: &str = "samples";
pub const MARKER_KEY: &str = "built-in";

/// Per-book ownership token recorded while an attempt is `creating`. Tied to
/// `book_id` in `local_state`, so purging a partial book's last document
/// revokes ownership in the same SQLite transaction even if updating the
/// global [`MARKER_SCOPE`] marker afterwards fails.
pub const OWNER_SCOPE: &str = "samples-owner";

/// `local_state` scope: how a held sample was written ([`Held`]).
const HELD_SCOPE: &str = "samples-held";

/// [`Outcome::Skipped`]: the library had a book (live or in Recently
/// Deleted), or had one deleted for good, before the samples came.
pub const NOT_A_NEW_LIBRARY: &str = "not-a-new-library";
/// [`Outcome::Skipped`]: [`MAX_ATTEMPTS`] attempts failed.
pub const ATTEMPTS_EXHAUSTED: &str = "attempts-exhausted";
/// [`Outcome::Skipped`]: the marker is not one this version wrote (a newer
/// version's, say); the library is left as it is.
pub const UNKNOWN_MARKER: &str = "unknown-marker";

/// What [`ensure_built_in`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// No marker, attempts or source state changed; explicit policy is missing.
    Pending { items: Vec<Pending> },
    /// Both samples were written now: their book ids, in shelf order
    /// (*Pride and Prejudice* first).
    Created { books: Vec<String> },
    /// This library received them before (they may have been deleted since;
    /// they never come back).
    AlreadyDone,
    /// This library does not get them: [`NOT_A_NEW_LIBRARY`],
    /// [`ATTEMPTS_EXHAUSTED`] or [`UNKNOWN_MARKER`].
    Skipped { reason: String },
    /// This attempt failed and nothing of it is left on the shelf; a later
    /// launch tries again while fewer than [`MAX_ATTEMPTS`] attempts were
    /// made. `attempts` counts this one.
    Failed { error: String, attempts: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    /// Claimed, not complete (or interrupted by a quit).
    Creating,
    /// Written once; never written again, even after deletion.
    Created,
    /// Rolled back; retried while attempts remain.
    Failed,
    /// The library had other content, or attempts ran out.
    Skipped,
}

/// The marker's stored value (JSON).
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Marker {
    status: Status,
    recipe: String,
    /// The sample books this attempt claimed, in shelf order.
    #[serde(default)]
    books: Vec<String>,
    /// Attempt-unique ownership token matching `local_state[OWNER_SCOPE, book]`
    /// while `status == Creating`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token: Option<String>,
    #[serde(default)]
    attempts: u32,
    /// The interface language they were laid out in ([`MappingChoices::names`]):
    /// what they are compared with to tell whether anybody wrote in them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    names: Option<String>,
    /// The set of ids they have ([`crate::layout::from_json_with_ids`]):
    /// this library's own in an account's library, else the fixed one.
    #[serde(default, skip_serializing_if = "is_fixed")]
    ids: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    /// How long the created samples took, for diagnostics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    duration_ms: Option<u64>,
}

fn is_fixed(ids: &u64) -> bool {
    *ids == 0
}

impl Marker {
    fn new(status: Status, attempts: u32) -> Self {
        Self {
            status,
            recipe: RECIPE.into(),
            books: Vec::new(),
            token: None,
            attempts,
            names: None,
            ids: 0,
            reason: None,
            duration_ms: None,
        }
    }
}

/// One run at a time in this process (a second caller waits, then finds
/// the marker).
static RUNNING: Mutex<()> = Mutex::new(());

/// Once per library: write *Pride and Prejudice* and 《阿Q正传》 into the
/// library under `ws` (both or neither), record the marker, and say which
/// books were made. Slow (seconds): run it off the main thread, before the
/// shelf first opens a book (a partial sample left by an interrupted launch
/// is removed here, which an open book would refuse). Failures come back as
/// [`Outcome::Failed`]; the lay-out runs under `catch_unwind`.
/// [`clear_interrupted`] has removed such a sample when the library opened.
pub fn ensure_built_in(ws: &Workspace) -> Outcome {
    ensure_built_in_with(ws, &MappingChoices::default())
}

/// Removes what a launch that was cut short wrote of the samples. Call it
/// when the library has just been opened, before anything reads its books:
/// the shelf holds a book open while it counts its words, and an open book
/// cannot be removed. Nothing to do in any other library (one small read).
pub fn clear_interrupted(lib: &Library) {
    let _running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(Some(marker)) = read_marker(lib) else {
        return;
    };
    if marker.status != Status::Creating {
        return;
    }
    if let Err(e) = clear_claim(lib, &marker) {
        log::warn!("the interrupted built-in samples could not be removed: {e}");
    }
}

/// How the samples `marker` tells of were laid out.
fn choices_of(marker: Option<&Marker>) -> MappingChoices {
    MappingChoices {
        names: marker.and_then(|m| m.names.clone()),
        ..MappingChoices::default()
    }
}

/// The attempt `marker` claimed never finished: what it wrote goes, and the
/// next attempt may begin.
fn clear_claim(lib: &Library, marker: &Marker) -> Result<(), String> {
    let choices = choices_of(Some(marker));
    let samples = std::panic::catch_unwind(|| {
        let [pride, a_q] = crate::with_ids(marker.ids)?;
        Ok::<_, dr_doc::DocError>([
            crate::v3::convert(&pride, &choices)?,
            crate::v3::convert(&a_q, &choices)?,
        ])
    })
    .map_err(|_| "sample recipe panicked".to_owned())?
    .map_err(|e| e.to_string())?;
    cleanup_creating_marker(lib, marker, &samples)?;
    write_marker(
        lib,
        &Marker {
            reason: Some("interrupted attempt cleaned up".into()),
            ..Marker::new(Status::Failed, marker.attempts)
        },
    )
}

/// The ordinary once-only path with the same explicit mapping choices as
/// the import adapter. Product defaults never borrow test policy.
pub fn ensure_built_in_with(ws: &Workspace, choices: &MappingChoices) -> Outcome {
    ensure(ws, choices, false)
}

/// The same for an account's library: the samples get ids of their own there
/// and stay on this device until somebody does something to them
/// ([`settle_account_samples`]). Call it only once the account is known to
/// hold nothing.
pub fn ensure_built_in_for_account(ws: &Workspace, choices: &MappingChoices) -> Outcome {
    ensure(ws, choices, true)
}

fn ensure(ws: &Workspace, choices: &MappingChoices, held: bool) -> Outcome {
    let _running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    let lib = ws.library();
    let ids = if held { own_ids() } else { 0 };
    let books = crate::book_ids_of(ids);
    let marker = match read_marker(lib) {
        Ok(m) => m,
        Err(Unreadable::Unknown) => {
            return Outcome::Skipped {
                reason: UNKNOWN_MARKER.into(),
            };
        }
        Err(Unreadable::Store(error)) => return Outcome::Failed { error, attempts: 0 },
    };
    let mut attempts = marker.as_ref().map_or(0, |m| m.attempts);
    match &marker {
        Some(m) if m.status == Status::Created => return Outcome::AlreadyDone,
        Some(m) if m.status == Status::Skipped => {
            return Outcome::Skipped {
                reason: m.reason.clone().unwrap_or_else(|| NOT_A_NEW_LIBRARY.into()),
            };
        }
        _ => {}
    }
    if marker.is_none() {
        match has_content(lib) {
            Ok(true) => return skip(lib, NOT_A_NEW_LIBRARY, attempts),
            Err(error) => return Outcome::Failed { error, attempts },
            Ok(false) => {}
        }
    }
    // Policy is validated before touching a prior claim or removing a partial
    // attempt. A Created marker above is terminal, even after sample deletion.
    let sources = match std::panic::catch_unwind(|| crate::with_ids(ids)) {
        Ok(Ok(sources)) => sources,
        Ok(Err(error)) => {
            return Outcome::Failed {
                error: error.to_string(),
                attempts,
            };
        }
        Err(_) => {
            return Outcome::Failed {
                error: "sample recipe panicked".into(),
                attempts,
            };
        }
    };
    let mut samples = Vec::new();
    let mut pending = Vec::new();
    for source in sources {
        pending.extend(choices.pending(&source.book.view()));
        if pending.is_empty() {
            match crate::v3::convert(&source, choices) {
                Ok(sample) => samples.push(sample),
                Err(error) => {
                    return Outcome::Failed {
                        error: error.to_string(),
                        attempts,
                    };
                }
            }
        }
    }
    if !pending.is_empty() {
        return Outcome::Pending { items: pending };
    }
    if let Some(m) = &marker
        && m.status == Status::Creating
        && let Err(error) = clear_claim(lib, m)
    {
        return Outcome::Failed { error, attempts };
    }
    match has_content(lib) {
        Ok(false) => {}
        Ok(true) => return skip(lib, NOT_A_NEW_LIBRARY, attempts),
        Err(error) => return Outcome::Failed { error, attempts },
    }
    if attempts >= MAX_ATTEMPTS {
        return skip(lib, ATTEMPTS_EXHAUSTED, attempts);
    }
    attempts += 1;
    let token = dr_model::id::BookId::new_v7().to_string();
    let started = Instant::now();
    // The claim names every book and a unique attempt token before any
    // document is written, so a later launch only removes partial documents
    // stamped by this attempt.
    let claim = Marker {
        books: books.clone(),
        token: Some(token.clone()),
        names: choices.names.clone(),
        ids,
        ..Marker::new(Status::Creating, attempts)
    };
    if let Err(error) = write_marker(lib, &claim) {
        return Outcome::Failed {
            error,
            attempts: attempts - 1,
        };
    }
    let result = write_all(lib, &books, &samples, &token, held).and_then(|()| {
        let created = Marker {
            status: Status::Created,
            token: None,
            duration_ms: Some(started.elapsed().as_millis() as u64),
            ..claim.clone()
        };
        write_marker(lib, &created).map_err(Failure::Error)
    });
    match result {
        Ok(()) => {
            clear_owner_tokens(lib, &books);
            log::info!(
                "built-in samples created in {} ms",
                started.elapsed().as_millis()
            );
            Outcome::Created { books }
        }
        Err(failure) => {
            // Nothing of this attempt stays; if even that fails, the claim
            // stays `creating` and the next launch removes only owned docs.
            let cleaned = cleanup_owned_attempt(lib, &books, &token, &samples);
            if let Err(e) = &cleaned {
                log::warn!("the partial built-in samples could not be removed yet: {e}");
            }
            match failure {
                Failure::NoLongerNew if cleaned.is_ok() => {
                    skip(lib, NOT_A_NEW_LIBRARY, attempts - 1)
                }
                Failure::NoLongerNew => Outcome::Failed {
                    error: "another book arrived while the samples were written".into(),
                    attempts,
                },
                Failure::Error(error) => {
                    log::warn!("the built-in samples were not created: {error}");
                    if cleaned.is_ok()
                        && let Err(e) = write_marker(
                            lib,
                            &Marker {
                                reason: Some(error.clone()),
                                ..Marker::new(Status::Failed, attempts)
                            },
                        )
                    {
                        log::warn!("could not record the failed built-in samples: {e}");
                    }
                    Outcome::Failed { error, attempts }
                }
            }
        }
    }
}

enum Failure {
    /// Another book appeared while the samples were written.
    NoLongerNew,
    Error(String),
}

impl From<String> for Failure {
    fn from(e: String) -> Self {
        Failure::Error(e)
    }
}

/// Lay out both books, stamp each book's attempt ownership token, store every
/// prose document, check that the library is still new, then store the book
/// documents (the moment they show on the shelf). 《阿Q正传》 is written
/// first, so *Pride and Prejudice*, changed last, leads the shelf. `held`:
/// sync takes nothing of them, neither now nor once they are whole.
fn write_all(
    lib: &Library,
    books: &[String],
    samples: &[SampleBookV3],
    token: &str,
    held: bool,
) -> Result<(), Failure> {
    debug_assert!(
        samples
            .iter()
            .map(|b| b.book_id().to_string())
            .eq(books.iter().cloned())
    );
    if has_content(lib)? {
        return Err(Failure::NoLongerNew);
    }
    for sample in samples.iter().rev() {
        let book = sample.book_id().as_str();
        lib.local_set(OWNER_SCOPE, book, token, Some(book))
            .map_err(|e| Failure::Error(e.to_string()))?;
        if held {
            lib.begin_book(book)
                .map_err(|e| Failure::Error(e.to_string()))?;
        }
        crate::v3::write_book(lib, sample).map_err(|e| Failure::Error(e.to_string()))?;
        if held {
            hold(lib, book)?;
        }
    }
    Ok(())
}

/// Whether the library has (or had) a book: one stored (live or in Recently
/// Deleted), or one deleted for good on this device. A sample book already
/// here without a claim of ours (sync, an import) counts too, so nothing
/// this function did not write is ever removed by it. The samples' own prose
/// documents are no book documents, so the check just before their book
/// documents are stored still holds.
fn has_content(lib: &Library) -> Result<bool, String> {
    let stored = lib.docs(None, Some("book")).map_err(|e| e.to_string())?;
    if !stored.is_empty() {
        return Ok(true);
    }
    if !lib.purged_books().map_err(|e| e.to_string())?.is_empty() {
        return Ok(true);
    }
    let purged = lib.purged_docs(None).map_err(|e| e.to_string())?;
    Ok(purged.iter().any(|d| d.kind == "book"))
}

/// The built-in samples in `lib` that are exactly as this build lays them out
/// in the language they were written in: nobody wrote a word in them, though the App may have had them open. A sample an earlier build laid out otherwise is not one of them.
/// The ones of an account's library are told by [`settle_account_samples`]
/// instead, whatever build laid them out.
pub fn untouched(lib: &Library) -> Result<Vec<String>, String> {
    settle_account_samples(lib, None)?;
    let held = lib.held_books().map_err(|e| e.to_string())?;
    let mut untouched: Vec<String> = held.into_iter().map(|h| h.book_id).collect();
    let books = crate::book_ids();
    let choices = choices_of(read_marker(lib).ok().flatten().as_ref());
    for (book, source) in books.into_iter().zip([
        crate::pride_and_prejudice as fn() -> dr_doc::Result<crate::SeededBook>,
        crate::a_q,
    ]) {
        let stored = lib
            .doc_info(&format!("book:{book}"))
            .map_err(|e| e.to_string())?;
        if stored.is_none() {
            continue;
        }
        let sample = source()
            .and_then(|source| crate::v3::convert(&source, &choices))
            .map_err(|e| e.to_string())?;
        if crate::v3::is_unwritten(lib, &sample)? {
            untouched.push(book);
        }
    }
    Ok(untouched)
}

/// How a held sample was when it was written, and when it was last looked at.
#[derive(Serialize, Deserialize)]
struct Held {
    /// [`HeldBook::stamp`] when nobody had done anything to it.
    stamp: (i64, i64),
    /// Where each of its documents stood when it was written, encoded.
    docs: BTreeMap<String, Vec<u8>>,
}

/// What became of an account's samples ([`settle_account_samples`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settled {
    /// Ordinary books from now on, which sync takes.
    pub released: Vec<String>,
    /// Gone: the same sample arrived from another device.
    pub replaced: Vec<String>,
}

/// Looks after the samples of an account's library that nobody has touched
/// ([`ensure_built_in_for_account`]):
///
/// - one that is no longer as it was written (edited or moved to Recently
///   Deleted, or deleted for good) is the author's: sync has it from now on.
///   What the App writes on its own is no change, as for [`untouched`];
/// - one whose like came from another device, or was deleted there, goes
///   without a trace, for that is the one the author did something to. While
///   it is on screen or in use it stays until the next time; what
///   `workspace`, the one open over `lib`, only keeps cached of it is let go.
///
/// Quick, so that it can be asked around every sync: only what was written
/// since is read, and next to nothing while there is none.
pub fn settle_account_samples(
    lib: &Library,
    workspace: Option<&Workspace>,
) -> Result<Settled, String> {
    let mut settled = Settled::default();
    let held = lib.held_books().map_err(|e| e.to_string())?;
    if held.is_empty() {
        return Ok(settled);
    }
    let mut others = Vec::new();
    for doc in lib.docs(None, Some("book")).map_err(|e| e.to_string())? {
        others.extend(doc.doc_id.strip_prefix("book:").map(str::to_owned));
    }
    let gone = lib.purged_books().map_err(|e| e.to_string())?;
    others.extend(gone.into_iter().map(|purged| purged.book_id));
    for HeldBook { book_id, stamp } in held {
        if !is_as_written(lib, &book_id, stamp)? {
            lib.release_held_book(&book_id).map_err(|e| e.to_string())?;
            let _ = lib.local_remove(HELD_SCOPE, &book_id);
            settled.released.push(book_id);
        } else if others
            .iter()
            .any(|other| *other != book_id && crate::is_same_sample(other, &book_id))
        {
            let on_screen = workspace.and_then(Workspace::active_book);
            if on_screen.is_some_and(|open| open.as_str() == book_id) {
                continue;
            }
            // As one deleted elsewhere: nobody is told of it.
            let purge = PurgedBook {
                book_id: book_id.clone(),
                purged_ms: dr_store::now_ms(),
            };
            match dr_workspace::sync::apply_remote_book_purge(workspace, lib, &purge) {
                Ok(_) => {
                    forget_book(lib, &book_id)?;
                    settled.replaced.push(book_id);
                }
                Err(StoreError::AlreadyOpen(_)) => {}
                Err(error) => return Err(error.to_string()),
            }
        }
    }
    Ok(settled)
}

/// Whether nobody did anything to the held sample `book` since it was
/// written, and the note of it that saves looking again.
fn is_as_written(lib: &Library, book: &str, stamp: (i64, i64)) -> Result<bool, String> {
    let stored = lib.local_get(HELD_SCOPE, book).map_err(|e| e.to_string())?;
    // Nothing says how it was: it is the author's.
    let Some(mut held) = stored.and_then(|held| serde_json::from_str::<Held>(&held).ok()) else {
        return Ok(false);
    };
    if held.stamp == stamp {
        return Ok(true);
    }
    let mut then = BTreeMap::new();
    for (doc, vv) in &held.docs {
        let vv = VersionVector::decode(vv).map_err(|e| e.to_string())?;
        then.insert(doc.clone(), vv);
    }
    if !crate::v3::is_unwritten_since(lib, book, &then)? {
        return Ok(false);
    }
    held.stamp = stamp;
    note_held(lib, book, &held)?;
    Ok(true)
}

/// A set of ids nothing else has.
fn own_ids() -> u64 {
    let id = dr_model::id::BookId::new_v7().to_string();
    dr_doc::peer::fnv1a64(id.as_bytes()).max(1)
}

fn note_held(lib: &Library, book: &str, held: &Held) -> Result<(), String> {
    let value = serde_json::to_string(held).map_err(|e| e.to_string())?;
    lib.local_set(HELD_SCOPE, book, &value, None)
        .map_err(|e| e.to_string())
}

/// `book` was just written, all of it: from now on it is held
/// ([`Library::hold_book`]).
fn hold(lib: &Library, book: &str) -> Result<(), String> {
    let docs = crate::v3::heads_of(lib, book)?;
    let held = Held {
        // Looked at before the first sync.
        stamp: (0, 0),
        docs: docs.into_iter().map(|(d, vv)| (d, vv.encode())).collect(),
    };
    note_held(lib, book, &held)?;
    lib.hold_book(book).map_err(|e| e.to_string())
}

fn sample_for<'a>(samples: &'a [SampleBookV3], book: &str) -> Option<&'a SampleBookV3> {
    samples.iter().find(|s| s.book_id().as_str() == book)
}

fn cleanup_creating_marker(
    lib: &Library,
    marker: &Marker,
    samples: &[SampleBookV3],
) -> Result<(), String> {
    if let Some(token) = marker.token.as_deref() {
        return cleanup_owned_attempt(lib, &marker.books, token, samples);
    }
    // Legacy `Creating` marker without an attempt token: only discard a
    // claimed sample book when its stored documents are unmodified sample
    // content; any user/modified book is preserved so `has_content` skips.
    for book in marker.books.iter().rev() {
        let Some(sample) = sample_for(samples, book) else {
            continue;
        };
        if crate::v3::is_unmodified_subset(lib, sample)? {
            discard_book(lib, book)?;
        }
    }
    Ok(())
}

fn cleanup_owned_attempt(
    lib: &Library,
    books: &[String],
    token: &str,
    samples: &[SampleBookV3],
) -> Result<(), String> {
    for book in books.iter().rev() {
        let owner = lib
            .local_get(OWNER_SCOPE, book)
            .map_err(|e| e.to_string())?;
        if owner.as_deref() != Some(token) {
            continue;
        }
        if let Some(sample) = sample_for(samples, book)
            && crate::v3::is_unmodified_subset(lib, sample)?
        {
            discard_book(lib, book)?;
        }
        let _ = lib
            .local_remove(OWNER_SCOPE, book)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn clear_owner_tokens(lib: &Library, books: &[String]) {
    for book in books {
        let _ = lib.local_remove(OWNER_SCOPE, book);
    }
}

/// Remove `book` with everything stored for it, all or nothing (a book
/// something holds open stays whole), and forget that it was purged, so a
/// later attempt can write the same id again.
fn discard_book(lib: &Library, book: &str) -> Result<(), String> {
    lib.purge_book(book).map_err(|e| e.to_string())?;
    forget_book(lib, book)
}

/// Nothing says any more that `book`, which was just purged, was ever here.
fn forget_book(lib: &Library, book: &str) -> Result<(), String> {
    lib.forget_purged_book(book).map_err(|e| e.to_string())?;
    lib.finish_book(book).map_err(|e| e.to_string())?;
    lib.release_held_book(book).map_err(|e| e.to_string())?;
    let _ = lib.local_remove(HELD_SCOPE, book);
    Ok(())
}

fn skip(lib: &Library, reason: &str, attempts: u32) -> Outcome {
    let marker = Marker {
        reason: Some(reason.into()),
        ..Marker::new(Status::Skipped, attempts)
    };
    if let Err(e) = write_marker(lib, &marker) {
        log::warn!("could not record the skipped built-in samples: {e}");
    }
    Outcome::Skipped {
        reason: reason.into(),
    }
}

/// Why the marker could not be read.
enum Unreadable {
    /// Not a marker this version wrote.
    Unknown,
    /// The library could not be read.
    Store(String),
}

fn read_marker(lib: &Library) -> Result<Option<Marker>, Unreadable> {
    let Some(value) = lib
        .local_get(MARKER_SCOPE, MARKER_KEY)
        .map_err(|e| Unreadable::Store(e.to_string()))?
    else {
        return Ok(None);
    };
    let marker: Marker = serde_json::from_str(&value).map_err(|e| {
        log::warn!("the built-in samples' marker is not one this version wrote: {e}");
        Unreadable::Unknown
    })?;
    if marker.recipe != RECIPE || marker.books.iter().any(|b| !crate::is_sample(b)) {
        log::warn!(
            "the built-in samples' marker names an unknown recipe or book ({:?}, {:?})",
            marker.recipe,
            marker.books
        );
        return Err(Unreadable::Unknown);
    }
    Ok(Some(marker))
}

fn write_marker(lib: &Library, marker: &Marker) -> Result<(), String> {
    let value = serde_json::to_string(marker).map_err(|e| e.to_string())?;
    lib.local_set(MARKER_SCOPE, MARKER_KEY, &value, None)
        .map_err(|e| e.to_string())
}
