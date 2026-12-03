//! Project Home's 继续写 reads (`v3::recent`). Its row of 「新建……」
//! buttons and their dialog are gone (r1204 H): new entries are made from
//! the dock's ＋.

use dr_shell::book::Book;
use dr_view_home::v3;
use dr_workspace::{Actor, Workspace as Library};
use serde_json::json;

fn fixture() -> (tempfile::TempDir, Library, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let store = dr_store::Library::open(&root, dr_workspace::library_options("test")).unwrap();
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = seed.books[0].book_id().to_string();
    seed.write_to(&store).unwrap();
    store.close().unwrap();
    (dir, Library::open_dir(&root, "test").unwrap(), book)
}

#[test]
fn recent_pages_preserve_modules_and_hide_trashed_ancestors_without_rewriting_history() {
    use dr_shell::nav::Target;
    let (_dir, ws, book) = fixture();
    let snapshot = Book::load(&ws, &book).unwrap();
    let chapter = snapshot
        .v3()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-chapter"))
        .unwrap();
    let parent = chapter.parent.clone().unwrap();
    let with_module = json!({"kind":"entry","id":chapter.id,"module":"mod-prose"});
    let whole = json!({"kind":"entry","id":chapter.id});
    for target in [with_module, whole] {
        ws.call(
            &Actor::User,
            "recent.touch",
            json!({"book":book,"target":target}),
        )
        .unwrap();
    }
    let before = ws.observe(&format!("book:{book}")).unwrap().version;
    let pages = v3::recent(&ws, &snapshot).unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(
        pages[0].target,
        Target::Entry {
            id: chapter.id.parse().unwrap(),
            module: None
        }
    );
    assert_eq!(
        pages[1].target,
        Target::Entry {
            id: chapter.id.parse().unwrap(),
            module: Some("mod-prose".parse().unwrap())
        }
    );
    assert_eq!(ws.observe(&format!("book:{book}")).unwrap().version, before);
    ws.call(
        &Actor::User,
        "entry.trash",
        json!({"book":book,"id":parent}),
    )
    .unwrap();
    assert!(
        v3::recent(&ws, &Book::load(&ws, &book).unwrap())
            .unwrap()
            .is_empty()
    );
    ws.call(
        &Actor::User,
        "entry.restore",
        json!({"book":book,"id":parent}),
    )
    .unwrap();
    assert_eq!(
        v3::recent(&ws, &Book::load(&ws, &book).unwrap()).unwrap(),
        pages
    );
    ws.close();
}

#[test]
fn recent_material_uses_v3_metadata_and_survives_reopening() {
    use dr_shell::nav::Target;
    let (dir, ws, book) = fixture();
    let snapshot = Book::load(&ws, &book).unwrap();
    let note = snapshot
        .v3()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-note"))
        .unwrap()
        .clone();
    ws.call(
        &Actor::User,
        "recent.touch",
        json!({"book":book,"target":{"kind":"entry","id":note.id,"module":"mod-prose"}}),
    )
    .unwrap();
    let before = ws.observe(&format!("book:{book}")).unwrap().version;
    let pages = v3::recent(&ws, &snapshot).unwrap();
    assert_eq!(pages.len(), 1);
    let expected_target = Target::Entry {
        id: note.id.parse().unwrap(),
        module: Some("mod-prose".parse().unwrap()),
    };
    assert_eq!(pages[0].target, expected_target);
    assert_eq!(pages[0].title, note.title);
    assert_eq!(ws.observe(&format!("book:{book}")).unwrap().version, before);

    let title = format!("{} {}", note.title, note.title);
    ws.call(
        &Actor::User,
        "entry.update",
        json!({"book":book,"id":note.id,"title":title}),
    )
    .unwrap();
    ws.shutdown().unwrap();
    let reopened = Library::open_dir(dir.path().join("library"), "test").unwrap();
    let snapshot = Book::load(&reopened, &book).unwrap();
    let pages = v3::recent(&reopened, &snapshot).unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].target, expected_target);
    assert_eq!(pages[0].title, title);
    reopened.shutdown().unwrap();
}
