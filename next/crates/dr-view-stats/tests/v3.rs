use dr_view_stats::{
    model::Live,
    v3::{self, Scope},
};
use dr_workspace::{Actor, Workspace};
use serde_json::{Value, json};

fn fixture() -> (tempfile::TempDir, Workspace, String) {
    let dir = tempfile::tempdir().unwrap();
    let store =
        dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev")).unwrap();
    let made = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = made.books[0].book_id().to_string();
    made.write_to(&store).unwrap();
    for doc in store.docs(Some(&book), None).unwrap() {
        store.reindex_doc(&doc.doc_id).unwrap();
    }
    store.close().unwrap();
    let ws = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    (dir, ws, book)
}
fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input).unwrap()["output"].clone()
}

#[test]
fn manuscript_uses_residence_and_live_prose_once_per_module() {
    let (_dir, ws, book) = fixture();
    let before = ws.observe(&format!("book:{book}")).unwrap().version;
    let data = v3::load(&ws, &book, Scope::Book).unwrap();
    assert!(data.entries > 0);
    assert_eq!(data.documents.len(), data.entries);
    assert!(
        data.documents
            .iter()
            .all(|d| d.module.as_deref() == Some("mod-prose"))
    );
    let first = data.documents[0].clone();
    let entry = first.entry.clone().unwrap();
    let one = v3::load(
        &ws,
        &book,
        Scope::Entry {
            id: entry.clone(),
            module: Some("mod-prose".into()),
        },
    )
    .unwrap();
    assert_eq!(one.documents, vec![first.clone()]);
    assert!(one.shape.unwrap().paragraphs > 0);
    assert_eq!(ws.observe(&format!("book:{book}")).unwrap().version, before);
    let baseline = data.book_words(&Live::default()).unwrap();
    call(&ws, "entry.trash", json!({"book":book,"id":entry}));
    let trashed = v3::load(&ws, &book, Scope::Book).unwrap();
    assert_eq!(trashed.entries + 1, data.entries);
    assert_eq!(
        trashed.book_words(&Live::default()).unwrap().words + first.metrics.unwrap().words,
        baseline.words
    );
    call(&ws, "entry.restore", json!({"book":book,"id":entry}));
    assert_eq!(
        v3::load(&ws, &book, Scope::Book)
            .unwrap()
            .book_words(&Live::default()),
        Some(baseline)
    );
    let mut live = Live::default();
    live.docs.insert(
        first.id.clone(),
        dr_text::TextMetrics { words: 7, chars: 7 },
    );
    assert_eq!(one.words(&live).unwrap().words, 7);
    assert_eq!(
        data.book_words(&live).unwrap().words,
        baseline.words - first.metrics.unwrap().words + 7
    );
    // A second pending document cannot be hidden by a ready live document.
    let mut pending = data.manuscript.clone();
    pending[1].metrics = None;
    assert!(v3::total(&pending, &live).is_none());
    ws.shutdown().unwrap();
}

/// X-ent2-5: with 「成书」 off a chapter open in an editor was counted twice,
/// as stored and as the editor has it.
#[test]
fn an_open_chapter_counts_once_with_or_without_a_manuscript() {
    let (_dir, ws, book) = fixture();
    let with = v3::load(&ws, &book, Scope::Book).unwrap();
    let bar = with.rhythm_bars().iter().find(|b| b.words > 0).unwrap();
    let entry = bar.entry_id.clone();
    let words = bar.words;
    let mut live = Live::default();
    let open = with.documents.iter().find(|d| d.id == bar.docs[0].0);
    let open = open.unwrap();
    live.docs.insert(open.id.clone(), open.metrics.unwrap());
    assert_eq!(bar.effective_words(&live), words);
    call(&ws, "project.update", json!({"book":book,"has_book":false}));
    let without = v3::load(&ws, &book, Scope::Book).unwrap();
    assert!(!without.has_book);
    let bars = without.rhythm_bars();
    let bar = bars.iter().find(|b| b.entry_id == entry).unwrap();
    assert_eq!(bar.words, words);
    assert_eq!(bar.effective_words(&live), words);
}

