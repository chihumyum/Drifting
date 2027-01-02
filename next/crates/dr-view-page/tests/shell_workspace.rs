//! The workspace on GPUI's test platform: shortcuts reach their actions
//! through the keymap, Esc closes layers one at a time, rebinding takes
//! effect at once, deep links open pages, the layout comes back; and over a
//! real library (the showcase's 《慢钟》, seeded through dr-testkit): the
//! panels list it from F3's queries, a chapter opens in its editor and what
//! is typed there (Enter, undo, redo, switching chapters) is kept through a
//! restart and reaches search and the word count, the whole book reads every
//! chapter, a chapter trashed through F3 closes its tab.

use std::sync::Arc;
use std::time::{Duration, Instant};

use dr_editor::ChapterEditor;
use dr_platform::DeepLinks;
use dr_shell::nav::{Open, Page, Target};
use dr_shell::panes::PaneId;
use dr_shell::settings::registry;
use dr_shell::workspace::editors::PageView;
use dr_shell::workspace::{FillPlace, Layer};
use dr_shell::{Services, Settings, SettingsFile, ShellInfo, Workspace};
use dr_workspace::{Actor, Workspace as Library};
use gpui::{AppContext as _, Entity, Focusable as _, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

const SCHEME: &str = "drifting-next-dev";

fn info() -> ShellInfo {
    ShellInfo {
        app_name: "Drifting Next",
        bundle_id: "cc.drifting.next.dev",
        version: "0.2.0-dev",
        url_scheme: SCHEME,
        forced_appearance: None,
    }
}

const VERSION: &str = "0.2.0-dev";

/// A library holding 《慢钟》 (dr-testkit's sample, written for Drifting).
fn slow_clock() -> (tempfile::TempDir, Library) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let lib = dr_store::Library::open(&root, dr_workspace::library_options(VERSION)).unwrap();
    let book = dr_testkit::samples::slow_clock().unwrap();
    dr_testkit::seed::write_book_v3(&lib, &dr_testkit::seed::book_to_v3(&book).unwrap()).unwrap();
    lib.close().unwrap();
    (dir, Library::open_dir(&root, VERSION).unwrap())
}

fn add_media_item(lib: &Library) {
    let book = lib.call(&Actor::User, "book.list", json!({})).unwrap()["output"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    lib.call(
        &Actor::User,
        "entry_template.put",
        json!({
            "book": &book,
            "template": {
                "id": "tpl-custom-media",
                "name": "自定义媒体",
                "modules": [{"id": "mod-media", "kind": "media", "name": "附件"}]
            }
        }),
    )
    .unwrap();
    let asset = "00000000-0000-7000-8000-000000000099";
    lib.call(
        &Actor::User,
        "asset.put",
        json!({
            "book": &book,
            "id": asset,
            "kind": "image",
            "mime": "image/png",
            "size": 68,
            "sha256": "0000000000000000000000000000000000000000000000000000000000000099",
            "width": 16,
            "height": 16
        }),
    )
    .unwrap();
    let entry = lib
        .call(
            &Actor::User,
            "entry.create",
            json!({"book":&book,"template":"tpl-custom-media","title":"慢钟示意图"}),
        )
        .unwrap()["output"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    lib.call(
        &Actor::User,
        "module.put_media",
        json!({"book":&book,"entry":entry,"module":"mod-media","item":{"id":"00000000-0000-7000-8000-00000000009a","asset":asset}}),
    )
    .unwrap();
}

fn setup(
    cx: &mut TestAppContext,
    file: SettingsFile,
    links: Option<Arc<DeepLinks>>,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    setup_with(cx, file, links, None)
}

fn setup_with(
    cx: &mut TestAppContext,
    file: SettingsFile,
    links: Option<Arc<DeepLinks>>,
    library: Option<Library>,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    if library.is_some() {
        // F3 reads and delivers events on its own threads.
        cx.executor().allow_parking();
    }
    cx.update(|cx| {
        dr_shell::init(
            info(),
            Services {
                deep_links: links,
                crash_reports: None,
                library,
                library_failure: None,
                book: None,
            },
            file,
            cx,
        );
        dr_view_page::init(cx);
    });
    let (view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    (view, cx)
}

/// Runs the app until `done` holds (F3's threads deliver in their own
/// time), at most five seconds.
fn wait_for(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    done: impl Fn(&Workspace) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        if view.read_with(cx, |ws, _| done(ws)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn chapter_of(ws: &Workspace, i: usize) -> Target {
    Target::Entry {
        id: ws.book.v3().unwrap().manuscript[i].entry.parse().unwrap(),
        module: Some("mod-prose".parse().unwrap()),
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// Draws until `target`'s editor is open and has the keyboard, and once more
/// so it is painted (an editor takes typing once it has painted focused).
#[track_caller]
fn open_editor(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    target: &Target,
) -> Entity<ChapterEditor> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        draw(cx);
        cx.run_until_parked();
        let editor = view.read_with(cx, |ws, _| ws.editor_of(target).cloned());
        if let Some(editor) = editor {
            draw(cx);
            let focused = cx.update(|window, cx| {
                let prose = editor.read(cx).editor().focus_handle(cx);
                window.focused(cx) == Some(prose)
            });
            assert!(
                focused,
                "the open page's editor takes the keyboard: {target:?}"
            );
            draw(cx);
            return editor;
        }
        assert!(Instant::now() < deadline, "the editor did not open");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Sends ordinary committed characters. Platform marked-text composition
/// is covered separately; simulate_input is not an IME probe.
fn type_text(cx: &mut VisualTestContext, text: &str) {
    for c in text.chars() {
        cx.simulate_input(&c.to_string());
    }
    cx.run_until_parked();
}

fn out(lib: &Library, name: &str, input: Value) -> Value {
    lib.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

/// A document's paragraphs as F3 reads them (what search, export and the
/// Agent see).
fn stored(lib: &Library, doc: &str) -> Vec<String> {
    out(lib, "prose.read", json!({"doc": doc}))["paragraphs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["text"].as_str().unwrap().to_owned())
        .collect()
}

/// [`counted`] once a new library's first indexing in the background has
/// settled (the same two answers 300 ms apart).
fn settled(lib: &Library, book: &str, query: &str) -> (u64, usize) {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut last = counted(lib, book, query);
    loop {
        std::thread::sleep(Duration::from_millis(300));
        let now = counted(lib, book, query);
        if (now == last && now.0 > 0) || Instant::now() > deadline {
            return now;
        }
        last = now;
    }
}

/// The book's word count and the search hits for `query`, once F2 has
/// indexed the open documents (the quit hook makes it now) and the stale
/// rest (F2 catches those up only after 500 ms without a write, and each
/// call here writes, so it is made now too).
fn counted(lib: &Library, book: &str, query: &str) -> (u64, usize) {
    lib.before_quit();
    lib.library()
        .rebuild_stale_indexes()
        .expect("stale indexes rebuilt");
    let words = dr_view_stats::v3::load(lib, book, dr_view_stats::v3::Scope::Book)
        .unwrap()
        .book_words(&Default::default())
        .expect("all indexes rebuilt")
        .words;
    let hits = lib.library().search(Some(book), query, 1000).unwrap().len();
    (words, hits)
}

/// Presses `strokes` until `done` holds, at most `times` times.
fn press_until(
    cx: &mut VisualTestContext,
    strokes: &str,
    times: usize,
    mut done: impl FnMut() -> bool,
) -> bool {
    for _ in 0..times {
        if done() {
            return true;
        }
        keys(cx, strokes);
        cx.run_until_parked();
    }
    done()
}

/// The tests write the primary modifier as `cmd-`; elsewhere it is Ctrl.
fn keys(cx: &mut VisualTestContext, strokes: &str) {
    let strokes = if cfg!(target_os = "macos") {
        strokes.to_owned()
    } else {
        // 批注 has a key of its own there (`dr_view_review::NEW_COMMENT_KEYS`).
        strokes
            .replace("cmd-alt-m", "ctrl-shift-m")
            .replace("cmd-", "ctrl-")
    };
    cx.simulate_keystrokes(&strokes);
}

fn chapter(n: u8) -> Target {
    Target::Entry {
        id: format!("ch-{n}").parse().unwrap(),
        module: Some("mod-prose".parse().unwrap()),
    }
}

#[gpui::test]
fn shortcuts_go_back_and_forward_through_the_keymap(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, SettingsFile::in_memory(), None);
    view.update(cx, |ws, cx| {
        ws.open(chapter(1), Open::KEEP, cx);
        ws.open(chapter(2), Open::KEEP, cx);
    });
    keys(cx, "cmd-[");
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.page()),
        Page::Target(chapter(1))
    );
    keys(cx, "cmd-]");
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.page()),
        Page::Target(chapter(2))
    );
    // ⌘⌥← and ⇧⌘[ both go to the previous tab; ⌘W closes it.
    keys(cx, "cmd-alt-left");
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.page()),
        Page::Target(chapter(1))
    );
    keys(cx, "cmd-shift-]");
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.page()),
        Page::Target(chapter(2))
    );
    keys(cx, "cmd-w");
    assert_eq!(view.read_with(cx, |ws, _| ws.nav.tabs().len()), 1);
    // ⌘N opens the 「新建」 page (r1204; it used to go home); retired ⌘⌥2
    // no longer opens a singleton whole-book page.
    keys(cx, "cmd-n");
    assert_eq!(view.read_with(cx, |ws, _| ws.nav.page()), Page::New);
    keys(cx, "cmd-alt-2");
    assert_eq!(view.read_with(cx, |ws, _| ws.nav.page()), Page::New);
}

#[gpui::test]
fn escape_closes_one_layer_at_a_time(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, SettingsFile::in_memory(), None);
    view.update_in(cx, |ws, window, cx| {
        ws.enter_fill(FillPlace::Left, window, cx)
    });
    assert_eq!(
        view.read_with(cx, |ws, _| ws.filled()),
        Some(FillPlace::Left)
    );
    view.update_in(cx, |ws, window, cx| ws.open_settings(window, cx));
    view.update(cx, |ws, cx| {
        ws.notifications_open = true;
        cx.notify();
    });
    cx.run_until_parked();
    let top = |cx: &mut VisualTestContext| view.read_with(cx, |ws, _| ws.top_layer());
    assert_eq!(top(cx), Some(Layer::Notifications));
    view.update_in(cx, |ws, window, cx| ws.dismiss(window, cx));
    assert_eq!(top(cx), Some(Layer::Settings));
    // The settings search field has the focus: its Esc clears, then closes.
    keys(cx, "escape");
    cx.run_until_parked();
    assert_eq!(top(cx), Some(Layer::Fill));
    keys(cx, "escape");
    assert_eq!(top(cx), None);
    // ⌘[ closes fill first, then goes back on the next press.
    view.update(cx, |ws, cx| ws.open(chapter(1), Open::KEEP, cx));
    view.update_in(cx, |ws, window, cx| {
        ws.enter_fill(FillPlace::Bottom, window, cx)
    });
    keys(cx, "cmd-[");
    assert_eq!(
        view.read_with(cx, |ws, _| (ws.filled(), ws.nav.page())),
        (None, Page::Target(chapter(1)))
    );
}

#[gpui::test]
fn a_rebound_shortcut_takes_effect_at_once_and_is_stored(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, SettingsFile::in_memory(), None);
    view.update(cx, |ws, cx| {
        ws.open(chapter(1), Open::KEEP, cx);
        ws.open(chapter(2), Open::KEEP, cx);
    });
    cx.update(|_, cx| {
        Settings::update(cx, |file| {
            file.set_key_binding("goBack", Some("alt-secondary-b"))
        });
        let overrides = Settings::read(cx).key_bindings();
        dr_shell::keymap::apply(&overrides, cx);
    });
    keys(cx, "cmd-[");
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.page()),
        Page::Target(chapter(2)),
        "the old key no longer goes back"
    );
    keys(cx, "cmd-alt-b");
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.page()),
        Page::Target(chapter(1))
    );
    let stored = cx.update(|_, cx| Settings::read(cx).key_bindings());
    assert_eq!(stored["goBack"], "alt-secondary-b");
    // A module's own key survives the keymap being rebuilt. Modules bind
    // their keys per platform (as the shelf's ⌘↵ / Ctrl+↵ does), and `keys`
    // presses `cmd-` as Ctrl off macOS.
    cx.update(|_, cx| {
        dr_shell::keymap::add_bindings(cx, || {
            vec![gpui::KeyBinding::new(
                if cfg!(target_os = "macos") {
                    "cmd-alt-y"
                } else {
                    "ctrl-alt-y"
                },
                dr_shell::actions::ShowProjectHome,
                Some("Workspace"),
            )]
        });
        let overrides = Settings::read(cx).key_bindings();
        dr_shell::keymap::apply(&overrides, cx);
    });
    keys(cx, "cmd-alt-y");
    assert_eq!(view.read_with(cx, |ws, _| ws.nav.page()), Page::Home);
}

#[gpui::test]
fn sidebars_open_with_their_shortcuts_and_slide(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, SettingsFile::in_memory(), None);
    assert!(
        !view.read_with(cx, |ws, _| ws.left.open),
        "new layouts start with both closed"
    );
    view.update_in(cx, |ws, window, cx| ws.toggle_left(window, cx));
    let (open, target) = view.read_with(cx, |ws, _| (ws.left.open, ws.left.reveal.to));
    assert!(open);
    assert_eq!(target, 1.0);
}

#[gpui::test]
fn a_deep_link_opens_its_page_on_the_main_thread(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let links = DeepLinks::new(SCHEME);
    let (view, cx) = setup_with(
        cx,
        SettingsFile::in_memory(),
        Some(links.clone()),
        Some(lib),
    );
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (book, third, fifth, fifth_title) = view.read_with(cx, |ws, _| {
        (
            ws.book_id.clone(),
            chapter_of(ws, 2),
            chapter_of(ws, 4),
            ws.book.v3().unwrap().manuscript[4].entry.clone(),
        )
    });
    let Target::Entry {
        id: third_id,
        module: Some(_),
    } = &third
    else {
        unreachable!()
    };
    // In the app the waker fires on whichever thread delivered the link and
    // the channel brings it to the main thread; here the push happens on
    // the test's thread.
    links.push_all([format!(
        "{SCHEME}://open/{book}/entries/id-{third_id}/modules/id-mod-prose/prose.md#L5-L7"
    )]);
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.page()),
        Page::Target(third.clone())
    );
    // The editor put the caret on the lines once it was open.
    let editor = open_editor(&view, cx, &third);
    let lines = view.update(cx, |ws, _| ws.nav.take_reveal(&third));
    assert_eq!(lines, None, "taken by the editor");
    let caret_line = editor.read_with(cx, |e, cx| {
        let prose = e.editor().read(cx);
        let doc = &prose.book().chapters[0].doc;
        doc.line_of(prose.selection().range().start)
    });
    assert_eq!(caret_line, 2, "L5 is the third paragraph");
    // An immutable entry/module document address, independent of its title.
    let href = format!(
        "drifting:entries/id-{}/modules/id-mod-prose/prose.md",
        fifth_title.replace(' ', "%20")
    );
    let opened = view.update_in(cx, |ws, window, cx| ws.open_link(&href, window, cx));
    assert!(opened);
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.page()),
        Page::Target(fifth)
    );
    // A book this library does not have: nothing opens.
    let opened = view.update_in(cx, |ws, window, cx| {
        ws.open_link(
            &format!("{SCHEME}://open/other/entries/id-{third_id}/modules/id-mod-prose/prose.md"),
            window,
            cx,
        )
    });
    assert!(!opened);
}

#[gpui::test]
fn the_layout_is_stored_per_book_and_comes_back(cx: &mut TestAppContext) {
    let (lib_dir, lib) = slow_clock();
    let dir = tempfile::tempdir().unwrap();
    let (view, vcx) = setup_with(cx, SettingsFile::open(dir.path()), None, Some(lib.clone()));
    wait_for(&view, vcx, |ws| !ws.book.is_empty());
    let (book, second, fourth) = view.read_with(vcx, |ws, _| {
        (ws.book_id.clone(), chapter_of(ws, 1), chapter_of(ws, 3))
    });
    view.update_in(vcx, |ws, window, cx| {
        ws.open(second.clone(), Open::KEEP, cx);
        ws.open(fourth.clone(), Open::PREVIEW, cx);
        ws.toggle_right(window, cx);
    });
    // As ⌘Q does: after the dispatch, when no window is checked out.
    vcx.update(|_, cx| {
        cx.defer(|cx| {
            dr_shell::workspace::save_all_layouts(cx);
            Settings::flush(cx);
        })
    });
    vcx.run_until_parked();
    let saved = SettingsFile::open(dir.path());
    let layout = saved.layout(&book).cloned().expect("stored");
    assert_eq!(layout["right"]["open"], Value::Bool(true));
    assert_eq!(saved.last_book(), Some(book.as_str()));
    // A new window over the same file and library restores the book, the
    // tabs and the page.
    let mut fresh = cx.new_app();
    let (again, vcx2) = setup_with(&mut fresh, saved, None, Some(lib));
    wait_for(&again, vcx2, |ws| !ws.book.is_empty());
    let (tabs, page, right) = again.read_with(vcx2, |ws, _| {
        (ws.nav.tabs().len(), ws.nav.page(), ws.right.open)
    });
    assert_eq!((tabs, right), (2, true));
    assert_eq!(page, Page::Target(fourth));
    drop(lib_dir);
}

#[gpui::test]
fn pages_open_in_their_editors_and_the_book_reads_every_chapter(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (first, title) = view.read_with(cx, |ws, _| {
        (
            chapter_of(ws, 0),
            ws.book.v3().unwrap().manuscript[0].title.clone(),
        )
    });
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &first);
    editor.read_with(cx, |e, cx| {
        let text = e.plain_text(cx);
        assert!(text.starts_with("推开怀山钟表铺的门时"), "{text}");
        let (head, _) = dr_view_page::page_views(e.doc_id(), cx).expect("canonical page chrome");
        assert_eq!(
            head.read(cx).title().read(cx).text(),
            title,
            "the mounted title field"
        );
        assert_eq!(e.book_id(), view.read(cx).book_id);
    });
    // A note entry with Markdown headings has them as H2.
    let note = view.read_with(cx, |ws, _| {
        let e = ws
            .book
            .v3()
            .unwrap()
            .entries
            .iter()
            .find(|e| e.title == "机械钟怎么走")
            .expect("the sample's note");
        Target::Entry {
            id: e.id.parse().unwrap(),
            module: Some("mod-prose".parse().unwrap()),
        }
    });
    view.update(cx, |ws, cx| ws.open(note.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &note);
    let headings: Vec<u8> = editor.read_with(cx, |e, cx| {
        let doc = &e.editor().read(cx).book().chapters[0].doc;
        doc.lines()[..doc.visible_lines()]
            .iter()
            .filter_map(|l| match l.kind {
                gpui_prose::text::BlockKind::Body => None,
                gpui_prose::text::BlockKind::H1 => Some(1),
                gpui_prose::text::BlockKind::H2 => Some(2),
                gpui_prose::text::BlockKind::H3 => Some(3),
            })
            .collect()
    });
    assert!(headings.contains(&2), "{headings:?}");
}

