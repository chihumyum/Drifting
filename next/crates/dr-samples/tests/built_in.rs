//! The built-in samples over a real workspace (a temporary library): a new
//! library gets both once, in shelf order and with their words; a deleted
//! sample never comes back; a library that has a book is skipped; a failed
//! attempt leaves nothing and is retried; an interrupted one is cleaned up;
//! attempts run out.

mod common;
use std::path::Path;

use dr_samples::{
    ATTEMPTS_EXHAUSTED, MARKER_KEY, MARKER_SCOPE, MAX_ATTEMPTS, NOT_A_NEW_LIBRARY, OWNER_SCOPE,
    Outcome, RECIPE, UNKNOWN_MARKER, book_ids, clear_interrupted, ensure_built_in,
    ensure_built_in_for_account, ensure_built_in_with, is_sample, settle_account_samples,
    untouched,
};
use dr_store::OpenDoc;
use dr_workspace::{Actor, Workspace};
use serde_json::{Value, json};

fn open(dir: &Path) -> Workspace {
    Workspace::open_dir(dir, "test").unwrap()
}

fn out(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

/// The live books on the shelf: (id, name, chapters, words).
fn shelf(ws: &Workspace) -> Vec<(String, String, u64, u64)> {
    ws.library().rebuild_stale_indexes().unwrap();
    out(ws, "book.shelf", json!({}))
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            (
                b["id"].as_str().unwrap().to_owned(),
                b["name"].as_str().unwrap().to_owned(),
                b["chapters"].as_u64().unwrap(),
                b["words"].as_u64().unwrap(),
            )
        })
        .collect()
}

fn marker(ws: &Workspace) -> Value {
    let v = ws
        .library()
        .local_get(MARKER_SCOPE, MARKER_KEY)
        .unwrap()
        .expect("a marker");
    serde_json::from_str(&v).unwrap()
}

fn set_marker(ws: &Workspace, v: Value) {
    ws.library()
        .local_set(MARKER_SCOPE, MARKER_KEY, &v.to_string(), None)
        .unwrap();
}

/// Every document stored for `book`.
fn stored(ws: &Workspace, book: &str) -> usize {
    ws.library().docs(Some(book), None).unwrap().len()
}

fn assert_both_on_the_shelf(ws: &Workspace, books: &[String]) {
    let shelf = shelf(ws);
    assert_eq!(
        shelf.iter().map(|b| &b.0).collect::<Vec<_>>(),
        books.iter().collect::<Vec<_>>(),
        "both samples, in shelf order"
    );
    assert_eq!(shelf[0].1, "Pride and Prejudice (Sample)");
    assert_eq!(shelf[0].2, 61);
    assert_eq!(shelf[1].1, "阿Q正传（示例）");
    assert_eq!(shelf[1].2, 9);
    for (_, name, _, words) in &shelf {
        assert!(*words > 0, "{name} has words on the shelf");
    }
    // Pride and Prejudice is about 122,000 words, the six chapters of 阿Q正传
    // about 13,500 characters.
    assert!(shelf[0].3 > 100_000, "{shelf:?}");
    assert!(shelf[1].3 > 10_000, "{shelf:?}");
}

#[test]
fn a_new_library_gets_both_samples_once() {
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let books = book_ids();
    assert_eq!(books.len(), 2);
    // The fixed ids: the same sample is the same book everywhere.
    assert_eq!(
        books[0],
        dr_samples::pride_and_prejudice()
            .unwrap()
            .book_id()
            .to_string()
    );
    assert_eq!(books[1], dr_samples::a_q().unwrap().book_id().to_string());

    assert_eq!(
        ensure_built_in(&ws),
        Outcome::Created {
            books: books.clone()
        }
    );
    assert_both_on_the_shelf(&ws, &books);
    let m = marker(&ws);
    assert_eq!(m["status"], "created");
    assert_eq!(m["recipe"], RECIPE);
    assert_eq!(m["attempts"], 1);
    assert_eq!(m["books"], json!(books));

    // Once: a second call, and a second launch, change nothing.
    assert_eq!(ensure_built_in(&ws), Outcome::AlreadyDone);
    ws.shutdown().unwrap();
    let ws = open(dir.path());
    assert_eq!(ensure_built_in(&ws), Outcome::AlreadyDone);
    assert_both_on_the_shelf(&ws, &books);
}

