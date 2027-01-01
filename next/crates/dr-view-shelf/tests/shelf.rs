//! The bookshelf on GPUI's test platform, over a real library (two of
//! dr-testkit's sample books, 《慢钟》 and 《阿Q正传》, read through F3): the
//! window opens on it and lists the books with F3's numbers (or straight on
//! the book open when it last closed); a card opens its book, the button
//! right of the traffic lights drops the row of projects, which goes to
//! 全部项目, and the red light closes the window; a new book is created
//! and opened; a book is
//! renamed, moved to Recently Deleted and restored; Recently Deleted counts
//! the days left and deletes a book for good; the books due go two minutes
//! after the shelf shows; a double click on the empty desk starts a new
//! book; Esc closes a dialog; each card carries its cover, its genre and
//! its last 30 days, the heat map follows the card under the pointer, and
//! the round button turns every cover; on the sea of characters a press on
//! the bare desk rings through it and a sample lands once, waiting until it
//! is opened.

use std::time::{Duration, Instant};

use dr_shell::{Services, SettingsFile, ShellInfo, Workspace};
use dr_view_shelf::{PURGE_EXPIRED_AFTER, Shelf, ShelfDialog, art};
use dr_view_shelf_art::{CoverStyle, cover_is_dark, cover_key};
use dr_workspace::{
    Actor, Workspace as Library,
    commands::{
        BookIn,
        book::BookTrash,
        stats::{WritingDayIn, WritingDayRecord},
    },
};
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext,
    VisualTestContext, point, px,
};

const VERSION: &str = "0.2.0-dev";

fn info() -> ShellInfo {
    ShellInfo {
        app_name: "Drifting Next",
        bundle_id: "cc.drifting.next.dev",
        version: VERSION,
        url_scheme: "drifting-next-dev",
        forced_appearance: None,
    }
}

/// A library holding 《慢钟》 and 《阿Q正传》.
fn library() -> (tempfile::TempDir, Library) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let lib = dr_store::Library::open(&root, dr_workspace::library_options(VERSION)).unwrap();
    for book in [
        dr_testkit::samples::slow_clock().unwrap(),
        dr_testkit::samples::a_q().unwrap(),
    ] {
        dr_testkit::seed::write_book_v3(&lib, &dr_testkit::seed::book_to_v3(&book).unwrap())
            .unwrap();
    }
    lib.close().unwrap();
    (dir, Library::open_dir(&root, VERSION).unwrap())
}

fn setup(cx: &mut TestAppContext, library: Library) -> (Entity<Workspace>, &mut VisualTestContext) {
    setup_with(cx, library, SettingsFile::in_memory())
}

fn setup_with(
    cx: &mut TestAppContext,
    library: Library,
    settings: SettingsFile,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    // F3 reads and delivers events on its own threads.
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            info(),
            Services {
                library: Some(library),
                ..Services::default()
            },
            settings,
            cx,
        );
        dr_view_shelf::init(cx);
    });
    let (view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    (view, cx)
}

