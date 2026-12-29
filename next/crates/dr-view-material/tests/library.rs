//! The 素材库 panel on GPUI's test platform, on a real workspace with
//! synthetic files (dr-testkit's media): files dropped in become materials
//! in the folder they land on (and what is not an image or a PDF is left
//! out); a copied image pasted becomes one; a new folder takes its typed
//! name; a selection moves into a folder and is deleted; folders fold.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dr_shell::book::Book;
use dr_shell::{Services, SettingsFile, ShellInfo};
use dr_store::Library;
use dr_store::asset::Variant;
use dr_ui::Appearance;
use dr_view_material::folders::{Entry, Selection};
use dr_view_material::library::LibraryPanel;
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use gpui::{
    ClipboardItem, Entity, Image, ImageFormat, TestAppContext, VisualTestContext, WeakEntity, px,
    size,
};
use serde_json::{Value, json};

struct Env {
    dir: tempfile::TempDir,
    ws: Workspace,
    book: String,
}

fn out(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path().join("lib"), library_options("test")).unwrap();
    let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    let book = out(&ws, "project.create", json!({"name": "素材"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    Env { dir, ws, book }
}

fn file(e: &Env, name: &str, bytes: Vec<u8>) -> PathBuf {
    let path = e.dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn info() -> ShellInfo {
    ShellInfo {
        app_name: "Drifting Next",
        bundle_id: "cc.drifting.next.dev",
        version: "0.2.0-dev",
        url_scheme: "drifting-next-dev",
        forced_appearance: Some(Appearance::Light),
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

#[track_caller]
fn wait_for(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.executor().advance_clock(Duration::from_millis(40));
        draw(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The panel in a 320 × 700 window, on the book as it is now.
fn open(cx: &mut TestAppContext, e: &Env) -> (Entity<LibraryPanel>, VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        if cx.try_global::<dr_shell::strings::Strings>().is_none() {
            let mut file = SettingsFile::in_memory();
            file.set(
                dr_shell::settings::registry::UI_LOCALE,
                "zh-CN".into(),
                None,
            )
            .ok();
            dr_shell::init(info(), Services::default(), file, cx);
            cx.bind_keys(dr_view_material::library::bindings());
        }
    });
    let book = Rc::new(Book::load(&e.ws, &e.book).unwrap());
    let lib = e.ws.clone();
    let window = cx.add_window(move |window, cx| {
        LibraryPanel::new(WeakEntity::new_invalid(), Some(lib), book, window, cx)
    });
    let panel = window.root(cx).unwrap();
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|window, _| window.activate_window());
    vcx.simulate_resize(size(px(320.), px(700.)));
    draw(&mut vcx);
    (panel, vcx)
}

/// The book read again into the panel (the shell does this after writes).
fn reload(e: &Env, panel: &Entity<LibraryPanel>, cx: &mut VisualTestContext) {
    let book = Rc::new(Book::load(&e.ws, &e.book).unwrap());
    panel.update(cx, |p, cx| p.set_book(book, cx));
    draw(cx);
}

fn materials(e: &Env) -> Vec<dr_shell::book::MaterialInfo> {
    Book::load(&e.ws, &e.book)
        .unwrap()
        .material_items()
        .to_vec()
}

fn keys(panel: &Entity<LibraryPanel>, cx: &mut VisualTestContext) -> Vec<String> {
    panel.read_with(cx, |p, _| p.entries().iter().map(Entry::key).collect())
}

#[gpui::test]
fn dropped_files_become_materials_and_keep_thumbnails(cx: &mut TestAppContext) {
    let e = env();
    let (panel, mut cx) = open(cx, &e);
    let cx = &mut cx;
    let png = file(&e, "东岸速写.png", dr_testkit::media::png(600, 400));
    let pdf = file(&e, "潮汐笔记.pdf", dr_testkit::media::sample_pdf());
    let doc = file(&e, "提纲.docx", b"not a picture".to_vec());
    panel.update(cx, |p, cx| p.import_paths(vec![png, pdf, doc], None, cx));
    assert!(panel.read_with(cx, |p, _| p.importing()));
    wait_for(cx, |cx| !panel.read_with(cx, |p, _| p.importing()));
    let made = materials(&e);
    assert_eq!(made.len(), 2, "the Word file is left out: {made:?}");
    let by_title = |title: &str| made.iter().find(|m| m.title == title).unwrap().clone();
    let image = by_title("东岸速写");
    assert_eq!(image.kind, "image");
    assert_eq!(by_title("潮汐笔记").kind, "pdf");
    // Display copy and thumbnail are kept beside the image; a PDF has a
    // thumbnail of its first page.
    let store = e.ws.library();
    let asset = image.asset.as_deref().unwrap();
    let display = store.asset(asset, Variant::Display).unwrap().unwrap();
    assert_eq!((display.width, display.height), (Some(600), Some(400)));
    assert!(store.asset(asset, Variant::Thumbnail).unwrap().is_some());
    let pdf_asset = by_title("潮汐笔记").asset.clone().unwrap();
    assert!(
        store
            .asset(&pdf_asset, Variant::Thumbnail)
            .unwrap()
            .is_some()
    );
    reload(&e, &panel, cx);
    assert_eq!(keys(&panel, cx).len(), 2);
}

/// What was left out is said in the author's words: a few files by their
/// names and why, many as how many (RMS-027).
#[gpui::test]
fn files_left_out_are_said_in_the_authors_words(cx: &mut TestAppContext) {
    use dr_view_material::import::{NOT_A_MATERIAL, QUOTA_REFUSED, UNREADABLE};
    let e = env();
    let (_panel, mut cx) = open(cx, &e);
    let said = |cx: &mut VisualTestContext, files: &[(&str, &str)]| {
        let files: Vec<_> = files
            .iter()
            .map(|(name, why)| (std::path::PathBuf::from(name), why.to_string()))
            .collect();
        cx.update(|_, cx| dr_view_material::library::skipped_words(&files, cx))
    };
    let cx = &mut cx;
    assert_eq!(said(cx, &[("大.png", QUOTA_REFUSED)]), None);
    assert_eq!(
        said(
            cx,
            &[("a/坏图.png", UNREADABLE), ("提纲.docx", NOT_A_MATERIAL)]
        )
        .unwrap(),
        "无法导入文件：坏图.png: 图片坏了，读不出来；提纲.docx: 不是图片或 PDF"
    );
    let many = [("一.txt", NOT_A_MATERIAL); 7];
    assert_eq!(
        said(cx, &many).unwrap(),
        "有 7 个文件没放进来：一.txt、一.txt、一.txt…"
    );
}

#[gpui::test]
fn a_copied_image_pastes_as_a_material(cx: &mut TestAppContext) {
    let e = env();
    let (panel, mut cx) = open(cx, &e);
    let cx = &mut cx;
    let existing = file(&e, "existing.png", dr_testkit::media::png(30, 30));
    panel.update(cx, |p, cx| p.import_paths(vec![existing], None, cx));
    wait_for(cx, |cx| !panel.read_with(cx, |p, _| p.importing()));
    cx.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
            ImageFormat::Png,
            dr_testkit::media::png(64, 48),
        )))
    });
    panel.update(cx, |p, cx| p.paste(cx));
    wait_for(cx, |cx| {
        !panel.read_with(cx, |p, _| p.importing()) && materials(&e).len() == 2
    });
    let made = materials(&e);
    assert_eq!(made.len(), 2);
    // Placed at the very top of the library with timestamped default name and inline rename active.
    assert!(
        made[0].title.starts_with("粘贴的图片 "),
        "unexpected pasted title: {}",
        made[0].title
    );
    assert_eq!(made[0].kind, "image");
    reload(&e, &panel, cx);
    wait_for(cx, |cx| panel.read_with(cx, |p, _| p.renaming().is_some()));
    assert_eq!(
        panel.read_with(cx, |p, _| p.renaming().map(str::to_owned)),
        Some(dr_view_material::folders::material_key(&made[0].id))
    );
}

