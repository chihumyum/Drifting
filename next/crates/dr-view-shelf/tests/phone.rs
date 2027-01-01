//! All Projects under a finger (docs/rust-rewrite/phone.md): the covers two
//! to a row, a tap that opens a project, a hold that opens its card, and
//! where each act of the card leads; the pages it leads to.
//!
//! On GPUI's test platform, with raw touches its own recognizer reads.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dr_shell::{Services, Settings, SettingsFile, ShellInfo, Workspace, settings::registry};
use dr_view_shelf::{
    ExportBook, FootCard, ImportBook, Shelf, ShelfDialog, TemplatePick, data::ShelfData,
};
use dr_workspace::{Actor, Workspace as Library, WorkspaceOptions};
use gpui::{
    Bounds, Entity, Pixels, PlatformInput, Point, TestAppContext, TouchEvent, TouchId, TouchPhase,
    VisualTestContext, point, px, size,
};
use serde_json::{Value, json};

const VERSION: &str = "0.2.0-dev";
const W: f32 = 393.0;
const H: f32 = 852.0;

fn call(lib: &Library, name: &str, input: Value) -> Value {
    lib.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

/// The two sample books, 《慢钟》 with a summary and a goal.
fn library() -> (tempfile::TempDir, Library, String) {
    let dir = tempfile::tempdir().unwrap();
    let store =
        dr_store::Library::open(dir.path(), dr_workspace::library_options(VERSION)).unwrap();
    let mut first = String::new();
    for book in [
        dr_testkit::samples::a_q().unwrap(),
        dr_testkit::samples::slow_clock().unwrap(),
    ] {
        let book = dr_testkit::seed::book_to_v3(&book).unwrap();
        first = book.book_id().to_string();
        dr_testkit::seed::write_book_v3(&store, &book).unwrap();
    }
    store.rebuild_stale_indexes().unwrap();
    let lib = Library::open(store, WorkspaceOptions::default()).unwrap();
    (dir, lib, first)
}

/// A phone's window on All Projects, motion reduced, once it has been read.
fn open(
    cx: &mut TestAppContext,
    lib: Library,
) -> (Entity<Workspace>, Entity<Shelf>, &mut VisualTestContext) {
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
        Settings::update(cx, |s| {
            s.set(registry::UI_LOCALE, "zh-CN".into(), None).unwrap();
            s.set(registry::REDUCE_MOTION, json!(true), None).unwrap();
        });
        dr_ui::touch::set_phone(true, cx);
        dr_shell::v3::set_custom_templates_enabled(true, cx);
        dr_view_shelf::init(cx);
    });
    let (view, cx) = cx.add_window_view(Workspace::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(W), px(H)));
    wait(cx, "All Projects", |cx| {
        view.read_with(cx, |ws, _| ws.shelf.is_some())
    });
    let shelf = view
        .read_with(cx, |ws, _| ws.shelf.clone())
        .unwrap()
        .view
        .downcast::<Shelf>()
        .unwrap();
    until(&shelf, cx, "the covers", |d| !d.books.is_empty());
    (view, shelf, cx)
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx)
    });
    cx.run_until_parked();
}

fn wait(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        pump(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn until(
    shelf: &Entity<Shelf>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&ShelfData) -> bool,
) {
    wait(cx, what, |cx| {
        shelf.read_with(cx, |s, _| s.data.as_deref().is_some_and(&done))
    });
    pump(cx);
}

fn seen(cx: &mut VisualTestContext, selector: &str) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(selector.to_owned().into_boxed_str()))
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
    seen(cx, selector).unwrap_or_else(|| panic!("{selector} is not drawn"))
}

fn touch_event(phase: TouchPhase, position: Point<Pixels>) -> PlatformInput {
    PlatformInput::Touch(TouchEvent {
        id: TouchId(1),
        phase,
        position,
        ..Default::default()
    })
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    cx.update(|window, cx| window.dispatch_event(touch_event(phase, at), cx));
    pump(cx);
}

