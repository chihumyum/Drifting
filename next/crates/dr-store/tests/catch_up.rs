//! The background catch-up of derived indexes while a library is open
//! (r1206 IX): a document whose holder closed before it derived its index,
//! or that was written with no holder at all, is indexed in the next quiet
//! moment, without reopening the library. The catch-up leaves open
//! documents to their holders, never writes while anyone else does, and
//! steps aside when the library closes or a document is purged.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::synthetic::{self, LinesDeriver};
use common::*;
use dr_store::index::{DeriveInput, DerivedUpdate, Deriver};
use dr_store::{
    AtomicNewDocument, AtomicScope, DocHandle, Library, LibrarySubscription, Origin, StoreError,
    StoreEvent,
};

fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Holders never derive by themselves here (their idle spell is a minute),
/// and nothing is rebuilt when the library opens: whatever is indexed was
/// indexed by the catch-up.
fn open_with(dir: &std::path::Path, deriver: Arc<dyn Deriver>, quiet_ms: u64) -> Library {
    let mut o = options();
    o.deriver = Some(deriver);
    o.rebuild_indexes_on_open = false;
    o.derive_idle = Duration::from_secs(60);
    o.compaction.idle = Duration::from_secs(60);
    o.background_quiet = Duration::from_millis(quiet_ms);
    Library::open(dir, o).unwrap()
}

/// The books catch-up runs announced at their end, as they come.
fn announced(lib: &Library) -> (Arc<Mutex<Vec<String>>>, LibrarySubscription) {
    let caught_up = Arc::new(Mutex::new(Vec::<String>::new()));
    let events = {
        let caught_up = caught_up.clone();
        lib.subscribe(move |e| {
            if let StoreEvent::Local(c) = e
                && c.table == dr_store::index::INDEX_CAUGHT_UP
            {
                caught_up.lock().unwrap().push(c.key.clone());
            }
        })
    };
    (caught_up, events)
}

fn indexed_seq(lib: &Library, doc: &str) -> Option<i64> {
    lib.doc_stats(doc).unwrap().map(|s| s.indexed_seq)
}

fn current(lib: &Library, doc: &str) -> bool {
    let head = lib.head(doc).unwrap().map(|h| h.seq);
    head.is_some() && indexed_seq(lib, doc) == head
}

/// Records which documents were derived from a copy (not by their holder),
/// and can take its time.
#[derive(Default)]
struct Recording {
    inner: LinesDeriver,
    copies: Mutex<Vec<String>>,
    pause: Mutex<Duration>,
    started: AtomicUsize,
}

impl Deriver for Recording {
    fn derive(&self, input: &DeriveInput<'_>) -> Option<DerivedUpdate> {
        self.started.fetch_add(1, Ordering::SeqCst);
        if !input.held {
            self.copies.lock().unwrap().push(input.doc_id.to_owned());
        }
        let pause = *self.pause.lock().unwrap();
        if !pause.is_zero() {
            std::thread::sleep(pause);
        }
        self.inner.derive(input)
    }

    /// `side:` documents stand for those whose index is always empty (a
    /// writing day, a conversation).
    fn holds_text(&self, doc_id: &str) -> bool {
        !doc_id.starts_with("side:")
    }
}

impl Recording {
    fn copies_of(&self, doc: &str) -> usize {
        self.copies
            .lock()
            .unwrap()
            .iter()
            .filter(|d| *d == doc)
            .count()
    }
}

#[test]
fn a_document_closed_before_its_holder_derived_is_indexed_without_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let deriver = Arc::new(Recording::default());
    let lib = open_with(dir.path(), deriver.clone(), 50);
    let h = create(&lib, "node:a");
    insert(&h, Origin::Import, 0, "写完就关的正文\n第二段");
    h.close();
    wait_until("node:a indexed", || current(&lib, "node:a"));
    assert!(lib.stale_index_docs().unwrap().is_empty());
    assert_eq!(lib.search(None, "就关的", 5).unwrap()[0].doc_id, "node:a");
    assert_eq!(lib.block_lengths("node:a").unwrap(), [7, 3]);
    // Derived once, from a copy.
    assert_eq!(deriver.copies_of("node:a"), 1);
    lib.close().unwrap();
}