#[gpui::test]
fn a_selection_selects_all_clears_and_is_deleted(cx: &mut TestAppContext) {
    let e = env();
    let (panel, mut cx) = open(cx, &e);
    let cx = &mut cx;
    // Two different pictures: the same bytes would be one file.
    let a = file(&e, "a.png", dr_testkit::media::png(32, 32));
    let b = file(&e, "b.png", dr_testkit::media::png(32, 33));
    panel.update(cx, |p, cx| p.import_paths(vec![a, b], None, cx));
    wait_for(cx, |cx| !panel.read_with(cx, |p, _| p.importing()));
    reload(&e, &panel, cx);
    assert_eq!(keys(&panel, cx).len(), 2);
    panel.update(cx, |p, cx| p.select_all(cx));
    assert_eq!(panel.read_with(cx, |p, _| p.picker().selected.len()), 2);
    cx.update(|window, cx| {
        let focus = gpui::Focusable::focus_handle(panel.read(cx), cx);
        window.focus(&focus, cx);
    });
    draw(cx);
    cx.simulate_keystrokes("escape");
    assert!(panel.read_with(cx, |p, _| p.picker().selected.is_empty()));
    let ids: Vec<String> = materials(&e).into_iter().map(|m| m.id).collect();
    let sel = Selection {
        materials: ids,
        folders: Vec::new(),
    };
    panel.update(cx, |p, cx| p.delete(sel, cx));
    wait_for(cx, |_| materials(&e).is_empty());
}

