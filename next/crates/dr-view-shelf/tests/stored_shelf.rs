//! Reading shelf cards, covers and writing days must not pin every book.
use dr_workspace::{Actor, Workspace};
use serde_json::json;

#[test]
fn shelf_open_documents() {
    check_shelf(20);
    check_shelf(100);
}

fn check_shelf(count: usize) {
    let tmp = tempfile::tempdir().unwrap();
    let ws = Workspace::open_dir(tmp.path(), "test").unwrap();
    for n in 0..count {
        ws.call(
            &Actor::User,
            "project.create",
            json!({"name":format!("Shelf {n}")}),
        )
        .unwrap();
        if n % 20 == 19 {
            ws.before_quit();
        }
    }
    ws.shutdown().unwrap();
    let ws = Workspace::open_dir(tmp.path(), "test").unwrap();
    let before = ws.library().open_doc_count();
    let start = std::time::Instant::now();
    let result = ws
        .call(&Actor::User, "book.shelf", json!({"trashed":true}))
        .unwrap();
    assert_eq!(result["output"].as_array().unwrap().len(), count);
    assert_eq!(ws.library().open_doc_count(), before);
    let first = start.elapsed();
    let start = std::time::Instant::now();
    let shelf = dr_view_shelf::data::ShelfData::load(&ws).unwrap();
    eprintln!(
        "{count} books, holders {before} -> {}, first query {first:?}, refresh {:?}",
        ws.library().open_doc_count(),
        start.elapsed()
    );
    let ids: Vec<_> = shelf.books.iter().map(|book| book.id.clone()).collect();
    assert_eq!(ids.len(), count);
    for row in &shelf.books {
        let _ = dr_view_shelf_art::cover_request(&ws, &row.id, &row.name);
    }
    let _ = dr_view_shelf_art::WritingYear::load(&ws, &ids, "2026-12-13");
    ws.call(&Actor::User, "book.list", json!({})).unwrap();
    ws.call(&Actor::User, "book.purge_expired", json!({}))
        .unwrap();
    assert_eq!(ws.library().open_doc_count(), before);
    ws.call(&Actor::User, "book.trash", json!({"book":ids[0]}))
        .unwrap();
    let shelf = dr_view_shelf::data::ShelfData::load(&ws).unwrap();
    assert_eq!(shelf.trashed.len(), 1);
    assert_eq!(shelf.trashed[0].id, ids[0]);
}