#[test]
fn material_and_nonmanuscript_entry_never_fall_back_to_whole_book() {
    let (_dir, ws, book) = fixture();
    let entries = call(&ws, "entry.list", json!({"book":book,"all":true}));
    let idea = entries
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["template"] == "tpl-idea")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let book_data = v3::load(&ws, &book, Scope::Book).unwrap();
    let one = v3::load(
        &ws,
        &book,
        Scope::Entry {
            id: idea.into(),
            module: None,
        },
    )
    .unwrap();
    assert!(!one.documents.is_empty());
    assert!(
        one.documents
            .iter()
            .all(|d| !book_data.manuscript.contains(d))
    );
    let note = entries
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["template"] == "tpl-note")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let note_data = v3::load(
        &ws,
        &book,
        Scope::Entry {
            id: note.into(),
            module: Some("mod-prose".into()),
        },
    )
    .unwrap();
    assert_eq!(note_data.documents.len(), 1);
    assert_eq!(note_data.documents[0].id, format!("body:{note}/mod-prose"));
    call(
        &ws,
        "entry_template.put",
        json!({
            "book": book,
            "template": {
                "id": "tpl-custom-media",
                "name": "自定义媒体",
                "modules": [{"id": "mod-media", "kind": "media", "name": "附件"}]
            }
        }),
    );
    call(
        &ws,
        "asset.put",
        json!({
            "book": book,
            "id": "00000000-0000-7000-8000-000000000081",
            "kind": "image",
            "mime": "image/png",
            "size": 68,
            "sha256": "0000000000000000000000000000000000000000000000000000000000000081",
            "width": 16,
            "height": 16
        }),
    );
    let media_entry = call(
        &ws,
        "entry.create",
        json!({"book": book, "template": "tpl-custom-media", "title": "附图"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let media_item = "00000000-0000-7000-8000-000000000082";
    call(
        &ws,
        "module.put_media",
        json!({
            "book": book,
            "entry": media_entry,
            "module": "mod-media",
            "item": {"id": media_item, "asset": "00000000-0000-7000-8000-000000000081"}
        }),
    );
    let mat = v3::load(&ws, &book, Scope::Material(media_item.into())).unwrap();
    assert!(mat.documents.is_empty());
    assert_eq!(
        mat.book_words(&Live::default()),
        book_data.book_words(&Live::default())
    );
    assert!(v3::load(&ws, &book, Scope::Material("missing".into())).is_err());
    let field = v3::load(
        &ws,
        &book,
        Scope::Entry {
            id: idea.into(),
            module: Some("mod-fields".into()),
        },
    )
    .unwrap();
    assert_eq!(field.words(&Live::default()).unwrap().words, 0);
    assert!(
        v3::load(
            &ws,
            &book,
            Scope::Entry {
                id: "missing".into(),
                module: None
            }
        )
        .is_err()
    );
    ws.shutdown().unwrap();
}

#[gpui::test]
fn changing_the_front_page_keeps_the_latest_scope(cx: &mut gpui::TestAppContext) {
    use gpui::{Context, ParentElement as _, Render, Styled as _, Window};
    use std::time::{Duration, Instant};
    struct Root {
        book: String,
        scope: Scope,
    }
    impl Render for Root {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
            gpui::div()
                .size_full()
                .child(dr_view_stats::v3_panel::panel(
                    "v3-stats-test",
                    &self.book,
                    self.scope.clone(),
                    dr_i18n::Locale::En,
                    dr_i18n::Platform::Mac,
                    None,
                    cx,
                ))
        }
    }
    let (_dir, ws, book) = fixture();
    let data = v3::load(&ws, &book, Scope::Book).unwrap();
    let selected = Scope::Entry {
        id: data.documents[0].entry.clone().unwrap(),
        module: Some("mod-prose".into()),
    };
    cx.executor().allow_parking();
    cx.update(|cx| dr_view_stats::init(Some(ws), cx));
    let (root, cx) = cx.add_window_view(move |_, _| Root {
        book,
        scope: Scope::Book,
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    // Replace the requested scope while the book read is still waiting.
    root.update(cx, |r, cx| {
        r.scope = selected.clone();
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let view = cx
        .update(|_, cx| dr_view_stats::v3_panel::view("v3-stats-test", cx))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        if view.read_with(cx, |v, _| v.loaded().is_some_and(|d| d.scope == selected)) {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        view.read_with(cx, |v, _| v.loaded().unwrap().documents.len()),
        1
    );
    cx.update(|_, cx| dr_view_stats::release(cx));
    assert!(
        cx.update(|_, cx| dr_view_stats::v3_panel::view("v3-stats-test", cx))
            .is_none()
    );
}

/// A day without words is not a run of 0 days.
#[gpui::test]
fn a_day_without_words_says_nothing_is_written_yet(cx: &mut gpui::TestAppContext) {
    use gpui::{Context, ParentElement as _, Render, Styled as _, Window};
    use std::time::{Duration, Instant};
    struct Root(String);
    impl Render for Root {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
            gpui::div()
                .size_full()
                .child(dr_view_stats::v3_panel::panel(
                    "v3-stats-streak",
                    &self.0,
                    Scope::Book,
                    dr_i18n::Locale::En,
                    dr_i18n::Platform::Mac,
                    None,
                    cx,
                ))
        }
    }
    let (_dir, ws, book) = fixture();
    let device = "device-0123456789abcdef01234567";
    let today = dr_view_stats::clock::today().to_string();
    let words = json!({"book": book, "device": device, "day": today, "words": 12});
    cx.executor().allow_parking();
    cx.update(|cx| dr_view_stats::init(Some(ws.clone()), cx));
    let (_root, cx) = cx.add_window_view(|_, _| Root(book));
    let mut wait = |selector: &'static str| {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            cx.executor().advance_clock(Duration::from_millis(50));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx)
            });
            if cx.debug_bounds(selector).is_some() {
                break;
            }
            assert!(Instant::now() < deadline, "{selector}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    wait("stats-streak-Not yet today");
    call(&ws, "writing_day.record", words);
    wait("stats-streak-1 days");
}

#[test]
fn writing_days_follow_only_manuscript_modules_and_survive_reopening() {
    use dr_view_stats::recorder::{Source, Tracker, WorkspaceSource};
    use std::time::{Duration, Instant};
    let (_dir, ws, book) = fixture();
    let day = dr_model::Day::parse("2026-11-10").unwrap();
    let device = "g4-synthetic-recorder";
    let source = WorkspaceSource {
        ws: ws.clone(),
        device: Some(device.into()),
    };
    let original = v3::load_at(&ws, &book, Scope::Book, &day).unwrap();
    let first = original.manuscript[0].clone();
    let stored = source.stored(&book, &day);
    let mut tracker = Tracker::new(source);
    assert!(tracker.track(&book, &day));
    let before = tracker.today(&book).unwrap();
    assert_eq!(before, stored);
    let paragraph = ws
        .prose_session(&first.id)
        .unwrap()
        .reader()
        .view()
        .paragraphs()
        .find(|p| !p.text().is_empty())
        .unwrap();
    let text = paragraph.text();
    let now = Instant::now();
    tracker.prose(&first.id, Some(&book), true, &day, now);
    call(
        &ws,
        "prose.replace",
        json!({"doc":first.id,"block_id":paragraph.id,
        "find":text,"replace":format!("{text} {text}")}),
    );
    ws.library().reindex_doc(&first.id).unwrap();
    tracker.indexed(&first.id, &day, now);
    let after = tracker.today(&book).unwrap();
    assert!(after > before);
    // Imported, off-manuscript and hidden documents never become local writing.
    let entries = call(&ws, "entry.list", json!({"book":book,"all":true}));
    let idea = entries
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["template"] == "tpl-idea")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let off = v3::load_at(
        &ws,
        &book,
        Scope::Entry {
            id: idea.into(),
            module: None,
        },
        &day,
    )
    .unwrap();
    for document in off.documents {
        tracker.prose(&document.id, Some(&book), true, &day, now);
        tracker.indexed(&document.id, &day, now);
    }
    call(&ws, "entry.trash", json!({"book":book,"id":first.entry}));
    tracker.chapters_changed(&book, &day, now);
    call(&ws, "entry.restore", json!({"book":book,"id":first.entry}));
    tracker.chapters_changed(&book, &day, now);
    assert_eq!(tracker.today(&book), Some(after));
    tracker.persist(now, Duration::ZERO);
    let mut reopened = Tracker::new(WorkspaceSource {
        ws: ws.clone(),
        device: Some(device.into()),
    });
    assert!(reopened.track(&book, &day));
    assert_eq!(reopened.today(&book), Some(after));
    let days = v3::load_at(&ws, &book, Scope::Book, &day).unwrap().days;
    assert_eq!(days.today, original.days.today + after - stored);
    assert_eq!(days.days.last().unwrap().words, days.today);
    ws.close();
}

#[gpui::test]
fn bookless_project_hides_word_counts_targets_and_evicts_recorder(cx: &mut gpui::TestAppContext) {
    use dr_view_stats::{
        load_progress,
        recorder::{Tracker, WorkspaceSource},
    };
    use std::time::{Duration, Instant};

    let (_dir, ws, book) = fixture();
    let day = dr_model::Day::parse("2026-11-12").unwrap();
    call(
        &ws,
        "project.update",
        json!({"book": book, "word_target": 50000, "daily_word_target": 1200}),
    );
    let before = v3::load_at(&ws, &book, Scope::Book, &day).unwrap();
    assert!(before.has_book);
    assert_eq!(before.word_target, Some(50000));
    assert_eq!(before.daily_word_target, Some(1200));
    let first_entry = before.manuscript[0].entry.clone().unwrap();
    let first_doc = before.manuscript[0].id.clone();

    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_view_stats::init(Some(ws.clone()), cx);
        dr_view_stats::track_book(&book, cx);
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while cx
        .update(|cx| dr_view_stats::today_live(&book, cx))
        .is_none()
    {
        assert!(
            Instant::now() < deadline,
            "recorder did not start tracking book"
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    // Disable `成书` (`has_book: false`).
    call(
        &ws,
        "project.update",
        json!({"book": book, "has_book": false}),
    );

    let after_book = v3::load_at(&ws, &book, Scope::Book, &day).unwrap();
    assert!(!after_book.has_book);
    assert!(after_book.manuscript.is_empty());
    assert_eq!(after_book.entries, 0);
    assert_eq!(after_book.book_words(&Live::default()), None);
    assert_eq!(after_book.words(&Live::default()), None);
    assert_eq!(after_book.word_target, None);
    assert_eq!(after_book.daily_word_target, None);
    assert_eq!(after_book.days.today, 0);
    assert!(after_book.days.days.is_empty());

    let after_entry = v3::load_at(
        &ws,
        &book,
        Scope::Entry {
            id: first_entry,
            module: Some("mod-prose".into()),
        },
        &day,
    )
    .unwrap();
    assert!(!after_entry.has_book);
    assert_eq!(after_entry.words(&Live::default()), None);
    assert_eq!(after_entry.book_words(&Live::default()), None);
    assert_eq!(after_entry.shape, None);

    let progress = load_progress(&ws, &book, &day, Some(500)).unwrap();
    assert!(!progress.counted);
    assert_eq!(progress.words, 0);
    assert_eq!(progress.word_target, None);
    assert_eq!(progress.book, None);
    assert_eq!(progress.today, 0);
    assert_eq!(progress.daily_word_target, None);
    assert_eq!(progress.daily, None);
    assert_eq!(progress.week, 0);
    assert_eq!(progress.streak, 0);

    // Both `Recorder` and `Tracker` stop tracking and refuse to re-track a bookless project.
    let deadline = Instant::now() + Duration::from_secs(5);
    while cx
        .update(|cx| dr_view_stats::today_live(&book, cx))
        .is_some()
    {
        assert!(
            Instant::now() < deadline,
            "recorder did not evict bookless project"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut tracker = Tracker::new(WorkspaceSource {
        ws: ws.clone(),
        device: Some("device-bookless-check00000000".into()),
    });
    assert!(!tracker.track(&book, &day));
    tracker.prose(&first_doc, Some(&book), true, &day, Instant::now());
    tracker.indexed(&first_doc, &day, Instant::now());
    assert_eq!(tracker.today(&book), None);

    cx.update(dr_view_stats::release);
    ws.close();
}

#[gpui::test]
fn warm_hydrates_loaded_and_revisiting_cached_scope_preserves_data_immediately(
    cx: &mut gpui::TestAppContext,
) {
    use std::time::{Duration, Instant};

    let (_dir, ws, book) = fixture();
    let expected_book = v3::load(&ws, &book, Scope::Book).unwrap();
    let entry_scope = Scope::Entry {
        id: expected_book.documents[0].entry.clone().unwrap(),
        module: Some("mod-prose".into()),
    };

    cx.executor().allow_parking();
    cx.update(|cx| dr_view_stats::init(Some(ws.clone()), cx));

    let id = "v3-stats-warm-test";
    cx.update(|cx| {
        dr_view_stats::v3_panel::warm(
            id,
            "",
            Scope::Book,
            dr_i18n::Locale::En,
            dr_i18n::Platform::Mac,
            cx,
        );
    });
    assert!(
        cx.update(|cx| dr_view_stats::v3_panel::view(id, cx))
            .is_none()
    );

    cx.update(|cx| {
        dr_view_stats::v3_panel::warm(
            id,
            &book,
            Scope::Book,
            dr_i18n::Locale::En,
            dr_i18n::Platform::Mac,
            cx,
        );
    });
    let view = cx
        .update(|cx| dr_view_stats::v3_panel::view(id, cx))
        .expect("warm should create and register the stats view");

    let wait_scope = |cx: &mut gpui::TestAppContext, want: &Scope| {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            cx.executor().advance_clock(Duration::from_millis(50));
            cx.run_until_parked();
            if view.read_with(cx, |v, _| v.loaded().is_some_and(|d| &d.scope == want)) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for stats scope {want:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    wait_scope(cx, &Scope::Book);
    assert_eq!(
        view.read_with(cx, |v, _| v.loaded().unwrap().documents.len()),
        expected_book.documents.len()
    );

    cx.update(|cx| {
        dr_view_stats::v3_panel::warm(
            id,
            &book,
            entry_scope.clone(),
            dr_i18n::Locale::En,
            dr_i18n::Platform::Mac,
            cx,
        );
    });
    wait_scope(cx, &entry_scope);
    assert_eq!(
        view.read_with(cx, |v, _| v.loaded().unwrap().documents.len()),
        1
    );

    cx.update(|cx| {
        dr_view_stats::v3_panel::warm(
            id,
            &book,
            Scope::Book,
            dr_i18n::Locale::En,
            dr_i18n::Platform::Mac,
            cx,
        );
    });
    assert_eq!(
        view.read_with(cx, |v, _| v
            .loaded()
            .map(|d| (d.scope.clone(), d.documents.len()))),
        Some((Scope::Book, expected_book.documents.len())),
        "revisiting a cached scope must preserve its data immediately without flashing None or stale scope"
    );

    cx.update(|cx| {
        dr_view_stats::v3_panel::warm(
            id,
            "uncached-other-book",
            Scope::Book,
            dr_i18n::Locale::En,
            dr_i18n::Platform::Mac,
            cx,
        );
    });
    assert!(
        view.read_with(cx, |v, _| v.loaded().is_none()),
        "switching to an uncached book clears stale data from the previous book"
    );
    cx.update(|cx| {
        dr_view_stats::v3_panel::warm(
            id,
            &book,
            entry_scope.clone(),
            dr_i18n::Locale::En,
            dr_i18n::Platform::Mac,
            cx,
        );
    });
    assert_eq!(
        view.read_with(cx, |v, _| v
            .loaded()
            .map(|d| (d.scope.clone(), d.documents.len()))),
        Some((entry_scope.clone(), 1)),
        "returning to a cached (book, scope) must restore cached data immediately without wiping loaded to None"
    );

    wait_scope(cx, &entry_scope);
    cx.update(dr_view_stats::release);
    ws.close();
}
