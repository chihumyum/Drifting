//! The recorder over a real library: the author's prose change, once the
//! index has it, becomes this device's words for today in the book
//! document, under the 0.1 writing-day key; a body template's never does.

use std::time::{Duration, Instant};

use dr_view_stats::Recorder;
use dr_workspace::{Actor, Workspace, WorkspaceOptions};
use serde_json::{Value, json};

fn out(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input).expect(name)["output"].clone()
}

#[test]
fn the_authors_words_are_stored_for_today() {
    let dir = tempfile::tempdir().unwrap();
    let device = dr_store::Device::open_with_machine_id(dir.path().join("device"), None).unwrap();
    let key = device.writing_device_key();
    let mut options = dr_workspace::library_options("0.2.0-dev");
    options.device = Some(device);
    let lib = dr_store::Library::open(dir.path().join("library"), options).unwrap();
    let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    assert_eq!(ws.writing_device().as_deref(), Some(key.as_str()));

    let book = out(&ws, "project.create", json!({"name": "Book"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let chapter = out(
        &ws,
        "entry.create", json!({"book": book, "parent": dr_testkit::seed::acceptance::novel_root(&ws, &book, "tpl-manuscript"), "template": "tpl-chapter", "title": "One", "bodies": {"mod-prose": "钟楼在镇口。"}}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let doc = format!("body:{chapter}/mod-prose");
    ws.library().reindex_doc(&doc).unwrap();

    let recorder = Recorder::over(&ws, |_| {});
    recorder.track(&book);
    // The recorder reads the book's words on its own thread: wait until it
    // has, or that read could already include the edit below.
    let deadline = Instant::now() + Duration::from_secs(5);
    while recorder.today(&book).is_none() {
        assert!(Instant::now() < deadline, "the book was never followed");
        std::thread::sleep(Duration::from_millis(5));
    }
    // The author adds four characters; the index catches up.
    out(
        &ws,
        "prose.replace",
        json!({"doc": doc, "find": "镇口", "replace": "镇口的石桥边"}),
    );
    ws.library().reindex_doc(&doc).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while recorder.today(&book) != Some(4) {
        assert!(Instant::now() < deadline, "{:?}", recorder.today(&book));
        std::thread::sleep(Duration::from_millis(5));
    }
    // A body template is written like a page but is not the book's text:
    // neither today's words nor the book's change.
    let template = out(
        &ws,
        "module.set_prose",
        json!({"book": book, "owner": "tpl-character", "module": "mod-prose", "template": true, "paragraphs": [{"heading": 1, "text": "外貌与来历"}]}),
    );
    ws.library()
        .reindex_doc(template["id"].as_str().unwrap())
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(recorder.today(&book), Some(4));
    assert!(recorder.flush(Duration::from_secs(5)));
    let today = dr_view_stats::clock::today().to_string();
    let days = out(
        &ws,
        "book.writing_days",
        json!({"book": book, "today": today, "device": key}),
    );
    assert_eq!(days["mine_today"], 4);
    assert_eq!(days["today"], 4);
    let progress =
        dr_view_stats::load_progress(&ws, &book, &dr_view_stats::clock::today(), Some(4)).unwrap();
    assert_eq!((progress.today, progress.streak), (4, 1));
    assert_eq!(progress.words, 9, "钟楼在镇口的石桥边");

    // A chapter made just now and written in at once, nothing else of the
    // book changing after: its words are today's (X-ent2-4). (Not its first
    // text, as above.)
    let parent = dr_testkit::seed::acceptance::novel_root(&ws, &book, "tpl-manuscript");
    let fresh = out(
        &ws,
        "entry.create",
        json!({"book": book, "parent": parent, "template": "tpl-chapter", "title": "新的一章", "bodies": {"mod-prose": "雨夜"}}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let doc = format!("body:{fresh}/mod-prose");
    assert!(recorder.flush(Duration::from_secs(5)));
    assert_eq!(recorder.today(&book), Some(4));
    ws.library().reindex_doc(&doc).unwrap();
    assert!(recorder.flush(Duration::from_secs(5)));
    out(
        &ws,
        "prose.replace",
        json!({"doc": doc, "find": "雨夜", "replace": "雨夜里灯灭了"}),
    );
    ws.library().reindex_doc(&doc).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while recorder.today(&book) != Some(8) {
        assert!(Instant::now() < deadline, "{:?}", recorder.today(&book));
        std::thread::sleep(Duration::from_millis(5));
    }
}