/// A finger from `from`, by `by` in eight moves of `ms` each, lifted while it
/// moves. GPUI takes a pan's speed from when its moves arrive and draws the
/// window after every update: they come in one, or a slow machine sees a
/// finger that stopped.
fn flick(cx: &mut VisualTestContext, from: Point<Pixels>, by: (f32, f32), ms: u64) {
    touch(cx, TouchPhase::Started, from);
    let at = |step: i32| from + point(px(by.0), px(by.1)) * (step as f32 / 8.0);
    cx.update(|window, cx| {
        for step in 1..=8 {
            let since = Instant::now();
            while since.elapsed() < Duration::from_millis(ms) {
                std::hint::spin_loop();
            }
            window.dispatch_event(touch_event(TouchPhase::Moved, at(step)), cx);
        }
        window.dispatch_event(touch_event(TouchPhase::Ended, at(8)), cx);
    });
    pump(cx);
}

fn tap(cx: &mut VisualTestContext, selector: &str) {
    let at = bounds(cx, selector).center();
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
    pump(cx);
}

/// A finger rests on `selector` and lifts.
fn hold(cx: &mut VisualTestContext, selector: &str) {
    let at = bounds(cx, selector).center();
    touch(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(700));
    pump(cx);
    touch(cx, TouchPhase::Ended, at);
    pump(cx);
}

fn dialog(shelf: &Entity<Shelf>, cx: &mut VisualTestContext) -> Option<ShelfDialog> {
    shelf.read_with(cx, |s, _| s.dialog())
}

fn cover(book: &str) -> String {
    format!("shelf-card-{book}")
}

#[gpui::test]
fn the_covers_stand_two_to_a_row(cx: &mut TestAppContext) {
    let (_dir, lib, _) = library();
    for name in ["旧稿", "短篇集"] {
        call(&lib, "project.create", json!({ "name": name }));
    }
    let (_view, shelf, cx) = open(cx, lib);
    until(&shelf, cx, "four projects", |d| d.books.len() == 4);
    let ids: Vec<String> = shelf.read_with(cx, |s, _| {
        let data = s.data.as_deref().unwrap();
        data.books.iter().map(|b| b.id.clone()).collect()
    });
    let at: Vec<Bounds<Pixels>> = ids.iter().map(|id| bounds(cx, &cover(id))).collect();
    assert_eq!(at[0].top(), at[1].top(), "the first two share a row");
    assert_eq!(at[2].top(), at[3].top(), "and so do the next");
    assert_eq!(at[0].left(), at[2].left());
    assert_eq!(at[1].left(), at[3].left());
    assert_eq!(at[0].size.width, at[1].size.width);
    assert!(at[2].top() >= at[0].bottom() && at[1].left() >= at[0].right());
    assert_eq!(
        at[0].left(),
        px(W) - at[1].right(),
        "the two stand in the middle"
    );
    // One paper, no rail: the desktop's cells are not here.
    assert!(seen(cx, "shelf-import-label").is_none());
    assert!(seen(cx, "shelf-new-card").is_none());
}

#[gpui::test]
fn a_tap_on_a_cover_opens_the_project(cx: &mut TestAppContext) {
    let (_dir, lib, book) = library();
    let (view, _shelf, cx) = open(cx, lib);
    tap(cx, &cover(&book));
    wait(cx, "the project", |cx| {
        view.read_with(cx, |ws, _| !ws.shelf_open && ws.book_id == book)
    });
}