#[gpui::test]
fn view_mode_persists_current_dedupes_keeping_zero_count_folders_and_trash_restores(
    cx: &mut TestAppContext,
) {
    use dr_view_material::library::ViewMode;
    let e = env();
    let (panel, mut vcx) = open(cx, &e);
    assert_eq!(panel.read_with(&vcx, |p, _| p.view_mode()), ViewMode::List);
    panel.update(&mut vcx, |p, cx| p.set_view_mode(ViewMode::Masonry, cx));
    assert_eq!(
        panel.read_with(&vcx, |p, _| p.view_mode()),
        ViewMode::Masonry
    );

    // Reopening a fresh LibraryPanel in the same Settings session restores Masonry.
    let book = Rc::new(Book::load(&e.ws, &e.book).unwrap());
    let lib = e.ws.clone();
    let window2 = cx.add_window(move |window, cx| {
        LibraryPanel::new(WeakEntity::new_invalid(), Some(lib), book, window, cx)
    });
    let panel2 = window2.root(cx).unwrap();
    let mut vcx2 = VisualTestContext::from_window(window2.into(), cx);
    draw(&mut vcx2);
    assert_eq!(
        panel2.read_with(&vcx2, |p, _| p.view_mode()),
        ViewMode::Masonry
    );
    panel2.update(&mut vcx2, |p, cx| p.set_view_mode(ViewMode::List, cx));

    // Create a folder whose sole file is used in an entry: `当前` pins the file,
    // `其他` deduplicates the file while keeping the folder row at count 0.
    let folder = dr_view_material::folders::create_folder(&e.ws, &e.book, "海图集", None).unwrap();
    let used_file = dr_view_material::import::import_bytes(
        &e.ws,
        &e.book,
        Some(&folder),
        dr_testkit::media::png(40, 30),
        "东岸海图",
    )
    .unwrap()
    .material;
    let other_file = dr_view_material::import::import_bytes(
        &e.ws,
        &e.book,
        None,
        dr_testkit::media::png(48, 36),
        "码头草图",
    )
    .unwrap()
    .material;
    out(
        &e.ws,
        "entry_template.put",
        json!({"book": e.book, "template": {"id": "test-media-tpl", "name": "设定",
            "modules": [{"id": "mod-media", "kind": "media", "name": "媒体"}]}}),
    );
    let entry = out(
        &e.ws,
        "entry.create",
        json!({"book": e.book, "template": "test-media-tpl", "title": "东岸"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    out(
        &e.ws,
        "module.put_media",
        json!({"book": e.book, "entry": entry, "module": "mod-media",
            "item": {"id": dr_model::id::new_uuid_v7(), "asset": used_file, "caption": ""}}),
    );
    reload(&e, &panel2, &mut vcx2);
    wait_for(&mut vcx2, |cx| {
        panel2.read_with(cx, |p, cx| p.current_for_entry(&entry, cx).len() == 1)
    });
    let current = panel2.read_with(&vcx2, |p, cx| p.current_for_entry(&entry, cx));
    assert_eq!(current[0].asset_id, used_file);
    assert_eq!(current[0].module_name, "媒体");
    let other_rows = panel2.read_with(&vcx2, |p, _| p.other_entries_for(&current));
    let folder_row = other_rows
        .iter()
        .find_map(|r| match r {
            Entry::Folder { id, count, .. } if id == &folder => Some(*count),
            _ => None,
        })
        .expect("empty-after-dedupe folder stays in 其他");
    assert_eq!(folder_row, 0);
    assert!(
        !other_rows
            .iter()
            .any(|r| matches!(r, Entry::Material { id, .. } if id == &used_file)),
        "pinned file is deduplicated from 其他"
    );
    assert!(
        other_rows
            .iter()
            .any(|r| matches!(r, Entry::Material { id, .. } if id == &other_file))
    );

    // Move `other_file` to Recently Deleted, verify it appears in trashed_assets,
    // restore it, then trash and permanently purge it.
    panel2.update(&mut vcx2, |p, cx| {
        p.delete(
            Selection {
                materials: vec![other_file.clone()],
                folders: Vec::new(),
            },
            cx,
        )
    });
    wait_for(&mut vcx2, |cx| {
        panel2.read_with(cx, |p, _| {
            p.trashed_assets().iter().any(|a| a.id == other_file)
        })
    });
    panel2.update(&mut vcx2, |p, cx| {
        p.restore_trashed_asset(other_file.clone(), cx)
    });
    wait_for(&mut vcx2, |cx| {
        panel2.read_with(cx, |p, _| {
            p.trashed_assets().is_empty() && materials(&e).iter().any(|m| m.id == other_file)
        })
    });
    panel2.update(&mut vcx2, |p, cx| {
        p.delete(
            Selection {
                materials: vec![other_file.clone()],
                folders: Vec::new(),
            },
            cx,
        )
    });
    wait_for(&mut vcx2, |cx| {
        panel2.read_with(cx, |p, _| {
            p.trashed_assets().iter().any(|a| a.id == other_file)
        })
    });
    panel2.update(&mut vcx2, |p, cx| {
        p.purge_trashed_asset(other_file.clone(), cx)
    });
    wait_for(&mut vcx2, |cx| {
        panel2.read_with(cx, |p, _| p.trashed_assets().is_empty())
    });

    // SAF-055: in Recently Deleted a file still says where it is used, before
    // it goes for good.
    panel2.update(&mut vcx2, |p, cx| {
        p.delete(
            Selection {
                materials: vec![used_file.clone()],
                folders: Vec::new(),
            },
            cx,
        )
    });
    wait_for(&mut vcx2, |cx| {
        panel2.read_with(cx, |p, _| {
            p.trashed_assets().iter().any(|a| a.id == used_file)
        })
    });
    let used = panel2.read_with(&vcx2, |p, _| p.usages_of(&used_file).to_vec());
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].entry_title, "东岸");
}

#[gpui::test]
fn filled_masonry_preserves_proportions_and_clicks_open_temporary_sheet(cx: &mut TestAppContext) {
    use dr_shell::Workspace as Shell;
    use dr_shell::nav::Target;
    use dr_shell::workspace::{FillPlace, RightTab};
    use dr_view_material::library::ViewMode;
    use gpui::{Modifiers, MouseButton};

    cx.executor().allow_parking();
    let e = env();
    let wide = dr_view_material::import::import_bytes(
        &e.ws,
        &e.book,
        None,
        dr_testkit::media::png(600, 200),
        "长卷风景",
    )
    .unwrap()
    .material;
    let square = dr_view_material::import::import_bytes(
        &e.ws,
        &e.book,
        None,
        dr_testkit::media::png(300, 300),
        "方图草稿",
    )
    .unwrap()
    .material;
    let tall = dr_view_material::import::import_bytes(
        &e.ws,
        &e.book,
        None,
        dr_testkit::media::png(200, 400),
        "立绘草图",
    )
    .unwrap()
    .material;

    cx.update(|cx| {
        let mut file = SettingsFile::in_memory();
        file.set(
            dr_shell::settings::registry::UI_LOCALE,
            "zh-CN".into(),
            None,
        )
        .ok();
        dr_shell::init(
            info(),
            Services {
                library: Some(e.ws.clone()),
                book: Some(e.book.clone()),
                ..Default::default()
            },
            file,
            cx,
        );
        dr_view_material::init(cx);
    });

    let (shell, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1400.0), px(900.0)));
    wait_for(cx, |cx| shell.read_with(cx, |ws, _| ws.book.id == e.book));

    shell.update_in(cx, |ws, window, cx| {
        if !ws.right.open {
            ws.toggle_right(window, cx);
        }
        ws.right.reveal.set(1.0);
        ws.right.panes.reveal(RightTab::Library);
        assert!(ws.enter_fill(FillPlace::Right, window, cx));
    });
    wait_for(cx, |cx| {
        shell.read_with(cx, |ws, _| {
            ws.is_filled(FillPlace::Right) && ws.fill_progress(FillPlace::Right) >= 1.0
        }) && !cx
            .update(|_, cx| dr_view_material::library::panels(cx))
            .is_empty()
    });
    let panel = cx
        .update(|_, cx| dr_view_material::library::panels(cx))
        .into_iter()
        .next()
        .unwrap();
    panel.update(cx, |p, cx| p.set_view_mode(ViewMode::Masonry, cx));

    let pic_wide: &'static str = Box::leak(format!("library-mc-pic-{wide}").into_boxed_str());
    let pic_square: &'static str = Box::leak(format!("library-mc-pic-{square}").into_boxed_str());
    let pic_tall: &'static str = Box::leak(format!("library-mc-pic-{tall}").into_boxed_str());
    let card_square: &'static str = Box::leak(format!("library-card-{square}").into_boxed_str());
    let card_tall: &'static str = Box::leak(format!("library-card-{tall}").into_boxed_str());
    let card_wide: &'static str = Box::leak(format!("library-card-{wide}").into_boxed_str());

    wait_for(cx, |cx| {
        cx.debug_bounds(pic_wide).is_some()
            && cx.debug_bounds(pic_square).is_some()
            && cx.debug_bounds(pic_tall).is_some()
            && panel.read_with(cx, |p, _| p.asset_info(&tall).is_some())
    });
    draw(cx);

    let b_wide = cx.debug_bounds(pic_wide).unwrap();
    let b_square = cx.debug_bounds(pic_square).unwrap();
    let b_tall = cx.debug_bounds(pic_tall).unwrap();
    for (label, b) in [("wide", b_wide), ("square", b_square), ("tall", b_tall)] {
        assert!(
            f32::from(b.size.width) <= 220.0,
            "{label} masonry image width should stay modest: {b:?}"
        );
    }
    assert!(
        b_tall.size.height > b_square.size.height && b_square.size.height > b_wide.size.height,
        "proportional heights: tall={b_tall:?}, square={b_square:?}, wide={b_wide:?}"
    );
    let tall_ratio = f32::from(b_tall.size.height) / f32::from(b_tall.size.width);
    assert!(
        (tall_ratio - 2.0).abs() < 0.25,
        "tall 1:2 image keeps ~2.0 aspect ratio: {tall_ratio} ({b_tall:?})"
    );
    let square_ratio = f32::from(b_square.size.height) / f32::from(b_square.size.width);
    assert!(
        (square_ratio - 1.0).abs() < 0.15,
        "square 1:1 image keeps ~1.0 aspect ratio: {square_ratio} ({b_square:?})"
    );

    let click = |cx: &mut VisualTestContext, pos| {
        cx.simulate_mouse_move(pos, None::<MouseButton>, Modifiers::default());
        cx.simulate_click(pos, Modifiers::default());
        draw(cx);
    };

    let pos = cx.debug_bounds(card_square).unwrap().center();
    click(cx, pos);
    wait_for(cx, |cx| cx.debug_bounds("peek-sheet").is_some());
    assert_eq!(
        panel.read_with(cx, |p, _| p.sheet_asset().map(str::to_owned)),
        Some(square.clone())
    );
    let sheet = cx.debug_bounds("peek-sheet").unwrap();
    for btn in ["se-sheet-open-tab", "se-sheet-close"] {
        let at = cx
            .debug_bounds(btn)
            .unwrap_or_else(|| panic!("missing sheet header button {btn}"));
        assert!(
            at.left() >= sheet.left() && at.right() <= sheet.right(),
            "{btn} inside sheet: {at:?} in {sheet:?}"
        );
    }

    let main_box = cx.debug_bounds("peek-split-main").unwrap();
    assert!(
        main_box.right() <= sheet.left() + px(2.0),
        "the sheet stands beside the library: main={main_box:?}, sheet={sheet:?}"
    );

    cx.simulate_keystrokes("escape");
    wait_for(cx, |cx| cx.debug_bounds("peek-sheet").is_none());
    assert_eq!(
        shell.read_with(cx, |ws, _| ws.filled()),
        Some(FillPlace::Right),
        "Esc dismissed Library sheet before exiting fill"
    );

    let tall_pos = cx.debug_bounds(card_tall).unwrap().center();
    click(cx, tall_pos);
    wait_for(cx, |cx| cx.debug_bounds("peek-sheet").is_some());
    let tall_pos = cx.debug_bounds(card_tall).unwrap().center();
    click(cx, tall_pos);
    wait_for(cx, |cx| cx.debug_bounds("peek-sheet").is_none());

    let wide_pos = cx.debug_bounds(card_wide).unwrap().center();
    click(cx, wide_pos);
    wait_for(cx, |cx| cx.debug_bounds("peek-sheet").is_some());
    let open_tab_pos = cx.debug_bounds("se-sheet-open-tab").unwrap().center();
    click(cx, open_tab_pos);
    wait_for(cx, |cx| {
        cx.debug_bounds("peek-sheet").is_none()
            && matches!(
                shell.read_with(cx, |ws, _| ws.nav.current().cloned()),
                Some(Target::Material(ref id)) if id.as_str() == wide
            )
    });
}