/// Runs the app until `done` holds, at most two minutes: a guard against
/// a hang, not a timing check (the covers come from background work, which
/// a loaded Windows runner took over thirty seconds to finish on 2026-12-26).
fn wait_for(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn shelf_of(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<Shelf> {
    view.read_with(cx, |ws, _| ws.shelf.clone())
        .expect("the bookshelf is made")
        .view
        .downcast::<Shelf>()
        .expect("the bookshelf is dr-view-shelf's")
}

/// Waits until the shelf has been read (again) and `done` holds for it.
fn shelf_until(
    shelf: &Entity<Shelf>,
    cx: &mut VisualTestContext,
    done: impl Fn(&dr_view_shelf::data::ShelfData) -> bool,
) {
    wait_for(cx, |cx| {
        cx.update(|window, _| window.refresh());
        shelf.read_with(cx, |s, _| s.data.as_deref().is_some_and(&done))
    });
}

#[gpui::test]
fn the_window_opens_on_the_shelf_with_every_book(cx: &mut TestAppContext) {
    let (_dir, library) = library();
    let lib = library.clone();
    let (view, cx) = setup(cx, library);
    assert!(view.read_with(cx, |ws, _| ws.shelf_open && ws.book_id.is_empty()));
    let shelf = shelf_of(&view, cx);
    // A freshly seeded library builds its derived indexes in the background;
    // the shelf reads again as each one lands (dr-store's `index` changes).
    lib.library().rebuild_stale_indexes().unwrap();
    // The live chapters' words in the derived index, as F3 lists them.
    let expected = |book: &str| -> u64 {
        let raw = lib.library().load_copy(&format!("book:{book}")).unwrap();
        let id = book.parse().unwrap();
        let borrowed = dr_doc::v3::BorrowedBookV3::new(&raw, &id).unwrap();
        let view = borrowed.view();
        view.structure_snapshot()
            .book_docs()
            .into_iter()
            .map(|doc| doc.to_string())
            .map(|doc| {
                lib.library()
                    .doc_stats(&doc)
                    .unwrap()
                    .map_or(0, |s| s.words)
            })
            .sum()
    };
    shelf_until(&shelf, cx, |d| {
        d.books.len() == 2 && d.books.iter().all(|b| b.words == Some(expected(&b.id)))
    });
    let data = shelf.read_with(cx, |s, _| s.data.clone().unwrap());
    let names: Vec<&str> = data.books.iter().map(|b| b.name.as_str()).collect();
    assert!(
        names.contains(&"慢钟") && names.iter().any(|n| n.starts_with("阿Q正传")),
        "{names:?}"
    );
    for book in &data.books {
        // The counts are F3's, the words the chapters' in the derived index.
        let count = dr_shell::book::Book::load(&lib, &book.id)
            .unwrap()
            .v3()
            .unwrap()
            .manuscript
            .iter()
            .map(|m| m.entry.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        assert_eq!(book.chapters as usize, count);
        assert_eq!(book.words, Some(expected(&book.id)));
        assert!(book.words.unwrap() > 0, "{} has words", book.name);
        assert!(book.edited_ms.is_some());
    }
    assert!(data.trashed.is_empty());
    // Every state draws.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

/// 2026-12-17 作者定 (0.1's restore banner): while the account's books
/// come down to this device, the shelf says how far, above the books; gone
/// once they are in.
#[gpui::test]
fn the_shelf_shows_the_books_coming_down(cx: &mut TestAppContext) {
    use std::cell::RefCell;
    use std::rc::Rc;

    use dr_shell::sync::{RestoreProgress, SyncControl, SyncUiStatus};

    let (_dir, library) = library();
    let (_view, cx) = setup(cx, library);
    let status = Rc::new(RefCell::new(SyncUiStatus {
        hosted_enabled: true,
        connected: true,
        syncing: true,
        restore: Some(RestoreProgress {
            done_bytes: 3 << 20,
            total_bytes: 12 << 20,
        }),
        ..Default::default()
    }));
    cx.update(|window, cx| {
        let status = Rc::clone(&status);
        dr_shell::sync::set_control_hook(
            cx,
            SyncControl {
                status: Rc::new(move |_| status.borrow().clone()),
                sync_now: Rc::new(|_| {}),
                set_paused: Rc::new(|_, _| {}),
                fetch_usage: Rc::new(|_| None),
            },
        );
        window.refresh();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("shelf-restore").is_some());
    let (line, expected) = cx.update(|_, cx| {
        (
            status.borrow().restore.unwrap().line(cx),
            dr_shell::strings::tf(
                cx,
                dr_i18n::keys::settings::hosted::restore::DOWNLOADING,
                &[("done", &"3.0 MB"), ("total", &"12 MB")],
            ),
        )
    });
    assert_eq!(line, expected);

    status.borrow_mut().restore = None;
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("shelf-restore").is_none());
}

/// X-r5and-2: signed in and closed before the books were down, then opened
/// without a network, the shelf was empty and said nothing. It says that the
/// first sync is not done, on a phone too, until it is or the bar above says
/// more.
#[gpui::test]
fn the_shelf_says_the_first_sync_is_not_done(cx: &mut TestAppContext) {
    use std::cell::RefCell;
    use std::rc::Rc;

    use dr_i18n::keys::auth::sync::TITLE;
    use dr_i18n::keys::settings::hosted::restore;
    use dr_shell::sync::{RestoreProgress, SyncControl, SyncUiStatus};

    let (_dir, library) = library();
    let (_view, cx) = setup(cx, library);
    let status = Rc::new(RefCell::new(SyncUiStatus {
        hosted_enabled: true,
        first_read_open: true,
        offline: true,
        ..Default::default()
    }));
    cx.update(|_, cx| {
        let status = Rc::clone(&status);
        dr_shell::sync::set_control_hook(
            cx,
            SyncControl {
                status: Rc::new(move |_| status.borrow().clone()),
                sync_now: Rc::new(|_| {}),
                set_paused: Rc::new(|_, _| {}),
                fetch_usage: Rc::new(|_| None),
            },
        );
    });
    let says = |cx: &mut gpui::VisualTestContext, key: Option<dr_i18n::Key>| {
        cx.update(|window, cx| {
            assert_eq!(
                status.borrow().first_read_line(cx),
                key.map(|key| dr_shell::t(cx, key))
            );
            window.refresh();
        });
        cx.run_until_parked();
        cx.debug_bounds("shelf-first-read").is_some()
    };
    for phone in [false, true] {
        cx.update(|_, cx| dr_ui::touch::set_phone(phone, cx));
        *status.borrow_mut() = SyncUiStatus {
            hosted_enabled: true,
            first_read_open: true,
            offline: true,
            ..Default::default()
        };
        assert!(says(cx, Some(restore::UNFINISHED_OFFLINE)));
        status.borrow_mut().offline = false;
        status.borrow_mut().syncing = true;
        assert!(says(cx, Some(TITLE)));
        status.borrow_mut().syncing = false;
        status.borrow_mut().retrying = true;
        assert!(says(cx, Some(restore::UNFINISHED_RETRYING)));
        status.borrow_mut().retrying = false;
        assert!(says(cx, Some(restore::UNFINISHED)));
        status.borrow_mut().restore = Some(RestoreProgress {
            done_bytes: 1,
            total_bytes: 2,
        });
        assert!(!says(cx, None));
        status.borrow_mut().restore = None;
        status.borrow_mut().first_read_open = false;
        assert!(!says(cx, None));
    }
}

/// FRS-051: a book whose own document is damaged was gone from the shelf,
/// and nothing said it was still there.
#[gpui::test]
fn the_shelf_says_a_book_cannot_be_read(cx: &mut TestAppContext) {
    let (dir, library) = library();
    let root = dir.path().join("library");
    library.shutdown().unwrap();
    let lib = dr_store::Library::open(&root, dr_workspace::library_options(VERSION)).unwrap();
    let books = lib.docs(None, Some("book")).unwrap();
    let broken = books[0].doc_id.clone();
    lib.local_transaction(|tx| {
        for table in ["loro_update", "loro_snapshot"] {
            tx.execute(
                &format!("UPDATE {table} SET bytes = x'00112233' WHERE doc_id = ?1"),
                [&broken],
            )?;
        }
        Ok(())
    })
    .unwrap();
    lib.close().unwrap();
    let (view, cx) = setup(cx, Library::open_dir(&root, VERSION).unwrap());
    let shelf = shelf_of(&view, cx);
    shelf_until(&shelf, cx, |data| {
        (data.books.len(), data.unreadable) == (1, 1)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("shelf-unreadable").is_some());
    assert!(cx.debug_bounds("shelf-unreadable-folder").is_some());
    let at = cx
        .debug_bounds("shelf-unreadable-feedback")
        .expect("the button")
        .center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
    shelf.read_with(cx, |shelf, _| assert!(shelf.dialog().is_none()));
}

/// The window opens on the book that was open when it last closed.
#[gpui::test]
fn the_window_opens_on_the_last_book(cx: &mut TestAppContext) {
    let (_dir, library) = library();
    let books: Vec<String> = library
        .library()
        .docs(None, Some("book"))
        .unwrap()
        .into_iter()
        .filter_map(|d| d.doc_id.strip_prefix("book:").map(str::to_owned))
        .collect();
    let last = books[1].clone();
    let mut settings = SettingsFile::in_memory();
    settings.set_last_book(&last);
    let (view, cx) = setup_with(cx, library, settings);
    wait_for(cx, |cx| view.read_with(cx, |ws, _| ws.book.id == last));
    assert!(view.read_with(cx, |ws, _| !ws.shelf_open));
}

/// A last book that cannot be opened any more (it is in Recently Deleted):
/// 全部项目 instead.
#[gpui::test]
fn a_last_book_gone_opens_all_projects(cx: &mut TestAppContext) {
    let (_dir, library) = library();
    let books: Vec<String> = library
        .library()
        .docs(None, Some("book"))
        .unwrap()
        .into_iter()
        .filter_map(|d| d.doc_id.strip_prefix("book:").map(str::to_owned))
        .collect();
    let gone = books[0].clone();
    library
        .run::<BookTrash>(&Actor::User, BookIn { book: gone.clone() })
        .unwrap();
    let mut settings = SettingsFile::in_memory();
    settings.set_last_book(&gone);
    let (view, cx) = setup_with(cx, library, settings);
    wait_for(cx, |cx| {
        cx.update(|window, _| window.refresh());
        view.read_with(cx, |ws, _| ws.shelf_open)
    });
    assert!(view.read_with(cx, |ws, _| ws.book.id.is_empty()));
}

/// FRS-011: a last book that went to Recently Deleted meanwhile: 全部项目
/// instead, with no way 「返回」 to a project that is not open.
#[gpui::test]
fn a_last_book_in_recently_deleted_opens_all_projects(cx: &mut TestAppContext) {
    let (_dir, library) = library();
    let book = library
        .library()
        .docs(None, Some("book"))
        .unwrap()
        .into_iter()
        .find_map(|d| d.doc_id.strip_prefix("book:").map(str::to_owned))
        .unwrap();
    library
        .call(
            &Actor::User,
            "book.trash",
            serde_json::json!({"book": book}),
        )
        .unwrap();
    let mut settings = SettingsFile::in_memory();
    settings.set_last_book(&book);
    let (view, cx) = setup_with(cx, library, settings);
    wait_for(cx, |cx| {
        cx.update(|window, _| window.refresh());
        view.read_with(cx, |ws, _| ws.shelf_open)
    });
    assert!(view.read_with(cx, |ws, _| ws.book_id.is_empty() && ws.book.id.is_empty()));
}

/// DW (`WORKING-COPY-LOCAL`): a template's working copy is never the
/// project the window opens on: one remembered as the last book opens
/// 全部项目, it is no card there, and opening it remembers nothing.
#[gpui::test]
fn a_working_copy_is_never_the_last_book(cx: &mut TestAppContext) {
    let (_dir, library) = library();
    let books: Vec<String> = library
        .library()
        .docs(None, Some("book"))
        .unwrap()
        .into_iter()
        .filter_map(|d| d.doc_id.strip_prefix("book:").map(str::to_owned))
        .collect();
    use dr_workspace::commands::v3::project_template::{
        ProjectTemplateEdit, ProjectTemplateEditIn, ProjectTemplateSave, ProjectTemplateSaveIn,
    };
    let template = library
        .run::<ProjectTemplateSave>(
            &Actor::User,
            ProjectTemplateSaveIn {
                book: books[0].clone(),
                name: Some("模板".into()),
                description: None,
                locale: None,
                credit: None,
                agent: None,
                exclude_skeleton: Vec::new(),
                sample_entries: Vec::new(),
                view_pins: Vec::new(),
                replace: None,
            },
        )
        .unwrap()
        .output
        .id;
    let copy = library
        .run::<ProjectTemplateEdit>(&Actor::User, ProjectTemplateEditIn { id: template })
        .unwrap()
        .output
        .book;
    let mut settings = SettingsFile::in_memory();
    settings.set_last_book(&copy);
    let (view, cx) = setup_with(cx, library, settings);
    wait_for(cx, |cx| {
        cx.update(|window, _| window.refresh());
        view.read_with(cx, |ws, _| ws.shelf_open)
    });
    assert!(view.read_with(cx, |ws, _| ws.book.id.is_empty()));
    let shelf = shelf_of(&view, cx);
    shelf_until(&shelf, cx, |d| d.books.len() == 2);
    assert!(shelf.read_with(cx, |s, _| {
        s.data
            .as_deref()
            .is_some_and(|d| d.books.iter().all(|b| b.id != copy))
    }));

    // A project opened is remembered; the copy opened after it (as editing
    // its template does) is not.
    let project = books[1].clone();
    view.update_in(cx, |ws, window, cx| ws.open_book(&project, window, cx));
    wait_for(cx, |cx| {
        view.read_with(cx, |ws, _| ws.book.id == project)
            && cx.update(|_, cx| dr_shell::Settings::read(cx).last_book() == Some(project.as_str()))
    });
    view.update_in(cx, |ws, window, cx| ws.open_book(&copy, window, cx));
    wait_for(cx, |cx| view.read_with(cx, |ws, _| ws.book.id == copy));
    let after = cx.update(|_, cx| dr_shell::Settings::read(cx).last_book().map(str::to_owned));
    assert_eq!(after.as_deref(), Some(project.as_str()));
}

#[gpui::test]
fn a_card_opens_its_book_the_row_of_projects_drops_and_the_red_light_closes(
    cx: &mut TestAppContext,
) {
    let (_dir, library) = library();
    let (view, cx) = setup(cx, library);
    let shelf = shelf_of(&view, cx);
    shelf_until(&shelf, cx, |d| d.books.len() == 2);
    let book = shelf.read_with(cx, |s, _| s.data.as_ref().unwrap().books[1].clone());
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.open(&book.id, window, cx)));
    wait_for(cx, |cx| view.read_with(cx, |ws, _| ws.book.id == book.id));
    view.read_with(cx, |ws, _| {
        assert!(!ws.shelf_open);
        assert_eq!(ws.book.name, book.name);
        // A book opened the first time shows its Home.
        assert!(ws.nav.current().is_none());
    });
    // ⇧⌘W is gone: it does nothing.
    let keys = if cfg!(target_os = "macos") {
        "cmd-shift-w"
    } else {
        "ctrl-shift-w"
    };
    cx.simulate_keystrokes(keys);
    assert!(view.read_with(cx, |ws, _| !ws.shelf_open));
    // The button right of the traffic lights drops the row of projects;
    // Esc puts it away, and so does the button again.
    cx.dispatch_action(dr_shell::actions::ToggleProjects);
    assert!(view.read_with(cx, |ws, _| ws.projects_open && ws.projects.is_some()));
    assert_eq!(
        view.read_with(cx, |ws, _| ws.top_layer()),
        Some(dr_shell::workspace::Layer::Projects)
    );
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.dismiss(window, cx)));
    assert!(view.read_with(cx, |ws, _| !ws.projects_open));
    cx.dispatch_action(dr_shell::actions::ToggleProjects);
    cx.dispatch_action(dr_shell::actions::ToggleProjects);
    assert!(view.read_with(cx, |ws, _| !ws.projects_open));
    // From the row: 全部项目, then the other book from there.
    cx.dispatch_action(dr_shell::actions::ToggleProjects);
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.show_shelf(window, cx)));
    assert!(view.read_with(cx, |ws, _| ws.shelf_open && !ws.projects_open));
    let other = shelf.read_with(cx, |s, _| s.data.as_ref().unwrap().books[0].clone());
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.open(&other.id, window, cx)));
    wait_for(cx, |cx| view.read_with(cx, |ws, _| ws.book.id == other.id));
    assert!(view.read_with(cx, |ws, _| !ws.shelf_open && ws.book_id == other.id));
    // The red light in a book closes the window.
    assert!(cx.simulate_close());
}