/// Draws until `target`'s page view (one document or the whole book) is
/// open and its editor has the keyboard.
fn open_page(view: &Entity<Workspace>, cx: &mut VisualTestContext, target: &Target) -> PageView {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        draw(cx);
        cx.run_until_parked();
        let page = view.read_with(cx, |ws, _| ws.page_view(target).cloned());
        if let Some(page) = page {
            draw(cx);
            let focused = cx.update(|window, cx| {
                let prose = page.prose(cx).focus_handle(cx);
                window.focused(cx) == Some(prose)
            });
            assert!(
                focused,
                "the open page's editor takes the keyboard: {target:?}"
            );
            draw(cx);
            return page;
        }
        assert!(Instant::now() < deadline, "the page did not open");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// M05 in the shell: the whole book's tab is one editor over every
/// chapter. Its outline lists the three acts and the 24 chapters and jumps
/// to a chapter; typing there writes that chapter and ⌘Z undoes it there;
/// a location link to a chapter is shown in place; the reading position is
/// stored with the layout and comes back.
#[gpui::test]
fn the_whole_book_is_one_editor(cx: &mut TestAppContext) {
    use dr_shell::workspace::outline;
    let (_dir, lib) = slow_clock();
    let settings_dir = tempfile::tempdir().unwrap();
    let (view, cx) = setup_with(
        cx,
        SettingsFile::open(settings_dir.path()),
        None,
        Some(lib.clone()),
    );
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (book, third, fifth_title) = view.read_with(cx, |ws, _| {
        (
            ws.book_id.clone(),
            chapter_of(ws, 2),
            ws.book.v3().unwrap().manuscript[4].entry.clone(),
        )
    });
    let Target::Entry {
        id: third_id,
        module: Some(_),
    } = &third
    else {
        unreachable!()
    };
    let manuscript_id = view.read_with(cx, |ws, _| ws.book.v3().unwrap().roots[0].clone());
    let book_target = Target::Book(manuscript_id.parse().unwrap());
    let third_doc = format!("body:{third_id}/mod-prose");
    view.update(cx, |ws, cx| ws.open(book_target.clone(), Open::KEEP, cx));
    let page = open_page(&view, cx, &book_target);
    let PageView::Book(editor) = page.clone() else {
        panic!("the whole book's page is a BookEditor")
    };
    assert_eq!(editor.read_with(cx, |e, _| e.chapter_docs().count()), 24);
    // The outline: three acts, 24 chapters (no headings in 《慢钟》's chapters).
    let (entries, ..) = cx.update(|_, cx| outline::read(&page, cx));
    let tiers = |t: u8| entries.iter().filter(|e| e.level == t).count();
    assert_eq!(
        (tiers(1), tiers(2)),
        (3, 24),
        "three prose-less act levels and 24 chapters"
    );
    // To the third chapter by the outline, then type there.
    let at = entries
        .iter()
        .find(|e| e.level == 2 && e.chapter == 2)
        .unwrap()
        .chapter;
    cx.update(|window, cx| outline::jump_to(&page, at, None, window, cx));
    draw(cx);
    let before = stored(&lib, &third_doc);
    type_text(cx, "钟");
    let after = stored(&lib, &third_doc);
    assert_eq!(after[0], format!("钟{}", before[0]), "typed into chapter 3");
    keys(cx, "cmd-z");
    cx.run_until_parked();
    assert_eq!(stored(&lib, &third_doc), before, "⌘Z undid it in chapter 3");
    // Canonical module addresses keep their precise page target. The whole
    // manuscript retains its own editor and reading identity.
    let tabs = view.read_with(cx, |ws, _| ws.nav.tabs().len());
    let href = format!(
        "drifting:entries/id-{}/modules/id-mod-prose/prose.md#L3",
        fifth_title.replace(' ', "%20")
    );
    assert!(view.update_in(cx, |ws, window, cx| ws.open_link(&href, window, cx)));
    draw(cx);
    assert_eq!(view.read_with(cx, |ws, _| ws.nav.tabs().len()), tabs + 1);
    let fifth = Target::from_key(&format!("entry:{fifth_title}/mod-prose")).unwrap();
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.current().cloned()),
        Some(fifth.clone())
    );
    open_editor(&view, cx, &fifth);
    view.update(cx, |ws, cx| ws.open(book_target.clone(), Open::KEEP, cx));
    let current = open_page(&view, cx, &book_target);
    cx.update(|_, cx| assert_eq!(current.prose(cx).entity_id(), page.prose(cx).entity_id()));
    cx.update(|window, cx| outline::jump_to(&page, 4, None, window, cx));
    draw(cx);
    let caret_chapter = editor.read_with(cx, |e, cx| e.editor().read(cx).selection().chapter);
    assert_eq!(caret_chapter, 4);
    // The reading position goes into the book's layout per starting level entry.
    view.update(cx, |ws, cx| ws.store_layout(cx));
    let saved = cx.update(|_, cx| {
        Settings::read(cx).layout(&book).cloned().unwrap()["book_positions"][manuscript_id.as_str()]
            .clone()
    });
    assert_eq!(
        saved["doc"].as_str(),
        Some(
            format!(
                "body:{}/mod-prose",
                view.read_with(cx, |ws, _| ws.book.v3().unwrap().manuscript[4]
                    .entry
                    .clone())
            )
            .as_str()
        )
    );
    // Closing the tab and opening it again comes back there.
    let book_key = book_target.key();
    view.update(cx, |ws, cx| {
        let i = ws
            .nav
            .tabs()
            .iter()
            .position(|t| t.key() == book_key)
            .unwrap();
        ws.nav.close(i);
        cx.notify();
    });
    draw(cx);
    view.update(cx, |ws, cx| ws.open(book_target.clone(), Open::KEEP, cx));
    let PageView::Book(again) = open_page(&view, cx, &book_target) else {
        unreachable!()
    };
    let position = again.read_with(cx, |e, cx| e.reading_position(cx)).unwrap();
    assert_eq!(position.doc, saved["doc"].as_str().unwrap());
}

/// EDT-061: only read on by scrolling, the read-through stays where it is
/// when a chapter comes or goes elsewhere; the keyboard and the caret, still
/// at the start of the book, do not take it back there.
#[gpui::test]
fn the_read_through_stays_where_it_is_when_a_chapter_comes(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib.clone()));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (book, manuscript, act) = view.read_with(cx, |ws, _| {
        let v3 = ws.book.v3().unwrap();
        let first = v3.manuscript[0].entry.clone();
        (
            ws.book_id.clone(),
            v3.roots[0].clone(),
            v3.entry(&first).unwrap().parent.clone(),
        )
    });
    let target = Target::Book(manuscript.parse().unwrap());
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    let PageView::Book(editor) = open_page(&view, cx, &target) else {
        panic!("the whole book's page is a BookEditor")
    };
    draw(cx);
    let scroll = |cx: &mut VisualTestContext, chapter: usize, line: usize| {
        editor.update(cx, |e, cx| {
            e.editor().clone().update(cx, |ed, cx| {
                let item_ix = ed.book().line_item(chapter, line);
                ed.list_state().scroll_to(gpui::ListOffset {
                    item_ix,
                    offset_in_item: px(5.),
                });
                cx.notify();
            })
        });
    };
    let at = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            draw(cx);
        }
        editor
            .read_with(cx, |e, cx| e.reading_position(cx))
            .unwrap()
    };
    let keyboard = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let prose = editor.read(cx).editor().clone();
            prose.focus_handle(cx).is_focused(window)
        })
    };
    assert!(keyboard(cx), "the page opened with the keyboard");
    for (n, caret) in [(1, None), (2, Some(1))] {
        if let Some(chapter) = caret {
            cx.update(|window, cx| {
                let prose = editor.read(cx).editor().clone();
                prose.update(cx, |p, cx| p.focus_at(chapter, 3, window, cx));
            });
            draw(cx);
        }
        scroll(cx, 4, 3);
        let was = at(cx);
        assert_eq!(was.paragraph, 3);
        let count = editor.read_with(cx, |e, _| e.chapter_docs().count());
        lib.call(
            &Actor::User,
            "entry.create",
            json!({"book": book, "parent": act, "template": "tpl-chapter", "title": "新的一章"}),
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while editor.read_with(cx, |e, _| e.chapter_docs().count()) == count {
            cx.run_until_parked();
            draw(cx);
            assert!(Instant::now() < deadline, "the chapter did not come");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(at(cx), was, "chapter {n} came");
        assert!(keyboard(cx), "the keyboard is the text's still");
    }
}

/// ⌘F: the find bar over the page finds in the chapter, Enter steps to the
/// next match, Esc closes it and the page gets the keyboard back. M07's
/// live count follows typing.
#[gpui::test]
fn the_find_bar_steps_through_matches_and_live_words_follow(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let first = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    let Target::Entry {
        id,
        module: Some(_),
    } = &first
    else {
        unreachable!()
    };
    let doc = format!("body:{id}/mod-prose");
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let page = open_page(&view, cx, &first);
    // The live count is the chapter's.
    let live = cx.update(|_, cx| dr_view_stats::LiveWords::read(cx).docs.get(&doc).copied());
    let words = live.expect("the open chapter's live count").words;
    assert!(words > 100, "{words}");
    type_text(cx, "钟");
    let live = cx.update(|_, cx| dr_view_stats::LiveWords::read(cx).docs[&doc].words);
    assert_eq!(live, words + 1, "the live count follows typing");

    keys(cx, "cmd-f");
    draw(cx);
    assert!(view.read_with(cx, |ws, _| ws.find.is_some()));
    type_text(cx, "钟");
    draw(cx);
    let bar = view.read_with(cx, |ws, _| ws.find.clone().unwrap());
    let status = bar.read_with(cx, |b, _| b.status());
    assert!(status.total > 3, "{status:?}");
    let first_hit = status.current.unwrap();
    // Every match is washed in the accent, the current one deeper (F4d's
    // find layer, with the looks the shell gives the editor).
    let prose = cx.update(|_, cx| page.prose(cx));
    let current = prose.read_with(cx, |p, _| {
        p.painted_decoration(0, "find", &first_hit.to_string())
    });
    let current = current.expect("the current match is painted");
    assert!((current.alpha - 0.34).abs() < 1e-3, "{}", current.alpha);
    let others = prose.read_with(cx, |p, _| {
        (0..status.total)
            .filter(|ix| *ix != first_hit)
            .filter_map(|ix| p.painted_decoration(0, "find", &ix.to_string()))
            .map(|d| d.alpha)
            .collect::<Vec<_>>()
    });
    assert!(!others.is_empty(), "other matches are in view");
    assert!(others.iter().all(|a| (a - 0.16).abs() < 1e-3), "{others:?}");
    keys(cx, "enter");
    let next = bar.read_with(cx, |b, _| b.status()).current.unwrap();
    assert_eq!(
        next,
        (first_hit + 1) % status.total,
        "Enter goes to the next"
    );
    keys(cx, "shift-enter");
    assert_eq!(
        bar.read_with(cx, |b, _| b.status()).current,
        Some(first_hit)
    );
    keys(cx, "escape");
    draw(cx);
    assert!(view.read_with(cx, |ws, _| ws.find.is_none()));
    let back = cx.update(|window, cx| window.focused(cx) == Some(page.prose(cx).focus_handle(cx)));
    assert!(back, "the page has the keyboard again");
    let cleared = cx.update(|_, cx| page.prose(cx).read(cx).find_query().is_none());
    assert!(cleared, "the query went with the bar");
}

/// With a screen reader reading the window, the caret goes from chapter to
/// chapter with the page after it, and the halves of a split swap: nothing is
/// told to it twice in one frame (X-edt-2, X-win2-1: a debug build stopped).
#[gpui::test]
fn a_screen_reader_is_told_of_each_thing_once(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    cx.simulate_accessibility_activation();
    let book = view.read_with(cx, |ws, _| ws.book.v3().unwrap().roots[0].clone());
    let book = Target::Book(book.parse().unwrap());
    view.update(cx, |ws, cx| ws.open(book.clone(), Open::KEEP, cx));
    let page = open_page(&view, cx, &book);
    let prose = cx.update(|_, cx| page.prose(cx));
    cx.simulate_resize(gpui::size(gpui::px(1200.0), gpui::px(420.0)));
    cx.update(|window, cx| {
        prose.update(cx, |p, cx| {
            p.select(0, 0..0, window, cx);
            window.focus(&p.focus_handle(cx), cx);
        })
    });
    draw(cx);
    let mut presses = 0;
    while prose.read_with(cx, |p, _| p.selection().chapter) < 2 {
        keys(cx, "down");
        cx.run_until_parked();
        for _ in 0..2 {
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            });
        }
        presses += 1;
        assert!(presses < 400, "the caret does not get on");
        let caret = prose.read_with(cx, |p, _| p.caret_bounds());
        let caret = caret.unwrap_or_else(|| panic!("press {presses}: no caret in sight"));
        assert!(
            caret.top() >= gpui::px(0.0) && caret.bottom() <= gpui::px(420.0),
            "press {presses}: {caret:?}"
        );
    }

    let (first, second) = view.read_with(cx, |ws, _| (chapter_of(ws, 0), chapter_of(ws, 1)));
    view.update(cx, |ws, cx| {
        ws.open(first.clone(), Open::KEEP, cx);
        ws.open(second.clone(), Open::KEEP, cx);
        let tab = ws.nav.active_index().unwrap() - 1;
        assert!(ws.nav.split_with(tab, dr_shell::nav::Side::Right));
        cx.notify();
    });
    wait_for(&view, cx, |ws| {
        [&first, &second].iter().all(|t| ws.page_view(t).is_some())
    });
    let half = view.read_with(cx, |ws, _| ws.page_view(&second).cloned());
    cx.update(|window, cx| {
        let focus = half.unwrap().prose(cx).focus_handle(cx);
        window.focus(&focus, cx)
    });
    draw(cx);
    view.update(cx, |ws, cx| {
        let index = ws.nav.active_index().unwrap();
        assert!(ws.nav.swap_split(index));
        cx.notify();
    });
    for _ in 0..30 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(16));
        draw(cx);
    }
}

/// A match gone to in the whole book, up or down it, stands clear of the tabs
/// over the top of the page (X-edt2-3: it stopped under them).
#[gpui::test]
fn a_match_gone_to_is_clear_of_the_tabs(cx: &mut TestAppContext) {
    matches_are_clear_of_the_tabs(cx, true, false);
}

/// The same with a screen reader reading the window, where the page goes
/// there in the frames after.
#[gpui::test]
fn a_match_gone_to_is_clear_of_the_tabs_for_a_screen_reader(cx: &mut TestAppContext) {
    matches_are_clear_of_the_tabs(cx, true, true);
}

/// The same on an entry's page.
#[gpui::test]
fn a_match_gone_to_on_a_page_is_clear_of_the_tabs(cx: &mut TestAppContext) {
    matches_are_clear_of_the_tabs(cx, false, false);
}

fn matches_are_clear_of_the_tabs(cx: &mut TestAppContext, whole: bool, read_out: bool) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(420.)));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    if read_out {
        cx.simulate_accessibility_activation();
    }
    let target = if whole {
        let root = view.read_with(cx, |ws, _| ws.book.v3().unwrap().roots[0].clone());
        Target::Book(root.parse().unwrap())
    } else {
        view.read_with(cx, |ws, _| chapter_of(ws, 2))
    };
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    let page = open_page(&view, cx, &target);
    let prose = cx.update(|_, cx| page.prose(cx));
    keys(cx, "cmd-f");
    draw(cx);
    type_text(cx, "的");
    draw(cx);
    let bar = view.read_with(cx, |ws, _| ws.find.clone().unwrap());
    let total = bar.read_with(cx, |b, _| b.status()).total;
    assert!(total > 6, "{total}");
    let tabs = gpui::px(dr_shell::workspace::TITLEBAR_HEIGHT);
    let mut at_the_top = 0;
    let mut clear = |cx: &mut VisualTestContext, step: &str| {
        for _ in 0..6 {
            cx.run_until_parked();
            draw(cx);
        }
        let at = prose.read_with(cx, |p, _| {
            let s = p.selection();
            p.range_bounds(s.chapter, s.range())
        });
        let at = at.unwrap_or_else(|| panic!("{step}: the match is not drawn"));
        assert!(at.top() >= tabs, "{step}: {at:?} is under the tabs");
        if at.top() < tabs + at.size.height * 1.5 {
            at_the_top += 1;
        }
    };
    clear(cx, "the first");
    let steps = total.min(40);
    for step in 0..steps {
        keys(cx, "enter");
        clear(cx, &format!("down {step}"));
    }
    for step in 0..steps {
        keys(cx, "shift-enter");
        clear(cx, &format!("up {step}"));
    }
    assert!(at_the_top > 0, "the page went up to one");
}