#[gpui::test]
fn a_held_cover_opens_its_card_and_lifting_leaves_it_open(cx: &mut TestAppContext) {
    let (_dir, lib, book) = library();
    let (view, shelf, cx) = open(cx, lib);
    let held = Some(FootCard::Book(book.clone()));
    hold(cx, &cover(&book));
    assert_eq!(shelf.read_with(cx, |s, _| s.foot_card().cloned()), held);
    assert!(
        view.read_with(cx, |ws, _| ws.shelf_open),
        "holding a cover does not open the project"
    );
    let card = bounds(cx, "shelf-held-card");
    assert!(card.bottom() <= px(H) && card.top() > px(H / 2.0));
    for part in [
        "shelf-held-summary",
        "shelf-held-recent",
        "shelf-held-edit",
        "shelf-held-export",
        "shelf-held-trash",
    ] {
        let part = bounds(cx, part);
        assert!(part.left() >= card.left() && part.right() <= card.right());
    }
    // A press off the card closes it, and does nothing else.
    let off = bounds(cx, &cover(&book)).origin + point(px(20.0), px(20.0));
    touch(cx, TouchPhase::Started, off);
    touch(cx, TouchPhase::Ended, off);
    assert!(shelf.read_with(cx, |s, _| s.foot_card().is_none()));
    assert!(view.read_with(cx, |ws, _| ws.shelf_open));
}

/// GPUI's coasting goes by time alone and takes the next touch for the finger
/// that stops it: a flick to the shelf's end went on for seconds after the
/// shelf had stood still, and a tap there did nothing.
#[gpui::test]
fn a_tap_after_a_flick_to_the_end_is_a_tap(cx: &mut TestAppContext) {
    let (_dir, lib, _) = library();
    for n in 1..=9 {
        call(
            &lib,
            "project.create",
            json!({ "name": format!("短篇{n}") }),
        );
    }
    let (view, shelf, cx) = open(cx, lib);
    until(&shelf, cx, "ten projects and the sample", |d| {
        d.books.len() == 11
    });
    pump(cx);
    let last = shelf.read_with(cx, |s, _| {
        s.data.as_deref().unwrap().books.last().unwrap().id.clone()
    });
    let push = |cx: &mut VisualTestContext| {
        flick(cx, point(px(196.0), px(700.0)), (0.0, -240.0), 4);
    };
    // Far less than the seconds the coasting has left.
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(8));
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
            });
            pump(cx);
        }
    };
    // Back to the head, the finger resting before it lifts.
    let back = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            touch(cx, TouchPhase::Started, point(px(196.0), px(200.0)));
            touch(cx, TouchPhase::Moved, point(px(196.0), px(260.0)));
            touch(cx, TouchPhase::Moved, point(px(196.0), px(700.0)));
            std::thread::sleep(Duration::from_millis(150));
            touch(cx, TouchPhase::Ended, point(px(196.0), px(700.0)));
        }
        pump(cx);
    };
    let start = bounds(cx, &cover(&last)).top();
    // A machine that stopped between two of the finger's moves saw no speed in
    // them (240 px and no more, on GitHub's Mac, 2026-12-27). Pushed again
    // then.
    let mut coasted = px(0.0);
    for _ in 0..6 {
        push(cx);
        frames(cx);
        coasted = start - bounds(cx, &cover(&last)).top();
        if coasted > px(300.0) {
            break;
        }
        back(cx);
        assert_eq!(bounds(cx, &cover(&last)).top(), start, "at the head again");
    }
    assert!(coasted > px(300.0), "it goes on by itself: {coasted:?}");
    // The end is reached with most of the speed left.
    for _ in 0..12 {
        push(cx);
        if bounds(cx, &cover(&last)).bottom() < px(H) {
            break;
        }
    }
    push(cx);
    push(cx);
    frames(cx);
    let at = bounds(cx, &cover(&last));
    assert!(at.top() < start && at.bottom() < px(H), "the shelf's end");
    tap(cx, &cover(&last));
    wait(cx, "the last project", |cx| {
        view.read_with(cx, |ws, _| !ws.shelf_open && ws.book_id == last)
    });
}

/// The writing map comes with the first words written.
#[gpui::test]
fn the_writing_map_comes_with_the_first_words(cx: &mut TestAppContext) {
    let (_dir, lib, book) = library();
    let (_view, shelf, cx) = open(cx, lib.clone());
    wait(cx, "the covers' pictures", |cx| {
        shelf.read_with(cx, |s, _| s.art.is_some())
    });
    pump(cx);
    assert!(seen(cx, "shelf-heat").is_none());
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    call(
        &lib,
        "writing_day.record",
        json!({ "book": book, "device": "synthetic", "day": today, "words": 420 }),
    );
    shelf.update(cx, |s, cx| s.reload(cx));
    wait(cx, "the writing map", |cx| seen(cx, "shelf-heat").is_some());
    let map = bounds(cx, "shelf-heat");
    let width = cx.update(|window, _| window.viewport_size().width);
    assert_eq!(map.left(), width - map.right(), "as far from either edge");
}

