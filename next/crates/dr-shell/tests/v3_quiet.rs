//! The window reads the book's lists again when the book's content changed.
//! The writing-day recorder writes once a minute and every saved entry
//! checkpoint once, both to documents beside the book (`stats:<book>`,
//! `checkpoints:<book>`): neither is a commit to the book document, and
//! neither changes anything the lists hold.
use std::rc::Rc;
use std::time::{Duration, Instant};

use dr_shell::{Services, SettingsFile, ShellInfo, Workspace as Shell};
use dr_workspace::{Actor, Workspace};
use gpui::VisualTestContext;
use serde_json::{Value, json};

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

fn seed() -> (tempfile::TempDir, Workspace, String) {
    seeded(false)
}

/// With its index: else the catch-up that starts with the library writes it,
/// and the window reads the book once more for that, whenever it is done.
fn seed_indexed() -> (tempfile::TempDir, Workspace, String) {
    seeded(true)
}

fn seeded(indexed: bool) -> (tempfile::TempDir, Workspace, String) {
    let dir = tempfile::tempdir().unwrap();
    let store =
        dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev")).unwrap();
    let made = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let id = made.books[0].book_id().to_string();
    made.write_to(&store).unwrap();
    if indexed {
        store.rebuild_stale_indexes().unwrap();
        assert!(store.stale_index_docs().unwrap().is_empty());
    }
    store.close().unwrap();
    let ws = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    (dir, ws, id)
}

/// Lets the holder threads' events reach the window, several times over.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..12 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
}