/// The text of a paragraph.
fn para_text(p: &dr_doc::prose::Paragraph) -> String {
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

/// *Pride and Prejudice* as a new library gets it is the 0.1 sample, as
/// importing that sample gives it (r1203 I, item 2; the author, 2026-12-03:
/// 「都按照推荐做」): Elizabeth and Darcy have their portraits, the five
/// plates are in 0.1's folder, each plate's note is a resolved note on the
/// file, and the two letters break the line before the signature inside
/// their last paragraph.
/// The samples are written through holders that close right after their
/// import, before they would have derived their index: the library's
/// background catch-up indexes every one of them while the library stays
/// open, so search, word counts and mentions have the samples without a
/// restart (r1206 IX; the first launch's 140 bodies stayed out of the index
/// until the app was next opened).
#[test]
fn the_samples_are_indexed_without_reopening_the_library() {
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    assert!(matches!(ensure_built_in(&ws), Outcome::Created { .. }));
    let lib = ws.library();
    let bodies = lib.docs(None, Some("body")).unwrap();
    assert!(bodies.len() > 100, "{} bodies", bodies.len());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let stale = lib.stale_index_docs().unwrap();
        if stale.is_empty() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{} documents still behind, e.g. {:?}",
            stale.len(),
            &stale[..stale.len().min(5)]
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    for body in &bodies {
        let head = lib.head(&body.doc_id).unwrap().unwrap().seq;
        let stats = lib.doc_stats(&body.doc_id).unwrap().expect("indexed");
        assert_eq!(stats.indexed_seq, head, "{}", body.doc_id);
    }
    // Read through the index, as the shelf does: no rebuild asked for.
    let shelf = out(&ws, "book.shelf", json!({}));
    for book in shelf.as_array().unwrap() {
        assert!(book["words"].as_u64().unwrap() > 0, "{book}");
    }
}

#[test]
fn pride_and_prejudice_has_the_portraits_plate_notes_folder_and_letters_of_0_1() {
    use dr_doc::peer::random_device_peer;
    use dr_doc::v3::novel::{MOD_FIELDS, MOD_PROSE};
    use dr_model::id::{BookId, ModuleId};
    use dr_model::kind::{
        AssetKind, CommentAuthorKind, CommentOrigin, CommentSource, CommentStatus, EntityKind,
    };
    use dr_model::prose::LINE_BREAK;
    use dr_samples::illustrations;
    use dr_store::asset::Variant;

    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let Outcome::Created { books } = ensure_built_in(&ws) else {
        panic!("a new library gets the samples");
    };
    let lib = ws.library();
    let load = |doc: &dr_model::DocId| {
        lib.load_copy(&doc.to_string())
            .unwrap()
            .export(loro::ExportMode::Snapshot)
            .unwrap()
    };
    let book_id = BookId::parse(&books[0]).unwrap();
    let book = dr_doc::v3::BookDocV3::load(
        book_id.clone(),
        random_device_peer(),
        &[load(&dr_model::DocId::Book(book_id.clone()))],
    )
    .unwrap();
    let v = book.view();
    let entries = v.entries();
    let entry = |title: &str| {
        entries
            .iter()
            .find(|e| e.title == title && !e.is_trashed())
            .unwrap_or_else(|| panic!("no entry {title}"))
    };
    let files = v.assets();
    let fields = ModuleId::parse(MOD_FIELDS).unwrap();
    let portrait = |e: &dr_model::v3::Entry| {
        e.fields
            .get(&fields)
            .and_then(|f| f.get("portrait"))
            .and_then(|p| p.as_str())
            .map(str::to_owned)
    };

    // The two portraits, in the 「立绘」 field, with their bytes stored. As
    // importing 0.1 leaves a portrait: a file of the book at the top of the
    // asset library, named after its element (the author, 2026-12-04).
    for (name, image) in [
        ("Elizabeth Bennet", "portrait-elizabeth"),
        ("Fitzwilliam Darcy", "portrait-darcy"),
    ] {
        let id = portrait(entry(name)).unwrap_or_else(|| panic!("{name} has a portrait"));
        let file = files
            .iter()
            .find(|a| a.id.as_str() == id)
            .unwrap_or_else(|| panic!("{name}'s portrait is a file of the book"));
        let bundled = illustrations::bundled(image).unwrap();
        assert_eq!(file.kind, AssetKind::Image);
        assert_eq!(file.sha256, illustrations::sha256(bundled), "{name}");
        assert_eq!(
            (file.width, file.height),
            (Some(bundled.width.into()), Some(bundled.height.into()))
        );
        assert_eq!(file.name, name);
        assert_eq!(file.folder, None);
        let stored = lib.asset(&id, Variant::Source).unwrap().expect("stored");
        assert_eq!(stored.sha256, file.sha256);
    }
    assert_eq!(
        entries.iter().filter(|e| portrait(e).is_some()).count(),
        2,
        "only Elizabeth and Darcy have portraits"
    );

    // The five plates in 0.1's folder, in 0.1's order, with their bytes.
    let folders = v.asset_folders();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].name, "Hugh Thomson’s illustrations (1894)");
    assert_eq!(folders[0].parent, None);
    let mut plates: Vec<_> = files
        .iter()
        .filter(|a| a.folder.as_ref() == Some(&folders[0].id))
        .collect();
    plates.sort_by(|a, b| a.pos.cmp(&b.pos));
    assert_eq!(files.len(), 7, "five plates and two portraits");
    // The notes are 0.1's `ILLUSTRATION_NOTES`, word for word.
    let expected = [
        (
            "Mr. & Mrs. Bennet",
            "Hugh Thomson, for the George Allen edition of 1894. Faces chapter I.",
        ),
        (
            "“She is tolerable”",
            "Hugh Thomson, 1894. Chapter III: Darcy declines to dance with Elizabeth at the Meryton assembly.",
        ),
        (
            "“Protested that he never read novels”",
            "Hugh Thomson, 1894. Chapter XIV: Mr. Collins chooses Fordyce’s Sermons.",
        ),
        (
            "“Hearing herself called”",
            "Hugh Thomson, 1894. Heading to chapter XXXV: Darcy gives Elizabeth his letter.",
        ),
        (
            "“After a short survey”",
            "Hugh Thomson, 1894. Chapter LVI: Lady Catherine at Longbourn.",
        ),
    ];
    assert_eq!(
        plates.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        expected.iter().map(|(t, _)| *t).collect::<Vec<_>>()
    );
    // Each plate's note: one resolved, hand-written note on the whole file.
    let comments = v.comments();
    for (plate, (title, note)) in plates.iter().zip(expected) {
        assert!(
            lib.asset(plate.id.as_str(), Variant::Source)
                .unwrap()
                .is_some(),
            "{title} is stored"
        );
        let on_file: Vec<_> = comments
            .iter()
            .filter(|c| {
                c.target
                    .as_ref()
                    .is_some_and(|t| t.kind == EntityKind::Asset && t.id == plate.id.as_str())
            })
            .collect();
        assert_eq!(on_file.len(), 1, "{title}");
        let c = on_file[0];
        // As stored (readers show its links under their entries' titles).
        assert_eq!(v.comment_body_raw(&c.id).unwrap().text, note, "{title}");
        assert_eq!(c.status, CommentStatus::Resolved);
        assert!(c.resolved_at.is_some());
        assert_eq!(c.origin, CommentOrigin::Manual);
        assert_eq!(c.source, CommentSource::Manual);
        assert_eq!(c.author_kind, CommentAuthorKind::User);
        assert_eq!(c.target_module, None);
        assert_eq!(c.part, None);
        assert_eq!(c.anchor, None);
        assert_eq!(c.metadata, None);
    }
    // The sample's six comments and the five plate notes.
    assert_eq!(comments.len(), 11);
    assert_eq!(
        comments
            .iter()
            .filter(|c| c.status == CommentStatus::Resolved)
            .count(),
        2 + 5
    );

    // The two letters: the closing and the signature are one quoted
    // paragraph with a line break between them, not two paragraphs.
    for (chapter, closing, signature) in [
        (
            "Chapter XLVII",
            "“Your affectionate friend,",
            "“Lydia Bennet.”",
        ),
        ("Chapter LII", "“Yours, very sincerely,", "“M. Gardiner.”"),
    ] {
        let id = dr_samples::v3::body_id(entry(chapter).id.as_str(), MOD_PROSE);
        let prose =
            dr_doc::prose::ProseDoc::load(id.clone(), random_device_peer(), &[load(&id)]).unwrap();
        let view = prose.view();
        let paragraphs: Vec<_> = view.paragraphs().collect();
        let want = format!("{closing}{LINE_BREAK}{signature}");
        let last = paragraphs
            .iter()
            .find(|p| para_text(p) == want)
            .unwrap_or_else(|| panic!("{chapter}: the letter ends in one paragraph"));
        assert!(last.attrs.quote, "{chapter}: it is the letter's");
        assert!(
            paragraphs
                .iter()
                .all(|p| para_text(p) != signature && para_text(p) != closing),
            "{chapter}: the signature is not a paragraph of its own"
        );
    }
}

