//! `.driftingproject` from the bookshelf, in the shell over a real library
//! (GPUI's test platform): the card's export action goes through the save
//! panel and writes the file; importing it adds a second book while the
//! dialog shows how far it is, then goes; a file that is not a book is
//! refused with the 0.1 reason and nothing written.

mod sheets;

use std::time::{Duration, Instant};

use dr_shell::{Services, SettingsFile, ShellInfo, Workspace};
use dr_store::Library;
use dr_view_transfer::{State, TransferDialog, book};
use dr_workspace::{Actor, Workspace as Lib, WorkspaceOptions, library_options};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

const VERSION: &str = "0.2.0-dev";

fn out(ws: &Lib, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

fn library() -> (tempfile::TempDir, Lib, String) {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path().join("library"), library_options(VERSION)).unwrap();
    let ws = Lib::open(lib, WorkspaceOptions::default()).unwrap();
    let book = out(&ws, "project.create", json!({"name": "慢钟"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    out(
        &ws,
        "entry.create",
        json!({"book": book, "parent": dr_testkit::seed::acceptance::novel_root(&ws, &book, "tpl-manuscript"), "template": "tpl-chapter", "title": "一", "bodies": {"mod-prose": "钟停了。"}}),
    );
    (dir, ws, book)
}

fn setup(cx: &mut TestAppContext, lib: Lib) -> (Entity<Workspace>, &mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: VERSION,
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_view_transfer::init(cx);
    });
    let (view, cx) = cx.add_window_view(Workspace::new);
    wait_for(cx, |cx| cx.read(|cx| !view.read(cx).book.is_empty()));
    (view, cx)
}

fn wait_for(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn shown(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<Entity<TransferDialog>> {
    cx.read(|cx| {
        view.read(cx)
            .dialog
            .clone()
            .and_then(|d| d.downcast::<TransferDialog>().ok())
    })
}

fn books(lib: &Lib) -> usize {
    out(lib, "book.list", json!({})).as_array().unwrap().len()
}

#[gpui::test]
fn a_book_is_exported_from_its_card_and_imported_again(cx: &mut TestAppContext) {
    let (dir, lib, id) = library();
    let (view, cx) = setup(cx, lib.clone());
    let file = dir.path().join("慢钟.driftingproject");

    // The card's export icon: the save panel, then the file.
    cx.update(|window, cx| {
        window.dispatch_action(Box::new(dr_view_shelf::ExportBook { book: id.clone() }), cx)
    });
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection({
        let file = file.clone();
        move |_| Some(file)
    });
    wait_for(cx, |_| file.exists());
    assert!(
        shown(&view, cx).is_none(),
        "an export that worked says nothing"
    );

    // Importing it: a dialog while it runs, then a second book.
    // From the app (as after the file panel), not inside a window update.
    let dialog = cx
        .cx
        .update(|cx| book::import_path(lib.clone(), file.clone(), cx));
    assert!(shown(&view, cx).is_some());
    wait_for(cx, |cx| shown(&view, cx).is_none());
    assert_eq!(books(&lib), 2);
    let _ = dialog;
}

#[gpui::test]
fn a_file_that_is_not_a_book_is_refused(cx: &mut TestAppContext) {
    let (dir, lib, _) = library();
    let (view, cx) = setup(cx, lib.clone());
    let file = dir.path().join("notes.driftingproject");
    std::fs::write(&file, "just text").unwrap();
    let dialog = cx.cx.update(|cx| book::import_path(lib.clone(), file, cx));
    assert!(shown(&view, cx).is_some());
    wait_for(cx, |cx| !dialog.read_with(cx, |d, _| d.is_working()));
    let state = dialog.read_with(cx, |d, _| d.state.clone());
    let State::Failed { title, reason, .. } = state else {
        panic!("{state:?}")
    };
    use dr_i18n::keys::project_picker::book_transfer as k;
    assert_eq!(
        (title, reason),
        (
            k::IMPORT_FAILED_TITLE,
            dr_i18n::keys::all_projects::transfer::NOT_PROJECT
        )
    );
    assert_eq!(books(&lib), 1);
    // 「关闭」 takes it away.
    cx.cx.update(|cx| dialog.update(cx, |d, cx| d.close(cx)));
    cx.run_until_parked();
    assert!(shown(&view, cx).is_none());
}

#[gpui::test]
fn a_refused_file_closes_with_escape(cx: &mut TestAppContext) {
    let (dir, lib, _) = library();
    let (view, cx) = setup(cx, lib.clone());
    let file = dir.path().join("notes.driftingproject");
    std::fs::write(&file, "just text").unwrap();
    let dialog = cx.cx.update(|cx| book::import_path(lib.clone(), file, cx));
    wait_for(cx, |cx| !dialog.read_with(cx, |d, _| d.is_working()));
    assert!(matches!(
        dialog.read_with(cx, |d, _| d.state.clone()),
        State::Failed { .. }
    ));
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(shown(&view, cx).is_none());
}

fn stored_zip(name: &[u8], body: &[u8]) -> Vec<u8> {
    let mut crc = !0u32;
    for &b in body {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 * (crc & 1));
        }
    }
    let crc = !crc;
    let len = body.len() as u32;
    let nlen = name.len() as u16;
    let mut out = Vec::new();
    out.extend_from_slice(b"PK\x03\x04");
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&nlen.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(name);
    out.extend_from_slice(body);
    let cd_offset = out.len() as u32;
    out.extend_from_slice(b"PK\x01\x02");
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&nlen.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(name);
    let cd_size = out.len() as u32 - cd_offset;
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[gpui::test]
fn a_format_3_book_file_is_refused_without_writing_anything(cx: &mut TestAppContext) {
    assert_eq!(dr_export::book_file::FORMAT_VERSION, 5);
    use dr_i18n::{I18n, Locale, Platform, keys::project_picker::book_transfer as k};
    let zh = I18n::new(Locale::ZhCn, Platform::Mac).t(k::OLDER);
    assert!(
        zh.contains("这是以前格式的书文件"),
        "unexpected zh-CN older book-file copy: {zh}"
    );
    assert!(
        !zh.contains("开发版"),
        "older book-file copy must not mention development builds: {zh}"
    );
    let (dir, lib, _) = library();
    let docs_before = lib.library().docs(None, None).unwrap().len();
    let (view, cx) = setup(cx, lib.clone());
    for version in [2, 3, 4] {
        let file = dir.path().join(format!("format{version}.driftingproject"));
        std::fs::write(
            &file,
            stored_zip(
                b"manifest.json",
                format!(r#"{{"format":"drifting.book","formatVersion":{version}}}"#).as_bytes(),
            ),
        )
        .unwrap();
        let dialog = cx.cx.update(|cx| book::import_path(lib.clone(), file, cx));
        assert!(shown(&view, cx).is_some());
        wait_for(cx, |cx| !dialog.read_with(cx, |d, _| d.is_working()));
        let state = dialog.read_with(cx, |d, _| d.state.clone());
        let State::Failed { title, reason, .. } = state else {
            panic!("{state:?}")
        };
        assert_eq!((title, reason), (k::IMPORT_FAILED_TITLE, k::OLDER));
        assert_eq!(books(&lib), 1);
        assert_eq!(lib.library().docs(None, None).unwrap().len(), docs_before);
        cx.cx.update(|cx| dialog.update(cx, |d, cx| d.close(cx)));
        cx.run_until_parked();
        assert!(shown(&view, cx).is_none());
    }
}

/// IMP-061: a backup of the whole library chosen for 「导入项目」 was only
/// said to be no Drifting project.
#[gpui::test]
fn a_backup_of_the_whole_library_says_where_it_goes(cx: &mut TestAppContext) {
    use dr_i18n::keys::project_picker::book_transfer as k;
    let (dir, lib, _) = library();
    let file = dir.path().join("Drifting.drifting");
    lib.library()
        .export_backup(&file, &Default::default())
        .unwrap();
    let (_view, cx) = setup(cx, lib.clone());
    let refused = |cx: &mut VisualTestContext, file: std::path::PathBuf| {
        let dialog = cx.cx.update(|cx| book::import_path(lib.clone(), file, cx));
        wait_for(cx, |cx| !dialog.read_with(cx, |d, _| d.is_working()));
        let state = dialog.read_with(cx, |d, _| d.state.clone());
        let State::Failed { title, reason, .. } = state else {
            panic!("{state:?}")
        };
        assert_eq!(title, k::IMPORT_FAILED_TITLE);
        cx.cx.update(|cx| dialog.update(cx, |d, cx| d.close(cx)));
        cx.run_until_parked();
        reason
    };
    assert_eq!(
        refused(cx, file),
        dr_i18n::keys::all_projects::transfer::WHOLE_LIBRARY
    );
    let other = dir.path().join("other.driftingproject");
    std::fs::write(&other, b"not a book").unwrap();
    assert_eq!(
        refused(cx, other),
        dr_i18n::keys::all_projects::transfer::NOT_PROJECT
    );
    assert_eq!(books(&lib), 1);
}

#[gpui::test]
fn a_v3_book_uses_the_same_save_and_import_flow(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let store = Library::open(&root, library_options(VERSION)).unwrap();
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let id = seed.books[0].book_id().to_string();
    let title = seed.books[0].book.view().meta().name;
    seed.write_to(&store).unwrap();
    store.close().unwrap();
    let lib = Lib::open_dir(&root, VERSION).unwrap();
    let before = dr_testkit::seed::digest_v3(lib.library(), &id).unwrap();
    let (view, cx) = setup(cx, lib.clone());
    let file = dir.path().join("v3.driftingproject");
    assert_eq!(dr_export::book_file::book_title(&lib, &id).unwrap(), title);
    cx.update(|window, cx| {
        window.dispatch_action(Box::new(dr_view_shelf::ExportBook { book: id.clone() }), cx)
    });
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection({
        let file = file.clone();
        move |_| Some(file)
    });
    wait_for(cx, |_| file.exists());
    assert!(shown(&view, cx).is_none());
    let old: std::collections::HashSet<_> = lib
        .library()
        .docs(None, Some("book"))
        .unwrap()
        .into_iter()
        .map(|d| d.doc_id)
        .collect();
    let _dialog = cx.cx.update(|cx| book::import_path(lib.clone(), file, cx));
    wait_for(cx, |cx| shown(&view, cx).is_none());
    let new = lib
        .library()
        .docs(None, Some("book"))
        .unwrap()
        .into_iter()
        .find(|d| !old.contains(&d.doc_id))
        .unwrap();
    assert_eq!(
        dr_testkit::seed::digest_v3(lib.library(), new.doc_id.strip_prefix("book:").unwrap())
            .unwrap(),
        before
    );
    lib.close();
}

/// A phone has no place to name: the whole file is written first, then handed
/// over under its own name; a picked file is a copy that goes when it is read.
#[gpui::test]
fn on_a_phone_a_project_is_handed_over_and_picked_again(cx: &mut TestAppContext) {
    let (dir, lib, id) = library();
    let (view, cx) = setup(cx, lib.clone());
    let folder = dir.path().join("passing");
    let phone = cx.update(|_, cx| sheets::Phone::new(&folder, cx));

    cx.update(|window, cx| {
        window.dispatch_action(Box::new(dr_view_shelf::ExportBook { book: id }), cx)
    });
    wait_for(cx, |_| phone.shown.borrow().is_some());
    assert!(!cx.did_prompt_for_new_path());
    assert!(shown(&view, cx).is_none(), "no dialog under the sheet");
    let handed = phone.shown.borrow().as_ref().unwrap().0.clone();
    assert_eq!(handed.file_name().unwrap(), "慢钟.driftingproject");
    let taken = dir.path().join("慢钟.driftingproject");
    std::fs::copy(&handed, &taken).unwrap();
    phone.answer(true);
    wait_for(cx, |_| sheets::passing(&folder) == 0);
    assert!(shown(&view, cx).is_none());

    // Closed without picking: nothing happens.
    let import = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.dispatch_action(Box::new(dr_view_shelf::ImportBook), cx));
        cx.run_until_parked();
    };
    import(cx);
    assert!(shown(&view, cx).is_none());

    phone.pick.replace(vec![taken.clone()]);
    import(cx);
    wait_for(cx, |cx| shown(&view, cx).is_none() && books(&lib) == 2);
    wait_for(cx, |_| sheets::passing(&folder) == 0);
    assert!(taken.is_file(), "the author's own file is only read");
    let asked = phone.asked.borrow();
    assert_eq!(asked[0].reads, ["driftingproject", "driftingbook"]);
    assert!(asked[0].files && !asked[0].folders && !asked[0].multiple);
}

/// An image or PDF whose file is gone: the project is exported all the same,
/// and the dialog names it.
#[gpui::test]
fn an_export_without_a_file_names_it(cx: &mut TestAppContext) {
    let (dir, lib, _) = library();
    let mut seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    dr_testkit::seed::with_showcase_files(&mut seed.books[0]).unwrap();
    seed.write_to(lib.library()).unwrap();
    seed.write_files_to(lib.library()).unwrap();
    let id = seed.books[0].book_id().to_string();
    let gone = lib
        .library()
        .assets_of_book(&id)
        .unwrap()
        .into_iter()
        .find(|a| a.ext == "pdf")
        .unwrap();
    std::fs::remove_file(gone.path).unwrap();
    let (view, cx) = setup(cx, lib.clone());
    let file = dir.path().join("缺一个.driftingproject");
    cx.cx
        .update(|cx| book::export_path(lib.clone(), id, file.clone(), cx));
    wait_for(cx, |cx| {
        shown(&view, cx).is_some_and(|d| !d.read_with(cx, |d, _| d.is_working()))
    });
    let state = shown(&view, cx)
        .unwrap()
        .read_with(cx, |d, _| d.state.clone());
    let State::Done { title, text } = state else {
        panic!("{state:?}")
    };
    assert_eq!(title, dr_i18n::keys::all_projects::transfer::EXPORTED);
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(lines[1].ends_with(".pdf"), "{text}");
    assert!(file.exists());
}

/// The project's conversations with the Agent go along, and the dialog says
/// so; without any it says nothing and goes (as above).
#[gpui::test]
fn an_export_with_conversations_says_so(cx: &mut TestAppContext) {
    let (dir, lib, id) = library();
    let talk = dr_model::id::ConversationId::parse("synthetic-talk").unwrap();
    let genesis = dr_doc::conversation::genesis(&talk);
    lib.library()
        .open_doc(
            &dr_model::DocId::Conversation(talk).to_string(),
            dr_store::OpenDoc::CreateIfMissing {
                kind: "conversation",
                book_id: Some(&id),
                genesis: &move |doc| {
                    doc.import(&genesis).unwrap();
                },
            },
        )
        .unwrap()
        .close();
    let (view, cx) = setup(cx, lib.clone());
    let file = dir.path().join("带对话.driftingproject");
    cx.cx
        .update(|cx| book::export_path(lib.clone(), id, file.clone(), cx));
    wait_for(cx, |cx| {
        shown(&view, cx).is_some_and(|d| !d.read_with(cx, |d, _| d.is_working()))
    });
    let state = shown(&view, cx)
        .unwrap()
        .read_with(cx, |d, _| d.state.clone());
    let said = cx.update(|_, cx| {
        dr_shell::t(
            cx,
            dr_i18n::keys::all_projects::transfer::WITH_CONVERSATIONS,
        )
    });
    assert_eq!(
        state,
        State::Done {
            title: dr_i18n::keys::all_projects::transfer::EXPORTED,
            text: said.to_string(),
        }
    );
    assert!(file.exists());
}

/// An account with no room for the project's pictures: none of it comes in,
/// and the dialog says why.
#[gpui::test]
fn a_project_the_account_has_no_room_for_says_so(cx: &mut TestAppContext) {
    let (dir, lib, book) = library();
    let picture = dir.path().join("picture.png");
    std::fs::write(&picture, vec![7u8; 2_000]).unwrap();
    lib.library()
        .import_asset(&dr_store::asset::SourceImport {
            book_id: &book,
            asset_id: "asset-1",
            source: &picture,
            mime: "image/png",
            ext: "png",
            dimensions: Some((4, 4)),
            limit: dr_store::asset::MAX_COPY_BYTES,
        })
        .unwrap();
    let file = dir.path().join("慢钟.driftingproject");
    dr_export::book_file::export_book(&lib, &book, &file, &|_| {}).unwrap();
    lib.library()
        .set_asset_gate(Some(std::sync::Arc::new(|_, _, _| {
            Err(dr_store::StoreError::QuotaExceeded {
                used: 450 * 1024 * 1024,
                quota: 500 * 1024 * 1024,
            })
        })));
    let (_, cx) = setup(cx, lib.clone());
    let dialog = cx.cx.update(|cx| book::import_path(lib.clone(), file, cx));
    wait_for(cx, |cx| !dialog.read_with(cx, |d, _| d.is_working()));
    let state = dialog.read_with(cx, |d, _| d.state.clone());
    let State::Failed { text, .. } = state else {
        panic!("{state:?}");
    };
    assert!(text.contains("450 MB of 500 MB"), "{text}");
    assert_eq!(books(&lib), 1);
}
