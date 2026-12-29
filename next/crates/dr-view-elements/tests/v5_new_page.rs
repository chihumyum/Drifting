//! The 「新建」 page (r1204, the author's whole-window prototype 甲,
//! 「先建后选」, taken with every recommendation): the dock's `+` and ⌘N open
//! it and never go home; 「新建条目」 there makes 「未命名条目」 where the left
//! column's selected Tab is (or where 「住在」 was set), with that level's
//! default template, and opens it kept with its title selected; a row of
//! templates under the title switches the template and folds away, and
//! writing in any module folds it too. 「新建模板」 is the column's.
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace as Shell,
    nav::{Open, Page, Target},
    workspace::{DOCK_NEW, NEW_PAGE},
};
use dr_view_elements::{
    create_page::{CreatePage, LIVES_IN, LIVES_IN_ROW, NEW_ENTRY, NEW_TEMPLATE},
    template_row::ROW,
};
use dr_workspace::{Workspace, commands::v3::types::TabMount};
use gpui::{
    App, Entity, Focusable, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Point,
    TestAppContext, VisualTestContext, px, size,
};

const BODY: &str = "mod-prose";
const UNTITLED: &str = "未命名条目";
/// The torii by the traffic lights (`chrome.rs`).
const TORII: &str = "home";
/// The page being turned away from, while the next one comes in over it.
const TURNING: &str = "page-main-under";

fn seed() -> (tempfile::TempDir, Workspace, String) {
    let dir = tempfile::tempdir().unwrap();
    let store =
        dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev")).unwrap();
    let made = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let id = made.books[0].book_id().to_string();
    made.write_to(&store).unwrap();
    store.close().unwrap();
    let ws = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    (dir, ws, id)
}

/// The tiny seed's entries this file uses, by title.
struct Ids {
    manuscript: String,
    ideas: String,
    chapter: String,
}

fn ids(lib: &Workspace, book: &str) -> Ids {
    let snapshot = dr_shell::book::Book::load(lib, book).unwrap();
    let v = snapshot.v3().unwrap();
    let id = |title: &str| {
        v.entries
            .iter()
            .find(|e| e.title.starts_with(title))
            .unwrap_or_else(|| panic!("no entry {title}"))
            .id
            .clone()
    };
    Ids {
        manuscript: id("书稿"),
        ideas: id("构想"),
        chapter: id("第1章"),
    }
}