/// The row of projects comes down with its first card, the open project,
/// open sideways as if the pointer rested on it (the author, 12-03).
/// Pointing at another card moves the opening there at once; when the
/// pointer leaves the row, the first card opens again.
#[gpui::test]
fn the_row_of_projects_drops_with_the_open_project_open(cx: &mut TestAppContext) {
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let (_dir, library) = library();
    let (view, cx) = setup(cx, library);
    let shelf = shelf_of(&view, cx);
    shelf_until(&shelf, cx, |d| d.books.len() == 2);
    let (open, other) = shelf.read_with(cx, |s, _| {
        let books = &s.data.as_ref().unwrap().books;
        (books[1].id.clone(), books[0].id.clone())
    });
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.open(&open, window, cx)));
    wait_for(cx, |cx| view.read_with(cx, |ws, _| ws.book.id == open));
    cx.dispatch_action(dr_shell::actions::ToggleProjects);
    let projects = view
        .read_with(cx, |ws, _| ws.projects.clone())
        .expect("projects row is mounted")
        .downcast::<dr_view_shelf::projects::Projects>()
        .expect("projects view");
    wait_for(cx, |cx| {
        cx.update(|window, _| window.refresh());
        projects.read_with(cx, |p, _| p.data().is_some_and(|d| d.books.len() == 2))
    });
    let draw = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    };
    draw(cx);
    // 2026-12-09: all cards in the horizontal strip are expanded by default;
    // the open project still comes first and every card shows its details
    // immediately without hovering.
    let first = cx
        .debug_bounds(leak(format!("projects-card-{open}")))
        .unwrap();
    let second = cx
        .debug_bounds(leak(format!("projects-card-{other}")))
        .unwrap();
    assert!(first.left() < second.left(), "the open project comes first");
    assert_eq!(
        first.size.width, second.size.width,
        "all project cards render expanded to the same full width"
    );
    assert!(
        cx.debug_bounds(leak(format!("projects-words-{open}")))
            .is_some(),
        "the open project's figures show immediately"
    );
    assert!(
        cx.debug_bounds(leak(format!("projects-words-{other}")))
            .is_some(),
        "other project cards are also expanded by default"
    );
}

