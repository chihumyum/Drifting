//! A book copied from one library on this device to another: whole, or nothing of it,
//! wherever the App stopped.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use dr_export::book_file::{BookFileError, copy_book, settle_copy};
use dr_model::id::BookId;
use dr_store::Library;
use dr_store::asset::Variant;
use dr_testkit::seed::{self, DEFAULT_SEED, Preset, digest_v3, generate_v3};

fn open(dir: &Path) -> Library {
    Library::open(dir, dr_workspace::library_options("test")).unwrap()
}

/// A library at `dir` with the small synthetic book, its pictures and PDF.
fn with_book(dir: &Path) -> (Library, String) {
    let lib = open(dir);
    let mut seeded = generate_v3(Preset::Tiny, DEFAULT_SEED).unwrap();
    seed::with_showcase_files(&mut seeded.books[0]).unwrap();
    seeded.write_to(&lib).unwrap();
    seeded.write_files_to(&lib).unwrap();
    let book = seeded.books[0].book_id().to_string();
    (lib, book)
}

/// The bytes of a book's files, as a set.
fn files(lib: &Library, book: &str) -> Vec<Vec<u8>> {
    let mut all: Vec<Vec<u8>> = lib
        .assets_of_book(book)
        .unwrap()
        .into_iter()
        .map(|a| std::fs::read(a.path).unwrap())
        .collect();
    all.sort();
    all
}

/// Everything a library holds: its documents, files on disk and deletion records.
fn contents(lib: &Library, dir: &Path) -> (Vec<String>, usize, usize) {
    fn count(dir: &Path) -> usize {
        std::fs::read_dir(dir).map_or(0, |entries| {
            entries
                .map(|e| {
                    let path = e.unwrap().path();
                    if path.is_dir() { count(&path) } else { 1 }
                })
                .sum()
        })
    }
    let docs = lib.docs(None, None).unwrap();
    (
        docs.into_iter().map(|d| d.doc_id).collect(),
        count(&dir.join("assets")),
        lib.purges_to_upload().unwrap().len(),
    )
}

#[test]
fn a_book_arrives_whole_with_its_files_and_leaves_the_other_library_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let (from, book) = with_book(&dir.path().join("from"));
    let before = digest_v3(&from, &book).unwrap();
    let to = open(&dir.path().join("to"));
    let new = BookId::new_v7();
    let summary = copy_book(&from, &book, &to, &new, &|_| {}).unwrap();
    assert_eq!(summary.book, new.to_string());
    assert!(!files(&from, &book).is_empty());
    assert_eq!(files(&to, new.as_str()), files(&from, &book));
    assert_eq!(digest_v3(&to, new.as_str()).unwrap(), before);
    assert_eq!(digest_v3(&from, &book).unwrap(), before);
    assert!(settle_copy(&to, &new).unwrap(), "it is all there");
    assert_eq!(digest_v3(&to, new.as_str()).unwrap(), before);
}