/// The shell on `book`. `templates` counts the presses on 「新建模板」 (the
/// template editor's own crate is not in these tests).
fn open<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    book: &str,
    templates: Rc<Cell<usize>>,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: Some(dr_ui::Appearance::Light),
            },
            Services {
                library: Some(lib.clone()),
                book: Some(book.to_owned()),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        dr_view_page::init(cx);
        dr_view_elements::init(cx);
        dr_shell::v3::add_template_creator(cx, move |_, _, _| {
            templates.set(templates.get() + 1);
        });
    });
    let (ws, vcx) = cx.add_window_view(Shell::new);
    vcx.update(|window, _| window.activate_window());
    vcx.simulate_resize(size(px(1280.0), px(860.0)));
    wait(&ws, vcx, "the book", |w, _| {
        w.book.v3().is_some() && w.book_memory_ready()
    });
    (ws, vcx)
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn wait(
    view: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Shell, &App) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pump(cx);
        if view.read_with(cx, |ws, cx| done(ws, cx)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_until(
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pump(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Presses `strokes` one by one. `secondary-` is the platform's primary
/// modifier, as the keymap binds it: ⌘ on macOS, Ctrl elsewhere.
fn keys(cx: &mut VisualTestContext, strokes: &str) {
    for stroke in strokes.split(' ') {
        cx.simulate_keystrokes(stroke);
        pump(cx);
    }
}

fn click(cx: &mut VisualTestContext, at: Point<gpui::Pixels>) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    pump(cx);
}

fn drawn(cx: &mut VisualTestContext, selector: &str) -> bool {
    cx.debug_bounds(Box::leak(selector.to_owned().into_boxed_str()))
        .is_some()
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> Option<gpui::Bounds<gpui::Pixels>> {
    cx.debug_bounds(Box::leak(selector.to_owned().into_boxed_str()))
}

/// A press in the middle of what `selector` drew, once it is drawn and has
/// stopped moving (the dock's pills grow out of its dots, a menu settles),
/// so the press lands where it was drawn.
fn press(cx: &mut VisualTestContext, selector: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let at = loop {
        pump(cx);
        let before = bounds(cx, selector);
        std::thread::sleep(Duration::from_millis(30));
        pump(cx);
        let after = bounds(cx, selector);
        if let Some(b) = after
            && before == after
        {
            break b.center();
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {selector}"
        );
    };
    click(cx, at);
}

fn entry(id: &str) -> Target {
    Target::Entry {
        id: id.parse().unwrap(),
        module: None,
    }
}

fn body(id: &str) -> Target {
    Target::Entry {
        id: id.parse().unwrap(),
        module: Some(BODY.parse().unwrap()),
    }
}

/// Selects the left column's Tab on `entry`, the column open.
fn tab(ws: &Entity<Shell>, cx: &mut VisualTestContext, entry: &str) {
    if !ws.read_with(cx, |w, _| w.left.open) {
        ws.update_in(cx, |w, window, cx| w.toggle_left(window, cx));
    }
    wait(ws, cx, "the left column", |w, _| {
        w.v3_sidebar.is_some() && w.left.shown() >= 1.0
    });
    let sidebar = ws.read_with(cx, |w, _| w.v3_sidebar.clone().unwrap());
    sidebar.update(cx, |s, cx| s.select(entry, cx));
    pump(cx);
}

/// ⌘N, and the 「新建」 page drawn.
fn new_page(ws: &Entity<Shell>, cx: &mut VisualTestContext) {
    keys(cx, "secondary-n");
    wait(ws, cx, "the 「新建」 page", |w, _| {
        w.nav.page() == Page::New
    });
    wait_until(cx, "the 「新建」 page drawn", |cx| {
        drawn(cx, NEW_PAGE) && drawn(cx, NEW_ENTRY) && drawn(cx, LIVES_IN)
    });
}

fn create_page(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<CreatePage> {
    ws.read_with(cx, |w, _| {
        w.v3_create
            .clone()
            .expect("the 「新建」 page's view")
            .downcast::<CreatePage>()
            .unwrap_or_else(|_| panic!("a CreatePage"))
    })
}

/// Where an entry made on the 「新建」 page now lives (`None`: 「全部」).
fn home(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    let page = create_page(ws, cx);
    cx.update(|_, cx| page.read(cx).home(cx))
}

/// The left column's selected Tab.
fn selected_tab(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    let sidebar = ws.read_with(cx, |w, _| w.v3_sidebar.clone().unwrap());
    cx.update(|_, cx| {
        sidebar.read(cx).state(cx)["selected"]
            .as_str()
            .map(str::to_owned)
    })
}

/// The Tab on `entry` (`None`: on the root, 「全部」).
fn tab_on(ws: &Entity<Shell>, cx: &mut VisualTestContext, entry: Option<&str>) -> Option<String> {
    let sidebar = ws.read_with(cx, |w, _| w.v3_sidebar.clone().unwrap());
    cx.update(|_, cx| {
        sidebar
            .read(cx)
            .tabs()
            .into_iter()
            .find(|tab| match (&tab.mount, entry) {
                (TabMount::Entry { entry: on }, Some(entry)) => on == entry,
                (TabMount::Root, None) => true,
                _ => false,
            })
            .map(|tab| tab.id)
    })
}

fn entry_ids(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.read_with(cx, |w, _| {
        w.book
            .v3()
            .unwrap()
            .entries
            .iter()
            .map(|e| e.id.clone())
            .collect()
    })
}

/// A press on 「新建条目」: one new 「未命名条目」, open on the paper and kept,
/// its whole title selected. Returns its id.
fn make_entry(ws: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    let before = entry_ids(ws, cx);
    press(cx, NEW_ENTRY);
    entry_made(ws, cx, &before)
}

/// The one entry made since `before`, once its title waits for a name.
fn entry_made(ws: &Entity<Shell>, cx: &mut VisualTestContext, before: &[String]) -> String {
    wait(ws, cx, "one new untitled entry, open and kept", |w, _| {
        let v = w.book.v3().unwrap();
        let made: Vec<_> = v
            .entries
            .iter()
            .filter(|e| !before.contains(&e.id))
            .collect();
        let [made] = made.as_slice() else {
            return false;
        };
        made.title == UNTITLED
            && w.nav.current() == Some(&entry(&made.id))
            && !w.nav.active_tab().unwrap().focused().preview
    });
    let id = ws.read_with(cx, |w, _| match w.nav.current().unwrap() {
        Target::Entry { id, .. } => id.to_string(),
        _ => unreachable!(),
    });
    wait_until(cx, "the whole title selected", |cx| {
        cx.update(|window, cx| {
            let Some(head) = dr_view_page::entry_head::head_of(&id, cx) else {
                return false;
            };
            let field = head.read(cx).title().read(cx);
            field.focus_handle(cx).is_focused(window)
                && field.text() == UNTITLED
                && field.composer().selection() == (0..UNTITLED.len())
        })
    });
    id
}

fn fresh(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|_, cx| dr_shell::v3::fresh::is_fresh(id, cx))
}

fn chip(template: &str) -> String {
    format!("{ROW}-{template}")
}

/// The entry's template and where it lives.
fn stored(
    ws: &Entity<Shell>,
    cx: &mut VisualTestContext,
    id: &str,
) -> (Option<String>, Option<String>) {
    ws.read_with(cx, |w, _| {
        let e = w.book.v3().unwrap().entry(id).cloned().unwrap();
        (e.template, e.parent)
    })
}

/// The default template of the level `id`.
fn default_template(ws: &Entity<Shell>, cx: &mut VisualTestContext, id: &str) -> Option<String> {
    ws.read_with(cx, |w, _| {
        w.book
            .v3()
            .unwrap()
            .levels
            .get(id)
            .and_then(|l| l.settings.default_template.clone())
    })
}

/// ⌘N and the dock's `+` open the 「新建」 page, from a page and from home,
/// with no pill of its own; neither goes home. Only the torii does.
#[gpui::test]
fn cmd_n_and_the_docks_plus_open_the_new_page_and_never_go_home(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book, Rc::default());
    ws.update(cx, |w, cx| w.open(entry(&ids.chapter), Open::KEEP, cx));
    wait(&ws, cx, "the chapter", |w, _| {
        w.nav.current() == Some(&entry(&ids.chapter))
    });
    let pills = ws.read_with(cx, |w, _| w.nav.tabs().len());

    // ⌘N on a page. Before r1204 it went home (to the home page's create
    // row).
    new_page(&ws, cx);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.nav.current(), None);
        assert!(w.nav.creating());
        assert_eq!(w.nav.tabs().len(), pills, "no pill of its own");
    });
    // ⌘N on the 「新建」 page stays there.
    keys(cx, "secondary-n");
    ws.read_with(cx, |w, _| assert_eq!(w.nav.page(), Page::New));

    // Back on the chapter, the dock's `+`.
    ws.update(cx, |w, cx| w.open(entry(&ids.chapter), Open::KEEP, cx));
    wait(&ws, cx, "the chapter again", |w, _| {
        w.nav.page() == Page::Target(entry(&ids.chapter))
    });
    // At the page's head the row is open by itself.
    press(cx, DOCK_NEW);
    wait(&ws, cx, "the 「新建」 page from the dock", |w, _| {
        w.nav.page() == Page::New
    });
    // Once more on the page itself: still there, not home.
    press(cx, DOCK_NEW);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.nav.page(), Page::New, "the `+` never goes home");
        assert_eq!(w.nav.tabs().len(), pills);
    });

    // The torii goes home; from home ⌘N opens the 「新建」 page too.
    press(cx, TORII);
    wait(&ws, cx, "home", |w, _| w.nav.page() == Page::Home);
    // Once the page has turned (it fades out over the home page).
    wait_until(cx, "the 「新建」 page turned away", |cx| {
        !drawn(cx, NEW_PAGE)
    });
    new_page(&ws, cx);
}

