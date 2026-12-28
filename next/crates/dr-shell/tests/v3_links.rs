//! G1 addresses reach precise v3 targets through document and F7 URL entry.
use dr_editor::v3_link::{Address, Endpoint};
use dr_platform::DeepLinks;
use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace,
    book::Book,
    nav::{Lines, Target},
};
use dr_workspace::{Actor, Workspace as Library};
use gpui::{AppContext as _, Entity, Focusable as _, TestAppContext, VisualTestContext};
use serde_json::json;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const SCHEME: &str = "drifting-next-dev";
fn fixture() -> (tempfile::TempDir, Library, String, String, String) {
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
    store.close().unwrap();
    let lib = Library::open_dir(dir.path(), "0.2.0-dev").unwrap();
    let snapshot = Book::load(&lib, &book).unwrap();
    let v3 = snapshot.v3().unwrap();
    let entry = v3
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-chapter"))
        .unwrap()
        .id
        .clone();
    let note = v3
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-note"))
        .unwrap()
        .id
        .clone();
    (dir, lib, book, entry, note)
}
fn address(book: &str, entry: &str) -> Address {
    Address {
        book: Some(book.parse().unwrap()),
        endpoint: Endpoint::Entry {
            id: entry.parse().unwrap(),
            module: Some("mod-prose".parse().unwrap()),
        },
        lines: Some((3, 7)),
    }
}
fn target(entry: &str) -> Target {
    Target::Entry {
        id: entry.parse().unwrap(),
        module: Some("mod-prose".parse().unwrap()),
    }
}
fn setup<'a>(
    cx: &'a mut TestAppContext,
    lib: &Library,
    book: &str,
    links: Arc<DeepLinks>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::v3::add_module_view(cx, "prose", |_, window, cx| {
            let field = cx.new(|cx| dr_ui::input::TextField::new("link-module-probe", window, cx));
            let focus = field.focus_handle(cx);
            dr_shell::v3::Rendered::new(field).focus(focus)
        });
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: SCHEME,
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(book.into()),
                deep_links: Some(links),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
    });
    cx.add_window_view(Workspace::new)
}
fn wait(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    done: impl Fn(&Workspace, &gpui::App) -> bool,
) {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        cx.update(|w, cx| w.draw(cx).clear(cx));
        if view.read_with(cx, |w, cx| done(w, cx)) {
            return;
        }
        assert!(Instant::now() < until, "v3 link did not settle");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[gpui::test]
fn cold_and_live_system_urls_keep_the_module_and_line_range(cx: &mut TestAppContext) {
    let (_dir, lib, book, entry, material) = fixture();
    let before = lib.observe(&format!("book:{book}")).unwrap().version;
    let links = DeepLinks::new(SCHEME);
    links.push_all([address(&book, &entry).format(SCHEME)]);
    let (view, cx) = setup(cx, &lib, &book, links.clone());
    let wanted = target(&entry);
    wait(&view, cx, |w, cx| {
        w.nav.current() == Some(&wanted)
            && w.editors
                .get(&wanted.key())
                .and_then(|p| p.v3.as_ref())
                .is_some_and(|v| {
                    v.read(cx).revealed
                        == Some(Lines {
                            start: 3,
                            end: Some(7),
                        })
                })
    });
    let note_target = target(&material);
    let href = Address {
        book: Some(book.parse().unwrap()),
        endpoint: Endpoint::Entry {
            id: material.parse().unwrap(),
            module: Some("mod-prose".parse().unwrap()),
        },
        lines: Some((1, 1)),
    }
    .format(SCHEME);
    assert_eq!(links.push_all([href]), 1);
    wait(&view, cx, |w, cx| {
        w.nav.current() == Some(&note_target)
            && w.editors
                .get(&note_target.key())
                .and_then(|p| p.v3.as_ref())
                .is_some_and(|v| {
                    v.read(cx).revealed
                        == Some(Lines {
                            start: 1,
                            end: None,
                        })
                })
    });
    assert_eq!(
        lib.observe(&format!("book:{book}")).unwrap().version,
        before
    );
    assert!(links.drain_matching("open/").is_empty());
}

/// WIN-043: a link that came while the snapshots of a page were open changed
/// the page behind them; they went on showing the page before, and neither
/// had the keyboard.
#[gpui::test]
fn a_link_that_comes_closes_the_snapshots_of_the_page_it_leaves(cx: &mut TestAppContext) {
    let (_dir, lib, book, entry, material) = fixture();
    let links = DeepLinks::new(SCHEME);
    links.push_all([address(&book, &entry).format(SCHEME)]);
    let (view, cx) = setup(cx, &lib, &book, links.clone());
    let here = target(&entry);
    wait(&view, cx, |w, _| w.nav.current() == Some(&here));
    view.update_in(cx, |w, window, cx| {
        w.open_entry_history(entry.clone(), "First".into(), window, cx);
        assert!(w.modal());
    });
    wait(&view, cx, |w, cx| {
        let dialog = w.dialog.clone().unwrap();
        (dialog.downcast::<dr_view_history::EntryHistoryDialog>())
            .is_ok_and(|dialog| !dialog.read(cx).is_busy())
    });
    let mut link = address(&book, &material);
    link.lines = None;
    assert_eq!(links.push_all([link.format(SCHEME)]), 1);
    let there = target(&material);
    wait(&view, cx, |w, _| {
        w.nav.current() == Some(&there) && w.editors.contains_key(&there.key())
    });
    view.update_in(cx, |w, window, cx| {
        assert!(!w.modal());
        assert!(w.focus_handle().contains_focused(window, cx));
    });
}

#[gpui::test]
fn document_addresses_preserve_targets_and_refuse_foreign_books(cx: &mut TestAppContext) {
    let (_dir, lib, book, entry, material) = fixture();
    let (view, cx) = setup(cx, &lib, &book, DeepLinks::new(SCHEME));
    wait(&view, cx, |w, _| w.book.v3().is_some());
    let mut link = address(&book, &entry);
    link.book = None;
    assert!(view.update_in(cx, |w, window, cx| w.open_link(
        &link.format(SCHEME),
        window,
        cx
    )));
    wait(&view, cx, |w, _| w.nav.current() == Some(&target(&entry)));
    let before = view.read_with(cx, |w, _| w.nav.tabs().len());
    let mut wrong = link.clone();
    wrong.book = Some("foreign-book".parse().unwrap());
    assert!(!view.update_in(cx, |w, window, cx| w.open_link(
        &wrong.format(SCHEME),
        window,
        cx
    )));
    assert_eq!(view.read_with(cx, |w, _| w.nav.tabs().len()), before);
    assert!(!view.update_in(cx, |w, window, cx| w.open_link(
        "drifting:entries/id-missing/modules/id-mod-prose/prose.md#L1",
        window,
        cx
    )));
    // A note entry address opens its existing document rather than a Book sentinel.
    let body = lib
        .call(
            &Actor::User,
            "prose.read",
            json!({"doc":format!("body:{material}/mod-prose")}),
        )
        .unwrap();
    let note_link = Address {
        book: None,
        endpoint: Endpoint::Entry {
            id: material.parse().unwrap(),
            module: Some("mod-prose".parse().unwrap()),
        },
        lines: Some((1, 1)),
    }
    .format(SCHEME);
    assert!(view.update_in(cx, |w, window, cx| w.open_link(&note_link, window, cx)));
    let wanted = target(&material);
    wait(&view, cx, |w, _| {
        w.editors
            .get(&wanted.key())
            .and_then(|p| p.v3.as_ref())
            .is_some()
    });
    assert_eq!(
        lib.call(
            &Actor::User,
            "prose.read",
            json!({"doc":format!("body:{material}/mod-prose")})
        )
        .unwrap()["output"],
        body["output"]
    );
    // Even an unavailable retained module must not hand typing to another body.
    let missing = Target::Entry {
        id: entry.parse().unwrap(),
        module: Some("unavailable".parse().unwrap()),
    };
    // On a page of its own (one entry is one tab: with the entry's page
    // open the module would only be where it scrolls).
    view.update(cx, |w, cx| {
        while w.nav.close_active() {}
        w.open(missing.clone(), dr_shell::nav::Open::KEEP, cx)
    });
    wait(&view, cx, |w, cx| {
        w.editors
            .get(&missing.key())
            .and_then(|p| p.v3.as_ref())
            .is_some_and(|v| !v.read(cx).sections.is_empty())
    });
    view.read_with(cx, |w, cx| {
        let p = w.editors[&missing.key()].v3.as_ref().unwrap().read(cx);
        assert_eq!(p.preferred_focus(), p.focus);
    });
}

#[gpui::test]
fn early_old_system_and_direct_entries_are_refused_without_adopting_the_book(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, book, entry, _) = fixture();
    let old = dr_testkit::seed::acceptance::empty_source(lib.library());
    let doc = format!("book:{old}");
    let before = lib.library().load_copy(&doc).unwrap().get_deep_value();
    assert!(!dr_shell::book::canonical(&lib, &old));
    let (view, cx) = setup(cx, &lib, &book, DeepLinks::new(SCHEME));
    let mut link = address(&old, &entry);
    link.book = Some(old.parse().unwrap());
    assert!(!view.update_in(cx, |w, window, cx| w.open_link(
        &link.format(SCHEME),
        window,
        cx
    )));
    view.update_in(cx, |w, window, cx| w.open_book(&old, window, cx));
    assert_ne!(view.read_with(cx, |w, _| w.book_id.clone()), old);
    wait(&view, cx, |w, _| w.book.v3().is_some());
    assert_eq!(view.read_with(cx, |w, _| w.book_id.clone()), book);
    assert_eq!(
        lib.library().load_copy(&doc).unwrap().get_deep_value(),
        before
    );
}