#[test]
fn documents_written_with_no_holder_are_indexed_and_open_ones_left_to_theirs() {
    let dir = tempfile::tempdir().unwrap();
    let deriver = Arc::new(Recording::default());
    let lib = open_with(dir.path(), deriver.clone(), 50);
    let (caught_up, _events) = announced(&lib);
    let a = create(&lib, "node:a");
    let new_doc = |id: &str| {
        let d = loro::LoroDoc::new();
        genesis(&d);
        AtomicNewDocument {
            id: id.into(),
            kind: "node".into(),
            genesis: d.export(loro::ExportMode::all_updates()).unwrap(),
            pre_registered: false,
        }
    };
    DocHandle::atomic_scoped(
        std::slice::from_ref(&a),
        Origin::Command,
        AtomicScope {
            book_id: "book-1",
            prefix: "node:",
        },
        &[new_doc("node:b"), new_doc("node:c")],
        |docs| -> Result<(), StoreError> {
            for (id, d) in docs {
                d.get_text(synthetic::BODY)
                    .insert(0, &format!("一起写的{id}"))?;
            }
            Ok(())
        },
    )
    .unwrap();
    // node:b and node:c have no holder: nobody but the catch-up indexes them.
    wait_until("the new documents indexed", || {
        current(&lib, "node:b") && current(&lib, "node:c")
    });
    assert_eq!(lib.search(None, "一起写的node:c", 5).unwrap().len(), 1);
    // Whoever read the book's index before is told, once the run ends.
    wait_until("the run announced its book", || {
        caught_up.lock().unwrap().iter().any(|b| b == "book-1")
    });
    // node:a is open: its holder derives it when idle (here never), the
    // catch-up does not take it from a copy.
    std::thread::sleep(Duration::from_millis(200));
    assert!(!current(&lib, "node:a"));
    assert_eq!(deriver.copies_of("node:a"), 0);
    // Once it closes with its index behind, it is caught up too.
    a.close();
    wait_until("node:a indexed after closing", || current(&lib, "node:a"));
    lib.close().unwrap();
}

/// A document whose index is always empty (a writing day, a conversation)
/// is caught up without announcing its book: nothing a reader of the book
/// reads has moved. A document of text announces it.
#[test]
fn only_text_announces_its_book() {
    let dir = tempfile::tempdir().unwrap();
    let deriver = Arc::new(Recording::default());
    let lib = open_with(dir.path(), deriver.clone(), 50);
    let (caught_up, _events) = announced(&lib);
    let s = create(&lib, "side:day");
    insert(&s, Origin::Import, 0, "写作日");
    s.close();
    wait_until("side:day indexed", || current(&lib, "side:day"));
    // The run that indexed it has ended (it ends with its last document).
    std::thread::sleep(Duration::from_millis(300));
    assert!(caught_up.lock().unwrap().is_empty());
    let a = create(&lib, "node:a");
    insert(&a, Origin::Import, 0, "正文");
    a.close();
    wait_until("node:a announced", || !caught_up.lock().unwrap().is_empty());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(*caught_up.lock().unwrap(), ["book-1"]);
    lib.close().unwrap();
}

/// While the author writes (one write every 20 ms, more often than the
/// quiet spell), the catch-up writes nothing: it waits for a quiet moment,
/// and the document being written stays with its holder.
#[test]
fn the_catch_up_never_writes_while_the_author_does() {
    let dir = tempfile::tempdir().unwrap();
    let deriver = Arc::new(Recording::default());
    // Long enough that a busy machine puts no such spell between two keys.
    let quiet = Duration::from_millis(1000);
    let lib = open_with(dir.path(), deriver.clone(), quiet.as_millis() as u64);
    let index_writes: Arc<Mutex<Vec<(String, Instant)>>> = Arc::default();
    let _sub = {
        let index_writes = index_writes.clone();
        lib.subscribe(move |e| {
            if let StoreEvent::Local(c) = e
                && c.table == "index"
            {
                index_writes
                    .lock()
                    .unwrap()
                    .push((c.key.clone(), Instant::now()));
            }
        })
    };
    let typing = create(&lib, "node:typing");
    let closed = create(&lib, "node:closed");
    insert(&closed, Origin::Import, 0, "合上的那一章");
    closed.close();
    let mut last_keystroke = Instant::now();
    let until = Instant::now() + quiet * 2;
    let mut n = 0;
    while Instant::now() < until {
        // Taken before the write: the quiet spell is counted from within it.
        last_keystroke = Instant::now();
        insert(&typing, Origin::User, n, "字");
        n += 1;
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        !current(&lib, "node:closed"),
        "nothing was caught up while the author wrote"
    );
    wait_until("node:closed indexed after the typing", || {
        current(&lib, "node:closed")
    });
    let writes = index_writes.lock().unwrap().clone();
    let (_, at) = writes
        .iter()
        .find(|(doc, _)| doc == "node:closed")
        .expect("the catch-up's write announced");
    assert!(
        *at >= last_keystroke + quiet,
        "written {:?} after the last keystroke",
        at.duration_since(last_keystroke)
    );
    assert_eq!(writes.len(), 1, "only node:closed: {writes:?}");
    assert_eq!(deriver.copies_of("node:typing"), 0);
    drop(typing);
    lib.close().unwrap();
}