/// AGT-064: what only this device remembers of a book (its Markdown folder, a renamed
/// conversation, its history points) names its entries and documents. Every one of them had
/// a new id in the other library, so all of that was lost.
#[test]
fn under_its_own_id_the_book_keeps_every_id_and_what_this_device_remembers_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let (from, book) = with_book(&dir.path().join("from"));
    let docs = |lib: &Library| -> Vec<String> {
        let docs = lib.docs(Some(&book), None).unwrap();
        docs.into_iter().map(|d| d.doc_id).collect()
    };
    let ids = docs(&from);
    let prose = ids.iter().find(|id| id.starts_with("body:")).unwrap();
    let head = from.load_copy(prose).unwrap().oplog_frontiers();
    let kept = dr_store::history::LabelRetention::Kept;
    for doc in [prose.as_str(), &format!("book:{book}")] {
        from.label_at(doc, &head, "named", 1_000, kept).unwrap();
    }
    let note = |lib: &Library| format!("{{\"doc\":\"{prose}\",\"epoch\":\"{}\"}}", lib.epoch());
    from.local_set("folder", &book, &note(&from), Some(&book))
        .unwrap();
    from.local_set("folder", "of no book", "left", None)
        .unwrap();
    from.local_set(
        dr_workspace::sync::SYNC_STATE_SCOPE,
        "seen",
        "left",
        Some(&book),
    )
    .unwrap();
    from.agent_create_session("run", "conversation:synthetic", &book)
        .unwrap();
    from.agent_append_event(&dr_store::agent::AgentEventAppend {
        session: "run".into(),
        expected_seq: 0,
        event_json: "{}".into(),
    })
    .unwrap();

    let to = open(&dir.path().join("to"));
    assert_ne!(from.epoch(), to.epoch());
    let own = BookId::parse(&book).unwrap();
    // Stopped right before the book document: nothing of it stays, and it comes whole.
    let total = Cell::new(0);
    copy_book(&from, &book, &open(&dir.path().join("whole")), &own, &|p| {
        total.set(p.total);
    })
    .unwrap();
    catch_unwind(AssertUnwindSafe(|| {
        copy_book(&from, &book, &to, &own, &|p| {
            assert!(p.done < p.total - 1, "the App stops here");
        })
    }))
    .unwrap_err();
    to.close().unwrap();
    let to = open(&dir.path().join("to"));
    assert!(!settle_copy(&to, &own).unwrap());
    assert!(to.local_entries("folder", None).unwrap().is_empty());

    copy_book(&from, &book, &to, &own, &|_| {}).unwrap();
    assert_eq!(docs(&to), ids);
    assert_eq!(
        digest_v3(&to, &book).unwrap(),
        digest_v3(&from, &book).unwrap()
    );
    for doc in [prose.as_str(), &format!("book:{book}")] {
        let points = |lib: &Library| -> Vec<_> {
            let points = lib.history(doc).unwrap();
            points
                .into_iter()
                .filter(|p| p.keep)
                .map(|p| (p.frontiers, p.label, p.ts))
                .collect()
        };
        assert_eq!(points(&to), points(&from));
        assert_eq!(points(&to).len(), 1);
    }
    let notes = to.local_entries("folder", None).unwrap();
    assert_eq!(notes.len(), 1, "the book's own only");
    assert_eq!(notes[0].value, note(&to));
    assert!(
        to.local_entries(dr_workspace::sync::SYNC_STATE_SCOPE, None)
            .unwrap()
            .is_empty()
    );
    assert_eq!(to.agent_sessions(Some(&book)).unwrap().len(), 1);
    assert_eq!(to.agent_events("run", 0).unwrap().len(), 1);
}

/// One document of it is another book's there: all of its ids are new, as ever.
#[test]
fn where_an_id_of_it_is_taken_the_book_comes_with_new_ones() {
    let dir = tempfile::tempdir().unwrap();
    let (from, book) = with_book(&dir.path().join("from"));
    let before = digest_v3(&from, &book).unwrap();
    let ids = from.docs(Some(&book), None).unwrap();
    let prose = ids.iter().find(|d| d.doc_id.starts_with("body:")).unwrap();
    let to = open(&dir.path().join("to"));
    let other = BookId::new_v7();
    to.register(&prose.doc_id, &prose.kind, Some(other.as_str()))
        .unwrap();
    let own = BookId::parse(&book).unwrap();
    copy_book(&from, &book, &to, &own, &|_| {}).unwrap();
    assert_eq!(digest_v3(&to, &book).unwrap(), before);
    let info = to.doc_info(&prose.doc_id).unwrap().unwrap();
    assert_eq!(info.book_id.as_deref(), Some(other.as_str()));
}