/// The card shows how far a project is only when it has a goal.
#[gpui::test]
fn the_progress_shows_with_a_goal(cx: &mut TestAppContext) {
    let (_dir, lib, book) = library();
    let (_view, shelf, cx) = open(cx, lib);
    let goal = shelf.read_with(cx, |s, _| {
        let data = s.data.as_deref().unwrap();
        let book = data.books.iter().find(|b| b.id == book).unwrap();
        book.word_target.filter(|t| *t > 0)
    });
    hold(cx, &cover(&book));
    assert_eq!(seen(cx, "shelf-held-progress").is_some(), goal.is_some());
}

#[gpui::test]
fn editing_from_the_card_is_a_page_that_saves(cx: &mut TestAppContext) {
    let (_dir, lib, book) = library();
    let (_view, shelf, cx) = open(cx, lib);
    hold(cx, &cover(&book));
    tap(cx, "shelf-held-edit");
    assert_eq!(dialog(&shelf, cx), Some(ShelfDialog::Edit(book.clone())));
    assert!(shelf.read_with(cx, |s, _| s.foot_card().is_none()));
    let page = bounds(cx, "shelf-form");
    assert_eq!(page.size, size(px(W), px(H)), "a page, not a dialog");
    let (name, _) = shelf.read_with(cx, |s, _| s.form_fields()).unwrap();
    name.update(cx, |field, cx| field.set_text("停摆", cx));
    tap(cx, "shelf-form-submit");
    until(&shelf, cx, "the new name", |d| {
        d.books.iter().any(|b| b.id == book && b.name == "停摆")
    });
    assert_eq!(dialog(&shelf, cx), None, "saving closes the page");

    // The way back leaves the project as it was.
    hold(cx, &cover(&book));
    tap(cx, "shelf-held-edit");
    tap(cx, "shelf-form-back");
    assert_eq!(dialog(&shelf, cx), None);
}

#[gpui::test]
fn exporting_from_the_card_asks_for_that_project(cx: &mut TestAppContext) {
    let (_dir, lib, book) = library();
    let (_view, shelf, cx) = open(cx, lib);
    let asked: Rc<RefCell<Vec<String>>> = Rc::default();
    cx.update(|_, cx| {
        let asked = Rc::clone(&asked);
        cx.on_action(move |a: &ExportBook, _| asked.borrow_mut().push(a.book.clone()));
    });
    hold(cx, &cover(&book));
    tap(cx, "shelf-held-export");
    assert_eq!(*asked.borrow(), [book]);
    assert!(shelf.read_with(cx, |s, _| s.foot_card().is_none()));
}

#[gpui::test]
fn a_project_goes_to_recently_deleted_and_comes_back(cx: &mut TestAppContext) {
    let (_dir, lib, book) = library();
    let (_view, shelf, cx) = open(cx, lib);
    // Asked first, at the foot; 取消 keeps it.
    hold(cx, &cover(&book));
    tap(cx, "shelf-held-trash");
    assert_eq!(dialog(&shelf, cx), Some(ShelfDialog::Trash(book.clone())));
    bounds(cx, "shelf-trash-card");
    tap(cx, "shelf-trash-cancel");
    assert_eq!(dialog(&shelf, cx), None);
    assert!(seen(cx, &cover(&book)).is_some());

    hold(cx, &cover(&book));
    tap(cx, "shelf-held-trash");
    tap(cx, "shelf-trash-confirm");
    until(&shelf, cx, "the project to go", |d| {
        d.trashed.iter().any(|b| b.id == book)
    });
    assert_eq!(dialog(&shelf, cx), None);
    assert!(seen(cx, &cover(&book)).is_none());

    // Its page: 恢复 brings it back.
    tap(cx, "shelf-deleted");
    assert_eq!(dialog(&shelf, cx), Some(ShelfDialog::RecentlyDeleted));
    bounds(cx, &format!("shelf-trashed-{book}"));
    tap(cx, &format!("shelf-restore-{book}"));
    until(&shelf, cx, "the project back", |d| {
        d.books.iter().any(|b| b.id == book) && d.trashed.is_empty()
    });
    tap(cx, "shelf-deleted-back");
    assert_eq!(dialog(&shelf, cx), None);
    assert!(seen(cx, &cover(&book)).is_some());
}