/// The acceptance of F6's third milestone: a chapter written in the app is
/// kept. Typing, Enter, ⌘Z and ⌘⇧Z go through the keymap (the edit menu's
/// bindings, handed to the editor), switching chapters keeps the first
/// one's editor, search and the word count follow, and after quitting and
/// opening the library again the chapter comes back with its text.
#[gpui::test]
fn a_chapter_written_in_the_app_is_kept(cx: &mut TestAppContext, cx2: &mut TestAppContext) {
    let (lib_dir, lib) = slow_clock();
    let settings_dir = tempfile::tempdir().unwrap();
    let (view, vcx) = setup_with(
        cx,
        SettingsFile::open(settings_dir.path()),
        None,
        Some(lib.clone()),
    );
    wait_for(&view, vcx, |ws| !ws.book.is_empty());
    let (book, first, second) = view.read_with(vcx, |ws, _| {
        (ws.book_id.clone(), chapter_of(ws, 0), chapter_of(ws, 1))
    });
    let Target::Entry {
        id,
        module: Some(_),
    } = &first
    else {
        unreachable!()
    };
    let doc = format!("body:{id}/mod-prose");
    let original = stored(&lib, &doc);
    let (words_before, hits_before) = settled(&lib, &book, "钟停了");
    assert_eq!(hits_before, 0);

    view.update(vcx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, vcx, &first);
    type_text(vcx, "钟停了。");
    keys(vcx, "enter");
    type_text(vcx, "夜里");
    let written = stored(&lib, &doc);
    assert_eq!(written[0], "钟停了。");
    assert_eq!(written[1], format!("夜里{}", original[0]));
    assert_eq!(written.len(), original.len() + 1);
    assert_eq!(
        editor.read_with(vcx, |e, cx| e.plain_text(cx)),
        format!(
            "{}
",
            written.join(
                "
"
            )
        )
    );

    // ⌘Z takes it all back, ⌘⇧Z brings it again.
    let undone = press_until(vcx, "cmd-z", 12, || stored(&lib, &doc) == original);
    assert!(
        undone,
        "undo reached the original: {:?}",
        stored(&lib, &doc)
    );
    let redone = press_until(vcx, "cmd-shift-z", 12, || stored(&lib, &doc) == written);
    assert!(redone, "redo reached the typing: {:?}", stored(&lib, &doc));

    // Another chapter, then back (⌘[): the first one's editor was kept.
    view.update(vcx, |ws, cx| ws.open(second.clone(), Open::KEEP, cx));
    open_editor(&view, vcx, &second);
    keys(vcx, "cmd-[");
    let back = open_editor(&view, vcx, &first);
    assert_eq!(back, editor, "the tab kept its editor");
    assert!(
        back.read_with(vcx, |e, cx| e.plain_text(cx))
            .starts_with("钟停了。\n夜里推开")
    );

    // Search and the word count follow (dr-text counts each Chinese
    // character as a word; 。 is not one).
    let (words_after, hits_after) = counted(&lib, &book, "钟停了");
    assert_eq!(words_after, words_before + 5);
    assert_eq!(hits_after, 1);

    // Quit (the hooks hand the library over and store the layout), let go
    // of the window and the library, and open it again in a new app.
    vcx.update(|_, cx| dr_shell::quit::request(cx));
    vcx.run_until_parked();
    let weak_ws = view.downgrade();
    let weak_editor = editor.downgrade();
    let weak_prose = editor.read_with(vcx, |e, _| e.editor().downgrade());
    vcx.update(|window, _| window.remove_window());
    cx.update(|cx| cx.remove_global::<Services>());
    drop((view, editor, back));
    for _ in 0..3 {
        cx.update(|_| {});
        cx.run_until_parked();
    }
    assert!(weak_ws.upgrade().is_none(), "the workspace is released");
    assert!(
        weak_editor.upgrade().is_none(),
        "the chapter's editor is released"
    );
    assert!(
        weak_prose.upgrade().is_none(),
        "its prose editor is released"
    );
    lib.close();
    drop(lib);
    let root = lib_dir.path().join("library");
    let deadline = Instant::now() + Duration::from_secs(30);
    let lib = loop {
        match Library::open_dir(&root, VERSION) {
            Ok(lib) => break lib,
            Err(error) => {
                assert!(
                    Instant::now() < deadline,
                    "the library stayed open: {error}"
                );
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    assert_eq!(stored(&lib, &doc), written);
    let (view, vcx) = setup_with(
        cx2,
        SettingsFile::open(settings_dir.path()),
        None,
        Some(lib.clone()),
    );
    wait_for(&view, vcx, |ws| !ws.book.is_empty());
    assert_eq!(
        view.read_with(vcx, |ws, _| ws.nav.page()),
        Page::Target(first.clone()),
        "the layout came back"
    );
    let reopened = open_editor(&view, vcx, &first);
    assert!(
        reopened
            .read_with(vcx, |e, cx| e.plain_text(cx))
            .starts_with("钟停了。\n夜里推开")
    );
    let (words, hits) = counted(&lib, &book, "钟停了");
    assert_eq!((words, hits), (words_after, 1));
}

/// M03: the paper's corner sets a chapter's writing status through F3
/// (what its ⋯ menu's rows run), puts it in the trash, and the incense
/// stick's shortcut hides everything but the paper until Esc.
#[gpui::test]
fn the_corner_sets_the_status_and_immersive_writing_keeps_only_the_paper(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (book, first, second) = view.read_with(cx, |ws, _| {
        (ws.book_id.clone(), chapter_of(ws, 0), chapter_of(ws, 1))
    });
    let (
        Target::Entry {
            id,
            module: Some(_),
        },
        Target::Entry {
            id: second_id,
            module: Some(_),
        },
    ) = (&first, &second)
    else {
        unreachable!()
    };
    view.update(cx, |ws, cx| {
        ws.open(second.clone(), Open::KEEP, cx);
        ws.open(first.clone(), Open::KEEP, cx);
    });
    open_editor(&view, cx, &first);
    let lib = view.read_with(cx, |ws, _| ws.library.as_ref().unwrap().clone());
    lib.call(
        &dr_workspace::Actor::User,
        "module.set_field",
        json!({"book": book, "entry": id.as_str(), "module": "mod-fields", "field": "status", "value": "finished"}),
    )
    .unwrap();
    wait_for(&view, cx, |ws| {
        ws.book
            .v3()
            .unwrap()
            .entry(id.as_str())
            .unwrap()
            .fields
            .get("mod-fields")
            .is_some_and(|f| f.get("status").is_some())
    });
    // 删除节点: into the trash, and F3's event closes its tab.
    view.update(cx, |ws, cx| {
        ws.run_command(
            "entry.trash",
            json!({"book": book, "id": second_id.to_string()}),
            cx,
        )
    });
    wait_for(&view, cx, |ws| !ws.nav.is_open(&second));

    // ⌘⇧↩: only the paper; Esc: everything back.
    keys(cx, "cmd-shift-enter");
    assert!(view.read_with(cx, |ws, _| ws.immersive));
    draw(cx);
    keys(cx, "escape");
    assert!(!view.read_with(cx, |ws, _| ws.immersive));
    keys(cx, "cmd-shift-enter");
    keys(cx, "cmd-shift-enter");
    assert!(!view.read_with(cx, |ws, _| ws.immersive));
    draw(cx);
}

#[gpui::test]
fn a_chapter_trashed_through_f3_closes_its_tab(cx: &mut TestAppContext) {
    use dr_workspace::commands::{EntityIn, v3::entry::EntryTrash};
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib.clone()));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (book, first, second) = view.read_with(cx, |ws, _| {
        (ws.book_id.clone(), chapter_of(ws, 0), chapter_of(ws, 1))
    });
    view.update(cx, |ws, cx| {
        ws.open(first.clone(), Open::KEEP, cx);
        ws.open(second.clone(), Open::KEEP, cx);
    });
    let Target::Entry {
        id,
        module: Some(_),
    } = &second
    else {
        unreachable!()
    };
    // Trashed by anyone (here: straight through F3, as an Agent or another
    // device would): F3's bus says so from its holder thread.
    lib.run::<EntryTrash>(
        &dr_workspace::Actor::User,
        EntityIn {
            book: book.clone(),
            id: id.to_string(),
        },
    )
    .unwrap();
    wait_for(&view, cx, |ws| !ws.nav.is_open(&second));
    wait_for(&view, cx, |ws| ws.book.v3().unwrap().manuscript.len() == 23);
    let (tabs, page) = view.read_with(cx, |ws, _| (ws.nav.tabs().len(), ws.nav.page()));
    assert_eq!(tabs, 1);
    assert_eq!(page, Page::Target(first));
}

#[gpui::test]
fn quitting_hands_the_library_over(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let first = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    open_editor(&view, cx, &first);
    // `Workspace::before_quit` runs from the quit flow; the library stays
    // usable after it.
    cx.update(|_, cx| dr_shell::quit::request(cx));
    cx.run_until_parked();
    let lib = cx.update(|_, cx| cx.global::<Services>().library.clone().unwrap());
    let book = view.read_with(cx, |ws, _| ws.book_id.clone());
    assert!(
        lib.call(
            &dr_workspace::Actor::User,
            "entry.list",
            serde_json::json!({"book":book,"all":true})
        )
        .is_ok()
    );
}

#[gpui::test]
fn settings_take_effect_and_reach_the_file(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_view, cx) = setup(cx, SettingsFile::open(dir.path()), None);
    cx.update(|window, cx| {
        Settings::update(cx, |f| f.set(registry::THEME, Value::from("dark"), None)).unwrap();
        Settings::update(cx, |f| {
            f.set(registry::TEXT_SIZE, Value::from("large"), None)
        })
        .unwrap();
        Settings::update(cx, |f| f.set(registry::UI_LOCALE, Value::from("en"), None)).unwrap();
        let theme = dr_ui::Theme::of(window, cx);
        assert_eq!(theme.appearance, dr_ui::Appearance::Dark);
        assert_eq!(theme.scale, dr_ui::tokens::TextSize::Large.scale());
        assert_eq!(
            dr_shell::t(cx, dr_shell::workspace::RightTab::Companion.label()),
            "Agent"
        );
        Settings::update(cx, |f| {
            f.set(registry::UI_LOCALE, Value::from("zh-CN"), None)
        })
        .unwrap();
        assert_eq!(
            dr_shell::t(cx, dr_shell::workspace::RightTab::Companion.label()),
            "Agent"
        );
        Settings::update(cx, |f| f.set(registry::UI_LOCALE, Value::from("en"), None)).unwrap();
    });
    // Written after the delay, not at once.
    assert!(!dir.path().join("settings.json").exists());
    cx.executor()
        .advance_clock(dr_shell::settings::SAVE_DELAY * 2);
    cx.run_until_parked();
    let raw: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("settings.json")).unwrap()).unwrap();
    assert_eq!(raw["account"]["appearance.theme"], "dark");
    assert_eq!(raw["device"]["appearance.interface_text_size"], "large");
}

/// M08: 还原推荐样式 puts every editor setting back; the diagnostics
/// summary names the version and the platform and nothing of the author's.
#[gpui::test]
fn settings_reset_the_editor_style_and_copy_a_plain_summary(cx: &mut TestAppContext) {
    use dr_shell::settings::panel::{diagnostics_summary, reset_editor_style, version_line};
    let (_view, cx) = setup(cx, SettingsFile::in_memory(), None);
    cx.update(|_, cx| {
        Settings::update(cx, |f| {
            f.set(registry::FONT_SIZE, Value::from(22), None).unwrap();
            f.set(registry::PAGE_WIDTH, Value::from(900), None).unwrap();
        });
        assert_eq!(Settings::read(cx).number(registry::FONT_SIZE), 22.0);
        reset_editor_style(cx);
        let file = Settings::read(cx);
        assert_eq!(file.number(registry::FONT_SIZE), 17.0);
        assert_eq!(file.number(registry::PAGE_WIDTH), 720.0);
        let summary = diagnostics_summary(cx);
        let parsed: Value = serde_json::from_str(&summary)
            .unwrap_or_else(|e| panic!("expected sanitized diagnostics JSON: {e}\n{summary}"));
        assert_eq!(parsed["format"], "drifting.sanitized-diagnostics");
        assert_eq!(parsed["app"]["version"], "0.2.0-dev");
        assert_eq!(parsed["app"]["platform"], std::env::consts::OS);
        assert_eq!(parsed["privacy"]["manuscriptIncluded"], false);
        assert_eq!(parsed["privacy"]["credentialsIncluded"], false);
        assert_eq!(parsed["privacy"]["absolutePathsIncluded"], false);
        assert!(!summary.contains('/'), "no paths: {summary}");
        assert!(version_line(cx).starts_with("0.2.0-dev · "));
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

#[gpui::test]
fn quitting_runs_the_hooks_and_writes_the_file_first(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_view, cx) = setup(cx, SettingsFile::open(dir.path()), None);
    let ran = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = ran.clone();
    cx.update(|_, cx| {
        Settings::update(cx, |f| f.set(registry::TYPEWRITER, Value::Bool(true), None)).unwrap();
        dr_shell::quit::before_quit(cx, move |_| seen.set(true));
        dr_shell::quit::request(cx);
    });
    cx.run_until_parked();
    assert!(ran.get());
    let raw: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("settings.json")).unwrap()).unwrap();
    assert_eq!(
        raw["account"]["editor.typewriter_mode"], true,
        "written before the quit, not after"
    );
}

#[gpui::test]
fn the_shell_draws_every_layer(cx: &mut TestAppContext) {
    // A smoke test: render each state once without panicking.
    let (view, cx) = setup(cx, SettingsFile::in_memory(), None);
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.toggle_right(window, cx);
        ws.open(chapter(1), Open::KEEP, cx);
        ws.open(chapter(2), Open::PREVIEW, cx);
        ws.nav.activate(0);
        ws.nav.split_with(1, dr_shell::nav::Side::Right);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    view.update_in(cx, |ws, window, cx| {
        ws.enter_fill(FillPlace::Right, window, cx);
        ws.open_settings(window, cx);
        ws.notifications_open = true;
    });
    cx.update(|_, cx| {
        dr_shell::notifications::Notifications::post(
            dr_shell::notifications::Source::Update,
            "Drifting 0.2.1",
            cx,
        );
        dr_view_page::init(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

#[gpui::test]
fn when_fill_covers_the_paper_its_tabs_do_not_answer_the_keyboard(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, SettingsFile::in_memory(), None);
    view.update(cx, |ws, cx| {
        ws.open(chapter(1), Open::KEEP, cx);
        ws.open(chapter(2), Open::KEEP, cx);
    });
    view.update_in(cx, |ws, window, cx| {
        ws.enter_fill(FillPlace::Right, window, cx)
    });
    keys(cx, "cmd-w");
    keys(cx, "cmd-alt-left");
    let (tabs, page) = view.read_with(cx, |ws, _| (ws.nav.tabs().len(), ws.nav.page()));
    assert_eq!((tabs, page), (2, Page::Target(chapter(2))));
}

/// M18 in the whole book: ⌘⌥M on a selection in chapter 3 brings up the
/// composer; ⌘↵ writes the comment on those words of chapter 3, and the
/// book view draws its sand there.
#[gpui::test]
fn a_comment_is_written_in_the_whole_book(cx: &mut TestAppContext) {
    use dr_shell::workspace::outline;
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib.clone()));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (book, third) = view.read_with(cx, |ws, _| (ws.book_id.clone(), chapter_of(ws, 2)));
    let Target::Entry {
        id: third_id,
        module: Some(_),
    } = &third
    else {
        unreachable!()
    };
    let book_target = view.read_with(cx, |ws, _| {
        Target::Book(ws.book.v3().unwrap().roots[0].parse().unwrap())
    });
    view.update(cx, |ws, cx| ws.open(book_target.clone(), Open::KEEP, cx));
    let page = open_page(&view, cx, &book_target);
    cx.update(|window, cx| outline::jump_to(&page, 2, None, window, cx));
    draw(cx);
    let prose = cx.update(|_, cx| page.prose(cx));
    prose.update_in(cx, |p, window, cx| p.select(2, 0..2, window, cx));
    draw(cx);
    keys(cx, "cmd-alt-m");
    draw(cx);
    assert!(view.read_with(cx, |ws, _| ws.composer.is_some()));
    type_text(cx, "要改");
    keys(cx, "cmd-enter");
    let written = |lib: &Library| {
        let listed = lib
            .call(&Actor::User, "comment.list", json!({"book": book}))
            .unwrap()["output"]
            .clone();
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["body"]["text"] == "要改")
            .cloned()
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    while written(&lib).is_none() && Instant::now() < deadline {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    let made = written(&lib).expect("the comment is written");
    assert_eq!(made["target"]["id"], third_id.to_string().as_str());
    assert_eq!(made["anchored"], true);
    assert!(view.read_with(cx, |ws, _| ws.composer.is_none()));
    // Drawn in the book, on chapter 3's first two characters.
    let id = made["id"].as_str().unwrap().to_owned();
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut range = None;
    while range.is_none() && Instant::now() < deadline {
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        range = prose.read_with(cx, |p, _| p.decoration_range(2, "comments", &id));
    }
    assert_eq!(range, Some(0..2));
}

/// A view with nothing in it, to stand for a modal dialog.
struct Blank;

impl gpui::Render for Blank {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::div()
    }
}

/// One modal mechanism (`dialogs::show`): while a dialog is open the
/// workspace's shortcuts are off; once it goes they work again.
#[gpui::test]
fn a_modal_dialog_turns_the_workspace_shortcuts_off(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, SettingsFile::in_memory(), None);
    let blank = cx.update(|_, cx| cx.new(|_| Blank));
    let id = blank.entity_id();
    // Outside the window's update, as the modules call it.
    TestAppContext::update(cx, |cx| dr_shell::dialogs::show(cx, blank.into()));
    cx.run_until_parked();
    assert!(view.read_with(cx, |ws, _| ws.modal()));
    view.update_in(cx, |ws, window, cx| {
        ws.enter_fill(FillPlace::Left, window, cx)
    });
    view.update_in(cx, |ws, window, cx| ws.open_settings(window, cx));
    assert_eq!(
        view.read_with(cx, |ws, _| (ws.filled(), ws.settings.is_some())),
        (None, false),
        "the dialog blocks fill and settings"
    );
    draw(cx);
    TestAppContext::update(cx, |cx| dr_shell::dialogs::hide(cx, id));
    cx.run_until_parked();
    assert!(!view.read_with(cx, |ws, _| ws.modal()));
    view.update_in(cx, |ws, window, cx| {
        ws.enter_fill(FillPlace::Left, window, cx)
    });
    assert_eq!(
        view.read_with(cx, |ws, _| ws.filled()),
        Some(FillPlace::Left)
    );
}

/// M06's search panel is a layer: Esc closes it before what is under it.
#[gpui::test]
fn escape_closes_the_search_panel_first(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    view.update_in(cx, |ws, window, cx| {
        ws.enter_fill(FillPlace::Left, window, cx)
    });
    view.update_in(cx, |ws, window, cx| ws.toggle_search(window, cx));
    draw(cx);
    let top = |cx: &mut VisualTestContext| view.read_with(cx, |ws, _| ws.top_layer());
    assert_eq!(top(cx), Some(Layer::Search));
    view.update_in(cx, |ws, window, cx| ws.dismiss(window, cx));
    assert_eq!(top(cx), Some(Layer::Fill));
}

/// The find bar's replace row (F4c's `replace_current` / `replace_all`):
/// ⌘⌥F opens it; 替换 replaces the current match and moves on, 全部替换 the
/// rest, and one ⌘Z on the page brings the rest back.
#[gpui::test]
fn the_find_bar_replaces_one_then_all_as_one_undo(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib.clone()));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let first = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    let Target::Entry {
        id,
        module: Some(_),
    } = &first
    else {
        unreachable!()
    };
    let doc = format!("body:{id}/mod-prose");
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    open_page(&view, cx, &first);
    let count = |lib: &Library, needle: &str| {
        stored(lib, &doc)
            .iter()
            .map(|p| p.matches(needle).count())
            .sum::<usize>()
    };
    let before = count(&lib, "钟");
    assert!(before > 3, "{before}");

    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-alt-f"
    } else {
        "ctrl-h"
    });
    draw(cx);
    let bar = view
        .read_with(cx, |ws, _| ws.find.clone())
        .expect("the find bar");
    assert!(
        bar.read_with(cx, |b, _| b.replacing),
        "with its replace row"
    );
    bar.update_in(cx, |b, window, cx| b.set_query("钟", window, cx));
    draw(cx);
    assert_eq!(bar.read_with(cx, |b, _| b.status()).total, before);
    bar.update_in(cx, |b, window, cx| {
        b.set_replacement("铃", cx);
        b.replace_current(window, cx);
    });
    draw(cx);
    assert_eq!(count(&lib, "钟"), before - 1);
    assert_eq!(bar.read_with(cx, |b, _| b.status()).total, before - 1);
    let replaced = bar.update_in(cx, |b, window, cx| b.replace_all(window, cx));
    draw(cx);
    assert_eq!(replaced, before - 1);
    assert_eq!(count(&lib, "钟"), 0);
    assert_eq!(count(&lib, "铃"), before);

    keys(cx, "escape");
    draw(cx);
    assert!(view.read_with(cx, |ws, _| ws.find.is_none()));
    keys(cx, "cmd-z");
    draw(cx);
    assert_eq!(count(&lib, "钟"), before - 1, "全部替换 is one undo");
}