/// XPL-002: with only the keyboard no other project could be opened. ⇧⌘O
/// drops the row with the keyboard on the open project's card; the arrows go
/// along the cards, Enter opens one, Esc gives the keyboard back.
#[gpui::test]
fn another_project_opens_with_only_the_keyboard(cx: &mut TestAppContext) {
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let (_dir, library) = library();
    let (view, cx) = setup(cx, library);
    let shelf = shelf_of(&view, cx);
    shelf_until(&shelf, cx, |d| d.books.len() == 2);
    let (open, other) = shelf.read_with(cx, |s, _| {
        let books = &s.data.as_ref().unwrap().books;
        (books[1].id.clone(), books[0].id.clone())
    });
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.open(&open, window, cx)));
    wait_for(cx, |cx| view.read_with(cx, |ws, _| ws.book.id == open));
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
        }
        cx.run_until_parked();
    };
    // A key comes up too: GPUI presses what has the keyboard then.
    let key = |cx: &mut VisualTestContext, key: &'static str| {
        cx.simulate_keystrokes(key);
        draw(cx);
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        draw(cx);
    };
    draw(cx);
    let before = cx.update(|window, cx| window.focused(cx));
    let row = if cfg!(target_os = "macos") {
        "cmd-shift-o"
    } else {
        "ctrl-shift-o"
    };
    let drop_row = |cx: &mut VisualTestContext| {
        key(cx, row);
        assert!(view.read_with(cx, |ws, _| ws.projects_open));
        let projects = view
            .read_with(cx, |ws, _| ws.projects.clone())
            .unwrap()
            .downcast::<dr_view_shelf::projects::Projects>()
            .unwrap();
        wait_for(cx, |cx| {
            cx.update(|window, _| window.refresh());
            projects.read_with(cx, |p, _| p.data().is_some_and(|d| d.books.len() == 2))
        });
        draw(cx);
    };
    let on = |cx: &mut VisualTestContext, selector: String| {
        let ring = cx.debug_bounds("keyboard-here");
        let at = cx.debug_bounds(leak(selector));
        matches!((ring, at), (Some(ring), Some(at)) if at.contains(&ring.center()))
    };

    drop_row(cx);
    assert!(on(cx, format!("projects-card-{open}")));
    key(cx, "right");
    assert!(on(cx, format!("projects-card-{other}")));
    key(cx, "right");
    assert!(on(cx, format!("projects-card-{other}")), "the last one");
    key(cx, "left");
    assert!(on(cx, format!("projects-card-{open}")));
    // Tab goes to the head as well, and 「导入」's menu is a list of its own.
    key(cx, "shift-tab");
    assert!(on(cx, "projects-import".into()));
    key(cx, "enter");
    assert!(on(cx, "projects-import-file".into()));
    key(cx, "down");
    assert!(on(cx, "projects-import-legacy".into()));
    key(cx, "escape");
    assert!(on(cx, "projects-import".into()));
    // 「新建项目」 is walked too: ↩ on 「取消」 creates nothing.
    key(cx, "shift-tab");
    key(cx, "enter");
    assert!(cx.debug_bounds("shelf-new-submit").is_some());
    let mut steps = 0;
    while !on(cx, "shelf-new-cancel".into()) {
        key(cx, "tab");
        steps += 1;
        assert!(steps < 12, "Tab never came to the button");
    }
    key(cx, "enter");
    assert!(cx.debug_bounds("shelf-new-submit").is_none());
    assert_eq!(view.read_with(cx, |ws, _| ws.book.id.clone()), open);
    assert!(view.read_with(cx, |ws, _| ws.projects_open));
    key(cx, "escape");
    assert!(view.read_with(cx, |ws, _| !ws.projects_open));
    assert_eq!(cx.update(|window, cx| window.focused(cx)), before);

    drop_row(cx);
    key(cx, "right");
    key(cx, "enter");
    wait_for(cx, |cx| view.read_with(cx, |ws, _| ws.book.id == other));
    assert!(view.read_with(cx, |ws, _| !ws.projects_open));
}

#[gpui::test]
fn a_new_book_is_created_and_opened(cx: &mut TestAppContext) {
    let (_dir, library) = library();
    let (view, cx) = setup(cx, library);
    let shelf = shelf_of(&view, cx);
    shelf_until(&shelf, cx, |d| d.books.len() == 2);
    let untitled = cx
        .update(|_, cx| dr_shell::t(cx, dr_i18n::keys::project_picker::desk::UNTITLED).to_string());
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.start_create(window, cx)));
    assert_eq!(
        shelf.read_with(cx, |s, _| s.dialog()),
        Some(ShelfDialog::Create)
    );
    assert!(shelf.read_with(cx, |s, _| s.form_fields().is_none()));
    let modal = shelf
        .read_with(cx, |s, _| s.new_project_dialog())
        .expect("template picker dialog is open");
    assert_eq!(
        modal.read_with(cx, |m, _| m.selected().clone()),
        dr_view_shelf::TemplatePick::Builtin
    );
    // ⌘↵ / Ctrl+↵ submits the template-picker dialog and creates an untitled project.
    let submit_keys = if cfg!(target_os = "macos") {
        "cmd-enter"
    } else {
        "ctrl-enter"
    };
    cx.simulate_keystrokes(submit_keys);
    wait_for(cx, |cx| {
        view.read_with(cx, |ws, _| !ws.shelf_open && ws.book.name == untitled)
    });
    assert_eq!(shelf.read_with(cx, |s, _| s.dialog()), None);
    assert!(view.read_with(cx, |ws, _| !ws.shelf_open));
    // Back on the shelf, it is there with empty summary.
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.show_shelf(window, cx)));
    shelf_until(&shelf, cx, |d| d.books.len() == 3);
    let made = shelf.read_with(cx, |s, _| {
        s.data
            .as_ref()
            .unwrap()
            .books
            .iter()
            .find(|b| b.name == untitled)
            .cloned()
            .unwrap()
    });
    assert_eq!(made.summary, "");
    assert_eq!(made.chapters, 0);
}