/// 「新建条目」 makes 「未命名条目」 in the level the left column's Tab is on,
/// with the level's default template, opens it kept with the whole title
/// selected, and shows the row of templates under the title.
#[gpui::test]
fn a_new_entry_lives_where_the_tab_is_and_opens_with_its_title_selected(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book, Rc::default());
    tab(&ws, cx, &ids.manuscript);
    new_page(&ws, cx);
    assert_eq!(home(&ws, cx), Some(ids.manuscript.clone()));
    let made = make_entry(&ws, cx);
    let template = default_template(&ws, cx, &ids.manuscript);
    assert!(template.is_some(), "the seed's 书稿 has a default template");
    assert_eq!(
        stored(&ws, cx, &made),
        (template.clone(), Some(ids.manuscript.clone())),
        "in 书稿, with its default template"
    );
    assert!(fresh(cx, &made));
    wait_until(cx, "the row of templates", |cx| drawn(cx, ROW));
    assert!(
        drawn(cx, &chip(template.as_deref().unwrap())),
        "its own template among them"
    );
    // A page opened any other way has no row.
    ws.update(cx, |w, cx| w.open(entry(&ids.chapter), Open::KEEP, cx));
    wait(&ws, cx, "the chapter", |w, _| {
        w.nav.current() == Some(&entry(&ids.chapter))
    });
    // Once the new entry's page has turned away (it stays whole underneath
    // while the chapter's comes in over it).
    wait_until(cx, "the page turned", |cx| !drawn(cx, TURNING));
    assert!(!drawn(cx, ROW), "only a new entry's page has the row");
}