#[test]
fn a_file_that_was_gone_already_does_not_keep_the_book_behind() {
    let dir = tempfile::tempdir().unwrap();
    let (from, book) = with_book(&dir.path().join("from"));
    let before = digest_v3(&from, &book).unwrap();
    let all = files(&from, &book).len();
    let gone = from
        .assets_of_book(&book)
        .unwrap()
        .into_iter()
        .find(|a| a.variant == Variant::Source)
        .unwrap();
    std::fs::remove_file(&gone.path).unwrap();
    let to = open(&dir.path().join("to"));
    let new = BookId::new_v7();
    copy_book(&from, &book, &to, &new, &|_| {}).unwrap();
    assert_eq!(files(&to, new.as_str()).len(), all - 1);
    assert_eq!(digest_v3(&to, new.as_str()).unwrap(), before);
}

/// The App stops after each step there is. The next start finds either the whole book or
/// nothing of it, and a second attempt gives exactly one.
#[test]
fn stopped_after_any_step_the_book_is_there_once_in_the_end() {
    let dir = tempfile::tempdir().unwrap();
    let (from, book) = with_book(&dir.path().join("from"));
    let before = digest_v3(&from, &book).unwrap();
    let total = Cell::new(0);
    let whole = open(&dir.path().join("whole"));
    copy_book(&from, &book, &whole, &BookId::new_v7(), &|p| {
        total.set(p.total);
    })
    .unwrap();
    assert!(total.get() > 5);
    for stop in 1..=total.get() {
        let path = dir.path().join(format!("stopped-{stop}"));
        let to = open(&path);
        // A book of the author's own that is none of this.
        generate_v3(Preset::Tiny, DEFAULT_SEED + 1)
            .unwrap()
            .write_to(&to)
            .unwrap();
        let untouched = contents(&to, &path);
        let first = BookId::new_v7();
        let stopped = catch_unwind(AssertUnwindSafe(|| {
            copy_book(&from, &book, &to, &first, &|p| {
                assert!(p.done < stop, "the App stops here");
            })
        }));
        assert!(stopped.is_err());
        to.close().unwrap();
        let to = open(&path);
        let there = settle_copy(&to, &first).unwrap();
        assert_eq!(there, stop == total.get(), "after step {stop}");
        let book_here = if there {
            first
        } else {
            assert_eq!(contents(&to, &path), untouched, "after step {stop}");
            let second = BookId::new_v7();
            copy_book(&from, &book, &to, &second, &|_| {}).unwrap();
            second
        };
        assert_eq!(to.docs(None, Some("book")).unwrap().len(), 2);
        assert_eq!(digest_v3(&to, book_here.as_str()).unwrap(), before);
        assert_eq!(files(&to, book_here.as_str()), files(&from, &book));
    }
}

/// Stopped between the two steps in which the book document goes in, the book has its
/// first change only: an untitled book that is not the author's.
#[test]
fn a_book_document_with_its_first_change_only_is_not_a_book() {
    let dir = tempfile::tempdir().unwrap();
    let to = open(dir.path());
    let new = BookId::new_v7();
    let genesis = dr_doc::v3::book_genesis(&new);
    to.open_doc(
        &format!("book:{new}"),
        dr_store::OpenDoc::CreateIfMissing {
            kind: "book",
            book_id: Some(new.as_str()),
            genesis: &move |d| {
                d.import(&genesis).unwrap();
            },
        },
    )
    .unwrap()
    .close();
    assert!(!settle_copy(&to, &new).unwrap());
    assert!(to.docs(None, None).unwrap().is_empty());
    assert!(!settle_copy(&to, &new).unwrap(), "twice is as good as once");
}

#[test]
fn a_book_that_is_not_there_is_said_to_be_missing() {
    let dir = tempfile::tempdir().unwrap();
    let from = open(&dir.path().join("from"));
    let to = open(&dir.path().join("to"));
    let missing = BookId::new_v7();
    let error = copy_book(&from, missing.as_str(), &to, &BookId::new_v7(), &|_| {}).unwrap_err();
    assert!(matches!(
        error,
        BookFileError::Store(dr_store::StoreError::NotFound(_))
    ));
    assert!(to.docs(None, None).unwrap().is_empty());
}