#[gpui::test]
fn a_writing_day_or_a_saved_checkpoint_does_not_read_the_book_again(cx: &mut gpui::TestAppContext) {
    let (_dir, lib, id) = seed_indexed();
    let doc = format!("book:{id}");
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(id.clone()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    let wait = |cx: &mut VisualTestContext, what: &str, done: &dyn Fn(&Shell) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            if view.read_with(cx, |ws, _| done(ws)) {
                break;
            }
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    wait(cx, "the book is read when the window opens", &|ws| {
        ws.book.v3().is_some()
    });
    settle(cx);
    let (reads, snapshot, revision, chapter) = view.read_with(cx, |ws, _| {
        let b = ws.book.v3().unwrap();
        (
            ws.book_reads,
            ws.book.clone(),
            b.revision.clone(),
            b.entries
                .iter()
                .find(|e| e.template.as_deref() == Some("tpl-chapter"))
                .unwrap()
                .id
                .to_string(),
        )
    });
    assert_eq!(lib.version(&doc).unwrap(), revision);

    // Writes that are none of the book's content: this device's writing
    // day, an automatic checkpoint of a chapter, one the author saved. None
    // of them is a commit to the book document. (What arrives from another
    // device goes to the same documents: dr-workspace's
    // `changes_from_another_device_reach_the_document_they_belong_to`.)
    let mut commits = 0;
    let mut moved = |what: &str, before: String| {
        assert_eq!(lib.version(&doc).unwrap(), before, "{what}");
        commits += 1;
    };
    for words in [40, 95, 130] {
        let before = lib.version(&doc).unwrap();
        call(
            &lib,
            "writing_day.record",
            json!({"book": id, "device": "device-000000000000000000000001",
                "day": "2026-11-12", "words": words}),
        );
        moved("a writing day", before);
    }
    let before = lib.version(&doc).unwrap();
    call(
        &lib,
        "entry_snapshot.capture",
        json!({"book": id, "entry": chapter, "reason": "close"}),
    );
    moved("a saved checkpoint", before);
    let before = lib.version(&doc).unwrap();
    call(
        &lib,
        "entry_snapshot.create",
        json!({"book": id, "entry": chapter}),
    );
    moved("a checkpoint the author saved", before);
    assert_eq!(commits, 5);

    settle(cx);
    view.read_with(cx, |ws, _| {
        assert_eq!(
            ws.book_reads, reads,
            "commits that are not content read the book again"
        );
        assert!(Rc::ptr_eq(&ws.book, &snapshot), "the lists were replaced");
        assert_eq!(ws.book.v3().unwrap().revision, revision);
    });
    assert_eq!(lib.version(&doc).unwrap(), revision);

    // The book's content: read again, once, and the lists carry the change
    // (and are as new as the document).
    call(
        &lib,
        "entry.update",
        json!({"book": id, "id": chapter, "title": "Synthetic renamed"}),
    );
    wait(cx, "a renamed chapter reaches the window", &|ws| {
        ws.book.v3().is_some_and(|b| {
            b.entries
                .iter()
                .any(|e| e.id.as_str() == chapter && e.title == "Synthetic renamed")
        })
    });
    settle(cx);
    view.read_with(cx, |ws, _| {
        assert_eq!(ws.book_reads, reads + 1);
        assert!(!Rc::ptr_eq(&ws.book, &snapshot));
        assert_eq!(
            ws.book.v3().unwrap().revision,
            lib.version(&doc).unwrap(),
            "the lists are read at the document's latest version"
        );
    });
}

/// The writes one working day makes, at the rates of the aging model
/// (docs/rust-rewrite/spikes/history-aging.md: three years, two devices, per
/// working day): 62 of the writing-day recorder and 16 saved checkpoints,
/// beside the book document, and 17 changes to the book's content, in it. They come minutes apart,
/// so each is let through before the next.
#[gpui::test]
fn a_day_of_writing_reads_the_book_once_for_each_change_to_its_content(
    cx: &mut gpui::TestAppContext,
) {
    let (_dir, lib, id) = seed_indexed();
    let doc = format!("book:{id}");
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(id.clone()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    // The window's lists are as new as the book document.
    let current = |cx: &mut VisualTestContext| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            let live = lib.version(&doc).unwrap();
            if view.read_with(cx, |ws, _| ws.book.v3().is_some_and(|b| b.revision == live)) {
                break;
            }
            assert!(Instant::now() < deadline, "the book was not read again");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    current(cx);
    settle(cx);
    let chapters: Vec<String> = view.read_with(cx, |ws, _| {
        ws.book
            .v3()
            .unwrap()
            .entries
            .iter()
            .filter(|e| e.template.as_deref() == Some("tpl-chapter"))
            .take(2)
            .map(|e| e.id.to_string())
            .collect()
    });
    // Each chapter's first point may create bodies it has not written yet.
    for chapter in &chapters {
        call(
            &lib,
            "entry_snapshot.create",
            json!({"book": id, "entry": chapter}),
        );
    }
    settle(cx);
    let reads = view.read_with(cx, |ws, _| ws.book_reads);

    let (mut days, mut points, mut content) = (0, 0, 0);
    let commit = |cx: &mut VisualTestContext, counted: &mut usize, name: &str, input: Value| {
        let before = lib.version(&doc).unwrap();
        call(&lib, name, input);
        let content = !matches!(name, "writing_day.record" | "entry_snapshot.capture");
        assert_eq!(
            lib.version(&doc).unwrap() != before,
            content,
            "{name}: only the book's content commits to the book document"
        );
        *counted += 1;
        // Minutes pass before the next: whatever this one asked for is done.
        for _ in 0..4 {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
        cx.run_until_parked();
    };
    let change_content = |n: usize| match n % 3 {
        0 => (
            "entry.update",
            json!({"book": id, "id": chapters[0], "title": format!("Synthetic title {n}")}),
        ),
        1 => (
            "fact.put",
            json!({"book": id, "key": format!("Synthetic fact {n}"), "value": "Synthetic"}),
        ),
        _ => (
            "book.update",
            json!({"book": id, "summary": format!("Synthetic summary {n}")}),
        ),
    };
    for minute in 0..62 {
        commit(
            cx,
            &mut days,
            "writing_day.record",
            json!({"book": id, "device": "device-000000000000000000000001",
                "day": "2026-11-12", "words": 40 * (minute + 1)}),
        );
        if minute % 4 == 1 {
            let chapter = &chapters[points % 2];
            // The chapter's text moved on (another document), then its point.
            call(
                &lib,
                "module.set_prose",
                json!({"book": id, "owner": chapter, "module": "mod-prose",
                    "paragraphs": [{"text": format!("Synthetic text {minute}")}]}),
            );
            commit(
                cx,
                &mut points,
                "entry_snapshot.capture",
                json!({"book": id, "entry": chapter, "reason": "close"}),
            );
        }
        if minute % 4 == 3 || minute >= 60 {
            let (name, input) = change_content(content);
            commit(cx, &mut content, name, input);
            current(cx);
        }
    }
    assert_eq!((days, points, content), (62, 16, 17));
    settle(cx);
    current(cx);
    assert_eq!(
        view.read_with(cx, |ws, _| ws.book_reads) - reads,
        17,
        "95 writes, 17 of them to the book's content"
    );
}

/// r1206 IX: words written while nobody held the chapter open (the samples,
/// an imported project, a Markdown file written back) are indexed by
/// dr-store's background catch-up. The book document does not change; the
/// window reads the book again once the catch-up announces it, once for the
/// run, and takes it although its revision is the same: the chapter's words
/// on the cards are the new ones.
#[gpui::test]
fn words_indexed_in_the_background_reach_the_window(cx: &mut gpui::TestAppContext) {
    let (_dir, lib, id) = seed();
    let doc = format!("book:{id}");
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(id.clone()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    let wait = |cx: &mut VisualTestContext, what: &str, done: &dyn Fn(&Shell) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            cx.run_until_parked();
            if view.read_with(cx, |ws, _| done(ws)) {
                break;
            }
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    wait(cx, "the book is read when the window opens", &|ws| {
        ws.book.v3().is_some()
    });
    // A chapter's body that nothing has open.
    let body = lib
        .library()
        .docs(Some(&id), Some("body"))
        .unwrap()
        .into_iter()
        .map(|d| d.doc_id)
        .next_back()
        .expect("a body");
    let entry = body["body:".len()..].split_once('/').unwrap().0.to_owned();
    // What the index holds for the entry's bodies.
    let indexed = |entry: &str| -> u64 {
        let prefix = format!("body:{entry}/");
        lib.library()
            .docs(Some(&id), Some("body"))
            .unwrap()
            .into_iter()
            .filter(|d| d.doc_id.starts_with(&prefix))
            .filter_map(|d| lib.library().doc_stats(&d.doc_id).unwrap())
            .map(|s| s.words)
            .sum()
    };
    // The seed is written without its index: the catch-up that starts with
    // the library indexes it first and the window takes the words it
    // announces. Measured from there.
    wait(
        cx,
        "the seed is indexed and its words reach the window",
        &|ws| {
            lib.library().stale_index_docs().unwrap().is_empty()
                && ws.book.v3().unwrap().entry_words(&entry) == indexed(&entry)
        },
    );
    settle(cx);
    let (reads, words, revision) = view.read_with(cx, |ws, _| {
        let b = ws.book.v3().unwrap();
        (ws.book_reads, b.entry_words(&entry), b.revision.clone())
    });

    let parsed: dr_model::DocId = body.parse().unwrap();
    let handle = lib
        .library()
        .open_doc(&body, dr_store::OpenDoc::Existing)
        .unwrap();
    handle
        .write(dr_store::Origin::Import, move |raw| {
            let prose = dr_doc::prose::BorrowedProse::new(raw, &parsed).unwrap();
            prose.txn().insert_text(0, "一二三四五六七八九十").unwrap();
        })
        .unwrap();
    // Let go before its holder's idle spell came: nobody derives it but
    // the catch-up.
    handle.close();

    wait(cx, "the chapter's new words reach the window", &|ws| {
        ws.book.v3().unwrap().entry_words(&entry) > words
    });
    settle(cx);
    view.read_with(cx, |ws, _| {
        assert_eq!(ws.book_reads, reads + 1, "read again once for the run");
        assert_eq!(ws.book.v3().unwrap().revision, revision);
        assert_eq!(ws.book.v3().unwrap().entry_words(&entry), indexed(&entry));
    });
    assert_eq!(
        lib.version(&doc).unwrap(),
        revision,
        "the book document did not move"
    );

    // Written while something holds it open: its words come too, and the
    // book is not read for them.
    let (reads, words) = view.read_with(cx, |ws, _| {
        (ws.book_reads, ws.book.v3().unwrap().entry_words(&entry))
    });
    let parsed: dr_model::DocId = body.parse().unwrap();
    let handle = lib
        .library()
        .open_doc(&body, dr_store::OpenDoc::Existing)
        .unwrap();
    handle
        .write(dr_store::Origin::User, move |raw| {
            let prose = dr_doc::prose::BorrowedProse::new(raw, &parsed).unwrap();
            prose.txn().insert_text(0, "一二三四五").unwrap();
        })
        .unwrap();
    wait(
        cx,
        "the words of the open chapter reach the window",
        &|ws| ws.book.v3().unwrap().entry_words(&entry) == words + 5,
    );
    view.read_with(cx, |ws, _| assert_eq!(ws.book_reads, reads));
    handle.close();
}

#[gpui::test]
fn comment_body_only_edits_do_not_read_the_book_again(cx: &mut gpui::TestAppContext) {
    let (_dir, lib, id) = seed_indexed();
    let doc = format!("book:{id}");
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(id.clone()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    let wait = |cx: &mut VisualTestContext, what: &str, done: &dyn Fn(&Shell) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            if view.read_with(cx, |ws, _| done(ws)) {
                break;
            }
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    wait(cx, "the book is read when the window opens", &|ws| {
        ws.book.v3().is_some()
    });
    settle(cx);

    let (reads_before_create, chapter) = view.read_with(cx, |ws, _| {
        let b = ws.book.v3().unwrap();
        (
            ws.book_reads,
            b.entries
                .iter()
                .find(|e| e.template.as_deref() == Some("tpl-chapter"))
                .unwrap()
                .id
                .to_string(),
        )
    });

    let cid = call(
        &lib,
        "comment.create",
        json!({
            "book": id,
            "target": {"kind": "entry", "id": chapter},
            "body": "Initial review comment",
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    wait(cx, "created comment reloads BookV3", &|ws| {
        ws.book
            .v3()
            .is_some_and(|b| b.entry_title_comments(&chapter).contains(&cid))
    });
    settle(cx);
    let (reads_after_create, snapshot_after_create) =
        view.read_with(cx, |ws, _| (ws.book_reads, ws.book.clone()));
    assert_eq!(reads_after_create, reads_before_create + 1);

    let version_before_plain = lib.version(&doc).unwrap();
    call(
        &lib,
        "comment.update",
        json!({"book": id, "id": cid, "body": "Edited plain comment body"}),
    );
    assert_ne!(
        lib.version(&doc).unwrap(),
        version_before_plain,
        "plain body edit commits to the book document"
    );
    settle(cx);
    view.read_with(cx, |ws, _| {
        assert_eq!(
            ws.book_reads, reads_after_create,
            "plain comment body edit must skip redundant BookV3 reload"
        );
        assert!(Rc::ptr_eq(&ws.book, &snapshot_after_create));
    });

    let version_before_rich = lib.version(&doc).unwrap();
    call(
        &lib,
        "comment.update",
        json!({
            "book": id,
            "id": cid,
            "body": {
                "blocks": [
                    {"runs": [{"text": "Edited rich comment body", "marks": {"bold": true}}]}
                ]
            }
        }),
    );
    assert_ne!(
        lib.version(&doc).unwrap(),
        version_before_rich,
        "rich body edit commits to the book document"
    );
    settle(cx);
    view.read_with(cx, |ws, _| {
        assert_eq!(
            ws.book_reads, reads_after_create,
            "rich comment body edit must skip redundant BookV3 reload"
        );
        assert!(Rc::ptr_eq(&ws.book, &snapshot_after_create));
    });

    call(
        &lib,
        "comment.update",
        json!({"book": id, "id": cid, "status": "resolved"}),
    );
    wait(cx, "resolved comment reloads BookV3", &|ws| {
        ws.book
            .v3()
            .is_some_and(|b| !b.entry_title_comments(&chapter).contains(&cid))
    });
    settle(cx);
    let reads_after_resolve = view.read_with(cx, |ws, _| {
        assert!(!Rc::ptr_eq(&ws.book, &snapshot_after_create));
        ws.book_reads
    });
    assert_eq!(reads_after_resolve, reads_after_create + 1);

    call(&lib, "comment.delete", json!({"book": id, "id": cid}));
    wait(cx, "deleted comment reloads BookV3", &|ws| {
        ws.book_reads > reads_after_resolve
    });
    settle(cx);
    view.read_with(cx, |ws, _| {
        assert_eq!(ws.book_reads, reads_after_resolve + 1);
    });
}