/// Deleting for good is asked over the page, which stays under the question
/// and after it.
#[gpui::test]
fn deleting_for_good_is_asked_over_its_page(cx: &mut TestAppContext) {
    let (_dir, lib, book) = library();
    call(&lib, "book.trash", json!({ "book": book }));
    let (_view, shelf, cx) = open(cx, lib);
    until(&shelf, cx, "Recently Deleted", |d| d.trashed.len() == 1);
    tap(cx, "shelf-deleted");
    tap(cx, &format!("shelf-purge-{book}"));
    assert_eq!(dialog(&shelf, cx), Some(ShelfDialog::Purge(book.clone())));
    bounds(cx, "shelf-deleted");
    bounds(cx, "shelf-purge-card");
    tap(cx, "shelf-purge-cancel");
    assert_eq!(dialog(&shelf, cx), Some(ShelfDialog::RecentlyDeleted));
    tap(cx, &format!("shelf-purge-{book}"));
    tap(cx, "shelf-purge-confirm");
    until(&shelf, cx, "the project gone", |d| d.trashed.is_empty());
    assert_eq!(dialog(&shelf, cx), Some(ShelfDialog::RecentlyDeleted));
}

#[gpui::test]
fn a_new_project_is_a_page_that_opens_what_it_makes(cx: &mut TestAppContext) {
    let (_dir, lib, book) = library();
    let template = template(&lib, &book);
    let (view, shelf, cx) = open(cx, lib);
    until(&shelf, cx, "the template", |d| d.templates.len() == 1);
    tap(cx, "shelf-new");
    assert_eq!(dialog(&shelf, cx), Some(ShelfDialog::Create));
    assert_eq!(bounds(cx, "shelf-new-page").size, size(px(W), px(H)));
    bounds(cx, "shelf-new-preview-tree");
    let page = shelf.read_with(cx, |s, _| s.new_project_dialog()).unwrap();
    tap(cx, &format!("shelf-new-pick-{template}"));
    assert_eq!(
        page.read_with(cx, |m, _| m.selected().clone()),
        TemplatePick::Library(template)
    );
    wait(cx, "the template's structure", |cx| {
        page.read_with(cx, |m, _| m.selected_value().is_some())
    });
    // Back and again: nothing was made.
    tap(cx, "shelf-new-page-back");
    assert_eq!(dialog(&shelf, cx), None);
    tap(cx, "shelf-new");
    tap(cx, "shelf-new-submit");
    wait(cx, "the new project", |cx| {
        view.read_with(cx, |ws, _| {
            !ws.shelf_open && !ws.book_id.is_empty() && ws.book_id != book
        })
    });
}