/// A letter or digit that is not Chinese: where a link must not cut in.
fn latin(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric() && !('\u{4E00}'..='\u{9FFF}').contains(&c))
}

/// Whether a link on `range` of `text` starts or ends inside a Latin word.
fn cuts_a_word(text: &str, range: std::ops::Range<usize>) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let at = |i: Option<usize>| i.and_then(|i| chars.get(i).copied());
    (latin(at(Some(range.start))) && latin(at(range.start.checked_sub(1))))
        || (latin(at(range.end.checked_sub(1))) && latin(at(Some(range.end))))
}

/// The links of both samples stop at Latin word boundaries (the author,
/// 2026-12-04, r1204b A): in the prose, the notes and the relation
/// descriptions. Before, 「Eliza」 (an alias of Elizabeth Bennet) was linked
/// inside 「Elizabeth」 in three notes, which read 「Elizabeth Bennetbeth」.
#[test]
fn sample_links_stop_at_latin_word_boundaries() {
    use dr_doc::peer::random_device_peer;
    use dr_model::id::BookId;

    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let Outcome::Created { books } = ensure_built_in(&ws) else {
        panic!("a new library gets the samples");
    };
    let lib = ws.library();
    let load = |doc: &str| {
        lib.load_copy(doc)
            .unwrap()
            .export(loro::ExportMode::Snapshot)
            .unwrap()
    };
    let mut cut = Vec::new();
    let mut prose_links = 0;
    let mut text_links = 0;
    for book in &books {
        let book_id = BookId::parse(book).unwrap();
        let doc = dr_doc::v3::BookDocV3::load(
            book_id.clone(),
            random_device_peer(),
            &[load(&dr_model::DocId::Book(book_id).to_string())],
        )
        .unwrap();
        let v = doc.view();
        let texts = v
            .comments()
            .iter()
            .map(|c| v.comment_body_raw(&c.id).unwrap())
            .chain(v.relation_types_raw().into_iter().map(|r| r.description))
            .collect::<Vec<_>>();
        for t in &texts {
            text_links += t.links.len();
            for l in t.links.iter().filter(|l| cuts_a_word(&t.text, l.range())) {
                cut.push(format!("{:?} at {:?}", t.text, l.range()));
            }
        }
        for info in lib.docs(Some(book), None).unwrap() {
            let id = dr_model::DocId::parse(&info.doc_id).unwrap();
            if !matches!(id, dr_model::DocId::Body(_)) {
                continue;
            }
            let prose =
                dr_doc::prose::ProseDoc::load(id, random_device_peer(), &[load(&info.doc_id)])
                    .unwrap();
            for p in prose.view().paragraphs() {
                let text = para_text(&p);
                for run in dr_workspace::autolink::link_runs(&p) {
                    prose_links += 1;
                    if cuts_a_word(&text, run.range.clone()) {
                        cut.push(format!("{} {:?} at {:?}", info.doc_id, text, run.range));
                    }
                }
            }
        }
    }
    assert!(prose_links > 1000, "the prose is linked ({prose_links})");
    assert!(text_links > 0, "the notes are linked");
    assert_eq!(cut, Vec::<String>::new(), "links cutting into a word");

    // The plate note that read 「Elizabeth Bennetbeth」: its other names are
    // still linked, 「Elizabeth」 is not (no name of the book is that word).
    let book_id = BookId::parse(&books[0]).unwrap();
    let doc = dr_doc::v3::BookDocV3::load(
        book_id.clone(),
        random_device_peer(),
        &[load(&dr_model::DocId::Book(book_id).to_string())],
    )
    .unwrap();
    let v = doc.view();
    let note = v
        .comments()
        .iter()
        .map(|c| v.comment_body_raw(&c.id).unwrap())
        .find(|t| t.text.starts_with("Hugh Thomson, 1894. Chapter III"))
        .expect("the note of “She is tolerable”");
    let linked: Vec<String> = note
        .links
        .iter()
        .map(|l| {
            note.text
                .chars()
                .skip(l.start)
                .take(l.end - l.start)
                .collect()
        })
        .collect();
    assert_eq!(linked, ["Chapter III", "Darcy", "Meryton"]);
}

