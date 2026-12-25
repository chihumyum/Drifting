//! Remote updates that arrive before the updates they build on (M36): never
//! acknowledged, set aside by themselves while everything else goes on, and
//! applied once what they lack arrives, for a document that is closed and for
//! one an editor holds open; and the engine's progress kept in the library
//! database, one row per fact.
//!
//! Loopback `FakeSyncServer`, temporary libraries, a synthetic token, and
//! canonical v3 data from `dr_testkit::seed` only. The fake server's
//! `withhold` breaks the in-order contract on purpose, so the second of two
//! updates is listed before the first.

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};

use common::{count, covers};
use dr_doc::prose::ProseReader;
use dr_model::id::DocId;
use dr_store::{Library, OpenDoc, StoreEvent, local_state};
use dr_sync::protocol::{FeedRecord, decode_vv};
use dr_sync::{FakeSyncServer, SYNC_STATE_SCOPE, SyncEngine};
use dr_testkit::seed::{self, DEFAULT_SEED, Preset};
use dr_workspace::{Actor, Workspace, WorkspaceOptions};
use loro::{LoroDoc, VersionVector};
use serde_json::json;
use tempfile::TempDir;

const TOKEN: &str = "synthetic-causal-delivery-token";
const VERSION: &str = "0.2.0-test";

/// The device that writes: a canonical v3 Tiny book behind a workspace.
struct Author {
    ws: Workspace,
    book: String,
    body: String,
    corpus: Vec<String>,
}

fn author(path: &Path) -> Author {
    let seed = seed::generate_v3(Preset::Tiny, DEFAULT_SEED).unwrap();
    let book = seed.books[0].book_id().to_string();
    // Every text written later comes from the seed too.
    let corpus: Vec<String> = seed.books[0]
        .prose
        .iter()
        .flat_map(|p| p.view().paragraphs().map(|p| p.text()).collect::<Vec<_>>())
        .filter(|s| !s.is_empty())
        .take(4)
        .collect();
    assert_eq!(corpus.len(), 4);
    let lib = Library::open(path, seed::library_options(VERSION)).unwrap();
    seed.write_to(&lib).unwrap();
    let body = lib
        .docs(Some(&book), None)
        .unwrap()
        .into_iter()
        .find(|d| matches!(DocId::parse(&d.doc_id), Ok(DocId::Body(_))))
        .unwrap()
        .doc_id;
    let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    Author {
        ws,
        book,
        body,
        corpus,
    }
}

impl Author {
    fn lib(&self) -> &Library {
        self.ws.library()
    }

    /// Replace the body's paragraphs: one commit of this device's peer, on
    /// top of the previous one.
    fn set_body(&self, texts: &[&str]) {
        let Ok(DocId::Body(id)) = DocId::parse(&self.body) else {
            unreachable!("a body document id");
        };
        self.ws
            .call(
                &Actor::User,
                "module.set_prose",
                json!({
                    "book": self.book,
                    "owner": id.entry().as_str(),
                    "module": id.module().as_str(),
                    "paragraphs": texts.iter().map(|t| json!({"text": t})).collect::<Vec<_>>(),
                }),
            )
            .unwrap();
    }
}

fn paragraphs(doc_id: &str, doc: &LoroDoc) -> Vec<String> {
    ProseReader::from_loro(DocId::parse(doc_id).unwrap(), doc)
        .unwrap()
        .view()
        .paragraphs()
        .map(|p| p.text())
        .collect()
}

fn stored_paragraphs(lib: &Library, doc_id: &str) -> Vec<String> {
    paragraphs(doc_id, &lib.load_copy(doc_id).unwrap())
}

fn record_vv(record: &FeedRecord) -> VersionVector {
    decode_vv(record.text("endVv").expect("an update")).unwrap()
}

fn latest_seq(server: &FakeSyncServer) -> u64 {
    server.records().last().map(|r| r.seq).unwrap_or(0)
}

/// Two devices in step, then two edits of one body on the author's device,
/// each uploaded on its own: `second` builds on `first`.
struct Scenario {
    root: TempDir,
    server: FakeSyncServer,
    author: Author,
    reader: Library,
    engine_b: SyncEngine,
    /// The body on the reader before both edits.
    before: Vec<String>,
    /// The body after both edits.
    after: Vec<String>,
    first: FeedRecord,
    second: FeedRecord,
}