#[gpui::test]
fn a_book_is_renamed_trashed_and_restored(cx: &mut TestAppContext) {
    let (_dir, library) = library();
    let (view, cx) = setup(cx, library);
    let shelf = shelf_of(&view, cx);
    shelf_until(&shelf, cx, |d| d.books.len() == 2);
    let book = shelf.read_with(cx, |s, _| {
        s.data
            .as_ref()
            .unwrap()
            .books
            .iter()
            .find(|b| b.name == "慢钟")
            .cloned()
            .unwrap()
    });
    // Edit: the dialog starts with the name and summary.
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.start_edit(book.clone(), window, cx)));
    assert_eq!(
        shelf.read_with(cx, |s, _| s.dialog()),
        Some(ShelfDialog::Edit(book.id.clone()))
    );
    let (name, summary) = shelf.read_with(cx, |s, _| s.form_fields().unwrap());
    assert_eq!(name.read_with(cx, |f, _| f.text()), "慢钟");
    assert_eq!(summary.read_with(cx, |f, _| f.text()), book.summary);
    cx.update(|_, cx| name.update(cx, |f, cx| f.set_text("慢钟（二稿）", cx)));
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.submit_form(window, cx)));
    shelf_until(&shelf, cx, |d| {
        d.books.iter().any(|b| b.name == "慢钟（二稿）")
    });
    assert_eq!(shelf.read_with(cx, |s, _| s.dialog()), None);
    assert!(
        view.read_with(cx, |ws, _| ws.shelf_open),
        "editing stays on the shelf"
    );

    // Move to Recently Deleted: asks first, then it leaves the shelf.
    let renamed = shelf.read_with(cx, |s, _| {
        s.data
            .as_ref()
            .unwrap()
            .books
            .iter()
            .find(|b| b.id == book.id)
            .cloned()
            .unwrap()
    });
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.ask_trash(renamed, window, cx)));
    assert_eq!(
        shelf.read_with(cx, |s, _| s.dialog()),
        Some(ShelfDialog::Trash(book.id.clone()))
    );
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.confirm_trash(window, cx)));
    shelf_until(&shelf, cx, |d| d.books.len() == 1 && d.trashed.len() == 1);
    assert_eq!(shelf.read_with(cx, |s, _| s.dialog()), None);
    // Thirty days to go, as F3 counts them.
    let gone = shelf.read_with(cx, |s, _| s.data.as_ref().unwrap().trashed[0].clone());
    assert_eq!(gone.id, book.id);
    assert_eq!(gone.days_left, Some(30));

    // Recently Deleted lists it; restoring brings it back.
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.open_deleted(window, cx)));
    assert_eq!(
        shelf.read_with(cx, |s, _| s.dialog()),
        Some(ShelfDialog::RecentlyDeleted)
    );
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.restore(&book.id, window, cx)));
    shelf_until(&shelf, cx, |d| d.books.len() == 2 && d.trashed.is_empty());
}

#[gpui::test]
fn recently_deleted_deletes_a_book_for_good(cx: &mut TestAppContext) {
    let (_dir, library) = library();
    let lib = library.clone();
    let (view, cx) = setup(cx, library);
    let shelf = shelf_of(&view, cx);
    shelf_until(&shelf, cx, |d| d.books.len() == 2);
    let id = shelf.read_with(cx, |s, _| s.data.as_ref().unwrap().books[0].id.clone());
    // Trashed elsewhere (the Agent, another window): the shelf follows.
    lib.run::<BookTrash>(&Actor::User, BookIn { book: id.clone() })
        .unwrap();
    shelf_until(&shelf, cx, |d| d.trashed.len() == 1);
    let gone = shelf.read_with(cx, |s, _| s.data.as_ref().unwrap().trashed[0].clone());
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.open_deleted(window, cx)));
    // 「立即删除」 asks first; Esc steps back to the list, not out of it.
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.ask_purge(gone.clone(), window, cx)));
    assert_eq!(
        shelf.read_with(cx, |s, _| s.dialog()),
        Some(ShelfDialog::Purge(id.clone()))
    );
    cx.simulate_keystrokes("escape");
    assert_eq!(
        shelf.read_with(cx, |s, _| s.dialog()),
        Some(ShelfDialog::RecentlyDeleted)
    );
    // Confirmed: it is gone for good, and the list shows again.
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.ask_purge(gone.clone(), window, cx)));
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.confirm_purge(window, cx)));
    shelf_until(&shelf, cx, |d| d.books.len() == 1 && d.trashed.is_empty());
    assert_eq!(
        shelf.read_with(cx, |s, _| s.dialog()),
        Some(ShelfDialog::RecentlyDeleted)
    );
    let left = lib
        .run::<dr_workspace::commands::book::BookShelf>(
            &Actor::User,
            dr_workspace::commands::book::ListBooksIn { trashed: true },
        )
        .unwrap()
        .output;
    assert!(left.iter().all(|b| b.info.id != id));
    // Esc on the list closes it.
    cx.simulate_keystrokes("escape");
    assert_eq!(shelf.read_with(cx, |s, _| s.dialog()), None);
}

#[gpui::test]
fn the_books_due_go_two_minutes_after_the_shelf_shows(cx: &mut TestAppContext) {
    let (_dir, library) = library();
    let (view, cx) = setup(cx, library);
    let shelf = shelf_of(&view, cx);
    shelf_until(&shelf, cx, |d| d.books.len() == 2);
    let runs = |cx: &mut VisualTestContext| shelf.read_with(cx, |s, _| s.expired_runs);
    cx.executor()
        .advance_clock(PURGE_EXPIRED_AFTER - Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(runs(cx), 0);
    cx.executor().advance_clock(Duration::from_secs(2));
    wait_for(cx, |cx| runs(cx) == 1);
    // In a book, the bookshelf does not count.
    let book = shelf.read_with(cx, |s, _| s.data.as_ref().unwrap().books[0].id.clone());
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.open(&book, window, cx)));
    wait_for(cx, |cx| view.read_with(cx, |ws, _| ws.book.id == book));
    cx.executor().advance_clock(PURGE_EXPIRED_AFTER * 2);
    cx.run_until_parked();
    assert_eq!(runs(cx), 1);
    // Back on the shelf for less than two minutes: nothing; it counts
    // afresh each time it comes up.
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.show_shelf(window, cx)));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.open(&book, window, cx)));
    cx.run_until_parked();
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.show_shelf(window, cx)));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(90));
    cx.run_until_parked();
    assert_eq!(runs(cx), 1);
    cx.executor().advance_clock(Duration::from_secs(31));
    wait_for(cx, |cx| runs(cx) == 2);
}

#[gpui::test]
fn a_double_click_on_the_empty_desk_starts_a_book_and_esc_closes_it(cx: &mut TestAppContext) {
    let (_dir, library) = library();
    let (view, cx) = setup(cx, library);
    let shelf = shelf_of(&view, cx);
    shelf_until(&shelf, cx, |d| d.books.len() == 2);
    // Far down the books column, below the cards.
    let size = cx.update(|window, _| window.viewport_size());
    let at = point(size.width - px(60.0), size.height - px(30.0));
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            position: at,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position: at,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count,
        });
    }
    cx.run_until_parked();
    assert_eq!(
        shelf.read_with(cx, |s, _| s.dialog()),
        Some(ShelfDialog::Create)
    );
    // Esc in the name field closes it; nothing is created.
    cx.simulate_keystrokes("escape");
    assert_eq!(shelf.read_with(cx, |s, _| s.dialog()), None);
    cx.run_until_parked();
    assert_eq!(
        shelf.read_with(cx, |s, _| s.data.as_ref().unwrap().books.len()),
        2
    );
}

/// The band along the window's top is the window's over the desk too: a
/// double click on it zooms the window (as the system says) and starts no
/// book (2026-12-06; before, it did both).
#[gpui::test]
fn a_double_click_on_the_band_over_the_desk_starts_no_book(cx: &mut TestAppContext) {
    let (_dir, library) = library();
    let (view, cx) = setup(cx, library);
    let shelf = shelf_of(&view, cx);
    shelf_until(&shelf, cx, |d| d.books.len() == 2);
    let size = cx.update(|window, _| window.viewport_size());
    let at = point(size.width - px(60.0), px(14.0));
    cx.simulate_mouse_move(at, None, Modifiers::default());
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            position: at,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position: at,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count,
        });
    }
    cx.run_until_parked();
    assert_eq!(shelf.read_with(cx, |s, _| s.dialog()), None);
    #[cfg(not(target_os = "windows"))]
    assert_eq!(
        view.read_with(cx, |ws, _| ws.caption_log().double_clicks),
        1,
        "the window's caption took the double click"
    );
}