#[test]
fn a_sample_is_untouched_until_something_is_written_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    assert!(untouched(ws.library()).unwrap().is_empty());
    ensure_built_in(&ws);
    assert_eq!(untouched(ws.library()).unwrap(), book_ids());
    let [pride, a_q] = book_ids().try_into().unwrap();
    // Looking at it writes nothing in it.
    out(&ws, "book.get", json!({"book": a_q}));
    assert_eq!(
        untouched(ws.library()).unwrap(),
        [pride.clone(), a_q.clone()]
    );
    // Nor does having had it open: the App keeps snapshots of the entries, and
    // makes the empty document of a description nobody wrote.
    let docs = || ws.library().docs(Some(&a_q), Some("body")).unwrap();
    let laid_out = docs().len();
    let entries: Vec<String> = {
        let stored = ws.library().load_copy(&format!("book:{a_q}")).unwrap();
        let book = dr_doc::v3::BookDocV3::load(
            dr_model::id::BookId::parse(&a_q).unwrap(),
            dr_doc::peer::random_device_peer(),
            &[stored.export(loro::ExportMode::Snapshot).unwrap()],
        )
        .unwrap();
        let entries = book.view().entries();
        entries.iter().map(|e| e.id.to_string()).collect()
    };
    for entry in &entries {
        out(
            &ws,
            "entry_snapshot.create",
            json!({"book": a_q, "entry": entry}),
        );
    }
    assert!(docs().len() > laid_out, "an empty document was made");
    assert_eq!(
        untouched(ws.library()).unwrap(),
        [pride.clone(), a_q.clone()]
    );
    out(&ws, "book.update", json!({"book": pride, "name": "改了名"}));
    assert_eq!(untouched(ws.library()).unwrap(), [a_q]);
    ws.close();
}

/// The links the App writes in the background are nobody's writing either: a
/// sample that got them is still not the author's, so an import does not bring
/// it along next to the author's books. One word of the author's, in a
/// document that got links too, still makes it theirs.
#[test]
fn links_the_app_adds_leave_a_sample_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    ws.set_auto_links(false);
    ensure_built_in(&ws);
    for book in book_ids() {
        out(&ws, "book.get", json!({ "book": book }));
    }
    ws.set_auto_links(true);
    assert!(ws.wait_for_link_backfill(std::time::Duration::from_secs(60)));
    let linked = |book: &str| -> Vec<String> {
        let docs = ws.library().docs(Some(book), Some("body")).unwrap();
        docs.into_iter()
            .map(|d| d.doc_id)
            .filter(|id| {
                let doc = ws.library().load_copy(id).unwrap();
                dr_store::history::changes_since(&doc, i64::MIN)
                    .iter()
                    .any(|c| c.message.as_deref() == Some("repair"))
            })
            .collect()
    };
    let [pride, a_q] = book_ids().try_into().unwrap();
    assert!(!linked(&pride).is_empty(), "the App added links");
    let in_a_q = linked(&a_q);
    assert!(!in_a_q.is_empty(), "the App added links");
    assert_eq!(
        untouched(ws.library()).unwrap(),
        [pride.clone(), a_q.clone()]
    );

    let handle = ws
        .library()
        .open_doc(&in_a_q[0], OpenDoc::Existing)
        .unwrap();
    handle
        .write(dr_store::Origin::User, |doc| {
            doc.get_text(dr_doc::schema::prose::BODY)
                .insert(0, "我")
                .unwrap();
        })
        .unwrap();
    handle.close();
    assert_eq!(untouched(ws.library()).unwrap(), [pride]);
    ws.close();
}

fn samples_of_an_account(ws: &Workspace) -> [String; 2] {
    match ensure_built_in_for_account(ws, &dr_samples::v3::MappingChoices::default()) {
        Outcome::Created { books } => books.try_into().unwrap(),
        outcome => panic!("{outcome:?}"),
    }
}

