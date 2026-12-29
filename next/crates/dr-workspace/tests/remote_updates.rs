//! Downloaded updates of a document applied together
//! (`dr_workspace::sync::apply_remote_updates`).

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use dr_doc::conversation::ConversationDoc;
use dr_model::conversation::{ConversationEntry, ConversationEntryKind};
use dr_model::id::ConversationId;
use dr_store::{DocInfo, Library, QuarantineReason, StoreError};
use dr_workspace::sync::{apply_remote_update, apply_remote_updates};
use dr_workspace::{Actor, WsEvent};
use loro::{ExportMode, LoroDoc};
use serde_json::json;

fn chapter(e: &Env, book: &str, text: &str) -> String {
    let entry = acceptance::novel_entry_as(
        &Actor::User,
        e.ws(),
        book,
        "tpl-chapter",
        "第一章",
        Some(text),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    format!("body:{entry}/mod-prose")
}

/// Type `text` at the start of `doc`, as an editor would.
fn write(e: &Env, doc: &str, text: String) {
    e.ws()
        .prose_session(doc)
        .unwrap()
        .edit(move |t| t.insert_text(0, &text).map(|_| ()))
        .unwrap();
}

/// Every update another device's library holds of a document, newest first.
fn updates(lib: &Library, doc_id: &str) -> Vec<Vec<u8>> {
    let mut all: Vec<Vec<u8>> = lib
        .updates_since(doc_id, 0)
        .unwrap()
        .into_iter()
        .map(|u| u.bytes)
        .collect();
    all.reverse();
    all
}

fn reasons(outcomes: &[dr_store::UpdateOutcome]) -> Vec<Option<QuarantineReason>> {
    outcomes.iter().map(|o| o.quarantine_reason()).collect()
}

#[test]
fn a_library_restored_from_shuffled_updates_is_the_same_library() {
    let (a, b) = (env(), env());
    let book = a.book();
    let body = chapter(&a, &book, "潮水退了。");
    for i in 0..30 {
        write(&a, &body, format!("第{i}段。"));
    }
    let docs = a.ws().library().syncable_docs().unwrap();
    assert!(docs.len() >= 2);
    for doc in &docs {
        let updates = updates(a.ws().library(), &doc.doc_id);
        if updates.is_empty() {
            continue;
        }
        let applied = apply_remote_updates(Some(b.ws()), b.ws().library(), doc, updates).unwrap();
        assert!(applied.outcomes.iter().all(|o| o.is_applied()), "{doc:?}");
        let (la, lb) = (a.ws().library(), b.ws().library());
        assert_eq!(applied.vv, la.head(&doc.doc_id).unwrap().map(|h| h.vv));
        assert_eq!(lb.updates_since(&doc.doc_id, 0).unwrap().len(), 1);
        assert_eq!(
            lb.load_copy(&doc.doc_id).unwrap().get_deep_value(),
            la.load_copy(&doc.doc_id).unwrap().get_deep_value()
        );
    }
    assert!(
        b.ws()
            .library()
            .docs_with_local_changes()
            .unwrap()
            .is_empty()
    );
    // Indexed already, without waiting for anything.
    let found = b.out("entry.search", json!({"book": book, "query": "第29段"}));
    assert_eq!(found["hits"].as_array().unwrap().len(), 1);
}

#[test]
fn an_open_chapter_takes_a_batch_as_one_change() {
    let (a, b) = (env(), env());
    let book = a.book();
    let body = chapter(&a, &book, "起头。");
    for doc in a.ws().library().syncable_docs().unwrap() {
        let updates = updates(a.ws().library(), &doc.doc_id);
        apply_remote_updates(Some(b.ws()), b.ws().library(), &doc, updates).unwrap();
    }
    let session = b.ws().prose_session(&body).unwrap();
    let before = a.ws().library().head(&body).unwrap().unwrap().seq;
    for i in 0..40 {
        write(&a, &body, format!("接着{i}。"));
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let _sub = b.ws().subscribe(move |e| {
        if let WsEvent::Prose(p) = e {
            sink.lock().unwrap().push(p.clone());
        }
    });
    let new: Vec<Vec<u8>> = a
        .ws()
        .library()
        .updates_since(&body, before)
        .unwrap()
        .into_iter()
        .map(|u| u.bytes)
        .collect();
    assert!(new.len() >= 40);
    let info = a.ws().library().doc_info(&body).unwrap().unwrap();
    let applied = apply_remote_updates(Some(b.ws()), b.ws().library(), &info, new).unwrap();
    assert!(applied.outcomes.iter().all(|o| o.is_applied()));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    // The ranges are places in the text as it is now.
    let len = session.reader().view().len();
    assert!(seen[0].ranges.iter().all(|r| r.end <= len));
    let (pa, pb) = (
        a.out("prose.read", json!({"doc": body})),
        b.out("prose.read", json!({"doc": body})),
    );
    assert_eq!(pa["paragraphs"], pb["paragraphs"]);
}

/// Before 2026-12-25 the import guard asked the empty document for its
/// identity, so a conversation could never reach another device by sync.
#[test]
fn a_conversation_new_to_this_device_arrives() {
    let e = env();
    let id = ConversationId::new_v7();
    let mut remote = ConversationDoc::create(id, 1).unwrap();
    let doc_id = remote.doc_id().to_string();
    let entry = |n: u32| ConversationEntry {
        id: format!("session-1:{n}"),
        session: "session-1".into(),
        turn: 1,
        kind: ConversationEntryKind::Assistant,
        payload: json!({"sequence": n}),
    };
    remote.append(dr_model::Origin::User, &entry(1)).0.unwrap();
    let first = remote.export_snapshot().unwrap();
    let waiting = apply_remote_update(
        Some(e.ws()),
        e.ws().library(),
        &doc_id,
        "conversation",
        None,
        first,
    )
    .unwrap();
    assert!(!waiting);

    // The next ones out of order: the later waits without being taken
    // unchecked, and comes in with the earlier.
    let mut parts = Vec::new();
    for n in 2..4 {
        let from = remote.version();
        remote.append(dr_model::Origin::User, &entry(n)).0.unwrap();
        parts.push(remote.export_updates_since(&from).unwrap());
    }
    let info = e.ws().library().doc_info(&doc_id).unwrap().unwrap();
    let apply = |updates: Vec<Vec<u8>>| {
        apply_remote_updates(Some(e.ws()), e.ws().library(), &info, updates).unwrap()
    };
    let early = apply(vec![parts[1].clone()]);
    assert_eq!(
        reasons(&early.outcomes),
        [Some(QuarantineReason::MissingBase)]
    );
    // Another conversation's history is not this one's.
    let other = ConversationDoc::create(ConversationId::new_v7(), 2).unwrap();
    let both = apply(vec![
        parts[1].clone(),
        other.export_snapshot().unwrap(),
        parts[0].clone(),
    ]);
    assert_eq!(
        reasons(&both.outcomes),
        [None, Some(QuarantineReason::Identity), None]
    );
    assert_eq!(both.vv, Some(remote.version()));
}

#[test]
fn a_book_takes_the_good_updates_and_names_the_ones_it_cannot_use() {
    let (a, b) = (env(), env());
    let book = a.book();
    let doc = a
        .ws()
        .library()
        .doc_info(&format!("book:{book}"))
        .unwrap()
        .expect("the book");
    for i in 0..20 {
        a.call(
            "book.update",
            json!({"book": book, "name": format!("改名 {i}")}),
        );
    }
    let mut all = updates(a.ws().library(), &doc.doc_id);
    let header = |v: i64, book: &str| {
        let d = LoroDoc::new();
        d.get_map("meta").insert("v", v).unwrap();
        d.get_map("meta").insert("book", book).unwrap();
        d.commit();
        d.export(ExportMode::all_updates()).unwrap()
    };
    let version = dr_doc::schema::BOOK_SCHEMA_VERSION;
    all.insert(2, header(version + 1, &book));
    all.insert(5, b"cut".to_vec());
    let applied = apply_remote_updates(Some(b.ws()), b.ws().library(), &doc, all.clone()).unwrap();
    let mut want = vec![None; all.len()];
    want[2] = Some(QuarantineReason::Unsupported);
    want[5] = Some(QuarantineReason::Damaged);
    assert_eq!(reasons(&applied.outcomes), want);
    assert_eq!(
        b.out("book.get", json!({"book": book}))["name"],
        json!("改名 19")
    );

    // A later format alone, or an update that builds on nothing here,
    // leaves no empty book on the shelf.
    let c = env();
    let newest = all[0].clone();
    let applied = apply_remote_updates(
        Some(c.ws()),
        c.ws().library(),
        &doc,
        vec![newest, header(version + 1, &book)],
    )
    .unwrap();
    assert_eq!(
        reasons(&applied.outcomes),
        [
            Some(QuarantineReason::MissingBase),
            Some(QuarantineReason::Unsupported)
        ]
    );
    assert_eq!(applied.vv, None);
    assert_eq!(c.ws().library().doc_info(&doc.doc_id).unwrap(), None);
}

#[test]
fn an_update_with_no_operations_only_makes_the_document_known() {
    let e = env();
    let doc = DocInfo {
        doc_id: "conversation:01900000-0000-7000-8000-000000000001".into(),
        kind: "conversation".into(),
        book_id: None,
    };
    let lib = e.ws().library();
    let applied = apply_remote_updates(Some(e.ws()), lib, &doc, vec![Vec::new()]).unwrap();
    assert!(applied.outcomes.iter().all(|o| o.is_applied()));
    assert_eq!(applied.vv, None);
    assert_eq!(lib.doc_info(&doc.doc_id).unwrap(), Some(doc.clone()));
    // Known as something else, it takes nothing.
    let other = DocInfo {
        kind: "book".into(),
        ..doc
    };
    assert!(matches!(
        apply_remote_updates(Some(e.ws()), lib, &other, vec![b"x".to_vec()]),
        Err(StoreError::OtherDocument(_))
    ));
}

/// Two devices fill in different slips of one plot grid while apart: both
/// stay, and so does a row renamed on one of them.
#[test]
fn different_cells_of_one_plot_grid_written_apart_both_stay() {
    let (a, b) = (env(), env());
    let book = a.book();
    let chapter =
        acceptance::novel_entry(a.ws(), &book, "tpl-chapter", "第一章", None)["id"].clone();
    let at = json!({"book": book, "entry": chapter, "module": "mod-plot-grid"});
    let read = |e: &Env| e.out("module.read", at.clone())["grid"].clone();
    let put = |e: &Env, grid: serde_json::Value| {
        let mut input = at.clone();
        input["grid"] = grid;
        e.call("module.put_grid", input);
    };
    let mut grid = read(&a);
    let (rows, columns) = (grid["rows"].clone(), grid["columns"].clone());
    let cell = |r: usize, c: usize, text: &str| json!({"row": rows[r]["id"], "column": columns[c]["id"], "text": text});
    grid["cells"] = json!([
        cell(0, 0, "x"),
        cell(0, 1, "x"),
        cell(1, 0, "x"),
        cell(1, 1, "x")
    ]);
    put(&a, grid);
    let send = |from: &Env, to: &Env| {
        for doc in from.ws().library().syncable_docs().unwrap() {
            let updates = updates(from.ws().library(), &doc.doc_id);
            apply_remote_updates(Some(to.ws()), to.ws().library(), &doc, updates).unwrap();
        }
    };
    send(&a, &b);

    let write = |e: &Env, r: usize, c: usize, text: &str, label: Option<&str>| {
        let mut grid = read(e);
        for cell in grid["cells"].as_array_mut().unwrap() {
            if cell["row"] == rows[r]["id"] && cell["column"] == columns[c]["id"] {
                cell["text"] = json!(text);
            }
        }
        if let Some(label) = label {
            grid["rows"][0]["label"] = json!(label);
        }
        put(e, grid);
    };
    write(&a, 0, 0, "这台写的", None);
    write(&b, 1, 1, "那台写的", Some("改过的行名"));
    send(&a, &b);
    send(&b, &a);
    let merged = read(&a);
    assert_eq!(merged, read(&b));
    let text = |r: usize, c: usize| {
        merged["cells"]
            .as_array()
            .unwrap()
            .iter()
            .find(|cell| cell["row"] == rows[r]["id"] && cell["column"] == columns[c]["id"])
            .unwrap()["text"]
            .clone()
    };
    assert_eq!(
        [text(0, 0), text(0, 1), text(1, 0), text(1, 1)],
        ["这台写的", "x", "x", "那台写的"]
    );
    assert_eq!(merged["rows"][0]["label"], "改过的行名");
}