/// 2026-12-23 作者:「没有什么让素材卡片变小的必要条件……重排、换行之类的也行」.
/// The sheet takes columns from the filled masonry, whose cards stay near
/// their size and fill it to the edge (「可以允许一些大小调整来填满空白」), the
/// clicked one at the height it was clicked at; closing it puts every card
/// back.
#[gpui::test]
fn the_sheet_takes_columns_and_the_clicked_card_stays_in_place(cx: &mut TestAppContext) {
    use dr_shell::Workspace as Shell;
    use dr_shell::workspace::{FillPlace, RightTab};
    use dr_view_material::library::ViewMode;
    use gpui::{Bounds, Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent, point};

    cx.executor().allow_parking();
    let e = env();
    let made: Vec<String> = (0..36)
        .map(|i| {
            dr_view_material::import::import_bytes(
                &e.ws,
                &e.book,
                None,
                dr_testkit::media::png(200 + i % 5 * 60, 220 + i % 7 * 50),
                &format!("合成图 {i}"),
            )
            .unwrap()
            .material
        })
        .collect();
    cx.update(|cx| {
        dr_shell::init(
            info(),
            Services {
                library: Some(e.ws.clone()),
                book: Some(e.book.clone()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_view_material::init(cx);
    });
    let (shell, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1800.0), px(800.0)));
    wait_for(cx, |cx| shell.read_with(cx, |ws, _| ws.book.id == e.book));
    shell.update_in(cx, |ws, window, cx| {
        if !ws.right.open {
            ws.toggle_right(window, cx);
        }
        ws.right.reveal.set(1.0);
        ws.right.panes.reveal(RightTab::Library);
        assert!(ws.enter_fill(FillPlace::Right, window, cx));
    });
    wait_for(cx, |cx| {
        shell.read_with(cx, |ws, _| ws.fill_progress(FillPlace::Right) >= 1.0)
            && !cx
                .update(|_, cx| dr_view_material::library::panels(cx))
                .is_empty()
    });
    let panel = cx
        .update(|_, cx| dr_view_material::library::panels(cx))
        .remove(0);
    panel.update(cx, |p, cx| p.set_view_mode(ViewMode::Masonry, cx));
    let selectors: Vec<&'static str> = made
        .iter()
        .map(|id| &*Box::leak(format!("library-card-{id}").into_boxed_str()))
        .collect();
    let cards = |cx: &mut VisualTestContext| -> Vec<Option<Bounds<Pixels>>> {
        selectors.iter().map(|s| cx.debug_bounds(s)).collect()
    };
    wait_for(cx, |cx| cards(cx).iter().all(Option::is_some));
    let still = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            draw(cx);
        }
    };
    still(cx);
    // Part of the way down the pictures.
    let over = cards(cx)[0].unwrap().center();
    cx.simulate_mouse_move(over, None::<MouseButton>, Modifiers::default());
    cx.simulate_event(ScrollEvent {
        position: over,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-260.0))),
        ..Default::default()
    });
    still(cx);
    let before = cards(cx);
    let click = |cx: &mut VisualTestContext, at| {
        cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
        cx.simulate_click(at, Modifiers::default());
        still(cx);
    };
    // One in the middle of the window, in the last column.
    let (ix, at) = before
        .iter()
        .enumerate()
        .filter_map(|(ix, b)| b.map(|b| (ix, b)))
        .filter(|(_, b)| b.top() > px(300.0) && b.bottom() < px(700.0))
        .max_by(|a, b| a.1.left().partial_cmp(&b.1.left()).unwrap())
        .expect("a card in the middle of the window");
    click(cx, at.center());
    wait_for(cx, |cx| cx.debug_bounds("peek-sheet").is_some());
    still(cx);
    let sheet = cx.debug_bounds("peek-sheet").unwrap();
    let beside = cards(cx);
    for (was, now) in before.iter().zip(&beside) {
        let (Some(was), Some(now)) = (was, now) else {
            continue;
        };
        assert!(
            (0.85..1.3).contains(&(now.size.width / was.size.width)),
            "near its size: {was:?} → {now:?}"
        );
        assert!(now.right() <= sheet.left(), "{now:?} {sheet:?}");
    }
    let edge = |all: &[Option<Bounds<Pixels>>]| {
        all.iter()
            .flatten()
            .map(|b| b.right())
            .fold(px(0.0), Pixels::max)
    };
    let margin = px(1800.0) - edge(&before);
    assert!(
        (sheet.left() - edge(&beside) - margin).abs() < px(8.0),
        "filled to the edge, {margin:?} from it: {:?} {sheet:?}",
        edge(&beside)
    );
    let now = beside[ix].expect("the clicked card drawn");
    assert!(
        (now.top() - at.top()).abs() < px(1.0) && now.left() < at.left(),
        "clicked at {at:?}, now at {now:?}"
    );
    click(cx, now.center());
    wait_for(cx, |cx| cx.debug_bounds("peek-sheet").is_none());
    still(cx);
    let back = cards(cx)[ix].unwrap();
    assert!(
        (back.top() - at.top()).abs() < px(1.0) && (back.left() - at.left()).abs() < px(1.0),
        "{at:?} → {back:?}"
    );
}