/// Switching the page in front tells F3 (`recent.touch`), which Project
/// Home's 「继续写」 reads.
#[gpui::test]
fn the_page_in_front_is_recorded_as_recent(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib.clone()));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (book, second) = view.read_with(cx, |ws, _| (ws.book_id.clone(), chapter_of(ws, 1)));
    view.update(cx, |ws, cx| ws.open(second.clone(), Open::KEEP, cx));
    draw(cx);
    let Target::Entry {
        id,
        module: Some(_),
    } = &second
    else {
        unreachable!()
    };
    let id = id.to_string();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        let recent = out(&lib, "recent.list", json!({ "book": book }));
        let front = recent.as_array().and_then(|a| a.first()).cloned();
        if front
            .as_ref()
            .is_some_and(|e| e["target"]["id"] == id.as_str())
        {
            assert_eq!(front.unwrap()["target"]["kind"], "entry");
            break;
        }
        assert!(Instant::now() < deadline, "not recorded: {recent}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// F4's selection bar asks for a comment (`CommentRequested`): the
/// composer comes up, and what is saved there is a comment on that range.
#[gpui::test]
fn a_comment_asked_for_from_the_selection_bar_is_written(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib.clone()));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let first = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    let book = view.read_with(cx, |ws, _| ws.book_id.clone());
    let Target::Entry {
        id,
        module: Some(_),
    } = &first
    else {
        unreachable!()
    };
    let doc = format!("body:{id}/mod-prose");
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &first);
    cx.update(|window, cx| {
        editor
            .read(cx)
            .editor()
            .clone()
            .update(cx, |p, cx| p.select(0, 0..2, window, cx));
    });
    editor.update(cx, |_, cx| {
        cx.emit(dr_editor::CommentRequested {
            doc: doc.clone(),
            range: 0..2,
            text: String::new(),
        })
    });
    draw(cx);
    let composer = view
        .read_with(cx, |ws, _| ws.composer.as_ref().map(|c| c.view().clone()))
        .expect("the composer");
    composer.update(cx, |c, cx| {
        c.set_text("看这里", cx);
        c.save(cx);
    });
    wait_for(&view, cx, |ws| ws.composer.is_none());
    let list = out(&lib, "comment.list", json!({ "book": book }));
    let mine: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["body"]["text"] == "看这里")
        .collect();
    assert_eq!(mine.len(), 1, "{list}");
    assert_eq!(mine[0]["target"]["id"], id.to_string());
}

/// 「批注」 in the slash menu: the composer comes up on the caret's
/// paragraph, and what is typed next is the comment's (EDT-023: it went into
/// the text).
#[gpui::test]
fn the_slash_menus_comment_is_on_the_carets_paragraph(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib.clone()));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (book, first) = view.read_with(cx, |ws, _| (ws.book_id.clone(), chapter_of(ws, 0)));
    let Target::Entry { id, .. } = &first else {
        unreachable!()
    };
    let doc = format!("body:{id}/mod-prose");
    let original = stored(&lib, &doc);
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &first);
    let prose = editor.read_with(cx, |e, _| e.editor().clone());
    prose.update_in(cx, |p, window, cx| p.select(0, 0..0, window, cx));
    type_text(cx, "/批注");
    draw(cx);
    keys(cx, "enter");
    draw(cx);
    assert!(view.read_with(cx, |ws, _| ws.composer.is_some()));
    assert_eq!(
        prose.read_with(cx, |p, _| (p.selection().head, p.selection().is_empty())),
        (0, true),
        "the caret stays where it was"
    );
    type_text(cx, "写在这");
    keys(cx, "cmd-enter");
    wait_for(&view, cx, |ws| ws.composer.is_none());
    assert_eq!(stored(&lib, &doc), original, "the text is as it was");
    let list = out(&lib, "comment.list", json!({ "book": book }));
    let made = list
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["body"]["text"] == "写在这")
        .expect("the comment is written");
    assert_eq!(made["target"]["id"], id.to_string());
    assert_eq!(made["quote"], original[0].as_str());
}

/// A comment is on one entry's words. With words of two selected in the book
/// view, the selection bar has no 「添加批注」, and ⌘⌥M says why (EDT-024:
/// both did nothing, and what was typed next replaced the words).
#[gpui::test]
fn words_of_two_entries_get_no_comment(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    cx.update(|_, cx| dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let book_target = view.read_with(cx, |ws, _| {
        Target::Book(ws.book.v3().unwrap().roots[0].parse().unwrap())
    });
    view.update(cx, |ws, cx| ws.open(book_target.clone(), Open::KEEP, cx));
    let page = open_page(&view, cx, &book_target);
    let prose = cx.update(|_, cx| page.prose(cx));
    let button = |cx: &mut VisualTestContext| {
        cx.executor()
            .advance_clock(dr_editor::assist::BAR_DELAY + Duration::from_millis(20));
        draw(cx);
        assert!(cx.debug_bounds("dr-editor-bar").is_some());
        cx.debug_bounds("dr-editor-bar-comment").is_some()
    };
    prose.update_in(cx, |p, window, cx| {
        window.focus(&p.focus_handle(cx), cx);
        p.select(0, 0..2, window, cx)
    });
    assert!(button(cx));
    prose.update_in(cx, |p, window, cx| {
        let end = p.book().chapters[0].doc.max_cursor();
        let at = |chapter, offset| gpui_prose::layout::BookPos { chapter, offset };
        p.select_across(at(0, end - 2), at(1, 2), window, cx)
    });
    draw(cx);
    assert!(!button(cx));
    keys(cx, "cmd-alt-m");
    draw(cx);
    view.read_with(cx, |ws, _| {
        assert!(ws.composer.is_none());
        assert_eq!(
            ws.toast.as_ref().unwrap().text.as_ref(),
            "批注只能写在同一个条目的字上。"
        );
    });
}

/// Round six: a page opened at its title (a create row, `Open::at_title`)
/// leaves the keyboard to its head; a page opened as usual gives it to its
/// text.
#[gpui::test]
fn a_page_opened_at_its_title_leaves_the_keyboard_alone(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (first, second) = view.read_with(cx, |ws, _| (chapter_of(ws, 0), chapter_of(ws, 1)));
    cx.update(|_, cx| dr_view_page::focus_new_title(dr_shell::book::doc_of(&first).unwrap(), cx));
    view.update(cx, |ws, cx| {
        ws.open(first.clone(), Open::KEEP.at_title(), cx)
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    while view.read_with(cx, |ws, _| ws.page_view(&first).is_none()) {
        draw(cx);
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the page did not open");
        std::thread::sleep(Duration::from_millis(2));
    }
    draw(cx);
    draw(cx);
    let prose = view.read_with(cx, |ws, cx| ws.page_view(&first).unwrap().prose(cx));
    let focused = cx.update(|window, cx| window.focused(cx) == Some(prose.focus_handle(cx)));
    assert!(
        !focused,
        "the title's page does not hand its text the keyboard"
    );
    view.update(cx, |ws, cx| ws.open(second.clone(), Open::KEEP, cx));
    open_page(&view, cx, &second);
}

/// What the export dialog remembers goes into the settings file and comes
/// back after a restart (M41's 「待协调」1).
#[gpui::test]
fn the_export_choices_come_back_after_a_restart(cx: &mut TestAppContext, cx2: &mut TestAppContext) {
    use dr_view_export::Format;
    use dr_view_export::prefs::{BookPrefs, Prefs};
    let dir = tempfile::tempdir().unwrap();
    let (_view, vcx) = setup(cx, SettingsFile::open(dir.path()), None);
    let mine = BookPrefs {
        format: Format::Pdf,
        entry_titles: false,
        title: Some("慢钟（修订）".into()),
    };
    let book = mine.clone();
    vcx.update(|_, cx| {
        let mut prefs = Prefs::get(cx);
        prefs.author = "沈知微".into();
        prefs.books.insert("book-1".into(), book);
        Prefs::set(prefs, cx);
    });
    vcx.run_until_parked();
    vcx.executor()
        .advance_clock(dr_shell::settings::SAVE_DELAY * 2);
    vcx.run_until_parked();
    let raw: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("settings.json")).unwrap()).unwrap();
    assert_eq!(raw["account"]["export.author"], "沈知微");
    assert_eq!(raw["books"]["book-1"]["export"]["format"], "pdf");
    cx2.update(|cx| {
        dr_shell::init(
            info(),
            Services::default(),
            SettingsFile::open(dir.path()),
            cx,
        )
    });
    let back = cx2.update(|cx| Prefs::get(cx));
    assert_eq!(back.author, "沈知微");
    assert_eq!(back.books.get("book-1"), Some(&mine));
}

/// Runs `replace` with `job` and waits for its outcome.
fn swap_library(
    cx: &mut VisualTestContext,
    job: impl FnOnce(&std::path::Path, dr_store::LibraryOptions) -> Result<dr_store::Library, String>
    + Send
    + 'static,
) -> Result<(), String> {
    let got = std::rc::Rc::new(std::cell::RefCell::new(None));
    let put = got.clone();
    cx.update(|_, cx| {
        dr_shell::library::replace(cx, job, move |result, _| *put.borrow_mut() = Some(result))
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        // Frames go on as in the app: the last frame's handlers let go of
        // what they held (the editors) once the next one is drawn.
        draw(cx);
        cx.run_until_parked();
        if let Some(result) = got.borrow_mut().take() {
            return result;
        }
        assert!(Instant::now() < deadline, "the swap did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// M41's restore swaps the library under the running app: the window lets
/// go of everything holding it (the job can open the library itself, so it
/// was closed), takes up what the job returns and reads its book again; a
/// job that fails leaves the old library in use again and says why.
#[gpui::test]
fn the_library_is_swapped_under_the_running_app(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let root = lib.library().paths().root.clone();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let first = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    open_page(&view, cx, &first);
    view.update_in(cx, |ws, window, cx| ws.toggle_search(window, cx));
    draw(cx);

    let seen = root.clone();
    let swapped = swap_library(cx, move |root, options| {
        assert_eq!(root, seen.as_path());
        // Only a closed library opens.
        dr_store::Library::open(root, options).map_err(|e| e.to_string())
    });
    assert_eq!(swapped, Ok(()));
    wait_for(&view, cx, |ws| ws.library.is_some() && !ws.book.is_empty());
    let (search, services) = view.read_with(cx, |ws, cx| {
        (
            ws.search.is_some(),
            cx.global::<Services>().library.is_some(),
        )
    });
    assert!(!search, "the search panel went with the old library");
    assert!(services, "Services offers the new library");
    // The new library is in use: a page opens in it.
    let first = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    open_page(&view, cx, &first);

    let failed = swap_library(cx, |_, _| Err("备份坏了".into()));
    assert_eq!(failed, Err("备份坏了".into()));
    wait_for(&view, cx, |ws| ws.library.is_some() && !ws.book.is_empty());
    assert!(cx.update(|_, cx| cx.global::<Services>().library.is_some()));
}

/// F4's link events: a click on a live entity link opens its page as a
/// preview; the slash menu's 位置链接 shows 「已复制位置链接」 for a moment.
#[gpui::test]
fn entity_links_open_and_a_copied_location_link_is_told(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (first, element) = view.read_with(cx, |ws, _| {
        (
            chapter_of(ws, 0),
            ws.book
                .v3()
                .unwrap()
                .entries
                .iter()
                .find(|e| e.template.as_deref() == Some("tpl-character"))
                .unwrap()
                .id
                .clone(),
        )
    });
    let Target::Entry {
        id,
        module: Some(_),
    } = &first
    else {
        unreachable!()
    };
    let doc = format!("body:{id}/mod-prose");
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &first);
    editor.update(cx, |_, cx| {
        cx.emit(dr_editor::EntityLinkOpened {
            doc: doc.clone(),
            kind: dr_model::kind::EntityKind::Entry,
            id: element.clone(),
        })
    });
    cx.run_until_parked();
    let opened = Target::Entry {
        id: element.parse().unwrap(),
        module: None,
    };
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.page()),
        Page::Target(opened),
        "the element's page is in front"
    );
    editor.update(cx, |_, cx| {
        cx.emit(dr_editor::PositionLinkCopied {
            doc,
            link: "drifting:entries/id-x/modules/id-mod-prose/prose.md#L1".into(),
        })
    });
    cx.run_until_parked();
    let shown = view.read_with(cx, |ws, _| {
        ws.toast.as_ref().map(|t| (t.text.clone(), t.shown))
    });
    let (text, on) = shown.expect("a notice");
    assert!(on && !text.is_empty());
    draw(cx);
    cx.executor()
        .advance_clock(dr_shell::workspace::toast::SHOWN + Duration::from_millis(500));
    cx.run_until_parked();
    assert!(
        view.read_with(cx, |ws, _| ws.toast.is_none()),
        "and it goes"
    );
}

/// F4c's selection across chapters in the whole book: its words count (each
/// chapter's part), not the empty range at the caret.
#[gpui::test]
fn a_selection_across_chapters_counts_its_words(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let book_target = view.read_with(cx, |ws, _| {
        Target::Book(ws.book.v3().unwrap().roots[0].parse().unwrap())
    });
    view.update(cx, |ws, cx| ws.open(book_target.clone(), Open::KEEP, cx));
    let page = open_page(&view, cx, &book_target);
    let prose = cx.update(|_, cx| page.prose(cx));
    cx.update(|window, cx| {
        prose.update(cx, |p, cx| {
            let end = p.book().chapters[1].doc.line_start(1);
            p.select_across(
                gpui_prose::layout::BookPos {
                    chapter: 0,
                    offset: 0,
                },
                gpui_prose::layout::BookPos {
                    chapter: 1,
                    offset: end,
                },
                window,
                cx,
            )
        })
    });
    cx.run_until_parked();
    let words = cx.update(|_, cx| dr_view_stats::LiveWords::read(cx).selection);
    assert!(words.is_some_and(|w| w > 100), "{words:?}");
}

/// What a module keeps for the book (`book_memory`, the timeline's order and
/// zoom) is in F2's `local_state`, tied to the book, and a workspace opened
/// on the book again reads it back.
#[gpui::test]
fn a_module_keeps_what_it_wants_for_the_book(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let store = lib.clone();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| {
        !ws.book.is_empty() && ws.book_memory_ready()
    });
    let kept = json!({"axis": "narrative", "zoom": 2.0});
    view.update(cx, |ws, cx| {
        ws.set_book_memory("timeline", kept.clone(), cx)
    });
    assert_eq!(
        view.read_with(cx, |ws, _| ws.book_memory("timeline").cloned()),
        Some(kept.clone())
    );
    let book = view.read_with(cx, |ws, _| ws.book_id.clone());
    let deadline = Instant::now() + Duration::from_secs(30);
    let rows = loop {
        cx.run_until_parked();
        let rows = store
            .library()
            .local_entries(dr_shell::workspace::BOOK_MEMORY_SCOPE, Some(&book))
            .unwrap();
        if !rows.is_empty() {
            break rows;
        }
        assert!(Instant::now() < deadline, "not stored");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(rows[0].key, format!("memory:{book}:timeline"));
    assert_eq!(rows[0].book_id.as_deref(), Some(book.as_str()));
    let again = cx.update(|window, cx| cx.new(|cx| Workspace::new(window, cx)));
    wait_for(&again, cx, |ws| {
        ws.book_id == book && ws.book_memory_ready()
    });
    assert_eq!(
        again.read_with(cx, |ws, _| ws.book_memory("timeline").cloned()),
        Some(kept)
    );
}

/// A dialog closed from inside its own window's update (a click on its
/// button) goes once that update is over.
#[gpui::test]
fn a_dialog_closes_from_a_click_in_its_window(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, SettingsFile::in_memory(), None);
    let blank = cx.update(|_, cx| cx.new(|_| Blank));
    let id = blank.entity_id();
    TestAppContext::update(cx, |cx| dr_shell::dialogs::show(cx, blank.into()));
    cx.run_until_parked();
    assert!(view.read_with(cx, |ws, _| ws.modal()));
    view.update_in(cx, |_, _, cx| dr_shell::dialogs::hide(cx, id));
    cx.run_until_parked();
    assert!(!view.read_with(cx, |ws, _| ws.modal()));
}

/// A swap whose library cannot be closed (something still holds it) does
/// not run its job: F3 hands the workspace back and the window carries on
/// with it.
#[gpui::test]
fn a_library_that_will_not_close_is_kept(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let held = lib.clone();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let job_ran = ran.clone();
    let swapped = swap_library(cx, move |root, options| {
        job_ran.store(true, std::sync::atomic::Ordering::SeqCst);
        dr_store::Library::open(root, options).map_err(|e| e.to_string())
    });
    let why = swapped.unwrap_err();
    assert!(why.contains("could not be closed"), "{why}");
    assert!(
        !ran.load(std::sync::atomic::Ordering::SeqCst),
        "the job did not run"
    );
    wait_for(&view, cx, |ws| ws.library.is_some() && !ws.book.is_empty());
    // The same library, still open.
    let first = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    open_page(&view, cx, &first);
    drop(held);
}

/// 「打开恢复前副本」 opens the folder M41's restore saves the library in
/// before replacing it, made if it is not there yet.
#[gpui::test]
fn the_pre_restore_folder_is_made_to_open(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let root = lib.library().paths().root.clone();
    let (_view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    let folder = cx
        .update(|_, cx| dr_shell::settings::panel::pre_restore_folder(cx))
        .unwrap();
    assert_eq!(folder, dr_store::Library::pre_restore_dir(&root));
    assert!(folder.is_dir());
}

/// A module's own element with a page's hover card (M14's slabs).
struct Carded {
    ws: Entity<Workspace>,
    target: Target,
}

impl gpui::Render for Carded {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{ParentElement as _, Styled as _, div, px};
        let extra = dr_shell::pages::PageMenuSection {
            title: None,
            items: vec![dr_shell::pages::PageMenuItem {
                id: "to-unaffiliated".into(),
                icon: dr_ui::sand::Icon::Close.into(),
                label: "未归属".into(),
                checked: false,
                danger: false,
                run: std::rc::Rc::new(|_, _| {}),
            }],
        };
        div()
            .size_full()
            .child(dr_shell::workspace::page_hover_card(
                "slab",
                div().w(px(400.0)).h(px(60.0)).child("slab"),
                &self.target,
                &self.ws,
                dr_shell::pages::CardRows {
                    lead: vec![extra.clone()],
                    before_danger: vec![extra],
                },
                cx,
            ))
    }
}

/// `page_hover_card` in a module's own view (here the Bottom Panel's): it
/// reads the workspace while the module draws, and its card opens under
/// the pointer with the page's rows and the module's.
#[gpui::test]
fn a_module_draws_a_pages_hover_card(cx: &mut TestAppContext) {
    use dr_shell::pages::BottomPanel;
    use gpui::{Modifiers, point, px, size};
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let first = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    let ws = view.clone();
    cx.update(|_, cx| {
        dr_shell::pages::add_v3_bottom_panel(cx, move |_, _, cx| {
            let (ws, target) = (ws.clone(), first.clone());
            Some(BottomPanel::new(cx.new(|_| Carded { ws, target })))
        });
    });
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    draw(cx);
    dr_ui::anim::freeze(Some(Instant::now() + Duration::from_secs(2)));
    draw(cx);
    cx.simulate_mouse_move(point(px(500.0), px(650.0)), None, Modifiers::none());
    for _ in 0..10 {
        draw(cx);
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
    }
    draw(cx);
    dr_ui::anim::freeze(None);
}

/// F4e's material notes: a click on an embedded material (`MaterialOpened`)
/// opens it as a preview tab; ⌘⇧H is bound to the editor's highlight, and
/// stays bound after the keymap is built again.
#[gpui::test]
fn an_embedded_material_opens_and_the_highlight_key_is_bound(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    add_media_item(&lib);
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (first, material) = view.read_with(cx, |ws, _| {
        (
            chapter_of(ws, 0),
            ws.book.v3().unwrap().materials[0].id.clone(),
        )
    });
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &first);
    editor.update(cx, |e, cx| {
        let doc = e.doc_id().to_owned();
        cx.emit(dr_editor::MaterialOpened {
            doc,
            material: material.clone(),
        })
    });
    cx.run_until_parked();
    let opened = Target::from_key(&format!("material:{material}")).unwrap();
    let (page, previewed) = view.read_with(cx, |ws, _| {
        (
            ws.nav.page(),
            ws.nav.active_tab().is_some_and(|t| t.focused().preview),
        )
    });
    assert_eq!(page, Page::Target(opened));
    assert!(previewed, "a preview tab, as the 0.1 note opened it");
    let bound = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            cx.key_bindings()
                .borrow()
                .bindings_for_action(&dr_editor::highlight::ToggleHighlight)
                .count()
        })
    };
    assert_eq!(bound(cx), 1);
    cx.update(|_, cx| dr_shell::keymap::apply(&Default::default(), cx));
    assert_eq!(bound(cx), 1, "still bound after the keymap is rebuilt");
}