/// An account's samples stay out of everything sync reads, through a restart
/// and through what the App does by itself, until the author does something
/// to one: then that one goes, whole, and the other stays.
#[test]
fn an_accounts_samples_are_syncs_once_somebody_did_something_to_them() {
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let choices = dr_samples::v3::MappingChoices::default();
    let books = samples_of_an_account(&ws);
    assert_both_on_the_shelf(&ws, &books);
    let waiting = |ws: &Workspace| -> usize {
        let lib = ws.library();
        lib.docs_with_local_changes().unwrap().len()
            + lib.docs_to_register().unwrap().len()
            + lib.assets_pending_upload().unwrap().len()
            + lib.purges_to_upload().unwrap().len()
    };
    assert_eq!(waiting(&ws), 0);
    ws.shutdown().unwrap();

    let ws = open(dir.path());
    clear_interrupted(ws.library());
    assert_eq!(
        ensure_built_in_for_account(&ws, &choices),
        Outcome::AlreadyDone
    );
    let released = |ws: &Workspace| {
        let settled = settle_account_samples(ws.library(), Some(ws)).unwrap();
        assert!(settled.replaced.is_empty());
        settled.released
    };
    assert!(released(&ws).is_empty());
    for book in &books {
        out(&ws, "book.get", json!({ "book": book }));
    }
    assert!(ws.wait_for_link_backfill(std::time::Duration::from_secs(60)));
    assert!(released(&ws).is_empty());
    assert_eq!(untouched(ws.library()).unwrap().len(), 2);
    assert_eq!(waiting(&ws), 0);

    let [pride, a_q] = books;
    out(&ws, "book.update", json!({"book": a_q, "name": "改了名"}));
    assert_eq!(released(&ws), std::slice::from_ref(&a_q));
    let going = ws.library().docs_with_local_changes().unwrap();
    assert_eq!(going.len(), stored(&ws, &a_q), "all of it goes");
    assert!(going.contains(&format!("book:{a_q}")));
    assert!(released(&ws).is_empty());
    assert_eq!(
        untouched(ws.library()).unwrap(),
        std::slice::from_ref(&pride)
    );

    // Moved to Recently Deleted is something done to it as well.
    out(&ws, "book.trash", json!({ "book": pride }));
    assert_eq!(released(&ws), std::slice::from_ref(&pride));
    assert!(ws.library().held_books().unwrap().is_empty());
    ws.close();

    // So is deleting it for good at once: the other devices hear of it.
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let [pride, _] = samples_of_an_account(&ws);
    assert!(released(&ws).is_empty());
    out(&ws, "book.trash", json!({ "book": pride }));
    out(&ws, "book.purge", json!({ "book": pride }));
    assert!(ws.library().purges_to_upload().unwrap().is_empty());
    assert_eq!(released(&ws), [pride]);
    assert!(!ws.library().purges_to_upload().unwrap().is_empty());
    assert_eq!(
        ensure_built_in_for_account(&ws, &choices),
        Outcome::AlreadyDone
    );
    ws.close();
}

/// The samples of two devices of an account may be in two languages or from
/// two versions. Nothing of them has an id of the other's, and each is
/// still known as the sample it is.
#[test]
fn two_accounts_libraries_share_no_document() {
    let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let [one, two] = dirs.each_ref().map(|dir| open(dir.path()));
    let (ours, theirs) = (samples_of_an_account(&one), samples_of_an_account(&two));
    let ids = |ws: &Workspace| -> std::collections::BTreeSet<String> {
        let lib = ws.library();
        let mut ids: std::collections::BTreeSet<String> = lib
            .docs(None, None)
            .unwrap()
            .into_iter()
            .map(|d| d.doc_id)
            .collect();
        for book in lib.held_books().unwrap() {
            let assets = lib.assets_of_book(&book.book_id).unwrap();
            ids.extend(assets.into_iter().map(|a| a.asset_id));
        }
        ids
    };
    assert!(ids(&one).len() > 100);
    let shared: Vec<String> = ids(&one).intersection(&ids(&two)).cloned().collect();
    assert!(shared.is_empty(), "{shared:?}");
    for book in ours.iter().chain(&theirs) {
        assert!(is_sample(book));
        assert!(!book_ids().contains(book));
    }
    assert!(book_ids().iter().all(|book| is_sample(book)));
    assert!(!is_sample(dr_model::id::BookId::new_v7().as_ref()));
    assert!(!is_sample(""));
}

#[test]
fn a_deleted_sample_never_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let Outcome::Created { books } = ensure_built_in(&ws) else {
        panic!("a new library gets the samples");
    };
    // Deleted for good, as the shelf does it: trash, then purge.
    out(&ws, "book.trash", json!({ "book": books[0] }));
    out(&ws, "book.purge", json!({ "book": books[0] }));
    assert_eq!(stored(&ws, &books[0]), 0);
    assert_eq!(ensure_built_in(&ws), Outcome::AlreadyDone);
    ws.shutdown().unwrap();

    let ws = open(dir.path());
    assert_eq!(ensure_built_in(&ws), Outcome::AlreadyDone);
    let shelf = shelf(&ws);
    assert_eq!(shelf.len(), 1);
    assert_eq!(shelf[0].0, books[1]);
    // The marker outlives the book it named.
    assert_eq!(marker(&ws)["status"], "created");
}

#[test]
fn a_library_with_a_book_is_skipped() {
    // A live book.
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let mine = out(&ws, "project.create", json!({ "name": "我的书" }))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let skipped = Outcome::Skipped {
        reason: NOT_A_NEW_LIBRARY.into(),
    };
    assert_eq!(ensure_built_in(&ws), skipped);
    assert_eq!(shelf(&ws).len(), 1);
    assert_eq!(marker(&ws)["status"], "skipped");
    for b in book_ids() {
        assert_eq!(stored(&ws, &b), 0, "nothing of the samples was written");
    }

    // Skipped stays skipped, even once the library is empty again.
    out(&ws, "book.trash", json!({ "book": mine }));
    out(&ws, "book.purge", json!({ "book": mine }));
    assert!(shelf(&ws).is_empty());
    assert_eq!(ensure_built_in(&ws), skipped);
    assert!(shelf(&ws).is_empty());

    // A book in Recently Deleted counts too.
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let mine = out(&ws, "project.create", json!({ "name": "废稿" }))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    out(&ws, "book.trash", json!({ "book": mine }));
    assert_eq!(ensure_built_in(&ws), skipped);
    assert!(shelf(&ws).is_empty());

    // So does a sample that arrived some other way (sync, an import): it is
    // left as it is, never removed and written again.
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let a_q = dr_samples::a_q().unwrap();
    let written = dr_samples::v3::write_book(
        ws.library(),
        &dr_samples::v3::convert(&a_q, &dr_samples::v3::MappingChoices::default()).unwrap(),
    )
    .unwrap();
    assert_eq!(ensure_built_in(&ws), skipped);
    assert_eq!(stored(&ws, &book_ids()[1]), written);
    assert_eq!(stored(&ws, &book_ids()[0]), 0);

    // So does one deleted for good before the samples were ever checked.
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let mine = out(&ws, "project.create", json!({ "name": "旧书" }))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    out(&ws, "book.trash", json!({ "book": mine }));
    out(&ws, "book.purge", json!({ "book": mine }));
    assert_eq!(ensure_built_in(&ws), skipped);
    assert!(shelf(&ws).is_empty());
}