#[gpui::test]
fn fill_and_unfill_flip_animation_has_zero_end_snap_including_from_beside_the_sheet(
    cx: &mut TestAppContext,
) {
    use dr_shell::Workspace as Shell;
    use dr_shell::workspace::{FillPlace, RightTab};
    use dr_view_material::library::ViewMode;
    use gpui::{Modifiers, MouseButton};

    struct Unfreeze;
    impl Drop for Unfreeze {
        fn drop(&mut self) {
            dr_ui::anim::freeze(None);
        }
    }

    cx.executor().allow_parking();
    let e = env();
    let folder = dr_view_material::folders::create_folder(&e.ws, &e.book, "参考集", None).unwrap();
    let _in_folder = dr_view_material::import::import_bytes(
        &e.ws,
        &e.book,
        Some(&folder),
        dr_testkit::media::png(300, 300),
        "夹内图",
    )
    .unwrap()
    .material;
    let img_a = dr_view_material::import::import_bytes(
        &e.ws,
        &e.book,
        None,
        dr_testkit::media::png(600, 300),
        "横图A",
    )
    .unwrap()
    .material;
    let img_b = dr_view_material::import::import_bytes(
        &e.ws,
        &e.book,
        None,
        dr_testkit::media::png(300, 500),
        "竖图B",
    )
    .unwrap()
    .material;
    let img_c = dr_view_material::import::import_bytes(
        &e.ws,
        &e.book,
        None,
        dr_testkit::media::png(400, 400),
        "方图C",
    )
    .unwrap()
    .material;

    cx.update(|cx| {
        let mut file = SettingsFile::in_memory();
        file.set(
            dr_shell::settings::registry::UI_LOCALE,
            "zh-CN".into(),
            None,
        )
        .ok();
        dr_shell::init(
            info(),
            Services {
                library: Some(e.ws.clone()),
                book: Some(e.book.clone()),
                ..Default::default()
            },
            file,
            cx,
        );
        dr_view_material::init(cx);
    });

    let _unfreeze = Unfreeze;
    let mut now = Instant::now();
    dr_ui::anim::freeze(Some(now));

    let (shell, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1400.0), px(900.0)));
    wait_for(cx, |cx| shell.read_with(cx, |ws, _| ws.book.id == e.book));

    shell.update_in(cx, |ws, window, cx| {
        if !ws.right.open {
            ws.toggle_right(window, cx);
        }
        ws.right.reveal.set(1.0);
        ws.right.panes.reveal(RightTab::Library);
    });
    wait_for(cx, |cx| {
        !cx.update(|_, cx| dr_view_material::library::panels(cx))
            .is_empty()
    });
    let panel = cx
        .update(|_, cx| dr_view_material::library::panels(cx))
        .into_iter()
        .next()
        .unwrap();
    panel.update(cx, |p, cx| {
        p.set_view_mode(ViewMode::Masonry, cx);
        p.set_masonry_flatten_folders(false, cx);
    });

    let sel_folder: &'static str =
        Box::leak(format!("library-folder-card-{folder}").into_boxed_str());
    let sel_a: &'static str = Box::leak(format!("library-card-{img_a}").into_boxed_str());
    let sel_b: &'static str = Box::leak(format!("library-card-{img_b}").into_boxed_str());
    let sel_c: &'static str = Box::leak(format!("library-card-{img_c}").into_boxed_str());
    let selectors = [sel_folder, sel_a, sel_b, sel_c];

    wait_for(cx, |cx| {
        selectors.iter().all(|s| cx.debug_bounds(s).is_some())
            && panel.read_with(cx, |p, _| p.asset_info(&img_c).is_some())
    });
    draw(cx);

    let capture = |cx: &mut VisualTestContext| -> Vec<(f32, f32, f32, f32)> {
        selectors
            .iter()
            .map(|s| {
                let b = cx.debug_bounds(s).unwrap_or_else(|| panic!("missing {s}"));
                (
                    f32::from(b.origin.x),
                    f32::from(b.origin.y),
                    f32::from(b.size.width),
                    f32::from(b.size.height),
                )
            })
            .collect()
    };

    let narrow_settled = capture(cx);

    let dur = dr_ui::tokens::motion::STRUCTURAL.duration;
    shell.update_in(cx, |ws, _, cx| {
        assert!(ws.enter_fill_with_motion(FillPlace::Right, false, cx));
    });
    draw(cx);
    let fill_frame0 = capture(cx);
    for (i, (a, b)) in narrow_settled.iter().zip(&fill_frame0).enumerate() {
        assert!(
            (a.0 - b.0).abs() < 0.5
                && (a.1 - b.1).abs() < 0.5
                && (a.2 - b.2).abs() < 0.5
                && (a.3 - b.3).abs() < 0.5,
            "fill frame 0 jumped at card {i}: narrow={a:?} frame0={b:?}"
        );
    }

    now += dur.mul_f32(0.99);
    dr_ui::anim::freeze(Some(now));
    draw(cx);
    let fill_near_end = capture(cx);

    now += dur.mul_f32(0.05);
    dr_ui::anim::freeze(Some(now));
    draw(cx);
    let fill_settled_1 = capture(cx);
    draw(cx);
    let fill_settled_2 = capture(cx);

    for (i, ((near, s1), s2)) in fill_near_end
        .iter()
        .zip(&fill_settled_1)
        .zip(&fill_settled_2)
        .enumerate()
    {
        assert!(
            (s1.0 - s2.0).abs() < 0.01
                && (s1.1 - s2.1).abs() < 0.01
                && (s1.2 - s2.2).abs() < 0.01
                && (s1.3 - s2.3).abs() < 0.01,
            "settled fill drifted on card {i}: {s1:?} vs {s2:?}"
        );
        assert!(
            (near.0 - s1.0).abs() < 3.0
                && (near.1 - s1.1).abs() < 3.0
                && (near.2 - s1.2).abs() < 2.0
                && (near.3 - s1.3).abs() < 2.0,
            "end-of-fill snap detected on card {i}: near={near:?} settled={s1:?}"
        );
    }

    let click = |cx: &mut VisualTestContext, pos| {
        cx.simulate_mouse_move(pos, None::<MouseButton>, Modifiers::default());
        cx.simulate_click(pos, Modifiers::default());
        draw(cx);
    };
    let pos_a = cx.debug_bounds(sel_a).unwrap().center();
    click(cx, pos_a);
    wait_for(cx, |cx| cx.debug_bounds("peek-sheet").is_some());
    draw(cx);
    let beside_settled = capture(cx);

    shell.update_in(cx, |ws, _, cx| {
        assert!(ws.exit_fill_with_motion(false, cx));
    });
    draw(cx);
    let unfill_frame0 = capture(cx);
    for (i, (a, b)) in beside_settled.iter().zip(&unfill_frame0).enumerate() {
        assert!(
            (a.0 - b.0).abs() < 0.5
                && (a.1 - b.1).abs() < 0.5
                && (a.2 - b.2).abs() < 0.5
                && (a.3 - b.3).abs() < 0.5,
            "unfill from beside the sheet jumped on frame 0 at card {i}: beside={a:?} frame0={b:?}"
        );
    }

    now += dur.mul_f32(0.99);
    dr_ui::anim::freeze(Some(now));
    draw(cx);
    let unfill_near_end = capture(cx);

    now += dur.mul_f32(0.05);
    dr_ui::anim::freeze(Some(now));
    draw(cx);
    let unfill_settled = capture(cx);

    for (i, ((near, settled), orig)) in unfill_near_end
        .iter()
        .zip(&unfill_settled)
        .zip(&narrow_settled)
        .enumerate()
    {
        assert!(
            (settled.0 - orig.0).abs() < 0.5
                && (settled.1 - orig.1).abs() < 0.5
                && (settled.2 - orig.2).abs() < 0.5
                && (settled.3 - orig.3).abs() < 0.5,
            "unfill settled did not return to original narrow rect at card {i}: settled={settled:?} orig={orig:?}"
        );
        assert!(
            (near.0 - settled.0).abs() < 3.0
                && (near.1 - settled.1).abs() < 3.0
                && (near.2 - settled.2).abs() < 2.0
                && (near.3 - settled.3).abs() < 2.0,
            "end-of-unfill snap detected on card {i}: near={near:?} settled={settled:?}"
        );
    }
}