/// Y-r2d-3: the tour's first cards lie over the new page's title and
/// templates. Once the author makes an entry the tour is put away, a
/// template picked or not, until a book is opened again.
#[gpui::test]
fn making_an_entry_puts_the_tour_away(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book, Rc::default());
    let covered = Rc::new(Cell::new(true));
    let told = covered.clone();
    cx.update(|_, cx| {
        dr_shell::pages::set_guide(
            cx,
            dr_shell::pages::Guide {
                anchor: Rc::new(|_, el| el),
                start: Rc::new(|_, _| {}),
                layer: Rc::new(move |covered, _, _| {
                    told.set(covered);
                    None
                }),
                reset: Rc::new(|_| {}),
                has_seen: Rc::new(|_| false),
                points_at: Rc::new(|_, _, _| false),
            },
        );
    });
    new_page(&ws, cx);
    assert!(!covered.get());
    let made = make_entry(&ws, cx);
    assert!(covered.get(), "put away");
    cx.update(|_, cx| dr_shell::v3::fresh::settle(&made, cx));
    ws.update(cx, |w, cx| w.open(entry(&ids.chapter), Open::KEEP, cx));
    pump(cx);
    assert!(covered.get(), "still away");
    ws.update_in(cx, |w, window, cx| w.open_book(&book, window, cx));
    wait(&ws, cx, "offered again", |_, _| !covered.get());
}

/// A press on another template in the row switches the entry to it, as the
/// hover card's 「换模板」 does, and the row folds away; a press on its own
/// template folds the row and writes nothing.
#[gpui::test]
fn picking_a_template_in_the_row_switches_it_and_folds_the_row(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book, Rc::default());
    tab(&ws, cx, &ids.manuscript);
    new_page(&ws, cx);
    let made = make_entry(&ws, cx);
    wait_until(cx, "the row of templates", |cx| drawn(cx, ROW));
    press(cx, &chip("tpl-note"));
    wait(&ws, cx, "the entry on 「笔记」's template", |w, _| {
        w.book
            .v3()
            .unwrap()
            .entry(&made)
            .unwrap()
            .template
            .as_deref()
            == Some("tpl-note")
    });
    pump(cx);
    assert!(!fresh(cx, &made));
    assert!(!drawn(cx, ROW), "the row folded away");
    // The title still waits for its name.
    cx.simulate_input("新的笔记");
    keys(cx, "enter");
    wait(&ws, cx, "the title saved", |w, _| {
        w.book.v3().unwrap().entry(&made).unwrap().title == "新的笔记"
    });

    // Its own template: the row folds, the template stays.
    new_page(&ws, cx);
    let again = make_entry(&ws, cx);
    let (own, _) = stored(&ws, cx, &again);
    let own = own.expect("a default template");
    press(cx, &chip(&own));
    pump(cx);
    assert!(!drawn(cx, ROW));
    assert!(!fresh(cx, &again));
    assert_eq!(stored(&ws, cx, &again).0.as_deref(), Some(own.as_str()));
}