#[test]
fn a_failed_attempt_leaves_nothing_and_is_retried() {
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let books = book_ids();
    // Make Pride and Prejudice, written after 阿Q正传, impossible to store:
    // one of its documents was deleted for good here, so the store refuses
    // every new document of that book (no book document is involved, so the
    // library still counts as new).
    let lib = ws.library();
    let pp = dr_samples::pride_and_prejudice().unwrap();
    let doc = dr_samples::v3::prose_id(pp.book_id(), pp.prose[10].doc_id()).to_string();
    lib.open_doc(
        &doc,
        OpenDoc::CreateIfMissing {
            kind: dr_model::DocId::parse(&doc).unwrap().kind().prefix(),
            book_id: Some(&books[0]),
            genesis: &|_| {},
        },
    )
    .unwrap()
    .close();
    lib.purge_doc(&doc).unwrap();
    assert!(lib.book_purged(&books[0]).unwrap());

    let Outcome::Failed { error, attempts } = ensure_built_in(&ws) else {
        panic!("the attempt fails");
    };
    assert_eq!(attempts, 1, "{error}");
    // Both or neither: 阿Q正传, already stored, went with it.
    assert!(shelf(&ws).is_empty());
    for b in &books {
        assert_eq!(stored(&ws, b), 0, "{b} left nothing behind");
    }
    let m = marker(&ws);
    assert_eq!(m["status"], "failed");
    assert_eq!(m["attempts"], 1);
    assert!(m["reason"].as_str().is_some_and(|r| !r.is_empty()));

    // The next launch tries again, and the same ids can be written again.
    ws.shutdown().unwrap();
    let ws = open(dir.path());
    assert_eq!(
        ensure_built_in(&ws),
        Outcome::Created {
            books: books.clone()
        }
    );
    assert_both_on_the_shelf(&ws, &books);
    assert_eq!(marker(&ws)["attempts"], 2);
}

#[test]
fn an_interrupted_attempt_is_cleaned_up_and_attempts_run_out() {
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let books = book_ids();
    // A launch quit midway: its claim, and 阿Q正传 stored.
    set_marker(
        &ws,
        json!({ "status": "creating", "recipe": RECIPE, "books": books, "attempts": 1 }),
    );
    dr_samples::v3::write_book(
        ws.library(),
        &dr_samples::v3::a_q(&dr_samples::v3::MappingChoices::default()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        ensure_built_in(&ws),
        Outcome::Created {
            books: books.clone()
        }
    );
    assert_both_on_the_shelf(&ws, &books);
    assert_eq!(marker(&ws)["attempts"], 2);

    // After the last attempt failed, the library gives up for good.
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    set_marker(
        &ws,
        json!({
            "status": "failed", "recipe": RECIPE, "books": books,
            "attempts": MAX_ATTEMPTS, "reason": "disk full",
        }),
    );
    let exhausted = Outcome::Skipped {
        reason: ATTEMPTS_EXHAUSTED.into(),
    };
    assert_eq!(ensure_built_in(&ws), exhausted);
    assert_eq!(ensure_built_in(&ws), exhausted);
    assert!(shelf(&ws).is_empty());
}

/// FRS-003: a launch killed while it wrote the samples, however far it was.
/// The next one starts with a clean library; when the shelf already holds a
/// sample open, that one stays whole.
#[test]
fn a_launch_killed_midway_leaves_no_broken_sample() {
    let dir = tempfile::tempdir().unwrap();
    let books = book_ids();
    let choices = dr_samples::v3::MappingChoices::default();
    let a_q = dr_samples::v3::a_q(&choices).unwrap();
    let pride = dr_samples::v3::pride_and_prejudice(&choices).unwrap();
    let token = "attempt-token-killed";
    let ws = open(dir.path());
    set_marker(
        &ws,
        json!({ "status": "creating", "recipe": RECIPE, "books": books, "attempts": 1,
                "token": token }),
    );
    for book in &books {
        ws.library()
            .local_set(OWNER_SCOPE, book, token, Some(book))
            .unwrap();
    }
    dr_samples::v3::write_book(ws.library(), &a_q).unwrap();
    // The first chapter of the other one was only begun.
    let begun = pride.prose[0].doc_id().to_string();
    let genesis = dr_doc::prose::genesis(pride.prose[0].doc_id());
    ws.library()
        .open_doc(
            &begun,
            OpenDoc::CreateIfMissing {
                kind: "body",
                book_id: Some(&books[0]),
                genesis: &|d| {
                    d.import(&genesis).unwrap();
                },
            },
        )
        .unwrap()
        .close();
    let whole = stored(&ws, &books[1]);

    // The shelf is quicker than the clean-up: nothing half goes.
    let shelf_read = ws
        .library()
        .open_doc(&format!("book:{}", books[1]), OpenDoc::Existing)
        .unwrap();
    assert!(matches!(ensure_built_in(&ws), Outcome::Failed { .. }));
    assert_eq!(stored(&ws, &books[1]), whole);
    shelf_read.close();
    ws.shutdown().unwrap();

    // As the App opens a library: before its books are read.
    let library = dr_store::Library::open(dir.path(), dr_workspace::library_options("test"));
    let library = library.unwrap();
    // FRS-009: and it was about to write one of the pictures.
    let picture = pride.book.view().assets_raw().remove(0).id;
    let folder = library
        .paths()
        .assets
        .join(&books[0])
        .join(picture.as_str());
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("..drifting-import-v1.0-1.part"), b"").unwrap();
    clear_interrupted(&library);
    assert!(library.docs(None, None).unwrap().is_empty());
    let ws = Workspace::open(library, Default::default()).unwrap();
    assert_eq!(
        ensure_built_in(&ws),
        Outcome::Created {
            books: books.clone()
        }
    );
    assert_both_on_the_shelf(&ws, &books);
    assert_eq!(marker(&ws)["attempts"], 2);
}