/// A file's hover card opens as every other: the pointer resting on its row
/// (or its picture) brings it, it stays while the pointer is on it and its
/// folders unfold, and it goes once the pointer has left both.
#[gpui::test]
fn a_file_has_its_card_under_a_resting_pointer(cx: &mut TestAppContext) {
    use dr_view_material::library::ViewMode;
    use gpui::{Modifiers, point};

    let e = env();
    let id = dr_view_material::import::import_bytes(
        &e.ws,
        &e.book,
        None,
        dr_testkit::media::png(300, 300),
        "方图草稿",
    )
    .unwrap()
    .material;
    let (panel, mut cx) = open(cx, &e);
    let cx = &mut cx;
    // The card floats beside the column.
    cx.simulate_resize(size(px(900.), px(700.)));
    let row: &'static str = Box::leak(format!("library-card-{id}").into_boxed_str());
    let rest = |cx: &mut VisualTestContext, at, ms| {
        cx.simulate_mouse_move(at, None, Modifiers::none());
        draw(cx);
        cx.executor().advance_clock(Duration::from_millis(ms));
        draw(cx);
        draw(cx);
    };
    let away = point(px(890.), px(690.));
    let folders = "library-hc-move-toggle";
    for mode in [ViewMode::List, ViewMode::Masonry] {
        panel.update(cx, |p, cx| p.set_view_mode(mode, cx));
        wait_for(cx, |cx| cx.debug_bounds(row).is_some());
        rest(cx, away, 400);
        assert!(cx.debug_bounds(folders).is_none());
        let at = cx.debug_bounds(row).unwrap().center();
        rest(cx, at, 100);
        assert!(
            cx.debug_bounds(folders).is_none(),
            "not in passing, {mode:?}"
        );
        rest(cx, at, 200);
        let toggle = cx.debug_bounds(folders);
        let toggle = toggle.unwrap_or_else(|| panic!("no card, {mode:?}"));

        rest(cx, toggle.center(), 600);
        assert!(cx.debug_bounds(folders).is_some(), "it stays, {mode:?}");
        cx.simulate_click(toggle.center(), Modifiers::none());
        draw(cx);
        rest(cx, toggle.center(), 600);
        assert!(cx.debug_bounds(folders).is_some(), "and unfolds, {mode:?}");
        cx.simulate_click(toggle.center(), Modifiers::none());
        rest(cx, away, 400);
        assert!(cx.debug_bounds(folders).is_none(), "it goes, {mode:?}");
    }
}