/// ⌘N and ↵ make an entry without the mouse, and its title takes what is typed
/// next.
#[gpui::test]
fn enter_on_the_new_page_makes_an_entry(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let (ws, cx) = open(cx, &lib, &book, Rc::default());
    new_page(&ws, cx);
    let before = entry_ids(&ws, cx);
    pump(cx);
    keys(cx, "enter");
    let made = entry_made(&ws, cx, &before);
    cx.simulate_input("只用键盘");
    keys(cx, "enter");
    wait(&ws, cx, "its name", |w, _| {
        w.book.v3().unwrap().entry(&made).unwrap().title == "只用键盘"
    });
}

/// Picked with the first press of a new entry, 「章」 brings a text the page
/// did not have: the keyboard stays in the title, which waits for its name.
#[gpui::test]
fn a_chapter_made_from_the_row_is_named_first(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let (ws, cx) = open(cx, &lib, &book, Rc::default());
    new_page(&ws, cx);
    let made = make_entry(&ws, cx);
    wait_until(cx, "the row of templates", |cx| drawn(cx, ROW));
    press(cx, &chip("tpl-chapter"));
    wait(&ws, cx, "the entry on 「章」's template", |w, _| {
        let entry = w.book.v3().unwrap().entry(&made).unwrap().clone();
        entry.template.as_deref() == Some("tpl-chapter")
    });
    for _ in 0..5 {
        pump(cx);
    }
    cx.simulate_input("第九章");
    keys(cx, "enter");
    wait(&ws, cx, "the title saved", |w, _| {
        w.book.v3().unwrap().entry(&made).unwrap().title == "第九章"
    });
    // Enter hands the caret to its text.
    for _ in 0..5 {
        pump(cx);
    }
    cx.simulate_input("第一句话。");
    let doc = format!("body:{made}/{BODY}");
    wait_until(cx, "the first words in the text", |_| {
        lib.call(
            &dr_workspace::Actor::User,
            "prose.read",
            serde_json::json!({"doc": doc}),
        )
        .is_ok_and(|read| read.to_string().contains("第一句话。"))
    });
}

/// X-saf2-7: with the left column on 「全部」, a chapter made from the row
/// lives in 书稿, where the book's chapters are, and starts as one made there;
/// one undo takes both back. An entry whose place was chosen stays there,
/// the outermost too.
#[gpui::test]
fn a_chapter_made_from_the_row_lives_where_the_chapters_do(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book, Rc::default());
    let root = tab_on(&ws, cx, None);
    assert_eq!(selected_tab(&ws, cx), root);
    let pick = |ws: &Entity<Shell>, cx: &mut VisualTestContext, template: &str| {
        let made = make_entry(ws, cx);
        wait_until(cx, "the row of templates", |cx| drawn(cx, ROW));
        press(cx, &chip(template));
        wait(ws, cx, template, |w, _| {
            let entry = w.book.v3().unwrap().entry(&made).unwrap();
            entry.template.as_deref() == Some(template)
        });
        made
    };
    new_page(&ws, cx);
    let made = pick(&ws, cx, "tpl-chapter");
    assert_eq!(stored(&ws, cx, &made).1, Some(ids.manuscript.clone()));
    let tab_there = tab_on(&ws, cx, Some(&ids.manuscript));
    assert!(tab_there.is_some());
    assert_eq!(
        selected_tab(&ws, cx),
        tab_there,
        "the left column goes there"
    );
    // Last in 书稿, as one made there is.
    ws.read_with(cx, |w, _| {
        let v = w.book.v3().unwrap();
        let mut there = v
            .entries
            .iter()
            .filter(|e| e.parent.as_ref() == Some(&ids.manuscript));
        assert_eq!(there.next_back().unwrap().id, made);
    });
    lib.undo_in(&dr_workspace::Actor::User, &book, None)
        .unwrap()
        .unwrap();
    wait(&ws, cx, "both taken back", |w, _| {
        let entry = w.book.v3().unwrap().entry(&made).unwrap();
        entry.template.is_none() && entry.parent.is_none()
    });

    // The outermost, chosen on the page: the chapter stays there.
    new_page(&ws, cx);
    press(cx, LIVES_IN);
    press(cx, &format!("{LIVES_IN_ROW}-root"));
    let outer = pick(&ws, cx, "tpl-chapter");
    assert_eq!(stored(&ws, cx, &outer).1, None);
}