/// A page a module draws whole (M19's image and PDF materials): asked
/// before an editor is opened, it lies on the desk instead of the sheet,
/// and goes when its tab closes; the pages it does not take still open in
/// an editor.
#[gpui::test]
fn a_module_draws_a_whole_page_instead_of_an_editor(cx: &mut TestAppContext) {
    struct Whole;
    impl gpui::Render for Whole {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled as _;
            gpui::div().size_full()
        }
    }
    let (_dir, lib) = slow_clock();
    add_media_item(&lib);
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = asked.clone();
    cx.update(|_, cx| {
        dr_shell::pages::add_page_view(cx, move |target, host, _, cx| {
            seen.set(seen.get() + 1);
            assert!(!host.book.is_empty(), "the maker sees the book's lists");
            matches!(target, Target::Material(_)).then(|| dr_shell::pages::ModulePage {
                view: cx.new(|_| Whole).into(),
                focus: cx.focus_handle(),
            })
        });
    });
    let (material, chapter) = view.read_with(cx, |ws, _| {
        (
            Target::Material(ws.book.v3().unwrap().materials[0].id.parse().unwrap()),
            chapter_of(ws, 0),
        )
    });
    view.update(cx, |ws, cx| ws.open(material.clone(), Open::KEEP, cx));
    let deadline = Instant::now() + Duration::from_secs(30);
    while view.read_with(cx, |ws, _| ws.module_page(&material).is_none()) {
        draw(cx);
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the module's page did not open");
    }
    draw(cx);
    assert!(
        view.read_with(cx, |ws, _| ws.page_view(&material).is_none()),
        "no editor"
    );
    // In front, the module's page has the keyboard, as an editor would.
    let module_focused = cx.update(|window, cx| {
        let ws = view.read(cx);
        let focus = ws.editors[&material.key()]
            .module
            .as_ref()
            .unwrap()
            .focus
            .clone();
        focus.is_focused(window)
    });
    assert!(module_focused, "the module's page takes the keyboard");
    assert!(asked.get() >= 1);
    // A chapter is not the module's: it opens in an editor, which gets the
    // keyboard back from the module's page.
    view.update(cx, |ws, cx| ws.open(chapter.clone(), Open::KEEP, cx));
    open_page(&view, cx, &chapter);
    assert!(
        view.read_with(cx, |ws, _| ws.module_page(&chapter).is_some()),
        "v3 body remains renderer-owned"
    );
    // Closing the material's tab lets its page go.
    view.update(cx, |ws, cx| {
        ws.nav.forget(&material);
        cx.notify();
    });
    draw(cx);
    cx.run_until_parked();
    draw(cx);
    assert!(view.read_with(cx, |ws, _| ws.module_page(&material).is_none()));
}

/// A stand-in hold on the sea: it lets go when dropped.
struct Held(
    dr_shell::pages::SeaHold,
    std::rc::Rc<std::cell::RefCell<Vec<dr_shell::pages::SeaHold>>>,
);

impl Drop for Held {
    fn drop(&mut self) {
        let mut held = self.1.borrow_mut();
        if let Some(at) = held.iter().position(|k| *k == self.0) {
            held.remove(at);
        }
    }
}