/// A file larger than the sync service takes says on its card where it is:
/// on this device only, or on the one it was added on; its page there says so
/// in place of the picture. Without an account nothing syncs and nothing is
/// said.
#[gpui::test]
fn a_file_too_large_to_sync_says_where_it_is(cx: &mut TestAppContext) {
    use dr_i18n::keys::v5_files as k;
    use dr_shell::sync::{SyncControl, SyncUiStatus};
    use dr_view_material::card::does_not_sync;
    use gpui::{Modifiers, point};

    let e = env();
    let big = dr_store::asset::MAX_SYNC_BYTES + 1;
    let source = file(&e, "大图.png", dr_testkit::media::png(8, 8));
    std::fs::File::options()
        .write(true)
        .open(&source)
        .unwrap()
        .set_len(big)
        .unwrap();
    let id = dr_model::id::new_uuid_v7();
    let stored =
        e.ws.library()
            .import_asset(&dr_store::asset::SourceImport {
                book_id: &e.book,
                asset_id: &id,
                source: &source,
                mime: "image/png",
                ext: "png",
                dimensions: Some((8, 8)),
                limit: dr_store::asset::MAX_COPY_BYTES,
            })
            .unwrap();
    out(
        &e.ws,
        "asset.put",
        json!({"book": e.book, "id": id, "name": "大图", "kind": "image", "mime": "image/png",
               "size": big, "sha256": stored.sha256, "width": 8, "height": 8}),
    );
    let (_, mut cx) = open(cx, &e);
    let cx = &mut cx;
    cx.simulate_resize(size(px(900.), px(700.)));
    let row: &'static str = Box::leak(format!("library-card-{id}").into_boxed_str());
    let card = |cx: &mut VisualTestContext| {
        let away = point(px(890.), px(690.));
        wait_for(cx, |cx| cx.debug_bounds(row).is_some());
        let at = cx.debug_bounds(row).unwrap().center();
        for (at, ms) in [(away, 400), (at, 100), (at, 200)] {
            cx.simulate_mouse_move(at, None, Modifiers::none());
            draw(cx);
            cx.executor().advance_clock(Duration::from_millis(ms));
            draw(cx);
            draw(cx);
        }
        f32::from(cx.debug_bounds("library-hc-move-toggle").unwrap().origin.y)
    };
    let said =
        |cx: &mut VisualTestContext| cx.update(|_, cx| does_not_sync(&e.ws, &id, big as i64, cx));
    assert_eq!(said(cx), None);
    let without = card(cx);

    cx.update(|_, cx| {
        dr_shell::sync::set_control_hook(
            cx,
            SyncControl {
                status: Rc::new(|_| SyncUiStatus {
                    hosted_enabled: true,
                    ..SyncUiStatus::default()
                }),
                sync_now: Rc::new(|_| {}),
                set_paused: Rc::new(|_, _| {}),
                fetch_usage: Rc::new(|_| None),
            },
        );
    });
    let text = |cx: &mut VisualTestContext, key| cx.update(|_, cx| dr_shell::t(cx, key));
    assert_eq!(said(cx), Some(text(cx, k::KEPT_HERE)));
    assert!(card(cx) > without + 10., "a line more on its card");
    assert_eq!(
        cx.update(|_, cx| does_not_sync(&e.ws, &id, (big - 1) as i64, cx)),
        None
    );

    // On another device the record comes and the file does not.
    e.ws.library().remove_asset(&id).unwrap();
    assert_eq!(said(cx), Some(text(cx, k::KEPT_ELSEWHERE)));
    let book = Rc::new(Book::load(&e.ws, &e.book).unwrap());
    let host = dr_shell::pages::PageViewHost {
        workspace: WeakEntity::new_invalid(),
        library: e.ws.clone(),
        book_id: e.book.clone(),
        book,
    };
    let page = cx.update(|window, cx| {
        use gpui::AppContext as _;
        let kind = dr_view_material::MediaKind::Image;
        cx.new(|cx| dr_view_material::MediaPage::new(id.clone(), kind, host, window, cx))
    });
    wait_for(cx, |cx| page.read_with(cx, |p, _| p.trouble().is_some()));
    assert_eq!(
        page.read_with(cx, |p, _| p.trouble().cloned()),
        Some(dr_view_material::media::Trouble::NotSynced)
    );
}

/// 「永久删除」 in the library's Recently Deleted asks first (ENT-017): a
/// file by its name, a folder with how many files in it go.
#[gpui::test]
fn deleting_a_file_or_a_folder_for_good_asks_first(cx: &mut TestAppContext) {
    use dr_shell::Workspace as Shell;
    use dr_shell::v3::purge::PurgeQuestion;
    use dr_shell::workspace::{FillPlace, RightTab};

    cx.executor().allow_parking();
    let e = env();
    let outer = dr_view_material::folders::create_folder(&e.ws, &e.book, "资料", None).unwrap();
    let inner =
        dr_view_material::folders::create_folder(&e.ws, &e.book, "地图", Some(&outer)).unwrap();
    let file = |folder: Option<&str>, name: &str, w: u32| {
        let png = dr_testkit::media::png(w, 40);
        dr_view_material::import::import_bytes(&e.ws, &e.book, folder, png, name)
            .unwrap()
            .material
    };
    let loose = file(None, "散页", 40);
    let inside = file(Some(&outer), "街景", 50);
    let deep = file(Some(&inner), "东岸", 60);
    cx.update(|cx| {
        let services = Services {
            library: Some(e.ws.clone()),
            book: Some(e.book.clone()),
            ..Default::default()
        };
        dr_shell::init(info(), services, SettingsFile::in_memory(), cx);
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        dr_view_material::init(cx);
    });
    let (shell, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1400.0), px(900.0)));
    wait_for(cx, |cx| shell.read_with(cx, |ws, _| ws.book.id == e.book));
    shell.update_in(cx, |ws, window, cx| {
        if !ws.right.open {
            ws.toggle_right(window, cx);
        }
        ws.right.panes.reveal(RightTab::Library);
        assert!(ws.enter_fill(FillPlace::Right, window, cx));
    });
    wait_for(cx, |cx| {
        !cx.update(|_, cx| dr_view_material::library::panels(cx))
            .is_empty()
    });
    let panel = cx
        .update(|_, cx| dr_view_material::library::panels(cx))
        .remove(0);
    panel.update(cx, |p, cx| {
        let all = Selection {
            materials: vec![loose.clone()],
            folders: vec![outer.clone()],
        };
        p.delete(all, cx)
    });
    wait_for(cx, |cx| {
        panel.read_with(cx, |p, _| {
            p.trashed_assets().len() == 3 && p.trashed_folders().len() == 2
        })
    });
    let asked = |cx: &mut VisualTestContext| {
        draw(cx);
        shell.read_with(cx, |w, cx| {
            let q = w.dialog.clone()?.downcast::<PurgeQuestion>().unwrap();
            let q = q.read(cx);
            Some((q.title().to_owned(), q.body().to_owned()))
        })
    };
    let said = |title: &str, body: &str| Some((title.to_owned(), body.to_owned()));

    panel.update_in(cx, |p, window, cx| {
        p.ask_purge_asset(loose.clone(), window, cx)
    });
    assert_eq!(
        asked(cx),
        said("永久删除「散页」？", "1 个文件会永久删除，不能撤回。")
    );
    cx.simulate_keystrokes("enter");
    assert_eq!(asked(cx), None);
    assert_eq!(panel.read_with(cx, |p, _| p.trashed_assets().len()), 3);

    panel.update_in(cx, |p, window, cx| {
        p.ask_purge_folder(outer.clone(), window, cx)
    });
    assert_eq!(
        asked(cx),
        said("永久删除「资料」？", "2 个文件会永久删除，不能撤回。")
    );
    let yes = cx.debug_bounds("v5-purge-confirm").unwrap().center();
    cx.simulate_click(yes, gpui::Modifiers::default());
    wait_for(cx, |cx| {
        panel.read_with(cx, |p, _| p.trashed_folders().is_empty())
    });
    let left: Vec<String> = panel.read_with(cx, |p, _| {
        p.trashed_assets().iter().map(|a| a.id.clone()).collect()
    });
    assert_eq!(left, [loose], "{inside} and {deep} went");
}