/// X-upd-7: with no project open a new notice shows under the bell too.
#[gpui::test]
fn a_new_notice_shows_under_the_shelfs_bell(cx: &mut TestAppContext) {
    let (_dir, lib) = library();
    let (view, cx) = setup(cx, lib);
    shelf_of(&view, cx);
    cx.run_until_parked();
    assert!(cx.debug_bounds("notification-arrival-flash").is_none());
    cx.update(|_, cx| {
        use dr_shell::notifications::{Notifications, Source};
        Notifications::post(Source::Update, "Drifting 0.2.1", cx)
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(cx.debug_bounds("notification-arrival-flash").is_some());
}

#[gpui::test]
fn without_a_library_the_shelf_is_empty_and_the_account_menu_works(cx: &mut TestAppContext) {
    cx.update(|cx| {
        dr_shell::init(info(), Services::default(), SettingsFile::in_memory(), cx);
        dr_view_shelf::init(cx);
    });
    let (view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    assert!(view.read_with(cx, |ws, _| ws.shelf_open));
    let shelf = shelf_of(&view, cx);
    let data = shelf.read_with(cx, |s, _| s.data.clone().unwrap());
    assert!(data.books.is_empty());
    // The account menu opens from the account cell; Esc closes it.
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.toggle_menu(window, cx)));
    cx.run_until_parked();
    assert!(shelf.read_with(cx, |s, _| s.menu_open()));
    cx.simulate_keystrokes("escape");
    assert!(!shelf.read_with(cx, |s, _| s.menu_open()));
}

#[gpui::test]
fn the_cards_carry_their_covers_and_days_and_the_button_turns_them(cx: &mut TestAppContext) {
    let (_dir, library) = library();
    let lib = library.clone();
    let books = lib
        .run::<dr_workspace::commands::book::BookList>(&Actor::User, Default::default())
        .unwrap()
        .output;
    let slow = books.iter().find(|b| b.name == "慢钟").unwrap().id.clone();
    // A genre for the cover's foot, and two writing days.
    let b = slow.parse().unwrap();
    lib.library()
        .open_doc(&format!("book:{slow}"), dr_store::OpenDoc::Existing)
        .unwrap()
        .write(dr_store::Origin::Import, move |doc| {
            dr_doc::v3::BorrowedBookV3::new(doc, &b)
                .unwrap()
                .txn()
                .put_fact(&dr_model::shared::KvEntry {
                    id: "cover-genre".parse().unwrap(),
                    key: "体裁".into(),
                    value: " 悬疑 ".into(),
                    pos: None,
                })
                .unwrap()
        })
        .unwrap();
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    for (day, words) in [(today.clone(), 420), (yesterday(&today), 80)] {
        lib.run::<WritingDayRecord>(
            &Actor::User,
            WritingDayIn {
                book: slow.clone(),
                device: "device-0123456789abcdef01234567".into(),
                day,
                words,
            },
        )
        .unwrap();
    }
    let (view, cx) = setup(cx, library);
    cx.update(|window, _| window.activate_window());
    let shelf = shelf_of(&view, cx);
    wait_for(cx, |cx| {
        cx.update(|window, _| window.refresh());
        shelf.read_with(cx, |s, _| {
            s.art.as_ref().is_some_and(|a| {
                a.books.len() == 2 && a.books.values().all(|b| b.cover.chapters > 0)
            })
        })
    });
    let art_now = shelf.read_with(cx, |s, _| s.art.clone().unwrap());
    let book = &art_now.books[&slow];
    assert_eq!(book.genre.as_deref(), Some("悬疑"));
    let recent = art_now.recent(&slow);
    assert_eq!(recent.len(), 30);
    assert_eq!(&recent[28..], [80, 420]);
    // The cover is drawn off the main thread, in the default style.
    assert_eq!(cx.update(|_, cx| art::cover_style(cx)), CoverStyle::Topo);
    // The shelf reads its books again once their words are counted, and the
    // cover is another one then: the key is the present one's.
    let drawn = |style: CoverStyle, cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        let art = shelf.read_with(cx, |s, _| s.art.clone().unwrap());
        let key = cover_key(&slow, style, &art.books[&slow].cover);
        cx.update(|_, cx| cover_is_dark(&key, cx)).is_some()
    };
    wait_for(cx, |cx| drawn(CoverStyle::Topo, cx));
    // The pointer on the card: the heat map shows that book alone.
    let card = cx
        .debug_bounds(Box::leak(format!("shelf-card-{slow}").into_boxed_str()))
        .expect("the card is drawn");
    cx.simulate_mouse_move(card.center(), None, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        shelf.read_with(cx, |s, _| s.pointed.clone()),
        Some(slow.clone())
    );
    // The round button turns every cover to the next style.
    let turn = cx
        .debug_bounds("shelf-cover-style")
        .expect("the button is drawn");
    cx.simulate_click(turn.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| art::cover_style(cx)),
        CoverStyle::Topo.next()
    );
    assert_eq!(shelf.read_with(cx, |s, _| s.dialog()), None);
    wait_for(cx, |cx| drawn(CoverStyle::Topo.next(), cx));
}

/// The day before `day` (`YYYY-MM-DD`).
fn yesterday(day: &str) -> String {
    let d = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap();
    (d - chrono::Duration::days(1))
        .format("%Y-%m-%d")
        .to_string()
}

#[gpui::test]
fn on_the_sea_the_desk_rings_and_a_sample_lands_until_opened(cx: &mut TestAppContext) {
    use dr_view_sea::{HoldKind, Sea, first_run};

    let (_dir, library) = library();
    let lib = library.clone();
    let books = lib
        .run::<dr_workspace::commands::book::BookList>(&Actor::User, Default::default())
        .unwrap()
        .output;
    let slow = books.iter().find(|b| b.name == "慢钟").unwrap().id.clone();
    let (view, cx) = setup_on_sea(cx, library);
    // 《慢钟》 is a sample this launch wrote; the shell holds the sea while
    // the shelf shows (here the test does).
    cx.update(|_, cx| first_run::note_samples_created(vec![slow.clone()], cx));
    let hold = cx.update(|window, cx| Sea::of(window, cx).hold(HoldKind::Surface, window));
    let shelf = shelf_of(&view, cx);
    shelf_until(&shelf, cx, |d| d.books.len() == 2);
    wait_for(cx, |cx| {
        cx.update(|window, cx| {
            window.refresh();
            Sea::of(window, cx).is_on()
        })
    });
    // Its card lands once it is drawn, and waits for the author.
    wait_for(cx, |cx| {
        cx.update(|window, cx| {
            window.refresh();
            !first_run::sample_on_shelf(&slow, cx).landing
        })
    });
    assert!(cx.update(|_, cx| first_run::sample_on_shelf(&slow, cx).waiting));
    // A press on the bare desk, far below the cards, rings through the sea.
    let size = cx.update(|window, _| window.viewport_size());
    let at = point(size.width - px(60.0), size.height - px(30.0));
    cx.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position: at,
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count: 1,
    });
    assert!(cx.update(|window, cx| Sea::of(window, cx).is_moving()));
    assert_eq!(shelf.read_with(cx, |s, _| s.dialog()), None);
    // Opened, the sample waits no longer.
    let card = cx
        .debug_bounds(Box::leak(format!("shelf-card-{slow}").into_boxed_str()))
        .expect("the sample's card");
    cx.simulate_click(card.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(!cx.update(|_, cx| first_run::sample_on_shelf(&slow, cx).waiting));
    drop(hold);
}