/// M24 in the shell, with stand-ins for dr-view-sea: the bookshelf holds
/// the sea; opening a book holds it as a wait until the page is ready, then
/// both let go; the first run lies over the bookshelf until it is done (the
/// device remembers); the tour starts once for the book, and the closed
/// sidebar's toggle is marked for it.
#[gpui::test]
fn what_waits_for_the_first_run_runs_once_none_lies_over_the_bookshelf(cx: &mut TestAppContext) {
    use dr_shell::pages;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    let (_dir, lib) = slow_clock();
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            info(),
            Services {
                deep_links: None,
                crash_reports: None,
                library: Some(lib),
                library_failure: None,
                book: None,
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_view_page::init(cx);
    });
    let over = Rc::new(Cell::new(0));
    let finish: Rc<RefCell<Option<pages::FirstRunDone>>> = Rc::default();
    cx.update(|cx| {
        pages::set_shelf(cx, |_, _, cx| pages::ShelfPage {
            view: cx.new(|_| Blank).into(),
            bell: None,
        });
        let keep = finish.clone();
        pages::set_first_run(cx, move |done, _, cx| {
            *keep.borrow_mut() = Some(done);
            pages::FirstRunPage {
                view: cx.new(|_| Blank).into(),
                shows_shelf: Rc::new(|_| false),
            }
        });
        let count = over.clone();
        pages::after_first_run(cx, move |_, _| count.set(count.get() + 1));
    });

    // The first run lies over the bookshelf: not yet.
    let (view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    assert!(view.read_with(cx, |ws, _| ws.sea.first_run_shows()));
    assert_eq!(over.get(), 0);

    // It ends: now.
    let done = finish.borrow_mut().take().unwrap();
    cx.update(|window, cx| done(window, cx));
    cx.run_until_parked();
    assert_eq!(over.get(), 1);

    // A window on a device that saw the first run: as it opens, and no
    // first run is made for it.
    let (second, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    assert!(second.read_with(cx, |ws, _| !ws.sea.first_run_shows()));
    assert!(finish.borrow().is_none());
    assert_eq!(over.get(), 2);
}

#[gpui::test]
fn the_sea_lies_under_the_shelf_and_the_opening_wait(cx: &mut TestAppContext) {
    use dr_shell::pages::{self, SeaHold};
    use std::cell::RefCell;
    use std::rc::Rc;
    let (_dir, lib) = slow_clock();
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            info(),
            Services {
                deep_links: None,
                crash_reports: None,
                library: Some(lib),
                library_failure: None,
                book: None,
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_view_page::init(cx);
    });
    let held: Rc<RefCell<Vec<SeaHold>>> = Rc::default();
    let marked: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let started = Rc::new(std::cell::Cell::new(0));
    let finish: Rc<RefCell<Option<pages::FirstRunDone>>> = Rc::default();
    cx.update(|cx| {
        pages::set_shelf(cx, |_, _, cx| pages::ShelfPage {
            view: cx.new(|_| Blank).into(),
            bell: None,
        });
        let holds = held.clone();
        pages::set_backdrop(
            cx,
            pages::Backdrop {
                draw: Rc::new(|_, _| gpui::IntoElement::into_any_element(gpui::div())),
                hold: Rc::new(move |kind, _, _| {
                    holds.borrow_mut().push(kind);
                    Box::new(Held(kind, holds.clone()))
                }),
                ebbing: Rc::new(|_, _| false),
                on_sea: Rc::new(|_, el| el),
            },
        );
        let keep = finish.clone();
        pages::set_first_run(cx, move |done, _, cx| {
            *keep.borrow_mut() = Some(done);
            pages::FirstRunPage {
                view: cx.new(|_| Blank).into(),
                shows_shelf: Rc::new(|_| false),
            }
        });
        let (marks, starts) = (marked.clone(), started.clone());
        pages::set_guide(
            cx,
            pages::Guide {
                anchor: Rc::new(move |id, el| {
                    marks.borrow_mut().push(id);
                    el
                }),
                start: Rc::new(move |_, _| starts.set(starts.get() + 1)),
                layer: Rc::new(|_, _, _| None),
                reset: Rc::new(|_| {}),
                has_seen: Rc::new(|_| true),
                points_at: Rc::new(|_, _, _| false),
            },
        );
    });
    let (view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    draw(cx);
    assert!(view.read_with(cx, |ws, _| ws.shelf_open));
    assert_eq!(
        *held.borrow(),
        [SeaHold::Surface],
        "the bookshelf lies on the sea"
    );
    assert!(
        view.read_with(cx, |ws, _| ws.sea.first_run_shows()),
        "a first run"
    );
    let done = finish.borrow_mut().take().unwrap();
    cx.update(|window, cx| done(window, cx));
    cx.run_until_parked();
    assert!(view.read_with(cx, |ws, _| !ws.sea.first_run_shows()));
    let remembered =
        cx.update(|_, cx| Settings::device_memory(cx, dr_shell::workspace::FIRST_RUN_DONE));
    assert_eq!(remembered, Some(json!(true)));

    let book = cx.update(|_, cx| {
        cx.global::<Services>()
            .library
            .as_ref()
            .unwrap()
            .call(&Actor::User, "book.list", json!({}))
            .unwrap()["output"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned()
    });
    view.update_in(cx, |ws, window, cx| ws.open_book(&book, window, cx));
    assert!(
        held.borrow().contains(&SeaHold::Loading),
        "opening waits on the sea"
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while !held.borrow().is_empty() {
        draw(cx);
        cx.run_until_parked();
        assert!(
            Instant::now() < deadline,
            "the wait never let go: {:?}",
            held.borrow()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    draw(cx);
    draw(cx);
    // The six steps' tour starts on a current-format book (UP, kernel-v5
    // §15 item 50), once for the book; the device decides whether it shows.
    assert_eq!(started.get(), 1, "the tour starts once for the book");
    draw(cx);
    assert_eq!(started.get(), 1, "and only once");
    for id in [
        pages::anchors::LEFT_SIDEBAR_CLOSED_TOGGLE,
        pages::anchors::LEFT_MOONS,
        pages::anchors::ALL_PROJECTS,
        pages::anchors::PROJECT_HOME,
        pages::anchors::NOTIFICATIONS,
    ] {
        assert!(marked.borrow().contains(&id), "{id}: {:?}", marked.borrow());
    }
}

/// A registered left Tab canvas is mounted only when selected, then kept
/// for the Tab when fill is put away.
#[gpui::test]
fn a_module_draws_a_filled_tab_canvas(cx: &mut TestAppContext) {
    use dr_shell::v3::{self, Rendered, tab_fill::FillLayout};
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let made = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = made.clone();
    cx.update(|_, cx| {
        v3::set_tab_canvas(cx, move |host, _, cx| {
            assert!(!host.page.book_id.is_empty());
            assert_eq!(host.layout, FillLayout::Island);
            count.set(count.get() + 1);
            Rendered::new(cx.new(|_| Blank))
        });
    });
    view.update_in(cx, |ws, window, cx| {
        ws.enter_fill(FillPlace::Left, window, cx)
    });
    draw(cx);
    assert_eq!(made.get(), 0);
    cx.update(|_, cx| {
        let sidebar = view.read(cx).v3_sidebar.clone().expect("left sidebar");
        sidebar.update(cx, |panel, cx| {
            panel.choose_fill_layout(FillLayout::Island, cx)
        });
    });
    draw(cx);
    draw(cx);
    assert_eq!(made.get(), 1);
    view.update_in(cx, |ws, window, cx| {
        ws.enter_fill(FillPlace::Bottom, window, cx)
    });
    draw(cx);
    assert_eq!(made.get(), 1);
    view.update_in(cx, |ws, window, cx| {
        ws.enter_fill(FillPlace::Left, window, cx)
    });
    draw(cx);
    assert_eq!(made.get(), 1, "kept for this Tab");
}

/// The three former window-wide shortcuts are unbound. On a swap, the
/// departing sidebar returns to its own previous open/closed state.
#[gpui::test]
fn fill_replaces_the_retired_shortcuts_and_restores_the_previous_sidebar(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, SettingsFile::in_memory(), None);
    for key in ["cmd-alt-3", "cmd-alt-4", "cmd-alt-5"] {
        keys(cx, key);
        assert_eq!(view.read_with(cx, |ws, _| ws.filled()), None);
    }
    view.update_in(cx, |ws, window, cx| {
        if ws.left.open {
            ws.toggle_left(window, cx);
        }
        assert!(ws.enter_fill(FillPlace::Left, window, cx));
        assert!(ws.left.open);
        assert!(ws.enter_fill(FillPlace::Bottom, window, cx));
        assert!(!ws.left.open);
        ws.toggle_left(window, cx);
        ws.enter_fill(FillPlace::Left, window, cx);
        ws.enter_fill(FillPlace::Bottom, window, cx);
        assert!(ws.left.open);
        ws.enter_fill(FillPlace::Left, window, cx);
        ws.toggle_left(window, cx);
        assert_eq!(ws.filled(), None);
        assert!(!ws.left.open);
        ws.enter_fill(FillPlace::Left, window, cx);
        ws.toggle_fill(FillPlace::Left, window, cx);
        assert_eq!(ws.filled(), None);
        assert!(ws.left.open);
    });
}

/// The 素材库 tab a module draws (`pages::set_library`): made once for the
/// half the first time it shows, then kept; its head takes the header row.
#[gpui::test]
fn a_module_draws_the_library_tab(cx: &mut TestAppContext) {
    use dr_shell::workspace::RightTab;
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let made = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = made.clone();
    cx.update(|_, cx| {
        dr_shell::pages::set_library(cx, move |_, _, cx| {
            count.set(count.get() + 1);
            dr_shell::pages::LeftPanel {
                head: cx.new(|_| Blank).into(),
                body: cx.new(|_| Blank).into(),
            }
        });
    });
    view.update_in(cx, |ws, window, cx| {
        if !ws.right.open {
            ws.toggle_right(window, cx);
        }
        ws.right.reveal.set(1.0);
        ws.right.panes.click(PaneId::Primary, RightTab::Library);
    });
    draw(cx);
    draw(cx);
    assert_eq!(made.get(), 1, "made once for the half");
    view.update(cx, |ws, cx| {
        ws.right.panes.click(PaneId::Primary, RightTab::Review);
        cx.notify();
    });
    draw(cx);
    view.update(cx, |ws, cx| {
        ws.right.panes.click(PaneId::Primary, RightTab::Library);
        cx.notify();
    });
    draw(cx);
    assert_eq!(made.get(), 1, "then kept");
}

/// The 帮手 tab a module draws (`pages::set_companion`): made once for the
/// half the first time it shows, then kept.
#[gpui::test]
fn a_module_draws_the_companion_tab(cx: &mut TestAppContext) {
    use dr_shell::workspace::RightTab;
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let made = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = made.clone();
    cx.update(|_, cx| {
        dr_shell::pages::set_companion(cx, move |_, _, cx| {
            count.set(count.get() + 1);
            dr_shell::pages::LeftPanel {
                head: cx.new(|_| Blank).into(),
                body: cx.new(|_| Blank).into(),
            }
        });
    });
    view.update_in(cx, |ws, window, cx| {
        if !ws.right.open {
            ws.toggle_right(window, cx);
        }
        ws.right.reveal.set(1.0);
        ws.right.panes.click(PaneId::Primary, RightTab::Companion);
    });
    draw(cx);
    draw(cx);
    assert_eq!(made.get(), 1, "made once for the half");
    view.update(cx, |ws, cx| {
        ws.right.panes.click(PaneId::Primary, RightTab::Review);
        cx.notify();
    });
    draw(cx);
    view.update(cx, |ws, cx| {
        ws.right.panes.click(PaneId::Primary, RightTab::Companion);
        cx.notify();
    });
    draw(cx);
    assert_eq!(made.get(), 1, "then kept");
}

/// A page open beside the conversation is a layer of the filled 「Agent」
/// column (`pages::set_companion_close_panel`): the first Esc closes it, the
/// next leaves the fill.
#[gpui::test]
fn esc_closes_what_the_filled_companion_opened_before_the_fill(cx: &mut TestAppContext) {
    use dr_shell::workspace::RightTab;
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let open = std::rc::Rc::new(std::cell::Cell::new(true));
    let page = open.clone();
    cx.update(|_, cx| {
        dr_shell::pages::set_companion(cx, |_, _, cx| dr_shell::pages::LeftPanel {
            head: cx.new(|_| Blank).into(),
            body: cx.new(|_| Blank).into(),
        });
        dr_shell::pages::set_companion_close_panel(cx, move |_, _| page.replace(false));
    });
    view.update_in(cx, |ws, window, cx| {
        if !ws.right.open {
            ws.toggle_right(window, cx);
        }
        ws.right.reveal.set(1.0);
        ws.right.panes.click(PaneId::Primary, RightTab::Companion);
        ws.enter_fill(FillPlace::Right, window, cx);
    });
    draw(cx);
    draw(cx);
    let filled = |cx: &mut VisualTestContext| view.read_with(cx, |ws, _| ws.filled());
    assert_eq!(filled(cx), Some(FillPlace::Right));
    view.update_in(cx, |ws, window, cx| ws.dismiss(window, cx));
    assert!(!open.get());
    assert_eq!(filled(cx), Some(FillPlace::Right));
    view.update_in(cx, |ws, window, cx| ws.dismiss(window, cx));
    assert_eq!(filled(cx), None);
}

/// M26: with 「打字时自动沉浸」 on, the author typing (F4's `WritingTyped`)
/// enters immersive writing, every open editor runs its typewriter line,
/// and a press off the paper leaves; entered by hand, a press off the paper
/// does not. The top band brings the tab dots back; a plain key puts them
/// away.
#[gpui::test]
fn typing_enters_immersive_writing_and_a_press_off_the_paper_leaves(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, point, px, size};
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    let first = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &first);
    let Target::Entry {
        id,
        module: Some(_),
    } = &first
    else {
        unreachable!()
    };
    let doc = format!("body:{id}/mod-prose");
    let typed = |cx: &mut VisualTestContext| {
        editor.update(cx, |_, cx| {
            cx.emit(dr_editor::WritingTyped { doc: doc.clone() })
        });
        cx.run_until_parked();
    };
    let state = |cx: &mut VisualTestContext| {
        view.read_with(cx, |ws, _| (ws.immersive, ws.immersed_by_typing()))
    };
    typed(cx);
    assert_eq!(state(cx), (false, false), "the setting is off");
    cx.update(|_, cx| {
        Settings::update(cx, |f| {
            f.set(registry::AUTO_IMMERSIVE, Value::from(true), None)
        })
        .unwrap()
    });
    typed(cx);
    assert_eq!(state(cx), (true, true), "typing entered");
    draw(cx);
    assert!(
        editor.read_with(cx, |e, _| e.immersive()),
        "the typewriter line runs"
    );
    // The paper is centred; the desk at the left is off it.
    cx.simulate_mouse_down(
        point(px(20.0), px(400.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(px(20.0), px(400.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.run_until_parked();
    assert_eq!(state(cx), (false, false), "a press off the paper left");
    draw(cx);
    assert!(!editor.read_with(cx, |e, _| e.immersive()));

    view.update(cx, |ws, cx| ws.set_immersive(true, cx));
    draw(cx);
    cx.simulate_mouse_down(
        point(px(20.0), px(400.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(px(20.0), px(400.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.run_until_parked();
    assert_eq!(state(cx), (true, false), "entered by hand: still in");
    cx.simulate_mouse_move(point(px(600.0), px(10.0)), None, Modifiers::none());
    cx.run_until_parked();
    assert!(
        view.read_with(cx, |ws, _| ws.immersion.top),
        "the top band reveals"
    );
    keys(cx, "a");
    assert!(
        !view.read_with(cx, |ws, _| ws.immersion.top),
        "a plain key conceals"
    );
    view.update_in(cx, |ws, window, cx| {
        ws.enter_fill(FillPlace::Left, window, cx)
    });
    assert_eq!(
        state(cx),
        (false, false),
        "filling a panel ends immersive writing"
    );
}

/// The caret's paragraph is the only clear one while the author writes; with
/// the keyboard elsewhere the whole page is, and immersive writing goes on.
/// In or out by its shortcut, whoever writes keeps the keyboard.
#[gpui::test]
fn immersive_writing_fades_the_page_only_while_it_is_written_in(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let first = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let page = open_editor(&view, cx, &first);
    let prose = page.read_with(cx, |page, _| page.editor().clone());
    let state = |cx: &mut VisualTestContext| {
        draw(cx);
        let writes = cx.update(|window, cx| {
            gpui::Focusable::focus_handle(prose.read(cx), cx).is_focused(window)
        });
        let fades = prose.read_with(cx, |e, _| e.paragraph_focus());
        (view.read_with(cx, |ws, _| ws.immersive), writes, fades)
    };
    cx.update(|window, cx| {
        let handle = gpui::Focusable::focus_handle(prose.read(cx), cx);
        window.focus(&handle, cx);
    });
    assert_eq!(state(cx), (false, true, false));
    keys(cx, "cmd-shift-enter");
    assert_eq!(state(cx), (true, true, true));
    cx.update(|window, cx| window.blur(cx));
    assert_eq!(
        state(cx),
        (true, false, false),
        "only read: all of it clear"
    );
    cx.update(|window, cx| {
        let handle = gpui::Focusable::focus_handle(prose.read(cx), cx);
        window.focus(&handle, cx);
    });
    assert_eq!(state(cx), (true, true, true));
    keys(cx, "cmd-shift-enter");
    assert_eq!(state(cx), (false, true, false));
}

/// Opening a v3 book onto an entry page while M24's sea wait covers `stage::mid`
/// still mounts all template modules immediately and settles without waiting
/// for the 2-second `OPENING_LIMIT` fallback.
#[gpui::test]
fn sea_opening_wait_prepares_v3_entry_modules_without_stalling(cx: &mut TestAppContext) {
    use dr_shell::pages::{self, SeaHold};
    use std::cell::RefCell;
    use std::rc::Rc;
    let (_dir, lib) = slow_clock();
    let book = lib.call(&Actor::User, "book.list", json!({})).unwrap()["output"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    lib.call(
        &Actor::User,
        "entry_template.put_module",
        json!({
            "book": book,
            "template": "tpl-chapter",
            "module": {
                "id": "archive-second-body",
                "kind": "prose",
                "name": "Archive second body",
            },
        }),
    )
    .unwrap();
    let chapter = lib
        .call(
            &Actor::User,
            "entry.list",
            json!({ "book": book, "all": true }),
        )
        .unwrap()["output"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["template"] == "tpl-chapter")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    cx.executor().allow_parking();
    let held: Rc<RefCell<Vec<SeaHold>>> = Rc::default();
    let mut settings = SettingsFile::in_memory();
    settings
        .set(dr_shell::workspace::FIRST_RUN_DONE, Value::from(true), None)
        .ok();
    cx.update(|cx| {
        dr_shell::init(
            info(),
            Services {
                deep_links: None,
                crash_reports: None,
                library: Some(lib),
                library_failure: None,
                book: None,
            },
            settings,
            cx,
        );
        dr_view_page::init(cx);
        pages::set_shelf(cx, |_, _, cx| pages::ShelfPage {
            view: cx.new(|_| Blank).into(),
            bell: None,
        });
        let holds = held.clone();
        pages::set_backdrop(
            cx,
            pages::Backdrop {
                draw: Rc::new(|_, _| gpui::IntoElement::into_any_element(gpui::div())),
                hold: Rc::new(move |kind, _, _| {
                    holds.borrow_mut().push(kind);
                    Box::new(Held(kind, holds.clone()))
                }),
                ebbing: Rc::new(|_, _| false),
                on_sea: Rc::new(|_, el| el),
            },
        );
    });
    let (view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    draw(cx);
    let target = Target::from_key(&format!("entry:{chapter}/mod-prose")).unwrap();
    // The wait's own time stands still: however slow the machine, what lets
    // go of it is the page.
    dr_ui::anim::freeze(Some(dr_ui::anim::now()));
    let started = Instant::now();
    view.update_in(cx, |ws, window, cx| {
        ws.open_book(&book, window, cx);
        ws.open(target.clone(), Open::KEEP, cx);
    });
    assert!(held.borrow().contains(&SeaHold::Loading));
    while !held.borrow().is_empty() {
        draw(cx);
        cx.run_until_parked();
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the page never let go of the wait: {:?}",
            held.borrow()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    dr_ui::anim::freeze(None);
    draw(cx);
    let owner = view.entity_id();
    let (status, sections) = view.read_with(cx, |ws, cx| {
        let key = target.key();
        let page = ws.editors.get(&key).expect("entry page mounted");
        let status = ws.page_status(owner, &key, page, cx);
        let sections: Vec<(String, bool)> = page
            .v3
            .as_ref()
            .unwrap()
            .read(cx)
            .sections
            .iter()
            .map(|s| (s.id.clone(), s.registered))
            .collect();
        (status, sections)
    });
    assert_eq!(status, (true, false, false));
    assert!(
        sections.contains(&("mod-prose".to_owned(), true)),
        "{sections:?}"
    );
    assert!(
        sections.contains(&("archive-second-body".to_owned(), true)),
        "{sections:?}"
    );
}

/// An entry with a long body: `(entry, module)`, the module after the body
/// (`after_body`) or a chapter's body itself, the body given `paragraphs`
/// paragraphs.
fn long_body_entry(
    lib: &Library,
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    after_body: bool,
    paragraphs: usize,
) -> (String, String) {
    let (book, entry, module) = view.read_with(cx, |ws, _| {
        let v3 = ws.book.v3().unwrap();
        v3.entries
            .iter()
            .find_map(|e| {
                let modules = &v3.template_of(&e.id)?.modules;
                let body = modules.iter().position(|m| m.id == "mod-prose")?;
                let module = if after_body {
                    modules.get(body + 1)?.id.clone()
                } else if e.template.as_deref() == Some("tpl-chapter") {
                    "mod-prose".to_owned()
                } else {
                    return None;
                };
                Some((ws.book_id.clone(), e.id.clone(), module))
            })
            .expect("an entry with a body")
    });
    let text = "钟表铺的门推开时，铜铃在头顶响了一声，柜台后面的老人没有抬头，只是把放大镜往眼前又推近了一点。";
    let paragraphs: Vec<Value> = (0..paragraphs)
        .map(|i| json!({ "text": format!("第{i}段。{text}") }))
        .collect();
    out(
        lib,
        "module.set_prose",
        json!({ "book": book, "owner": entry, "module": "mod-prose", "paragraphs": paragraphs }),
    );
    (entry, module)
}

/// Draws until the entry page of `target` has its body editor and has drawn
/// it a few times since.
fn settle_entry_page(view: &Entity<Workspace>, cx: &mut VisualTestContext, target: &Target) {
    let owner = view.entity_id();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        draw(cx);
        cx.run_until_parked();
        let ready = view.read_with(cx, |ws, cx| {
            let key = target.key();
            ws.editors
                .get(&key)
                .is_some_and(|page| ws.page_status(owner, &key, page, cx).0)
        });
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "the entry page did not settle");
        std::thread::sleep(Duration::from_millis(2));
    }
    for _ in 0..8 {
        draw(cx);
        cx.run_until_parked();
    }
}

/// An entry page opened at a module (`entry:<id>/<module>`) shows that
/// module, and keeps showing it while the body above it loads and grows to
/// its text's height; a body is as tall as its text, the page scrolling it
/// (not a box of its own; gpui-prose's `render::flow_tests` check that only
/// what the window shows of it is laid out). Scrolling the page lets the
/// module go.
#[gpui::test]
fn an_entry_page_opened_at_a_module_keeps_it_in_view_while_the_body_grows(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let writer = lib.clone();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (entry, module) = long_body_entry(&writer, &view, cx, true, 160);
    wait_for(&view, cx, |ws| ws.book.v3().is_some());
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(800.)));
    let target = Target::from_key(&format!("entry:{entry}/{module}")).unwrap();
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    settle_entry_page(&view, cx, &target);
    let body = cx
        .debug_bounds(Box::leak(
            format!("v3-body-{entry}-mod-prose").into_boxed_str(),
        ))
        .expect("the body");
    assert!(
        body.size.height > gpui::px(4000.),
        "the body is as tall as its text: {body:?}"
    );
    let section = cx
        .debug_bounds(Box::leak(format!("v3-section-{module}").into_boxed_str()))
        .expect("the module");
    assert!(
        section.top() >= gpui::px(0.) && section.top() < gpui::px(800.),
        "{module} is in view: {section:?} (body {body:?})"
    );
    let pinned = |cx: &mut VisualTestContext| {
        view.read_with(cx, |ws, cx| {
            ws.editors
                .get(&target.key())
                .and_then(|p| p.v3.as_ref())
                .and_then(|p| p.read(cx).pinned().map(str::to_owned))
        })
    };
    assert_eq!(pinned(cx).as_deref(), Some(module.as_str()));
    // The author scrolls: the page is theirs.
    cx.simulate_event(gpui::ScrollEvent {
        position: gpui::point(gpui::px(600.), gpui::px(400.)),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-200.))),
        ..Default::default()
    });
    draw(cx);
    assert_eq!(pinned(cx), None);
}

/// An entry page opened at a chapter's body keeps the page head above it
/// when the body starts on screen: the page does not scroll the head away to
/// put the (long) body's top at the window's top.
#[gpui::test]
fn an_entry_page_opened_at_its_body_keeps_its_head(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let writer = lib.clone();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (entry, _) = long_body_entry(&writer, &view, cx, false, 160);
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(800.)));
    let target = Target::from_key(&format!("entry:{entry}/mod-prose")).unwrap();
    view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx));
    settle_entry_page(&view, cx, &target);
    let body = cx
        .debug_bounds(Box::leak(
            format!("v3-body-{entry}-mod-prose").into_boxed_str(),
        ))
        .expect("the body");
    let section = cx
        .debug_bounds("v3-section-mod-prose")
        .expect("the body's section");
    assert!(
        body.size.height > gpui::px(4000.),
        "the body is as tall as its text: {body:?}"
    );
    // The page head shows, and the body's section starts under it.
    let head = cx.debug_bounds("v3-entry-head").expect("the page head");
    assert!(head.top() >= gpui::px(0.), "{head:?}");
    assert!(
        head.bottom() <= section.top() && section.top() < gpui::px(400.),
        "head {head:?}, body section {section:?}"
    );
}

/// The section an entry page holds in view and ⌘Z do not get in each other's
/// way. With the caret in the body of a page opened at it, ⌘Z still undoes
/// only the typing, the book's latest command untouched. With the keyboard
/// on a page held at another module but outside any prose, ⌘Z undoes the
/// book's latest command, and the page lets go of the section as it does
/// for any key the author presses in it.
#[gpui::test]
fn a_page_holding_a_section_in_view_and_cmd_z_leave_each_other_alone(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let writer = lib.clone();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (entry, module) = long_body_entry(&writer, &view, cx, true, 160);
    wait_for(&view, cx, |ws| ws.book.v3().is_some());
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(800.)));
    let book = view.read_with(cx, |ws, _| ws.book_id.clone());
    let title = || {
        out(&writer, "entry.get", json!({"book": book, "id": entry}))["title"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let original = title();
    // The book's latest command of the author's: a rename.
    out(
        &writer,
        "entry.update",
        json!({"book": book, "id": entry, "title": "改过的名字"}),
    );
    wait_for(&view, cx, |ws| {
        ws.book.v3().unwrap().entry(&entry).unwrap().title == "改过的名字"
    });
    let pinned = |cx: &mut VisualTestContext, target: &Target| {
        view.read_with(cx, |ws, cx| {
            ws.editors
                .get(&target.key())
                .and_then(|p| p.v3.as_ref())
                .and_then(|p| p.read(cx).pinned().map(str::to_owned))
        })
    };

    // Opened at its body: the body is held in view and has the keyboard.
    let body = Target::from_key(&format!("entry:{entry}/mod-prose")).unwrap();
    view.update(cx, |ws, cx| ws.open(body.clone(), Open::KEEP, cx));
    settle_entry_page(&view, cx, &body);
    assert_eq!(pinned(cx, &body).as_deref(), Some("mod-prose"));
    let doc = format!("body:{entry}/mod-prose");
    let before = stored(&writer, &doc);
    cx.update(|window, cx| assert!(!view.read(cx).structure_has_keyboard(window, cx)));
    type_text(cx, "钟");
    assert_eq!(stored(&writer, &doc)[0], format!("钟{}", before[0]));
    keys(cx, "cmd-z");
    cx.run_until_parked();
    assert_eq!(stored(&writer, &doc), before, "⌘Z undid the typing");
    assert_eq!(title(), "改过的名字", "and left the book's command alone");

    // Opened at another module (the same page: one entry is one tab, the
    // module is where it scrolls), the keyboard on the page itself: ⌘Z
    // undoes the rename and the page lets go of the module.
    let other = Target::from_key(&format!("entry:{entry}/{module}")).unwrap();
    view.update(cx, |ws, cx| ws.open(other.clone(), Open::KEEP, cx));
    settle_entry_page(&view, cx, &body);
    view.read_with(cx, |ws, _| assert_eq!(ws.nav.tabs().len(), 1));
    assert_eq!(pinned(cx, &body).as_deref(), Some(module.as_str()));
    cx.update(|window, cx| {
        let page = view.read(cx).editors[&body.key()].v3.clone().unwrap();
        let handle = page.read(cx).focus.clone();
        handle.focus(window, cx);
    });
    draw(cx);
    cx.update(|window, cx| assert!(view.read(cx).structure_has_keyboard(window, cx)));
    assert_eq!(
        pinned(cx, &body).as_deref(),
        Some(module.as_str()),
        "taking the keyboard is not taking the page"
    );
    keys(cx, "cmd-z");
    wait_for(&view, cx, |ws| {
        ws.book.v3().unwrap().entry(&entry).unwrap().title == original
    });
    draw(cx);
    assert_eq!(pinned(cx, &body), None, "⌘Z let go of the module");
}

/// SAF-052: a snapshot was restored and the entry written in again. ⌘Z does
/// not take the restore back from under what was written: it says why, not
/// that saving failed, and the next one takes back the step before.
#[gpui::test]
fn undo_goes_on_past_a_restore_that_was_written_over(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib.clone()));
    cx.update(|_, cx| dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (book, first) = view.read_with(cx, |ws, _| (ws.book_id.clone(), chapter_of(ws, 0)));
    let Target::Entry { id, .. } = &first else {
        unreachable!()
    };
    let chapter = id.to_string();
    let title = |ws: &Workspace| {
        let v = ws.book.v3().unwrap();
        v.entry(&chapter).unwrap().title.clone()
    };
    let was = view.read_with(cx, |ws, _| title(ws));
    out(
        &lib,
        "entry.update",
        json!({"book": book, "id": chapter, "title": "新名字"}),
    );
    let point = out(
        &lib,
        "entry_snapshot.create",
        json!({"book": book, "entry": chapter}),
    )["id"]
        .clone();
    let expected = out(
        &lib,
        "entry_snapshot.preview",
        json!({"book": book, "entry": chapter, "point": point}),
    )["expected"]
        .clone();
    out(
        &lib,
        "entry_snapshot.restore",
        json!({"book": book, "entry": chapter, "point": point, "expected": expected}),
    );
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    open_editor(&view, cx, &first);
    type_text(cx, "钟");
    let doc = format!("body:{chapter}/mod-prose");
    let typed = stored(&lib, &doc);
    wait_for(&view, cx, |ws| title(ws) == "新名字");

    cx.update(|window, cx| {
        let handle = view.read(cx).focus_handle().clone();
        handle.focus(window, cx);
    });
    draw(cx);
    keys(cx, "cmd-z");
    wait_for(&view, cx, |ws| ws.toast.is_some());
    view.read_with(cx, |ws, _| {
        assert_eq!(
            ws.toast.as_ref().unwrap().text.as_ref(),
            "恢复快照以后这里又改过，撤不了这一步。再撤一次，会撤更早的一步。"
        );
        assert_eq!(title(ws), "新名字");
    });
    keys(cx, "cmd-z");
    wait_for(&view, cx, |ws| title(ws) == was);
    assert_eq!(stored(&lib, &doc), typed, "what was written stays");
}

/// Author 2026-11-13: the book's structure undoes from the window. With the
/// caret in the prose, ⌘Z stays the editor's and undoes only its typing; in
/// the find bar's field and in a dialog it undoes nothing of the book's.
/// The notice after turning a 层级 off undoes that one step (the switch and
/// every entry that moved come back together) and then offers 「重做」.
/// Outside the prose, ⌘Z / ⇧⌘Z undo and redo the author's latest command in
/// this book, and never an Agent's.
#[gpui::test]
fn the_books_structure_undoes_from_the_notice_and_outside_the_prose(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib.clone()));
    cx.update(|_, cx| dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (book, first) = view.read_with(cx, |ws, _| (ws.book_id.clone(), chapter_of(ws, 0)));
    let Target::Entry {
        id,
        module: Some(_),
    } = &first
    else {
        unreachable!()
    };
    let chapter = id.to_string();
    let title = view.read_with(cx, |ws, _| {
        ws.book.v3().unwrap().entry(&chapter).unwrap().title.clone()
    });
    let doc = format!("body:{chapter}/mod-prose");
    // Its switch on and two entries living under it: the author's commands.
    out(
        &lib,
        "entry.set_level",
        json!({"book": book, "id": chapter, "level": true}),
    );
    let below: Vec<String> = ["甲", "乙"]
        .into_iter()
        .map(|t| {
            out(
                &lib,
                "entry.create",
                json!({"book": book, "parent": chapter, "template": "tpl-chapter", "title": t}),
            )["id"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    let children = |ws: &Workspace| -> Option<Vec<String>> {
        Some(ws.book.v3()?.levels.get(&chapter)?.children.clone())
    };
    wait_for(&view, cx, |ws| children(ws) == Some(below.clone()));
    let top = |lib: &Library| {
        let row = lib.journal(Some("user"), 1).unwrap().remove(0);
        (row.seq, row.state)
    };

    // Typing in the chapter: the editor's own step, not the book's.
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &first);
    let original = stored(&lib, &doc);
    type_text(cx, "钟");
    assert_eq!(stored(&lib, &doc)[0], format!("钟{}", original[0]));
    let typed = stored(&lib, &doc);

    // The find bar's field keeps ⌘Z: nothing of the book's is undone.
    let journal = top(&lib);
    keys(cx, "cmd-f");
    draw(cx);
    cx.run_until_parked();
    assert!(view.read_with(cx, |ws, _| ws.find.is_some()));
    cx.update(|window, cx| {
        let in_field = window
            .context_stack()
            .iter()
            .any(|c| c.contains(dr_ui::input::field::KEY_CONTEXT));
        assert!(in_field, "the find bar's field has the keyboard");
        assert!(!view.read(cx).structure_has_keyboard(window, cx));
    });
    keys(cx, "cmd-z");
    cx.run_until_parked();
    assert_eq!(top(&lib), journal, "⌘Z in a text field undid no command");
    assert_eq!(stored(&lib, &doc), typed);
    keys(cx, "escape");
    draw(cx);
    cx.run_until_parked();

    // Turning the switch off asks (two entries live under it); ⌘Z in the
    // dialog undoes nothing of the book's.
    let host = view.read_with(cx, |ws, _| dr_shell::pages::PageViewHost {
        workspace: view.downgrade(),
        library: lib.clone(),
        book_id: ws.book_id.clone(),
        book: ws.book.clone(),
    });
    let entry = chapter.clone();
    cx.update(|window, cx| dr_shell::v3::page::toggle_level(host, entry, window, cx));
    wait_for(&view, cx, |ws| ws.dialog.is_some());
    draw(cx);
    keys(cx, "cmd-z");
    cx.run_until_parked();
    assert_eq!(top(&lib), journal, "⌘Z in a dialog undid no command");
    let dialog = view.read_with(cx, |ws, _| {
        ws.dialog
            .clone()
            .unwrap()
            .downcast::<dr_shell::v3::page::TurnOffLevelDialog>()
            .unwrap()
    });
    dialog.update_in(cx, |d, window, cx| d.confirm(window, cx));
    wait_for(&view, cx, |ws| {
        children(ws).is_none() && ws.toast.as_ref().is_some_and(|t| t.offer.is_some())
    });
    view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        for id in &below {
            assert!(
                v.entry(id).is_none(),
                "resident children are trashed in place"
            );
        }
        assert_eq!(
            ws.toast.as_ref().unwrap().text.as_ref(),
            format!("关闭层级 · {title}")
        );
    });

    // The caret is back in the prose: ⌘Z takes back what the dialog did,
    // the latest, and then the typing before it.
    draw(cx);
    cx.update(|window, cx| {
        let prose = editor.read(cx).editor().focus_handle(cx);
        assert_eq!(
            window.focused(cx),
            Some(prose),
            "the editor has the keyboard"
        );
    });
    let typed = stored(&lib, &doc);
    assert_ne!(typed, original);
    let offers = |ws: &Workspace, redo: bool| {
        let offer = ws.toast.as_ref().and_then(|t| t.offer.as_ref());
        offer.is_some_and(|o| o.redo == redo)
    };
    keys(cx, "cmd-z");
    wait_for(&view, cx, |ws| {
        children(ws) == Some(below.clone()) && offers(ws, true)
    });
    assert_eq!(stored(&lib, &doc), typed, "the words stay");
    keys(cx, "cmd-z");
    cx.run_until_parked();
    assert_eq!(stored(&lib, &doc), original, "the editor undid its typing");
    assert_eq!(
        out(&lib, "entry.get", json!({"book": book, "id": chapter}))["level"],
        true,
        "the switch stays on"
    );
    view.update(cx, |ws, cx| ws.press_toast_offer(cx));
    wait_for(&view, cx, |ws| children(ws).is_none() && offers(ws, false));

    // The notice's 「撤销」: the switch and both entries back in one step.
    let off = top(&lib);
    view.update(cx, |ws, cx| ws.press_toast_offer(cx));
    wait_for(&view, cx, |ws| {
        children(ws) == Some(below.clone())
            && ws
                .toast
                .as_ref()
                .and_then(|t| t.offer.as_ref())
                .is_some_and(|o| o.redo)
    });
    assert_eq!(top(&lib).0, off.0);

    // Outside the prose (the workspace has the keyboard): ⇧⌘Z redoes it,
    // ⌘Z undoes it again; each notice says what.
    cx.update(|window, cx| {
        let handle = view.read(cx).focus_handle().clone();
        handle.focus(window, cx);
    });
    draw(cx);
    cx.update(|window, cx| assert!(view.read(cx).structure_has_keyboard(window, cx)));
    keys(cx, "cmd-shift-z");
    wait_for(&view, cx, |ws| {
        children(ws).is_none()
            && ws
                .toast
                .as_ref()
                .and_then(|t| t.offer.as_ref())
                .is_some_and(|o| !o.redo)
    });
    view.read_with(cx, |ws, _| {
        assert_eq!(
            ws.toast.as_ref().unwrap().text.as_ref(),
            format!("层级 · {title}")
        );
    });
    keys(cx, "cmd-z");
    wait_for(&view, cx, |ws| children(ws) == Some(below.clone()));
    assert_eq!(stored(&lib, &doc), original, "no prose was touched");

    // An Agent's write is not the author's to undo: ⌘Z takes back the
    // author's previous command (the second entry's creation) instead.
    lib.call(
        &Actor::agent("s", 1, "c"),
        "entry.update",
        json!({"book": book, "id": below[0], "title": "帮手改的"}),
    )
    .unwrap();
    wait_for(&view, cx, |ws| {
        ws.book.v3().unwrap().entry(&below[0]).unwrap().title == "帮手改的"
    });
    cx.update(|window, cx| assert!(view.read(cx).structure_has_keyboard(window, cx)));
    keys(cx, "cmd-z");
    wait_for(&view, cx, |ws| children(ws) == Some(vec![below[0].clone()]));
    view.read_with(cx, |ws, _| {
        assert_eq!(
            ws.book.v3().unwrap().entry(&below[0]).unwrap().title,
            "帮手改的"
        );
    });

    // A move of the author's, wherever it was made from (here the command a
    // drag commits): the notice names it and its 「撤销」 puts it back.
    out(
        &lib,
        "entry.move",
        json!({"book": book, "id": below[0], "parent": null}),
    );
    wait_for(&view, cx, |ws| {
        children(ws) == Some(vec![])
            && ws.toast.as_ref().is_some_and(|t| {
                t.offer.as_ref().is_some_and(|o| !o.redo) && t.text.as_ref() == "移动 · 帮手改的"
            })
    });
    view.update(cx, |ws, cx| ws.press_toast_offer(cx));
    wait_for(&view, cx, |ws| children(ws) == Some(vec![below[0].clone()]));

    // So does one put in Recently Deleted, whichever card or list it was
    // done from (EDT-033: from a name in the text nothing was said, and ⌘Z
    // there is the text's).
    out(&lib, "entry.trash", json!({"book": book, "id": below[0]}));
    wait_for(&view, cx, |ws| {
        children(ws) == Some(vec![])
            && ws.toast.as_ref().is_some_and(|t| {
                t.offer.as_ref().is_some_and(|o| !o.redo)
                    && t.text.as_ref() == "放进最近删除 · 帮手改的"
            })
    });
    view.update(cx, |ws, cx| ws.press_toast_offer(cx));
    wait_for(&view, cx, |ws| children(ws) == Some(vec![below[0].clone()]));
}

/// 2026-12-06, the author: 「现在entry 编辑器里面的右下三点按钮怎么只有一个操
/// 作？删除都不行了？」 An entry page's ⋯ (the paper's corner) lists what the
/// entry's hover card does, each once, 「打开」 aside (this is its page),
/// with 「写批注」 first and 「放进最近删除」 last, as the 0.1 client's ⋯ and
/// hover cards read one list. Its 「放进最近删除」 puts the entry there.
/// Before, it held 「写批注」 alone (since a273a8957, 2026-11-15).
#[gpui::test]
fn an_entry_pages_more_menu_lists_what_its_hover_card_does(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (book, target) = view.read_with(cx, |ws, _| (ws.book_id.clone(), chapter_of(ws, 1)));
    let Target::Entry { id, .. } = &target else {
        unreachable!()
    };
    let id = id.to_string();
    let host = |cx: &mut VisualTestContext| {
        view.read_with(cx, |w, _| dr_shell::pages::PageMenuHost {
            workspace: view.downgrade(),
            library: w.library.clone(),
            book_id: w.book_id.clone(),
            book: w.book.clone(),
        })
    };
    let host = host(cx);
    let (menu, card) = cx.update(|_, cx| {
        let menu: Vec<(String, bool)> =
            dr_shell::workspace::page_actions::page_actions(&view, &host, &target, cx)
                .into_iter()
                .flat_map(|s| s.items)
                .map(|i| (i.id.to_string(), i.danger))
                .collect();
        let card: Vec<String> = dr_shell::v3::card::rows(&target, &host, &Default::default(), cx)
            .into_iter()
            .filter(|r| r.run.is_some())
            .map(|r| r.id.to_string())
            .collect();
        (menu, card)
    });
    let ids: Vec<&str> = menu.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids.first(), Some(&"page-write-comment"), "{ids:?}");
    assert_eq!(ids.last(), Some(&dr_shell::v3::card::TRASH), "{ids:?}");
    assert!(
        menu.iter().filter(|(_, danger)| *danger).count() == 1 && menu.last().unwrap().1,
        "what deletes is last: {menu:?}"
    );
    for row in &card {
        // The card's 「打开」 (`dr_shell::v3::card::OPEN`).
        if row == "entry-open" {
            assert!(!ids.contains(&row.as_str()), "no 「打开」 on its own page");
        } else if !row.contains("comment") {
            assert!(ids.contains(&row.as_str()), "{row} on the ⋯: {ids:?}");
        }
    }
    // 「新建」「换模板」「归属到」 come with the left column's pickers
    // (dr-view-elements), not drawn here; `entry-edit-template` is hidden by
    // default in v1 (2026-12-09) while `entry-snapshot-history` stays.
    assert!(
        !ids.contains(&"entry-edit-template"),
        "entry-edit-template hidden by default: {ids:?}"
    );
    assert!(
        ids.contains(&"entry-snapshot-history"),
        "entry-snapshot-history: {ids:?}"
    );
    let mut once = ids.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), ids.len(), "each once: {ids:?}");

    // 「放进最近删除」 from the ⋯.
    let trash = cx.update(|_, cx| {
        dr_shell::workspace::page_actions::page_actions(&view, &host, &target, cx)
            .into_iter()
            .flat_map(|s| s.items)
            .find(|i| i.id.as_ref() == dr_shell::v3::card::TRASH)
            .unwrap()
            .run
    });
    cx.update(|window, cx| trash(window, cx));
    wait_for(&view, cx, |ws| {
        ws.book_id == book && ws.book.v3().is_some_and(|v| v.entry(&id).is_none())
    });
}