/// `book` saved as a template of mine.
fn template(lib: &Library, book: &str) -> String {
    call(
        lib,
        "project_template.save",
        json!({ "book": book, "name": "短篇集" }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Of my templates one card has what can be done with each; the page is
/// under the question of deleting it, and goes with the last of them.
#[gpui::test]
fn my_templates_have_a_page(cx: &mut TestAppContext) {
    let (_dir, lib, book) = library();
    let template = template(&lib, &book);
    let (_view, shelf, cx) = open(cx, lib);
    until(&shelf, cx, "the template", |d| d.templates.len() == 1);
    tap(cx, "shelf-my-templates");
    assert_eq!(dialog(&shelf, cx), Some(ShelfDialog::Templates));
    let delete = format!("shelf-template-delete-{template}");
    tap(cx, &format!("shelf-template-{template}"));
    bounds(cx, &format!("shelf-template-edit-{template}"));
    bounds(cx, &format!("shelf-template-export-{template}"));
    tap(cx, &delete);
    let asked = Some(ShelfDialog::DeleteTemplate(template.clone()));
    assert_eq!(dialog(&shelf, cx), asked);
    bounds(cx, "shelf-templates");
    assert!(seen(cx, &delete).is_none(), "the act closed its card");
    tap(cx, "shelf-delete-template-cancel");
    assert_eq!(dialog(&shelf, cx), Some(ShelfDialog::Templates));
    tap(cx, &format!("shelf-template-{template}"));
    tap(cx, &delete);
    tap(cx, "shelf-delete-template-confirm");
    until(&shelf, cx, "the template gone", |d| d.templates.is_empty());
    assert_eq!(dialog(&shelf, cx), None);
    assert!(seen(cx, "shelf-my-templates").is_none(), "its row went too");
}

#[gpui::test]
fn my_modules_have_a_page_that_leads_to_the_workbench(cx: &mut TestAppContext) {
    let (_dir, lib, _) = library();
    let (_, raw) = dr_testkit::samples::MODULE_FILES[0];
    let value: Value = serde_json::from_str(raw).unwrap();
    let id = call(&lib, "custom_module.create", json!({ "value": value }))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (view, shelf, cx) = open(cx, lib);
    until(&shelf, cx, "the module", |d| d.modules.len() == 1);
    tap(cx, "shelf-my-modules");
    assert_eq!(dialog(&shelf, cx), Some(ShelfDialog::Modules));
    // Held, it has its card; tapped, it opens.
    hold(cx, &format!("shelf-module-{id}"));
    bounds(cx, &format!("shelf-module-export-{id}"));
    assert!(view.read_with(cx, |ws, _| ws.shelf_open));
    let off = point(px(200.0), px(60.0));
    touch(cx, TouchPhase::Started, off);
    touch(cx, TouchPhase::Ended, off);
    tap(cx, &format!("shelf-module-{id}"));
    wait(cx, "the workbench's project", |cx| {
        view.read_with(cx, |ws, _| !ws.shelf_open)
    });
}

/// A notice stands over the page's own buttons; one that takes back a step
/// of a project belongs to that project and is not shown here.
#[gpui::test]
fn a_notice_stands_over_the_buttons_at_the_foot(cx: &mut TestAppContext) {
    let (_dir, lib, book) = library();
    let (view, _shelf, cx) = open(cx, lib);
    view.update(cx, |ws, cx| ws.toast("已导出", cx));
    pump(cx);
    let (notice, button) = (bounds(cx, "workspace-toast"), bounds(cx, "shelf-import"));
    assert!(notice.bottom() <= button.top(), "{notice:?} {button:?}");
    assert!(notice.bottom() >= button.top() - px(40.0), "near them");

    view.update(cx, |ws, cx| ws.offer_undo("移动 · 第一章", &book, 1, cx));
    pump(cx);
    assert!(seen(cx, "workspace-toast").is_none());
}

#[gpui::test]
fn import_is_a_card_at_the_foot(cx: &mut TestAppContext) {
    let (_dir, lib, _) = library();
    let (_view, shelf, cx) = open(cx, lib);
    let asked: Rc<RefCell<usize>> = Rc::default();
    cx.update(|_, cx| {
        let asked = Rc::clone(&asked);
        cx.on_action(move |_: &ImportBook, _| *asked.borrow_mut() += 1);
    });
    tap(cx, "shelf-import");
    assert_eq!(
        shelf.read_with(cx, |s, _| s.foot_card().cloned()),
        Some(FootCard::Import)
    );
    bounds(cx, "shelf-import-template");
    bounds(cx, "shelf-import-module");
    tap(cx, "shelf-import-book");
    assert_eq!(*asked.borrow(), 1);
    assert!(shelf.read_with(cx, |s, _| s.foot_card().is_none()));
}

/// A finger from `from`, by `by`, not lifted yet.
fn push(cx: &mut VisualTestContext, from: Point<Pixels>, by: (f32, f32)) -> Point<Pixels> {
    let at = |t: f32| from + point(px(by.0 * t), px(by.1 * t));
    touch(cx, TouchPhase::Started, from);
    for i in 1..=8 {
        touch(cx, TouchPhase::Moved, at(i as f32 / 8.0));
    }
    at(1.0)
}

/// The row of projects over an open project, more of them than fit, with
/// the open one's card and every project's id.
fn dropped_row(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<Workspace>,
    String,
    Vec<String>,
    &mut VisualTestContext,
) {
    let (dir, lib, first) = library();
    for n in 0..4 {
        call(
            &lib,
            "project.create",
            json!({ "name": format!("项目{n}") }),
        );
    }
    let (view, shelf, cx) = open(cx, lib);
    until(&shelf, cx, "six projects", |d| d.books.len() == 6);
    let all = shelf.read_with(cx, |s, _| {
        let data = s.data.as_deref().unwrap();
        data.books.iter().map(|b| b.id.clone()).collect()
    });
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.open(&first, window, cx)));
    wait(cx, "the project", |cx| {
        view.read_with(cx, |ws, _| ws.book.id == first && !ws.shelf_open)
    });
    cx.dispatch_action(dr_shell::actions::ToggleProjects);
    let card = format!("projects-card-{first}");
    wait(cx, "the row", |cx| seen(cx, &card).is_some());
    (dir, view, card, all, cx)
}

fn row_open(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |ws, _| ws.projects_open)
}