/// Typing in the new entry's body folds the row away too (the recommended
/// 甲: writing in any module).
#[gpui::test]
fn writing_in_a_module_folds_the_row(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book, Rc::default());
    tab(&ws, cx, &ids.manuscript);
    new_page(&ws, cx);
    let made = make_entry(&ws, cx);
    wait_until(cx, "the row of templates", |cx| drawn(cx, ROW));
    // Retitling is not writing in a module: the row stays.
    cx.simulate_input("新的一章");
    keys(cx, "enter");
    wait(&ws, cx, "the new title saved", |w, _| {
        w.book.v3().unwrap().entry(&made).unwrap().title == "新的一章"
    });
    assert!(fresh(cx, &made));
    assert!(drawn(cx, ROW));
    // The body.
    ws.update(cx, |w, cx| w.open(body(&made), Open::KEEP, cx));
    wait_until(cx, "the body's editor with the keyboard", |cx| {
        cx.update(|window, cx| {
            ws.read(cx)
                .editor_of(&body(&made))
                .is_some_and(|e| e.read(cx).editor().focus_handle(cx).is_focused(window))
        })
    });
    cx.simulate_input("字");
    wait_until(cx, "the row folded away", |cx| {
        !fresh(cx, &made) && !drawn(cx, ROW)
    });
}

/// 「住在」 lists 「全部」 and every level; a choice holds for this visit of
/// the page, and the next visit starts from the left column's Tab again.
/// Once an entry is made, the left column goes to the Tab of where it lives
/// (the prototype's `openMade`).
#[gpui::test]
fn where_it_lives_can_be_chosen_for_one_visit(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let ids = ids(&lib, &book);
    let (ws, cx) = open(cx, &lib, &book, Rc::default());
    tab(&ws, cx, &ids.manuscript);
    new_page(&ws, cx);
    press(cx, LIVES_IN);
    let root_row = format!("{LIVES_IN_ROW}-root");
    let ideas_row = format!("{LIVES_IN_ROW}-{}", ids.ideas);
    let manuscript_row = format!("{LIVES_IN_ROW}-{}", ids.manuscript);
    wait_until(cx, "the menu", |cx| {
        drawn(cx, &root_row) && drawn(cx, &ideas_row) && drawn(cx, &manuscript_row)
    });
    assert!(
        !drawn(cx, &format!("{LIVES_IN_ROW}-{}", ids.chapter)),
        "a chapter is no level"
    );
    press(cx, &ideas_row);
    assert_eq!(home(&ws, cx), Some(ids.ideas.clone()));
    assert!(!drawn(cx, &root_row), "the menu closed");
    let made = make_entry(&ws, cx);
    assert_eq!(
        stored(&ws, cx, &made),
        (
            default_template(&ws, cx, &ids.ideas),
            Some(ids.ideas.clone())
        ),
        "in 构想, with its default template"
    );
    assert_eq!(
        selected_tab(&ws, cx),
        tab_on(&ws, cx, Some(&ids.ideas)),
        "the left column on 构想's Tab"
    );

    // The next visit starts from the Tab (now 构想's); a choice not used is
    // not kept for the visit after.
    new_page(&ws, cx);
    assert_eq!(home(&ws, cx), Some(ids.ideas.clone()));
    press(cx, LIVES_IN);
    press(cx, &manuscript_row);
    assert_eq!(home(&ws, cx), Some(ids.manuscript.clone()));
    ws.update(cx, |w, cx| w.open(entry(&ids.chapter), Open::KEEP, cx));
    new_page(&ws, cx);
    assert_eq!(home(&ws, cx), Some(ids.ideas.clone()));

    // Esc closes the menu and leaves the page as it is (Y-r2c-13).
    press(cx, LIVES_IN);
    assert!(drawn(cx, &root_row));
    cx.simulate_keystrokes("escape");
    assert!(!drawn(cx, &root_row), "Esc closed it");
    assert!(ws.read_with(cx, |w, _| w.nav.creating()));
    assert_eq!(home(&ws, cx), Some(ids.ideas.clone()));

    // 「全部」 is the outermost; the left column goes to 「全部」.
    press(cx, LIVES_IN);
    press(cx, &root_row);
    assert_eq!(home(&ws, cx), None);
    let outer = make_entry(&ws, cx);
    assert_eq!(stored(&ws, cx, &outer).1, None, "at the outermost");
    assert_eq!(selected_tab(&ws, cx), tab_on(&ws, cx, None));
}