/// EDT-031: the switch on a name's card in the prose is held to the book as
/// it is, not as it was when the page opened: it turned off once and never
/// back on.
#[gpui::test]
fn the_name_cards_automatic_link_turns_off_and_on_again(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let first = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &first);
    let assist = editor.read_with(cx, |e, _| e.assist().clone());
    let entry = view.read_with(cx, |ws, _| {
        let v3 = ws.book.v3().unwrap();
        let named = v3.entries.iter().find(|e| e.auto_link).unwrap();
        named.id.clone()
    });
    for on in [false, true, false, true] {
        assist.update(cx, |_, cx| {
            cx.emit(dr_editor::assist::AssistEvent::AutoLink {
                entry: entry.clone(),
                on,
            })
        });
        wait_for(&view, cx, |ws| {
            ws.book.v3().unwrap().entry(&entry).unwrap().auto_link == on
        });
    }
    // TRL-049: a relation placed in the prose that could not be stored is
    // said at the bottom of the window.
    assert!(view.read_with(cx, |ws, _| ws.toast.is_none()));
    assist.update(cx, |_, cx| {
        cx.emit(dr_editor::assist::AssistEvent::RelationNotPlaced)
    });
    let said = cx.update(|_, cx| dr_shell::t(cx, dr_i18n::keys::common::SAVE_FAILED));
    wait_for(&view, cx, |ws| {
        ws.toast.as_ref().is_some_and(|t| t.text == said)
    });
}

/// EDT-035: more results than fit keep their height and scroll. X-edt-3:
/// ⌥⌘F with nothing to look for yet asks for that first.
#[gpui::test]
fn find_keeps_its_rows_whole_and_asks_for_the_word_first(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let first = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &first);
    view.update_in(cx, |ws, window, cx| ws.open_replace(window, cx));
    draw(cx);
    let bar = view.read_with(cx, |ws, _| ws.find.clone().unwrap());
    cx.simulate_input("的");
    cx.run_until_parked();
    assert_eq!(bar.read_with(cx, |b, cx| b.replacement(cx)), "");
    assert!(
        bar.read_with(cx, |b, _| b.status().total) > 0,
        "it looks for it"
    );
    view.update_in(cx, |ws, window, cx| ws.open_replace(window, cx));
    draw(cx);
    cx.simulate_input("地");
    assert_eq!(bar.read_with(cx, |b, cx| b.replacement(cx)), "地");

    // A chapter with forty places.
    let prose = editor.read_with(cx, |e, _| e.editor().clone());
    prose.update_in(cx, |p, window, cx| {
        let end = p.book().chapters[0].doc.max_cursor();
        p.select(0, end..end, window, cx);
        p.paste_text(&"\n渔火一点".repeat(40), window, cx);
    });
    bar.update_in(cx, |b, window, cx| {
        b.results_open = true;
        b.set_query("渔火", window, cx);
    });
    draw(cx);
    draw(cx);
    let line = cx.update(|window, cx| gpui::px(dr_ui::Theme::of(window, cx).scale.line_caption));
    let rows: Vec<_> = (0..40)
        .map(|i| {
            let selector: &'static str = Box::leak(format!("find-hit-{i}").into_boxed_str());
            cx.debug_bounds(selector).unwrap().size.height
        })
        .collect();
    assert!(rows.iter().all(|h| *h == rows[0] && *h >= line), "{rows:?}");
}

/// Find does not go into a table's cells, nor does replacing reach them:
/// the bar says how many are there (EDT-037).
#[gpui::test]
fn find_says_what_is_left_in_the_tables(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let first = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &first);
    let prose = editor.read_with(cx, |e, _| e.editor().clone());
    prose.update_in(cx, |p, window, cx| {
        p.select(0, 0..0, window, cx);
        p.paste_text("渔火在外面\n\n", window, cx);
        p.select(0, 6..6, window, cx);
    });
    assert!(editor.update_in(cx, |e, window, cx| e.insert_table(window, cx)));
    draw(cx);
    let table = editor.read_with(cx, |e, _| e.note_embeds().unwrap().tables()[0].clone());
    table.update_in(cx, |t, window, cx| {
        let row = ["渔火在格里", "渔火、渔火"].map(str::to_owned);
        t.paste_grid(0, 0, vec![row.to_vec()], window, cx)
    });
    cx.run_until_parked();
    view.update_in(cx, |ws, window, cx| ws.open_replace(window, cx));
    draw(cx);
    let bar = view.read_with(cx, |ws, _| ws.find.clone().unwrap());
    let said = |cx: &mut VisualTestContext| {
        draw(cx);
        cx.debug_bounds("find-in-tables").is_some()
    };
    bar.update_in(cx, |b, window, cx| b.set_query("渔火", window, cx));
    assert!(said(cx));
    assert_eq!(prose.read_with(cx, |p, _| p.find_in_embeds()), 3);
    bar.update_in(cx, |b, window, cx| {
        b.set_replacement("小灯", cx);
        assert_eq!(b.replace_all(window, cx), 1);
    });
    assert!(said(cx), "still there, and said so");
    // Changed by hand, one cell after another.
    let cells: Vec<_> = (0..2)
        .map(|col| table.read_with(cx, |t, _| t.cell_editor(0, col).unwrap().clone()))
        .collect();
    for (cell, left) in cells.iter().zip([2, 0]) {
        cell.update_in(cx, |c, window, cx| {
            let end = c.book().chapters[0].doc.max_cursor();
            c.select(0, 0..end, window, cx);
            c.paste_text("小灯", window, cx);
        });
        cx.run_until_parked();
        assert_eq!(prose.read_with(cx, |p, _| p.find_in_embeds()), left);
        assert_eq!(said(cx), left > 0);
    }
    bar.update_in(cx, |b, window, cx| b.set_query("小灯", window, cx));
    assert!(said(cx));
}