/// The author, 2026-12-26: a push up on the cards moved them sideways.
#[gpui::test]
fn the_row_of_projects_goes_up_with_a_finger_and_its_cards_go_sideways(cx: &mut TestAppContext) {
    let (_dir, view, card, _, cx) = dropped_row(cx);
    let from = bounds(cx, &card);

    // Up: the whole sheet, by as much as the finger, and no card sideways.
    let at = push(cx, from.center(), (-6.0, -80.0));
    let moved = bounds(cx, &card);
    assert_eq!(moved.left(), from.left());
    assert!((moved.top() - from.top() + px(80.0)).abs() < px(1.0));
    touch(cx, TouchPhase::Ended, at);
    assert!(!row_open(&view, cx));
    assert!(seen(cx, &card).is_none());
    // Nothing coasts on: the next tap is a tap.
    cx.dispatch_action(dr_shell::actions::ToggleProjects);
    wait(cx, "the row again", |cx| seen(cx, &card).is_some());
    assert_eq!(bounds(cx, &card), from);

    // Not far enough, or down: it comes back.
    for by in [-20.0, 70.0] {
        let at = push(cx, from.center(), (0.0, by));
        touch(cx, TouchPhase::Ended, at);
        assert!(row_open(&view, cx), "{by}");
        assert_eq!(bounds(cx, &card), from, "{by}");
    }

    // Sideways: the cards, the sheet where it was.
    let at = push(cx, from.center(), (-90.0, 6.0));
    let moved = bounds(cx, &card);
    assert!(moved.left() < from.left() - px(60.0), "{moved:?}");
    assert_eq!(moved.top(), from.top());
    touch(cx, TouchPhase::Ended, at);
    assert!(row_open(&view, cx));
}

#[gpui::test]
fn a_push_up_or_a_tap_below_the_row_of_projects_puts_it_away(cx: &mut TestAppContext) {
    let (_dir, view, card, _, cx) = dropped_row(cx);
    let below = point(px(W / 2.0), px(700.0));
    let at = push(cx, below, (0.0, -60.0));
    touch(cx, TouchPhase::Ended, at);
    assert!(!row_open(&view, cx));

    cx.dispatch_action(dr_shell::actions::ToggleProjects);
    wait(cx, "the row again", |cx| seen(cx, &card).is_some());
    touch(cx, TouchPhase::Started, below);
    touch(cx, TouchPhase::Ended, below);
    assert!(!row_open(&view, cx));
}