fn scenario() -> Scenario {
    let root = tempfile::tempdir().unwrap();
    let server = FakeSyncServer::start(TOKEN);
    let author = author(&root.path().join("author"));
    let mut engine_a = SyncEngine::new(server.base_url(), author.lib()).unwrap();
    engine_a.sync_once(author.lib(), TOKEN).unwrap();
    let reader = Library::open(root.path().join("reader"), seed::library_options(VERSION)).unwrap();
    let mut engine_b = SyncEngine::new(server.base_url(), &reader).unwrap();
    engine_b.sync_once(&reader, TOKEN).unwrap();
    let base = engine_b.cursor();
    assert!(base > 0);
    let before = stored_paragraphs(&reader, &author.body);
    assert_eq!(before, stored_paragraphs(author.lib(), &author.body));

    let edits = [
        vec![author.corpus[3].as_str()],
        vec![author.corpus[3].as_str(), author.corpus[2].as_str()],
    ];
    for edit in &edits {
        author.set_body(edit);
        engine_a.sync_once(author.lib(), TOKEN).unwrap();
    }
    let after = stored_paragraphs(author.lib(), &author.body);
    assert_eq!(after, edits[1]);
    assert_ne!(after, before);
    let mut body_records: Vec<FeedRecord> = server
        .records()
        .into_iter()
        .filter(|r| r.seq > base && r.text("docId") == Some(&author.body))
        .collect();
    assert_eq!(body_records.len(), 2, "one record per edit");
    let second = body_records.pop().unwrap();
    let first = body_records.pop().unwrap();
    assert!(covers(&record_vv(&second), &record_vv(&first)));
    assert!(!covers(&record_vv(&first), &record_vv(&second)));
    Scenario {
        root,
        server,
        author,
        reader,
        engine_b,
        before,
        after,
        first,
        second,
    }
}

impl Scenario {
    /// One cycle in which only the second edit was listed: it is set aside,
    /// not stored, not marked as on the server, the reader's body is as
    /// before, and the feed went on past it.
    fn sync_with_the_second_only(&mut self) {
        let body = &self.author.body;
        let confirmed = self.reader.remote_vv(body).unwrap();
        self.engine_b.sync_once(&self.reader, TOKEN).unwrap();
        assert_eq!(
            self.engine_b.set_aside_counts(&self.reader).unwrap(),
            (1, 0)
        );
        assert_eq!(self.reader.remote_vv(body).unwrap(), confirmed);
        assert!(!covers(
            &self.reader.head(body).unwrap().unwrap().vv,
            &record_vv(&self.first)
        ));
        assert_eq!(stored_paragraphs(&self.reader, body), self.before);
        assert!(self.engine_b.cursor() >= self.second.seq);
        assert_eq!(
            self.engine_b.health_snapshot().library_failed_cycles,
            0,
            "one update that waits is no failure of the library"
        );
    }

    /// Both edits arrived, acknowledged, and the next cycle has nothing left.
    fn assert_healed(&mut self) {
        let body = &self.author.body;
        assert_eq!(stored_paragraphs(&self.reader, body), self.after);
        assert_eq!(
            self.reader.head(body).unwrap().unwrap().vv,
            self.author.lib().head(body).unwrap().unwrap().vv
        );
        assert!(covers(
            &self.reader.remote_vv(body).unwrap(),
            &record_vv(&self.second)
        ));
        assert_eq!(self.engine_b.cursor(), latest_seq(&self.server));
        assert_eq!(
            self.engine_b.set_aside_counts(&self.reader).unwrap(),
            (0, 0)
        );
        let again = self.engine_b.sync_once(&self.reader, TOKEN).unwrap();
        assert_eq!((again.downloaded_docs, again.uploaded_docs), (0, 0));
    }

    fn reopened_text(self) -> Vec<String> {
        self.reader.close().unwrap();
        let path = self.root.path().join("reader");
        let reader = Library::open(path, seed::library_options(VERSION)).unwrap();
        let text = stored_paragraphs(&reader, &self.author.body);
        reader.close().unwrap();
        text
    }
}

#[test]
fn an_update_ahead_of_its_dependency_waits_and_applies_once_that_arrives() {
    let mut s = scenario();
    s.server.withhold(s.first.seq);
    s.sync_with_the_second_only();

    // What it builds on is listed: both apply in one go.
    s.server.release_withheld();
    let report = s.engine_b.sync_once(&s.reader, TOKEN).unwrap();
    assert_eq!(report.downloaded_docs, 2, "{report:?}");
    s.assert_healed();
    // Stored complete: reopening loads it (dr-store refuses stored updates
    // with missing dependencies).
    let after = s.after.clone();
    assert_eq!(s.reopened_text(), after);
}

#[test]
fn a_doc_held_open_never_shows_the_early_update_and_ends_with_both() {
    let mut s = scenario();
    let body = s.author.body.clone();
    let held = s.reader.open_doc(&body, OpenDoc::Existing).unwrap();
    let read_held = |held: &dr_store::DocHandle| {
        let id = body.clone();
        held.read(move |doc| paragraphs(&id, doc)).unwrap()
    };
    s.server.withhold(s.first.seq);
    s.sync_with_the_second_only();
    assert_eq!(read_held(&held), s.before);

    s.server.release_withheld();
    s.engine_b.sync_once(&s.reader, TOKEN).unwrap();
    assert_eq!(read_held(&held), s.after);
    s.assert_healed();
    held.close();
    let after = s.after.clone();
    assert_eq!(s.reopened_text(), after);
}