/// A phone's filled library is the same column, wider: two columns of cards
/// inside the window, and a tap opens the file on the paper, no sheet beside
/// (docs/rust-rewrite/phone.md).
#[gpui::test]
fn on_a_phone_a_tapped_card_opens_the_file_and_no_sheet(cx: &mut TestAppContext) {
    use dr_shell::Workspace as Shell;
    use dr_shell::nav::Target;
    use dr_shell::workspace::{FillPlace, RightTab};
    use dr_view_material::library::ViewMode;

    cx.executor().allow_parking();
    let e = env();
    let made: Vec<String> = [
        (600, 200, "长卷风景"),
        (300, 300, "方图草稿"),
        (200, 400, "立绘草图"),
    ]
    .into_iter()
    .map(|(w, h, name)| {
        let bytes = dr_testkit::media::png(w, h);
        dr_view_material::import::import_bytes(&e.ws, &e.book, None, bytes, name)
            .unwrap()
            .material
    })
    .collect();
    cx.update(|cx| {
        let services = Services {
            library: Some(e.ws.clone()),
            book: Some(e.book.clone()),
            ..Default::default()
        };
        dr_shell::init(info(), services, SettingsFile::in_memory(), cx);
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        dr_view_material::init(cx);
        dr_ui::touch::set_phone(true, cx);
        dr_ui::theme::set_reduce_motion(Some(true), cx);
    });
    let (shell, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(393.0), px(852.0)));
    wait_for(cx, |cx| shell.read_with(cx, |ws, _| ws.book.id == e.book));
    shell.update_in(cx, |ws, window, cx| {
        if !ws.right.open {
            ws.toggle_right(window, cx);
        }
        ws.right.panes.reveal(RightTab::Library);
        assert!(ws.enter_fill(FillPlace::Right, window, cx));
    });
    wait_for(cx, |cx| {
        !cx.update(|_, cx| dr_view_material::library::panels(cx))
            .is_empty()
    });
    let panel = cx
        .update(|_, cx| dr_view_material::library::panels(cx))
        .remove(0);
    panel.update(cx, |p, cx| p.set_view_mode(ViewMode::Masonry, cx));
    let cards: Vec<&'static str> = (made.iter())
        .map(|id| &*Box::leak(format!("library-card-{id}").into_boxed_str()))
        .collect();
    wait_for(cx, |cx| {
        cards.iter().all(|card| cx.debug_bounds(card).is_some())
    });
    let at: Vec<_> = cards.iter().map(|c| cx.debug_bounds(c).unwrap()).collect();
    let mut lefts: Vec<i32> = at.iter().map(|b| f32::from(b.left()) as i32).collect();
    lefts.sort_unstable();
    lefts.dedup();
    assert_eq!(lefts.len(), 2, "two columns: {at:?}");
    assert!(
        at.iter()
            .all(|b| b.left() >= px(0.0) && b.right() <= px(393.0))
    );

    let finger = |cx: &mut VisualTestContext, phase, position| {
        let touch = gpui::TouchEvent {
            id: gpui::TouchId(1),
            phase,
            position,
            ..Default::default()
        };
        cx.update(|window, cx| window.dispatch_event(gpui::PlatformInput::Touch(touch), cx));
        draw(cx);
    };
    // Held, it has its card; a press off that closes it.
    let sheet = |cx: &mut VisualTestContext| {
        let card = format!("library-card-main-i:{}-sheet-card", made[1]);
        cx.debug_bounds(Box::leak(card.into_boxed_str()))
    };
    finger(cx, gpui::TouchPhase::Started, at[1].center());
    cx.executor().advance_clock(Duration::from_millis(700));
    draw(cx);
    finger(cx, gpui::TouchPhase::Ended, at[1].center());
    let card = sheet(cx).expect("a held card has its actions");
    assert!(card.left() >= px(0.0) && card.right() <= px(393.0));
    // The folders to move it to unfold in it.
    let folders = cx.debug_bounds("library-hc-move-toggle").unwrap();
    assert!(folders.size.height >= px(44.0));
    finger(cx, gpui::TouchPhase::Started, folders.center());
    finger(cx, gpui::TouchPhase::Ended, folders.center());
    let unfolded = sheet(cx).expect("the card stays for its folders");
    assert!(unfolded.size.height > card.size.height);
    let off = gpui::point(px(20.0), px(60.0));
    finger(cx, gpui::TouchPhase::Started, off);
    finger(cx, gpui::TouchPhase::Ended, off);
    assert!(sheet(cx).is_none());

    finger(cx, gpui::TouchPhase::Started, at[1].center());
    finger(cx, gpui::TouchPhase::Ended, at[1].center());
    wait_for(cx, |cx| {
        matches!(
            shell.read_with(cx, |ws, _| ws.nav.current().cloned()),
            Some(Target::Material(ref id)) if id.as_str() == made[1]
        )
    });
    assert!(panel.read_with(cx, |p, _| p.sheet_asset().is_none()));
    assert!(cx.debug_bounds("peek-sheet").is_none());
}

/// DST-005: a picture whose file is no longer on the disk says so instead of
/// looking as if it were still coming, until the file is there again.
#[gpui::test]
fn a_file_gone_from_the_disk_is_said_to_be_gone(cx: &mut TestAppContext) {
    let e = env();
    cx.update(|cx| {
        let mut settings = SettingsFile::in_memory();
        settings
            .set(
                dr_shell::settings::registry::UI_LOCALE,
                "zh-CN".into(),
                None,
            )
            .unwrap();
        let services = Services {
            library: Some(e.ws.clone()),
            ..Services::default()
        };
        dr_shell::init(info(), services, settings, cx);
    });
    let source = file(&e, "灯塔.png", dr_testkit::media::png(60, 40));
    let import = || {
        dr_view_material::import::import_paths(&e.ws, &e.book, None, std::slice::from_ref(&source))
    };
    let id = import().imported[0].material.clone();
    let folder = {
        let stored = e.ws.library().asset(&id, dr_store::asset::Variant::Source);
        stored.unwrap().unwrap().path.parent().unwrap().to_owned()
    };
    for kept in std::fs::read_dir(&folder).unwrap() {
        std::fs::remove_file(kept.unwrap().path()).unwrap();
    }
    let (panel, mut vcx) = open(cx, &e);
    let says = |cx: &mut VisualTestContext| {
        let info = materials(&e)[0].clone();
        panel.read_with(cx, |p, cx| p.subline_of(&info, cx).to_string())
    };
    wait_for(&mut vcx, |cx| says(cx) == "图片 · 文件不在了");
    // Put in again, the same file is the library's once more.
    assert_eq!(import().imported[0].material, id);
    wait_for(&mut vcx, |cx| says(cx) == "图片");
}