/// One frame, and when what coasts moved in it.
fn frame(cx: &mut VisualTestContext) -> Instant {
    std::thread::sleep(Duration::from_millis(8));
    let at = Instant::now();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    pump(cx);
    at
}

fn frames(cx: &mut VisualTestContext, n: usize) {
    for _ in 0..n {
        frame(cx);
    }
}

/// A project other than the open one, and a point in sight on its card.
fn other_card(
    view: &Entity<Workspace>,
    all: &[String],
    cx: &mut VisualTestContext,
) -> (String, Point<Pixels>) {
    let open = view.read_with(cx, |ws, _| ws.book_id.clone());
    all.iter()
        .filter(|id| **id != open)
        .find_map(|id| {
            let card = seen(cx, &format!("projects-card-{id}"))?;
            let (left, right) = (card.left().max(px(0.0)), card.right().min(px(W)));
            let at = point((left + right) / 2.0, card.center().y);
            (right - left > px(60.0)).then(|| (id.clone(), at))
        })
        .expect("another card is in sight")
}

fn tap_at(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
}

/// The author, 2026-12-26: after a slide along the row it sometimes took two
/// taps to go to a project. GPUI still coasted, over a row that stood at its
/// end or as good as still, and took the first for the finger that stops it.
#[gpui::test]
fn one_tap_opens_a_project_after_the_row_was_slid(cx: &mut TestAppContext) {
    let (_dir, view, card, all, cx) = dropped_row(cx);
    let from = bounds(cx, &card).center();
    let right = point(px(W - 20.0), from.y);
    // To the row's end, with most of the speed left.
    for _ in 0..8 {
        flick(cx, right, (-340.0, 0.0), 4);
        frames(cx, 6);
    }
    flick(cx, right, (-340.0, 0.0), 4);
    frames(cx, 30);
    let (book, at) = other_card(&view, &all, cx);
    tap_at(cx, at);
    wait(cx, "the project at the end", |cx| {
        view.read_with(cx, |ws, _| ws.book_id == book)
    });

    // Part of the way: the tap comes while the row still slides, slower than
    // a hand would let it go by.
    let mut slid = false;
    let mut slowest = Duration::ZERO;
    for by in [-120.0, -160.0, 160.0, -200.0, 200.0, -160.0] {
        if !row_open(&view, cx) {
            cx.dispatch_action(dr_shell::actions::ToggleProjects);
        }
        let open = view.read_with(cx, |ws, _| ws.book_id.clone());
        let card = format!("projects-card-{open}");
        wait(cx, "the row again", |cx| seen(cx, &card).is_some());
        // Slow enough not to reach the row's end every time.
        flick(cx, point(px(W / 2.0), from.y), (by, 0.0), 16);
        let mut at = frame(cx);
        let speed = loop {
            let (since, x) = (at, bounds(cx, &card).left());
            // Long enough to tell a speed by, short enough on a slow machine
            // not to sleep through the rest of the slide. What a machine
            // stands still for after a frame is the next one's.
            while at - since < Duration::from_millis(40) {
                let next = frame(cx);
                slowest = slowest.max(next - at);
                at = next;
            }
            let gone = f32::from((bounds(cx, &card).left() - x).abs());
            let speed = gone / (at - since).as_secs_f32();
            if speed < 350.0 {
                break speed;
            }
        };
        let x = bounds(cx, &card).left();
        frame(cx);
        if bounds(cx, &card).left() == x {
            // At its end: as above, it is told from a slide by a few steps
            // that move nothing.
            frames(cx, 30);
        } else {
            slid |= speed > 60.0;
        }
        let (book, at) = other_card(&view, &all, cx);
        tap_at(cx, at);
        wait(cx, "the project tapped", |cx| {
            view.read_with(cx, |ws, _| ws.book_id == book)
        });
    }
    // A machine that takes this long for a frame may miss every slide.
    assert!(
        slid || slowest > Duration::from_millis(60),
        "one of the taps came on a row that slid"
    );
}