#[test]
fn an_update_that_goes_on_waiting_holds_up_nothing_and_is_not_fetched_every_time() {
    let mut s = scenario();
    s.server.withhold(s.first.seq);
    s.sync_with_the_second_only();

    // Other documents keep arriving, and the waiting update is fetched again
    // only after a while.
    let mut engine_a = SyncEngine::new(s.server.base_url(), s.author.lib()).unwrap();
    let book = format!("book:{}", s.author.book);
    for name in ["改名一", "改名二"] {
        s.author
            .ws
            .call(
                &Actor::User,
                "book.update",
                json!({"book": s.author.book, "name": name}),
            )
            .unwrap();
        engine_a.sync_once(s.author.lib(), TOKEN).unwrap();
        s.server.forget_requests();
        s.sync_with_the_second_only();
        assert_eq!(count(&s.server, "fetch"), 1, "only the news");
        assert_eq!(
            s.reader.head(&book).unwrap().unwrap().vv,
            s.author.lib().head(&book).unwrap().unwrap().vv
        );
    }

    // The app starts again: it still knows, and still does not hurry.
    s.engine_b = SyncEngine::new(s.server.base_url(), &s.reader).unwrap();
    s.server.forget_requests();
    s.sync_with_the_second_only();
    assert_eq!(count(&s.server, "fetch"), 0);
    let later = u64::try_from(dr_store::now_ms()).unwrap() + 2 * 60_000;
    s.engine_b.sync_once_at(&s.reader, TOKEN, later).unwrap();
    assert_eq!(count(&s.server, "fetch"), 1, "in case it is whole now");
    assert_eq!(s.engine_b.set_aside_counts(&s.reader).unwrap(), (1, 0));

    s.server.release_withheld();
    s.engine_b.sync_once(&s.reader, TOKEN).unwrap();
    s.assert_healed();
}

#[test]
fn sync_progress_lives_in_the_library_one_row_per_fact() {
    let root = tempfile::tempdir().unwrap();
    let server = FakeSyncServer::start(TOKEN);
    let author = author(&root.path().join("author"));
    let mut engine_a = SyncEngine::new(server.base_url(), author.lib()).unwrap();
    engine_a.sync_once(author.lib(), TOKEN).unwrap();

    let reader = Library::open(root.path().join("reader"), seed::library_options(VERSION)).unwrap();
    let mut engine_b = SyncEngine::new(server.base_url(), &reader).unwrap();
    assert_eq!(engine_b.cursor(), 0);

    let changes = Arc::new(Mutex::new(Vec::<String>::new()));
    let _subscription = reader.subscribe({
        let changes = Arc::clone(&changes);
        let prefix = format!("{SYNC_STATE_SCOPE}/");
        move |event| {
            if let StoreEvent::Local(change) = event
                && change.table == local_state::TABLE
                && change.key.starts_with(&prefix)
            {
                changes.lock().unwrap().push(change.key.clone());
            }
        }
    });
    let value = |key: &str| reader.local_get(SYNC_STATE_SCOPE, key).unwrap();

    // First pull: what the documents have is kept beside them, so a hundred
    // of them cost no more rows here than one.
    engine_b.sync_once(&reader, TOKEN).unwrap();
    assert!(reader.docs(None, None).unwrap().len() > 1);
    let rows = reader.local_entries(SYNC_STATE_SCOPE, None).unwrap();
    let keys: Vec<&str> = rows.iter().map(|e| e.key.as_str()).collect();
    assert_eq!(
        keys,
        ["audited", "cursor/assets", "cursor/docs", "seq", "stream"]
    );
    assert_eq!(value("seq"), Some(latest_seq(&server).to_string()));
    changes.lock().unwrap().clear();

    // More records, all for a document already known: the cursors and the
    // number move once, whatever their count.
    for texts in [
        [author.corpus[3].as_str()],
        [author.corpus[2].as_str()],
        [author.corpus[1].as_str()],
    ] {
        author.set_body(&texts);
        engine_a.sync_once(author.lib(), TOKEN).unwrap();
    }
    assert!(latest_seq(&server) >= engine_b.cursor() + 3);
    engine_b.sync_once(&reader, TOKEN).unwrap();
    assert_eq!(
        *changes.lock().unwrap(),
        ["cursor/docs", "seq", "cursor/assets"].map(|key| format!("{SYNC_STATE_SCOPE}/{key}"))
    );
    assert_eq!(value("seq"), Some(engine_b.cursor().to_string()));

    // A new engine on the same library resumes from these rows.
    drop(engine_b);
    let engine_b = SyncEngine::new(server.base_url(), &reader).unwrap();
    assert_eq!(engine_b.cursor(), latest_seq(&server));
    assert!(!engine_b.has_pending_uploads(&reader).unwrap());
}