/// A second book in `lib`, with one chapter.
fn second_book(lib: &Library) -> String {
    let made = out(lib, "project.create", json!({"name":"另一本"}));
    made["id"].as_str().unwrap().to_owned()
}

fn caret(editor: &Entity<ChapterEditor>, cx: &VisualTestContext) -> std::ops::Range<usize> {
    editor.read_with(cx, |e, cx| e.editor().read(cx).selection().range())
}

fn select(editor: &Entity<ChapterEditor>, at: std::ops::Range<usize>, cx: &mut VisualTestContext) {
    let prose = editor.read_with(cx, |e, _| e.editor().clone());
    prose.update_in(cx, |prose, window, cx| prose.select(0, at, window, cx));
    cx.run_until_parked();
    draw(cx);
}

/// WIN-027: to another book and back, the page is where it was left and
/// typing goes on where the caret was, not before the chapter's first word.
#[gpui::test]
fn a_book_come_back_to_has_its_caret_where_it_was(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let other = second_book(&lib);
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib.clone()));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let home = out(&lib, "book.list", json!({}))
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["id"].as_str().unwrap().to_owned())
        .find(|id| *id != other)
        .unwrap();
    view.update_in(cx, |ws, window, cx| ws.open_book(&home, window, cx));
    wait_for(&view, cx, |ws| ws.book_id == home && !ws.book.is_empty());
    let chapter = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    view.update(cx, |ws, cx| ws.open(chapter.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &chapter);
    let end = editor.read_with(cx, |e, cx| {
        e.editor().read(cx).book().chapters[0].doc.max_cursor()
    });
    let at = end - 5;
    select(&editor, at..at, cx);
    let place = |editor: &Entity<ChapterEditor>, cx: &VisualTestContext| {
        editor.read_with(cx, |e, cx| e.editor().read(cx).place())
    };
    let was = place(&editor, cx).unwrap();
    drop(editor);

    let visit = |view: &Entity<Workspace>, book: &str, cx: &mut VisualTestContext| {
        view.update_in(cx, |ws, window, cx| ws.open_book(book, window, cx));
        wait_for(view, cx, |ws| ws.book_id == book && !ws.book.is_empty());
        draw(cx);
    };
    visit(&view, &other, cx);
    visit(&view, &home, cx);
    let editor = open_editor(&view, cx, &chapter);
    assert_eq!(caret(&editor, cx), at..at);
    for _ in 0..4 {
        draw(cx);
        cx.run_until_parked();
    }
    let now = place(&editor, cx).unwrap();
    assert_eq!(now.0, was.0, "the page is where it was");
    assert!((now.1 - was.1).abs() < 2.0, "{now:?} for {was:?}");

    // By way of the bookshelf, too.
    drop(editor);
    view.update_in(cx, |ws, window, cx| {
        dr_shell::pages::set_shelf(cx, |_, _, cx| dr_shell::pages::ShelfPage {
            view: cx.new(|_| Blank).into(),
            bell: None,
        });
        assert!(ws.show_shelf(window, cx));
    });
    draw(cx);
    visit(&view, &home, cx);
    let editor = open_editor(&view, cx, &chapter);
    assert_eq!(caret(&editor, cx), at..at);
}

/// Y-r2c-14: a page left at its head, its text below the view, comes back at
/// its head, not at the caret in the text.
#[gpui::test]
fn a_page_left_above_its_text_comes_back_there(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let other = second_book(&lib);
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let home = view.read_with(cx, |ws, _| ws.book_id.clone());
    let chapter = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    view.update(cx, |ws, cx| ws.open(chapter.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &chapter);
    cx.simulate_resize(size(px(1100.0), px(70.0)));
    let page = |cx: &VisualTestContext| {
        view.read_with(cx, |ws, cx| {
            let page = ws.editors[&chapter.key()].v3.clone().unwrap();
            f32::from(page.read(cx).scroll_handle().offset().y)
        })
    };
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            draw(cx);
            cx.run_until_parked();
        }
    };
    settle(cx);
    // Scrolled up to its head: the page opened at its text.
    view.update(cx, |ws, cx| {
        let page = ws.editors[&chapter.key()].v3.clone().unwrap();
        page.update(cx, |page, cx| {
            page.release_pin(cx);
            page.scroll_handle().set_offset(gpui::Point::default());
            cx.notify();
        });
    });
    settle(cx);
    let was = page(cx);
    let unseen = |editor: &Entity<ChapterEditor>, cx: &VisualTestContext| {
        editor.read_with(cx, |e, cx| e.editor().read(cx).place().is_none())
    };
    assert!(unseen(&editor, cx), "the text is below the view");
    drop(editor);
    for book in [&other, &home] {
        view.update_in(cx, |ws, window, cx| ws.open_book(book, window, cx));
        wait_for(&view, cx, |ws| ws.book_id == *book && !ws.book.is_empty());
        draw(cx);
    }
    let editor = open_editor(&view, cx, &chapter);
    settle(cx);
    assert!(unseen(&editor, cx), "it went to the text");
    assert_eq!(page(cx), was);
}

/// WIN-023: with Settings or the row of projects over the desk its shortcuts
/// do nothing there; X-edt-5: and with the row, the account menu or the
/// notifications open, what is typed is not written behind them.
#[gpui::test]
fn what_lies_over_the_page_keeps_the_keys_from_it(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib.clone()));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (first, second) = view.read_with(cx, |ws, _| (chapter_of(ws, 0), chapter_of(ws, 1)));
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    open_editor(&view, cx, &first);
    view.update(cx, |ws, cx| ws.open(second.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &second);
    let state = |cx: &VisualTestContext| {
        view.read_with(cx, |ws, _| {
            (
                ws.nav.page(),
                ws.nav.tabs().len(),
                ws.bottom.layout.timeline_hidden,
                ws.immersive,
            )
        })
    };
    let before = state(cx);
    let press_all = |over: &str, cx: &mut VisualTestContext| {
        for stroke in [
            "cmd-[",
            "cmd-n",
            "cmd-alt-1",
            "cmd-j",
            "cmd-shift-enter",
            "cmd-alt-left",
            "cmd-w",
        ] {
            keys(cx, stroke);
            cx.run_until_parked();
            assert_eq!(state(cx), before, "{stroke} under {over}");
        }
    };
    view.update_in(cx, |ws, window, cx| ws.open_settings(window, cx));
    draw(cx);
    press_all("Settings", cx);
    view.update_in(cx, |ws, window, cx| ws.dismiss(window, cx));
    open_editor(&view, cx, &second);

    let Target::Entry { id, .. } = &second else {
        unreachable!()
    };
    let doc = format!("body:{id}/mod-prose");
    let text = stored(&lib, &doc);
    let open = |name: &str, on: bool, cx: &mut VisualTestContext| {
        view.update_in(cx, |ws, window, cx| {
            match name {
                "projects" => ws.set_projects_open(on, window, cx),
                "account" => ws.account_open = on,
                _ => ws.notifications_open = on,
            }
            cx.notify();
        });
        draw(cx);
        cx.run_until_parked();
    };
    for name in ["projects", "account", "notifications"] {
        cx.update(|window, cx| {
            let prose = editor.read(cx).editor().clone();
            prose.update(cx, |p, cx| p.select(0, 0..2, window, cx));
        });
        cx.executor().advance_clock(Duration::from_secs(1));
        draw(cx);
        assert!(cx.debug_bounds("dr-editor-bar").is_some(), "no bar");
        open(name, true, cx);
        assert!(
            cx.debug_bounds("dr-editor-bar").is_none(),
            "the selection's bar over {name}"
        );
        if name == "projects" {
            press_all(name, cx);
        }
        type_text(cx, "写到背后");
        keys(cx, "cmd-a");
        keys(cx, "backspace");
        cx.run_until_parked();
        assert_eq!(stored(&lib, &doc), text, "typed behind {name}");
        open(name, false, cx);
        let focused = cx.update(|window, cx| {
            window.focused(cx) == Some(editor.read(cx).editor().focus_handle(cx))
        });
        assert!(focused, "{name} closed and the page has no keyboard");
    }
}

/// Esc takes the notifications before the search they lie over.
#[gpui::test]
fn escape_closes_the_notifications_before_the_search_under_them(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    keys(cx, "cmd-shift-f");
    draw(cx);
    let top = |cx: &mut VisualTestContext| view.read_with(cx, |ws, _| ws.top_layer());
    assert_eq!(top(cx), Some(Layer::Search));
    view.update(cx, |ws, cx| {
        ws.notifications_open = true;
        cx.notify();
    });
    draw(cx);
    cx.run_until_parked();
    keys(cx, "escape");
    draw(cx);
    assert_eq!(top(cx), Some(Layer::Search));
    keys(cx, "escape");
    draw(cx);
    assert_eq!(top(cx), None);
}

/// WIN-032: the edit menu's items reach what has the caret, the prose and a
/// field alike (a click on one is this action, with no key to fall through).
#[gpui::test]
fn the_edit_menu_works_on_what_has_the_caret(cx: &mut TestAppContext) {
    use dr_shell::actions::{Copy, Cut, Paste, SelectAll, Undo};
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib.clone()));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let first = view.read_with(cx, |ws, _| chapter_of(ws, 0));
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &first);
    let end = editor.read_with(cx, |e, cx| {
        e.editor().read(cx).book().chapters[0].doc.max_cursor()
    });
    cx.dispatch_action(SelectAll);
    assert_eq!(caret(&editor, cx), 0..end);
    cx.dispatch_action(Copy);
    let copied = |cx: &mut VisualTestContext| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    };
    assert!(copied(cx).chars().count() > 20);

    keys(cx, "cmd-shift-f");
    draw(cx);
    type_text(cx, "钟声");
    cx.dispatch_action(SelectAll);
    cx.dispatch_action(Cut);
    assert_eq!(copied(cx), "钟声");
    cx.dispatch_action(Undo);
    cx.dispatch_action(SelectAll);
    cx.dispatch_action(Copy);
    assert_eq!(copied(cx), "钟声", "the menu's undo gave the word back");
    cx.dispatch_action(Paste);
    cx.dispatch_action(SelectAll);
    cx.dispatch_action(Cut);
    assert_eq!(copied(cx), "钟声");
}

/// DST-005: another program has the library (a tool that looks into it, a
/// backup). Typing goes on, undo too; after about a second a notice says why
/// nothing is stored, and all of it is once that program lets go.
#[gpui::test]
fn typing_goes_on_while_another_program_has_the_library(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib.clone()));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (book, first) = view.read_with(cx, |ws, _| (ws.book_id.clone(), chapter_of(ws, 0)));
    let Target::Entry { id, .. } = &first else {
        unreachable!()
    };
    let doc = format!("body:{id}/mod-prose");
    view.update(cx, |ws, cx| ws.open(first.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &first);
    let begins = |cx: &mut VisualTestContext, words: &str| {
        let text = editor.read_with(cx, |e, cx| e.plain_text(cx));
        text.starts_with(words)
    };
    let said = |cx: &mut VisualTestContext| {
        view.read_with(cx, |ws, _| {
            ws.toast
                .as_ref()
                .filter(|t| t.shown)
                .map(|t| t.text.clone())
        })
    };
    type_text(cx, "钟");
    let words = cx.update(|_, cx| dr_shell::t(cx, dr_i18n::keys::k4_pages::LIBRARY_IN_USE));

    let other = rusqlite::Connection::open(&lib.library().paths().db).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let since = Instant::now();
    type_text(cx, "停了又走");
    draw(cx);
    keys(cx, "cmd-z");
    keys(cx, "cmd-shift-z");
    let took = since.elapsed();
    assert!(took < Duration::from_secs(4), "typing waited: {took:?}");
    assert!(begins(cx, "钟停了又走"));
    assert!(lib.waits_to_save(&book));
    assert_eq!(said(cx), None, "a short wait is not told");
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    assert_eq!(said(cx).as_ref(), Some(&words));
    // For as long as it takes, and typing goes on.
    for _ in 0..8 {
        cx.executor().advance_clock(Duration::from_millis(1100));
        cx.run_until_parked();
    }
    type_text(cx, "。");
    assert_eq!(said(cx).as_ref(), Some(&words));

    other.execute_batch("ROLLBACK").unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while lib.waits_to_save(&book) {
        assert!(Instant::now() < deadline, "it was not stored");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(begins(cx, "钟停了又走。"));
    assert!(stored(&lib, &doc)[0].starts_with("钟停了又走。"));
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    assert_eq!(said(cx), None, "it goes with what it says");
}

/// WIN-044: a link into another book of this library opens that book first;
/// one into a deleted book says so and leaves the author where they are.
#[gpui::test]
fn a_link_into_another_book_opens_it_and_a_deleted_one_is_told(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let other = second_book(&lib);
    let links = DeepLinks::new(SCHEME);
    let (view, cx) = setup_with(
        cx,
        SettingsFile::in_memory(),
        Some(links.clone()),
        Some(lib.clone()),
    );
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    view.update_in(cx, |ws, window, cx| ws.open_book(&other, window, cx));
    wait_for(&view, cx, |ws| ws.book_id == other && !ws.book.is_empty());
    let home = out(&lib, "book.list", json!({}))
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["id"].as_str().unwrap().to_owned())
        .find(|id| *id != other)
        .unwrap();
    let third = dr_shell::book::Book::load(&lib, &home).unwrap();
    let third = third.v3().unwrap().manuscript[2].entry.clone();
    let link =
        format!("{SCHEME}://open/{home}/entries/id-{third}/modules/id-mod-prose/prose.md#L5");
    links.push_all([link.clone()]);
    let there = Page::Target(Target::Entry {
        id: third.parse().unwrap(),
        module: Some("mod-prose".parse().unwrap()),
    });
    wait_for(&view, cx, |ws| ws.book_id == home && !ws.book.is_empty());
    draw(cx);
    wait_for(&view, cx, |ws| ws.nav.page() == there);

    view.update_in(cx, |ws, window, cx| ws.open_book(&other, window, cx));
    wait_for(&view, cx, |ws| ws.book_id == other && !ws.book.is_empty());
    out(&lib, "book.trash", json!({"book":home}));
    links.push_all([link]);
    cx.run_until_parked();
    let (book, said) = view.read_with(cx, |ws, _| {
        (
            ws.book_id.clone(),
            ws.toast.as_ref().map(|t| t.text.to_string()),
        )
    });
    assert_eq!(book, other);
    assert!(said.is_some(), "nothing was said");
}

/// WIN-047, WIN-032: with the window closed the app is still there; a link
/// opens the window on what it points to, and so does 「设置…」.
#[gpui::test]
fn a_link_and_settings_open_the_window_when_there_is_none(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let links = DeepLinks::new(SCHEME);
    let (book, first) = {
        let book = out(&lib, "book.list", json!({}))[0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let read = dr_shell::book::Book::load(&lib, &book).unwrap();
        (book, read.v3().unwrap().manuscript[1].entry.clone())
    };
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            info(),
            Services {
                deep_links: Some(links.clone()),
                crash_reports: None,
                library: Some(lib),
                library_failure: None,
                book: None,
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_view_page::init(cx);
    });
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
    links.push_all([format!(
        "{SCHEME}://open/{book}/entries/id-{first}/modules/id-mod-prose/prose.md#L1"
    )]);
    let shown = |cx: &mut TestAppContext| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            cx.run_until_parked();
            if let Some(window) = cx.windows().first() {
                return window.downcast::<Workspace>().unwrap();
            }
            assert!(Instant::now() < deadline, "no window opened");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let window = shown(cx);
    let there = Page::Target(Target::Entry {
        id: first.parse().unwrap(),
        module: Some("mod-prose".parse().unwrap()),
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    while window.read_with(cx, |ws, _| ws.nav.page()).unwrap() != there {
        assert!(Instant::now() < deadline, "the link was not followed");
        cx.run_until_parked();
        cx.update_window(*window, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        std::thread::sleep(Duration::from_millis(2));
    }

    // (The test platform goes on calling a closed window the active one.)
    VisualTestContext::from_window(*window, cx).deactivate_window();
    cx.update_window(*window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
    cx.update(|cx| cx.dispatch_action(&dr_shell::actions::OpenSettings));
    let window = shown(cx);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !window.read_with(cx, |ws, _| ws.settings.is_some()).unwrap() {
        assert!(Instant::now() < deadline, "Settings did not open");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// X-jny-2: with the read-through kept in a tab behind, the count was the
/// one before the last keystrokes.
#[gpui::test]
fn the_words_counted_are_those_of_the_page_written_in(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib.clone()));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    let (chapter, whole) = view.read_with(cx, |ws, _| {
        let chapter = chapter_of(ws, 0);
        let id = match &chapter {
            Target::Entry { id, .. } => id.to_string(),
            _ => unreachable!(),
        };
        let parent = ws.book.v3().unwrap().entry(&id).unwrap().parent.clone();
        let parent = parent.expect("in the manuscript");
        (chapter, Target::Book(parent.parse().unwrap()))
    });
    view.update(cx, |ws, cx| ws.open(whole.clone(), Open::KEEP, cx));
    open_page(&view, cx, &whole);
    view.update(cx, |ws, cx| ws.open(chapter.clone(), Open::KEEP, cx));
    let editor = open_editor(&view, cx, &chapter);
    let doc = editor.read_with(cx, |e, _| e.doc_id().to_owned());
    select(&editor, 0..0, cx);
    let live = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            dr_view_stats::LiveWords::read(cx)
                .docs
                .get(&doc)
                .map(|m| m.words)
        })
    };
    let before = live(cx).expect("counted while it is open");
    for n in 1..=3 {
        type_text(cx, "一二三四五六七八九十");
        assert_eq!(live(cx), Some(before + 10 * n));
    }
}

/// X-upd-7: a notice that came while the bookshelf was up said nothing.
#[gpui::test]
fn a_notice_says_so_on_the_bookshelf_too(cx: &mut TestAppContext) {
    let (_dir, lib) = slow_clock();
    let (view, cx) = setup_with(cx, SettingsFile::in_memory(), None, Some(lib));
    wait_for(&view, cx, |ws| !ws.book.is_empty());
    view.update_in(cx, |ws, window, cx| {
        let bell = cx.new(|_| {
            Some(gpui::Bounds {
                origin: gpui::point(gpui::px(200.0), gpui::px(8.0)),
                size: gpui::size(gpui::px(28.0), gpui::px(28.0)),
            })
        });
        dr_shell::pages::set_shelf(cx, move |_, _, cx| dr_shell::pages::ShelfPage {
            view: cx.new(|_| Blank).into(),
            bell: Some(bell.clone()),
        });
        assert!(ws.show_shelf(window, cx));
    });
    draw(cx);
    assert!(cx.debug_bounds("notification-arrival-flash").is_none());
    cx.update(|_, cx| {
        dr_shell::notifications::Notifications::post(
            dr_shell::notifications::Source::Update,
            "上次出了故障",
            cx,
        );
    });
    view.update(cx, |_, cx| cx.notify());
    draw(cx);
    assert!(cx.debug_bounds("notification-arrival-flash").is_some());
}