/// 「新建模板」 is the left column's flow (an 「未命名模板」 pill and its
/// editor, `dr-view-templates`).
#[gpui::test]
fn new_template_is_the_columns(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let presses = Rc::new(Cell::new(0));
    let (ws, cx) = open(cx, &lib, &book, presses.clone());
    new_page(&ws, cx);
    // 2026-12-09: custom templates UI is gated off by default in v1.
    assert!(!drawn(cx, NEW_TEMPLATE));
    cx.update(|_, cx| dr_shell::v3::set_custom_templates_enabled(true, cx));
    pump(cx);
    assert!(drawn(cx, NEW_TEMPLATE));
    press(cx, NEW_TEMPLATE);
    assert_eq!(presses.get(), 1);
    let _ = ws;
}

/// ENT-032: another template switched to, what it has no module or field for
/// is one folded line at the foot of the page, all of it there when it is
/// opened; a value its options do not have says its own name.
#[gpui::test]
fn what_a_new_template_has_no_place_for_is_kept_at_the_foot_of_the_page(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let call = |name: &str, input: serde_json::Value| {
        lib.call(&dr_workspace::Actor::User, name, input).unwrap()["output"].clone()
    };
    let snapshot = dr_shell::book::Book::load(&lib, &book).unwrap();
    let v = snapshot.v3().unwrap();
    let of = |template: &str| {
        let e = v
            .entries
            .iter()
            .find(|e| e.template.as_deref() == Some(template));
        e.unwrap().id.clone()
    };
    let who = of("tpl-character");
    let place = |kind: &str| {
        let t = v.template("tpl-character").unwrap();
        t.modules
            .iter()
            .find(|m| m.kind == kind)
            .unwrap()
            .id
            .clone()
    };
    call(
        "module.put_kv",
        serde_json::json!({"book":book,"entry":who,"module":place("kv"),"row":{"id":"kv-word","key":"口头禅","value":"再等等"}}),
    );
    call(
        "module.put_patch",
        serde_json::json!({"book":book,"entry":who,"module":place("patches"),"title":"补一刀","body":"他没有回头"}),
    );
    let (ws, cx) = open(cx, &lib, &book, Rc::default());
    let target = entry(&who);
    ws.update(cx, |ws, cx| ws.open(target, Open::KEEP, cx));
    wait_until(cx, "the character's page", |cx| drawn(cx, "v3-entry-page"));
    for _ in 0..20 {
        pump(cx);
    }
    assert!(!drawn(cx, dr_view_elements::retained::LINE));

    call(
        "entry.update",
        serde_json::json!({"book":book,"id":who,"template":"tpl-chapter"}),
    );
    wait_until(cx, "what is kept, one line", |cx| {
        drawn(cx, dr_view_elements::retained::LINE)
    });
    assert!(!drawn(cx, dr_view_elements::retained::BODY));
    // The foot is below the fold of a chapter's page.
    cx.simulate_resize(size(px(1280.0), px(1200.0)));
    press(cx, dr_view_elements::retained::LINE);
    wait_until(cx, "it opened", |cx| {
        drawn(cx, dr_view_elements::retained::BODY)
    });
}