#[gpui::test]
fn switching_language_from_shelf_account_menu_updates_locale_and_repaints(cx: &mut TestAppContext) {
    let (_dir, library) = library();
    let (view, cx) = setup(cx, library);
    let shelf = shelf_of(&view, cx);
    shelf_until(&shelf, cx, |d| d.books.len() == 2);

    cx.update(|_, cx| {
        dr_shell::Settings::update(cx, |file| {
            file.set(
                dr_shell::settings::registry::UI_LOCALE,
                "zh-CN".into(),
                None,
            )
            .unwrap();
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(
        cx.update(|_, cx| dr_shell::Settings::locale(cx)),
        dr_i18n::Locale::ZhCn
    );

    // Draw a second frame so overlay::probe populates Select's trigger bounds.
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });

    // Open the standalone language Select in the shelf rail (Smoke #2).
    let lang_select = cx
        .debug_bounds("shelf-language")
        .expect("language select in shelf rail");
    cx.simulate_click(lang_select.center(), Modifiers::none());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });

    // The system's language is first, then Locale::ALL: English is its third.
    let choice_sel: &'static str = Box::leak(
        dr_ui::style::child_id(&"shelf-language".into(), "choice-3")
            .to_string()
            .into_boxed_str(),
    );
    let en_choice = cx
        .debug_bounds(choice_sel)
        .expect("English choice in language select");
    cx.simulate_click(en_choice.center(), Modifiers::none());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert_eq!(
        cx.update(|_, cx| dr_shell::Settings::locale(cx)),
        dr_i18n::Locale::En
    );
    assert_eq!(
        cx.update(|_, cx| { dr_shell::t(cx, dr_i18n::keys::all_projects::TITLE).to_string() }),
        "All projects"
    );
}

#[gpui::test]
fn bookless_project_hides_words_and_heatmap_and_shows_recent_entries_on_shelf_and_dropdown(
    cx: &mut TestAppContext,
) {
    use dr_workspace::commands::v3::{
        entry::{CreateIn, EntryCreate},
        project::{ProjectUpdate, ProjectUpdateIn},
    };

    let (_dir, library) = library();
    let lib = library.clone();
    lib.library().rebuild_stale_indexes().unwrap();

    let listed = lib
        .run::<dr_workspace::commands::book::BookList>(&Actor::User, Default::default())
        .unwrap()
        .output;
    let slow = listed.iter().find(|b| b.name == "慢钟").unwrap().id.clone();
    let aq = listed.iter().find(|b| b.id != slow).unwrap().id.clone();

    for target in [&slow, &aq] {
        lib.run::<ProjectUpdate>(
            &Actor::User,
            ProjectUpdateIn {
                book: target.clone(),
                word_target: Some(Some(50_000)),
                ..Default::default()
            },
        )
        .unwrap();
    }
    lib.run::<ProjectUpdate>(
        &Actor::User,
        ProjectUpdateIn {
            book: aq.clone(),
            has_book: Some(false),
            ..Default::default()
        },
    )
    .unwrap();
    let created = lib
        .run::<EntryCreate>(
            &Actor::User,
            CreateIn {
                book: aq.clone(),
                title: "未庄补记".into(),
                parent: None,
                host: None,
                mark: None,
                template: None,
                level: Some(false),
                bodies: Default::default(),
                looks: Default::default(),
                auto_link: None,
                place: None,
            },
        )
        .unwrap()
        .output;

    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    for (target, words) in [(&slow, 400), (&aq, 999)] {
        lib.run::<WritingDayRecord>(
            &Actor::User,
            WritingDayIn {
                book: target.clone(),
                device: "device-0123456789abcdef01234567".into(),
                day: today.clone(),
                words,
            },
        )
        .unwrap();
    }

    let (view, cx) = setup(cx, library);
    cx.update(|window, _| window.activate_window());
    let shelf = shelf_of(&view, cx);
    wait_for(cx, |cx| {
        cx.update(|window, _| window.refresh());
        shelf.read_with(cx, |s, _| {
            s.data.as_ref().is_some_and(|d| {
                d.books
                    .iter()
                    .find(|b| b.id == slow)
                    .and_then(|b| b.words)
                    .is_some()
            }) && s.art.as_ref().is_some_and(|a| a.books.len() == 2)
        })
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });

    let data = shelf.read_with(cx, |s, _| s.data.clone().unwrap());
    let slow_book = data.books.iter().find(|b| b.id == slow).unwrap();
    let aq_book = data.books.iter().find(|b| b.id == aq).unwrap();
    assert!(slow_book.has_book);
    assert!(slow_book.words.unwrap() > 0);
    assert_eq!(slow_book.word_target, Some(50_000));
    assert!(!aq_book.has_book);
    assert_eq!(aq_book.words, None);
    assert_eq!(aq_book.word_target, None);
    assert!(aq_book.entry_count > 0);
    assert!(aq_book.edited_ms.is_some());
    assert_eq!(
        aq_book.recent_entries.first().map(|e| e.id.as_str()),
        Some(created.id.as_str())
    );
    assert_eq!(
        aq_book.recent_entries.first().map(|e| e.title.as_str()),
        Some("未庄补记")
    );
    // Total shelf word count excludes bookless projects.
    assert_eq!(data.words(), slow_book.words);

    // WritingYear excludes bookless projects' writing-day cells.
    let art_now = shelf.read_with(cx, |s, _| s.art.clone().unwrap());
    assert!(art_now.year.by_book.contains_key(&slow));
    assert!(!art_now.year.by_book.contains_key(&aq));
    assert_eq!(art_now.year.total.last().copied(), Some(400));

    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };

    // On Shelf: the book project shows words, sand strip and target progress;
    // the bookless project hides all three and shows entry count instead.
    assert!(
        cx.debug_bounds(leak(format!("shelf-words-{slow}")))
            .is_some()
    );
    assert!(
        cx.debug_bounds(leak(format!("shelf-strip-wrap-{slow}")))
            .is_some()
    );
    assert!(
        cx.debug_bounds(leak(format!("shelf-progress-wrap-{slow}")))
            .is_some()
    );
    assert!(cx.debug_bounds(leak(format!("shelf-words-{aq}"))).is_none());
    assert!(
        cx.debug_bounds(leak(format!("shelf-strip-wrap-{aq}")))
            .is_none()
    );
    assert!(
        cx.debug_bounds(leak(format!("shelf-progress-wrap-{aq}")))
            .is_none()
    );
    assert!(
        cx.debug_bounds(leak(format!("shelf-entry-count-{aq}")))
            .is_some()
    );
    assert!(
        cx.debug_bounds(leak(format!("shelf-recent-entries-{aq}")))
            .is_none()
    );

    // Hovering the bookless card reveals its recently modified entries without
    // hiding or focusing the heatmap (which stays on the remaining book project).
    let aq_card = cx
        .debug_bounds(leak(format!("shelf-card-{aq}")))
        .expect("bookless card is drawn on shelf");
    cx.simulate_mouse_move(aq_card.center(), None, Modifiers::none());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    assert_eq!(
        shelf.read_with(cx, |s, _| s.pointed.clone()),
        Some(aq.clone())
    );
    assert!(
        cx.debug_bounds(leak(format!("shelf-recent-entries-{aq}")))
            .is_some()
    );
    assert!(cx.debug_bounds("heat-cells").is_some());

    // Trash dialog on a bookless project uses the bookless prompt cleanly.
    cx.update(|window, cx| {
        shelf.update(cx, |s, cx| s.ask_trash(aq_book.clone(), window, cx));
        window.refresh();
        window.draw(cx).clear(cx);
    });
    assert_eq!(
        shelf.read_with(cx, |s, _| s.dialog()),
        Some(ShelfDialog::Trash(aq.clone()))
    );
    cx.simulate_keystrokes("escape");
    assert_eq!(shelf.read_with(cx, |s, _| s.dialog()), None);

    // Open `慢钟` and drop the top `Projects` row: check closed and expanded cards.
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.open(&slow, window, cx)));
    wait_for(cx, |cx| view.read_with(cx, |ws, _| ws.book.id == slow));
    cx.dispatch_action(dr_shell::actions::ToggleProjects);
    let projects = view
        .read_with(cx, |ws, _| ws.projects.clone())
        .expect("projects row is mounted")
        .downcast::<dr_view_shelf::projects::Projects>()
        .expect("projects view");
    wait_for(cx, |cx| {
        cx.update(|window, _| window.refresh());
        projects.read_with(cx, |p, _| {
            p.data().is_some_and(|d| d.books.len() == 2)
                && p.art().is_some_and(|a| a.books.len() == 2)
        })
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    assert!(
        cx.debug_bounds(leak(format!("projects-words-{slow}")))
            .is_some()
    );
    assert!(
        cx.debug_bounds(leak(format!("projects-heat-{slow}")))
            .is_some()
    );
    assert!(
        cx.debug_bounds(leak(format!("projects-progress-wrap-{slow}")))
            .is_some()
    );

    // Bookless card in `Projects` is expanded by default: entry count + recent
    // entries are already visible without hover, no words, no 16-week heat grid,
    // no word-target progress.
    let _aq_drop_card = cx
        .debug_bounds(leak(format!("projects-card-{aq}")))
        .expect("bookless card is drawn in projects row");
    assert!(
        cx.debug_bounds(leak(format!("projects-entry-count-{aq}")))
            .is_some()
    );
    assert!(
        cx.debug_bounds(leak(format!("projects-recent-entries-{aq}")))
            .is_some()
    );
    assert!(
        cx.debug_bounds(leak(format!("projects-words-{aq}")))
            .is_none()
    );
    assert!(
        cx.debug_bounds(leak(format!("projects-heat-{aq}")))
            .is_none()
    );
    assert!(
        cx.debug_bounds(leak(format!("projects-progress-wrap-{aq}")))
            .is_none()
    );

    // When every project in the library has `成书` off, Shelf hides both total
    // words and the library-wide heatmap altogether.
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.show_shelf(window, cx)));
    lib.run::<ProjectUpdate>(
        &Actor::User,
        ProjectUpdateIn {
            book: slow.clone(),
            has_book: Some(false),
            ..Default::default()
        },
    )
    .unwrap();
    shelf_until(&shelf, cx, |d| d.books.iter().all(|b| !b.has_book));
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    assert_eq!(
        shelf.read_with(cx, |s, _| s.data.as_ref().unwrap().words()),
        None
    );
    assert!(cx.debug_bounds("heat-cells").is_none());
}