/// The samples of a library in another language: nobody wrote in them, which
/// is told by laying them out in that language again, and so is what a quit
/// left of them when the interface has changed its language since.
#[test]
fn samples_in_another_language_are_known_again() {
    let named_in = |locale| dr_samples::v3::MappingChoices::default().named_in(locale);
    let books = book_ids();
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let created = ensure_built_in_with(&ws, &named_in("en"));
    assert_eq!(
        created,
        Outcome::Created {
            books: books.clone()
        }
    );
    assert_both_on_the_shelf(&ws, &books);
    assert_eq!(marker(&ws)["names"], "en");
    let entries = out(&ws, "entry.list", json!({"book": books[1]}));
    let titled = |title| {
        let entries = entries.as_array().unwrap();
        entries.iter().any(|e| e["title"] == title)
    };
    assert!(titled("Manuscript") && !titled("书稿"), "{entries}");
    assert_eq!(untouched(ws.library()).unwrap(), books);
    out(
        &ws,
        "book.update",
        json!({"book": books[1], "name": "Mine"}),
    );
    assert_eq!(untouched(ws.library()).unwrap(), books[..1]);

    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let token = "attempt-token-killed";
    set_marker(
        &ws,
        json!({ "status": "creating", "recipe": RECIPE, "books": books, "attempts": 1,
                "token": token, "names": "de" }),
    );
    for book in &books {
        ws.library()
            .local_set(OWNER_SCOPE, book, token, Some(book))
            .unwrap();
    }
    let a_q = dr_samples::v3::a_q(&named_in("de")).unwrap();
    dr_samples::v3::write_book(ws.library(), &a_q).unwrap();
    assert_eq!(
        ensure_built_in_with(&ws, &named_in("en")),
        Outcome::Created {
            books: books.clone()
        }
    );
    assert_both_on_the_shelf(&ws, &books);
    assert_eq!(marker(&ws)["names"], "en");
    assert_eq!(marker(&ws)["attempts"], 2);
}

#[test]
fn created_markers_never_resurrect_books_and_an_act_imports_as_a_ruler_pin_with_its_idea() {
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    set_marker(
        &ws,
        json!({"status":"created","recipe":RECIPE,"books":book_ids(),"attempts":1}),
    );
    assert_eq!(dr_samples::ensure_built_in(&ws), Outcome::AlreadyDone);
    assert!(ws.library().docs(None, None).unwrap().is_empty());
    ws.shutdown().unwrap();

    // 2026-12-04 作者定：幕变成标尺钉 — an act imports as one 标尺钉 of the
    // narrative view, with its idea bound to the pin; no 幕 entry and no act
    // track are made (it overturns the 11-11 #22 act track).
    let mut source = dr_samples::a_q().unwrap();
    let drift_node = source
        .book
        .view()
        .nodes()
        .into_iter()
        .find(|n| n.kind == dr_model::import_v1::NodeKind::Drift)
        .unwrap()
        .id;
    let act_id = dr_model::import_v1::ActId::parse("sample-act-with-drift").unwrap();
    source
        .book
        .edit(dr_model::Origin::Import, |t| {
            let act = t.act(&act_id)?;
            act.name("第一幕")?
                .start_order(Some(0.0))?
                .drift(Some(&drift_node))?;
            Ok(())
        })
        .0
        .unwrap();
    let pending = dr_samples::v3::MappingChoices::default().pending(&source.book.view());
    assert!(pending.is_empty(), "{pending:?}");
    let converted =
        dr_samples::v3::convert(&source, &dr_samples::v3::MappingChoices::default()).unwrap();
    let view = converted.book.view();
    dr_samples::v3::validate(&view).unwrap();
    assert!(
        view.root_entry_by_template(
            &dr_model::id::EntryTemplateId::parse(dr_doc::v3::novel::TPL_ACT_TRACK).unwrap(),
        )
        .is_none(),
        "no act track is made any more"
    );
    assert!(
        view.entries().iter().all(|e| e.title != "幕"),
        "no 幕 entry is made any more"
    );
    let timeline = &view.timeline_views_raw()[0];
    let storylines = view
        .root_entry_by_template(
            &dr_model::id::EntryTemplateId::parse(dr_doc::v3::novel::TPL_STORYLINES).unwrap(),
        )
        .expect("the storylines level");
    assert_eq!(timeline.level.as_ref(), Some(&storylines.id));
    let pin = timeline
        .pins
        .iter()
        .find(|p| p.id.as_str() == act_id.as_str())
        .expect("the act as a 标尺钉");
    assert_eq!(pin.label, "第一幕");
    assert_eq!(
        pin.entry.as_ref().map(dr_model::id::EntryId::as_str),
        Some(drift_node.as_str())
    );
    assert!(
        view.memberships_raw()
            .iter()
            .all(|m| m.member.as_str() != drift_node.as_str() || m.host != storylines.id),
        "the idea is bound to the pin, not hung on a lane"
    );
}