/// Closing the library while the catch-up works waits for at most the
/// document in hand, and is never refused for it.
#[test]
fn closing_the_library_stops_the_catch_up_without_waiting_for_the_queue() {
    let dir = tempfile::tempdir().unwrap();
    let deriver = Arc::new(Recording::default());
    let lib = open_with(dir.path(), deriver.clone(), 0);
    *deriver.pause.lock().unwrap() = Duration::from_millis(200);
    for i in 0..20 {
        let h = create(&lib, &format!("node:{i:02}"));
        insert(&h, Origin::Import, 0, "一章");
        h.close();
    }
    wait_until("the catch-up started", || {
        deriver.started.load(Ordering::SeqCst) > 0
    });
    let started = Instant::now();
    let refused = lib.try_close().err().map(|r| r.error);
    let took = started.elapsed();
    assert!(refused.is_none(), "close refused: {refused:?}");
    // Twenty documents at 200 ms would be four seconds.
    assert!(took < Duration::from_millis(1500), "close took {took:?}");
    // What was not caught up is caught up when the library next opens.
    let lib = Library::open(dir.path(), {
        let mut o = options();
        o.deriver = Some(Arc::new(LinesDeriver::default()));
        o
    })
    .unwrap();
    wait_until("caught up on the next open", || {
        lib.stale_index_docs().unwrap().is_empty()
    });
    lib.close().unwrap();
}

/// A document purged while it waits in the queue (or while it is derived)
/// is passed over: the purge is not refused, nothing of it comes back, and
/// the rest is still caught up.
#[test]
fn a_purge_while_the_catch_up_works_is_not_refused_and_the_rest_carries_on() {
    let dir = tempfile::tempdir().unwrap();
    let deriver = Arc::new(Recording::default());
    let lib = open_with(dir.path(), deriver.clone(), 0);
    *deriver.pause.lock().unwrap() = Duration::from_millis(150);
    for id in ["node:a", "node:b", "node:c", "node:d"] {
        let h = create(&lib, id);
        insert(&h, Origin::Import, 0, "要删的和要留的");
        h.close();
    }
    wait_until("the catch-up started", || {
        deriver.started.load(Ordering::SeqCst) > 0
    });
    lib.purge_doc("node:a").unwrap();
    lib.purge_doc("node:c").unwrap();
    wait_until("the others indexed", || {
        current(&lib, "node:b") && current(&lib, "node:d")
    });
    for gone in ["node:a", "node:c"] {
        assert_eq!(indexed_seq(&lib, gone), None, "{gone}");
        assert!(lib.doc_info(gone).unwrap().is_none());
    }
    assert!(lib.stale_index_docs().unwrap().is_empty());
    lib.close().unwrap();
}

/// Sync and the 0.1 import index what they wrote themselves, right away;
/// the catch-up then finds those documents current and derives nothing
/// for them a second time.
#[test]
fn a_document_indexed_meanwhile_is_not_derived_again() {
    let dir = tempfile::tempdir().unwrap();
    let deriver = Arc::new(Recording::default());
    let lib = open_with(dir.path(), deriver.clone(), 200);
    let h = create(&lib, "node:synced");
    insert(&h, Origin::Sync, 0, "同步来的");
    h.close();
    assert!(lib.reindex_doc("node:synced").unwrap());
    assert_eq!(deriver.copies_of("node:synced"), 1);
    // Long enough for the catch-up to have come and gone.
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(deriver.copies_of("node:synced"), 1);
    lib.close().unwrap();
}

/// A phone app put away brings the index of what is open up to date at once;
/// it asks every open document, so one that nothing was written in since is
/// not read again.
#[test]
fn an_open_document_catches_up_when_asked_and_only_when_it_is_behind() {
    let dir = tempfile::tempdir().unwrap();
    let deriver = Arc::new(Recording::default());
    let lib = open_with(dir.path(), deriver.clone(), 60_000);
    let h = create(&lib, "node:a");
    insert(&h, Origin::Import, 0, "写完还开着的正文");
    assert!(!current(&lib, "node:a"));
    assert!(h.catch_up_index().unwrap());
    assert!(current(&lib, "node:a"));
    assert!(!h.catch_up_index().unwrap());
    assert_eq!(deriver.started.load(Ordering::SeqCst), 1);
    h.close();
    lib.close().unwrap();
}