/// The sea under the whole window, the workspace over it (what the shell's
/// backdrop will do, M24).
struct OnSeaRoot {
    ws: Entity<Workspace>,
}

impl gpui::Render for OnSeaRoot {
    fn render(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{ParentElement as _, Styled as _};
        let sea = dr_view_sea::Sea::of(window, cx);
        gpui::div()
            .size_full()
            .relative()
            .child(dr_view_sea::char_sea(&sea))
            .child(
                gpui::div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .child(self.ws.clone()),
            )
    }
}

fn setup_on_sea(
    cx: &mut TestAppContext,
    library: Library,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    use gpui::AppContext as _;
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            info(),
            Services {
                library: Some(library),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_view_shelf::init(cx);
    });
    let (root, cx) = cx.add_window_view(|window, cx| OnSeaRoot {
        ws: cx.new(|cx| Workspace::new(window, cx)),
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let ws = root.read_with(cx, |r, _| r.ws.clone());
    (ws, cx)
}

/// 2026-12-09: In v1 (default `custom_templates_enabled == false`), All Projects
/// hides custom template/module sections and import cells, and shows a top-left
/// back button whenever returning from an open project.
#[gpui::test]
fn custom_templates_and_modules_ui_are_hidden_by_default_in_v1(cx: &mut TestAppContext) {
    let (_dir, lib) = library();
    let (view, cx) = setup(cx, lib);
    let shelf = shelf_of(&view, cx);
    shelf_until(&shelf, cx, |d| d.books.len() == 2);
    cx.update(|window, cx| window.draw(cx).clear(cx));

    // No open project yet: no back button, and custom template/module entries are hidden.
    assert!(cx.debug_bounds("shelf-back").is_none());
    assert!(cx.debug_bounds("shelf-import-template").is_none());
    assert!(cx.debug_bounds("shelf-import-module").is_none());
    assert!(cx.debug_bounds("shelf-my-templates-header").is_none());
    assert!(cx.debug_bounds("shelf-my-modules-header").is_none());

    // Open a project, then return to All Projects: top-left Back button appears
    // and clicking it returns to the open project.
    let book_id = shelf.read_with(cx, |s, _| s.data.as_ref().unwrap().books[0].id.clone());
    cx.update(|window, cx| shelf.update(cx, |s, cx| s.open(&book_id, window, cx)));
    wait_for(cx, |cx| {
        view.read_with(cx, |ws, _| ws.book.id == book_id && !ws.shelf_open)
    });
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.show_shelf(window, cx)));
    wait_for(cx, |cx| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.debug_bounds("shelf-back").is_some()
    });
    // What it says begins where the lines under it do; the rest of it, what
    // lights under the pointer, is only as wide as that. It keeps clear of
    // the window controls (14 px round) in the narrowest window and a wide
    // one alike.
    let lights = dr_shell::workspace::TRAFFIC_LIGHT_POSITION.y + px(14.0);
    for window in [
        dr_shell::workspace::MIN_SIZE,
        gpui::size(px(2200.0), px(1200.0)),
    ] {
        cx.simulate_resize(window);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let back = cx.debug_bounds("shelf-back").unwrap();
        let words = cx.debug_bounds("shelf-rail-count").unwrap();
        assert_eq!(back.left() + px(7.0), words.left(), "{back:?}");
        assert!(back.right() < words.right(), "{back:?} {words:?}");
        assert!(back.bottom() < words.top());
        assert!(back.top() > lights, "{back:?}");
    }
    let back = cx.debug_bounds("shelf-back").unwrap();
    cx.simulate_click(back.center(), Modifiers::none());
    wait_for(cx, |cx| view.read_with(cx, |ws, _| !ws.shelf_open));
}