#[test]
fn same_id_user_book_is_never_deleted_after_failed_attempt_or_unflushed_creating_cleanup() {
    let books = book_ids();
    let aq_id = &books[1];

    // 1. After a `failed` marker, importing/syncing a book that shares a sample
    //    ID (whether modified or unmodified) skips sample seeding and preserves
    //    the book untouched.
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    set_marker(
        &ws,
        json!({
            "status": "failed",
            "recipe": RECIPE,
            "books": books,
            "attempts": 1,
            "reason": "transient disk error",
        }),
    );
    dr_samples::v3::write_book(
        ws.library(),
        &dr_samples::v3::a_q(&dr_samples::v3::MappingChoices::default()).unwrap(),
    )
    .unwrap();
    out(
        &ws,
        "book.update",
        json!({ "book": aq_id, "name": "我的阿Q续写" }),
    );
    assert_eq!(
        ensure_built_in(&ws),
        Outcome::Skipped {
            reason: NOT_A_NEW_LIBRARY.into(),
        }
    );
    let on_shelf = shelf(&ws);
    assert_eq!(on_shelf.len(), 1);
    assert_eq!(on_shelf[0].0, *aq_id);
    assert_eq!(on_shelf[0].1, "我的阿Q续写");
    assert_eq!(stored(&ws, &books[0]), 0);

    // 2. Cleanup succeeded (`discard` removed the partial sample and revoked
    //    `OWNER_SCOPE`), then releasing the global `creating` marker failed:
    //    even an unmodified or edited user book later imported under the same
    //    sample ID must never be deleted or overwritten on the next launch.
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let token = "attempt-token-interrupted-1";
    set_marker(
        &ws,
        json!({
            "status": "creating",
            "recipe": RECIPE,
            "books": books,
            "token": token,
            "attempts": 1,
        }),
    );
    ws.library()
        .local_set(OWNER_SCOPE, aq_id, token, Some(aq_id))
        .unwrap();
    dr_samples::v3::write_book(
        ws.library(),
        &dr_samples::v3::a_q(&dr_samples::v3::MappingChoices::default()).unwrap(),
    )
    .unwrap();

    // Fault-inject global marker update so cleanup commits while releasing the
    // `creating` marker fails.
    ws.library()
        .local_write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER fail_samples_marker_update
                 BEFORE INSERT ON local_state
                 WHEN NEW.scope = 'samples' AND NEW.key = 'built-in'
                 BEGIN
                     SELECT RAISE(ABORT, 'simulated disk full on marker release');
                 END;
                 CREATE TRIGGER fail_samples_marker_update_2
                 BEFORE UPDATE ON local_state
                 WHEN NEW.scope = 'samples' AND NEW.key = 'built-in'
                 BEGIN
                     SELECT RAISE(ABORT, 'simulated disk full on marker release');
                 END;",
            )
            .map_err(dr_store::StoreError::from)
        })
        .unwrap();

    let res = ensure_built_in(&ws);
    assert!(
        matches!(res, Outcome::Failed { attempts: 1, .. }),
        "marker release fault returns Failed: {res:?}"
    );
    // Partial sample was cleaned up and its ownership token was revoked, while
    // the global marker remained stuck at `creating`.
    assert_eq!(stored(&ws, aq_id), 0);
    assert_eq!(ws.library().local_get(OWNER_SCOPE, aq_id).unwrap(), None);
    assert_eq!(marker(&ws)["status"], "creating");

    // Clear the disk fault; the author now imports a book with the same sample
    // ID (even completely unmodified!) before the next sample check.
    ws.library()
        .local_write(|tx| {
            tx.execute_batch(
                "DROP TRIGGER fail_samples_marker_update;
                 DROP TRIGGER fail_samples_marker_update_2;",
            )
            .map_err(dr_store::StoreError::from)
        })
        .unwrap();
    let expected_docs = dr_samples::v3::write_book(
        ws.library(),
        &dr_samples::v3::a_q(&dr_samples::v3::MappingChoices::default()).unwrap(),
    )
    .unwrap();

    assert_eq!(
        ensure_built_in(&ws),
        Outcome::Skipped {
            reason: NOT_A_NEW_LIBRARY.into(),
        }
    );
    assert_eq!(stored(&ws, aq_id), expected_docs);
    assert_eq!(stored(&ws, &books[0]), 0);
    assert_eq!(shelf(&ws).len(), 1);
    assert_eq!(shelf(&ws)[0].0, *aq_id);

    // 3. Even under a legacy `creating` marker without `token`, an author-edited
    //    book sharing a sample ID is preserved and never discarded.
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    set_marker(
        &ws,
        json!({ "status": "creating", "recipe": RECIPE, "books": books, "attempts": 1 }),
    );
    dr_samples::v3::write_book(
        ws.library(),
        &dr_samples::v3::a_q(&dr_samples::v3::MappingChoices::default()).unwrap(),
    )
    .unwrap();
    out(
        &ws,
        "book.update",
        json!({ "book": aq_id, "name": "作者改过的阿Q" }),
    );
    assert_eq!(
        ensure_built_in(&ws),
        Outcome::Skipped {
            reason: NOT_A_NEW_LIBRARY.into(),
        }
    );
    assert_eq!(shelf(&ws)[0].1, "作者改过的阿Q");

    // 4. Unknown recipe or non-sample book ID in marker is refused as
    //    `UNKNOWN_MARKER` without touching any stored book.
    let dir = tempfile::tempdir().unwrap();
    let ws = open(dir.path());
    let user_book = out(&ws, "project.create", json!({ "name": "独立作品" }))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    set_marker(
        &ws,
        json!({
            "status": "creating",
            "recipe": RECIPE,
            "books": [user_book],
            "attempts": 1,
        }),
    );
    assert_eq!(
        ensure_built_in(&ws),
        Outcome::Skipped {
            reason: UNKNOWN_MARKER.into(),
        }
    );
    assert_eq!(shelf(&ws).len(), 1);
    assert_eq!(shelf(&ws)[0].0, user_book);
}
