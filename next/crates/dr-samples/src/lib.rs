//! Drifting's built-in sample books: *Pride and Prejudice* (Jane Austen,
//! 1813) and 《阿Q正传》 (鲁迅, 1921–22, left half written), each taken
//! apart into a working book as the 0.1 client's samples were
//! (`docs/sample-project.md`; definitions and rights in `books/`).
//!
//! **Once per library.** [`ensure_built_in`] gives a brand-new library both
//! books, once:
//!
//! - Both land or neither does. The prose documents of both are stored
//!   first and the two book documents last (the shelf lists a book once its
//!   book document is stored), so the shelf never shows half a sample; any
//!   failure removes everything the attempt stored.
//! - A device-local marker in dr-store's `local_state` (scope
//!   [`MARKER_SCOPE`], key [`MARKER_KEY`], JSON, tied to no book) makes it
//!   once-only: `created` is never written again, so deleting a sample never
//!   brings it back; `creating` (a quit midway) and `failed` are cleaned up
//!   and retried on later launches, up to [`MAX_ATTEMPTS`] attempts in all,
//!   then `skipped`.
//! - A library that has a book (live or in Recently Deleted, a sample that
//!   came by sync or import included), or had one deleted for good, is
//!   `skipped` before anything is written, and stays so: samples never go
//!   into a library that was in use. Checked again just before the samples
//!   become visible. Only books its own marker claimed are ever removed.
//! - [`Outcome::Created`] names the two books in shelf order, so the first
//!   run can play their landing.
//!
//! The caller runs it off the main thread (laying *Pride and Prejudice* out
//! takes a moment) and decides when: a local library's first run.
//!
//! **An account's library** gets them as well
//! ([`ensure_built_in_for_account`]), once its first sync has shown that the
//! account holds nothing. They stay on this device as long as nobody does
//! anything to them ([`dr_store::Library::hold_book`]): they take no room in
//! the account, and an account with nothing but them still lets a 0.1 library
//! be imported. The first edit, or moving one to Recently Deleted, makes it
//! an ordinary book that is synced whole, and where it arrives the same
//! sample goes if nobody touched it there ([`settle_account_samples`]): a
//! sample written in or deleted on one device is so on the others, once.
//!
//! **Fixed ids.** In a local library a sample's ids (book, chapters,
//! elements …) are fixed per sample ([`layout::sample_id`]), so it is the
//! same book in every one. In an account's library they are this library's
//! own: two devices may lay a sample out in two languages or from two
//! versions, and documents that differ can never share an id. The start of
//! the book's id still says which sample it is ([`is_sample`]).
//!
//! The lay-out ([`layout`], [`build`], [`para`], [`rng`]) is shared with
//! dr-testkit, whose seed writes its synthetic presets and the showcase
//! with it; the test kit re-exports what it used to define.

pub mod build;
mod built_in;
pub mod illustrations;
pub mod layout;
pub mod v3;
mod write_error;

/// The random number generator and the paragraph model, in `dr-corpus`
/// (no store) so dr-store's tests can use them too.
pub use dr_corpus::{para, rng};

pub use build::SeededBook;
pub use built_in::{
    ATTEMPTS_EXHAUSTED, MARKER_KEY, MARKER_SCOPE, MAX_ATTEMPTS, NOT_A_NEW_LIBRARY, OWNER_SCOPE,
    Outcome, RECIPE, UNKNOWN_MARKER, clear_interrupted, ensure_built_in,
    ensure_built_in_for_account, ensure_built_in_with, settle_account_samples, untouched,
};
pub use write_error::WriteError;

const PRIDE_AND_PREJUDICE: &str = include_str!("../books/pride-and-prejudice.json");
const A_Q: &str = include_str!("../books/a-q.json");

const PRIDE_AND_PREJUDICE_KEY: &str = "sample/pride-and-prejudice";
const A_Q_KEY: &str = "sample/a-q";

/// *Pride and Prejudice* (Jane Austen, 1813), 61 chapters, with the 0.1
/// sample's elements, storylines, notes and review items.
pub fn pride_and_prejudice() -> dr_doc::Result<SeededBook> {
    layout::from_json(
        "books/pride-and-prejudice.json",
        PRIDE_AND_PREJUDICE,
        PRIDE_AND_PREJUDICE_KEY,
    )
}

/// 《阿Q正传》 (鲁迅, 1921–22): six written chapters and three planned ones.
pub fn a_q() -> dr_doc::Result<SeededBook> {
    layout::from_json("books/a-q.json", A_Q, A_Q_KEY)
}

/// Both samples in shelf order, with the ids of the set `ids`
/// ([`layout::from_json_with_ids`]).
fn with_ids(ids: u64) -> dr_doc::Result<[SeededBook; 2]> {
    Ok([
        layout::from_json_with_ids(
            "books/pride-and-prejudice.json",
            PRIDE_AND_PREJUDICE,
            PRIDE_AND_PREJUDICE_KEY,
            ids,
        )?,
        layout::from_json_with_ids("books/a-q.json", A_Q, A_Q_KEY, ids)?,
    ])
}

/// The built-in samples' book ids in a local library, in shelf order (*Pride
/// and Prejudice*, then 《阿Q正传》), without laying them out.
pub fn book_ids() -> Vec<String> {
    book_ids_of(0)
}

fn book_ids_of(ids: u64) -> Vec<String> {
    [PRIDE_AND_PREJUDICE_KEY, A_Q_KEY]
        .iter()
        .map(|k| layout::book_id(k, ids))
        .collect()
}

/// Whether `book` is one of the built-in samples, in a local library or an
/// account's.
pub fn is_sample(book: &str) -> bool {
    book_ids().iter().any(|sample| is_same_sample(sample, book))
}

/// Whether two sample books are the same sample.
fn is_same_sample(a: &str, b: &str) -> bool {
    let kept = |book: &str| book.get(..layout::BOOK_ID_KEPT).map(str::to_owned);
    kept(a).is_some() && kept(a) == kept(b)
}
