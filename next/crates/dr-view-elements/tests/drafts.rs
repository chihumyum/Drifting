//! What is typed in an entry's title and fields is not lost because the
//! field was never left: it is stored when the hands rest, and before the
//! window closes, the system ends the app, the entry goes to Recently
//! Deleted, or another card takes its page's place.
use std::time::{Duration, Instant};

use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace as Shell,
    nav::{Open, Target},
    pages::PageViewHost,
};
use dr_view_peek::{EntryPeek, Facts, Graph};
use dr_workspace::{Actor, Workspace};
use gpui::{
    AppContext as _, Context, Entity, Focusable as _, IntoElement, Modifiers, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use serde_json::{Value, json};

const FIELDS: &str = "mod-fields";
const TITLE: &str = "v3-entry-title";

fn call(ws: &Workspace, actor: &Actor, name: &str, input: Value) -> Value {
    ws.call(actor, name, input).unwrap()["output"].clone()
}

struct Fixture {
    _dir: tempfile::TempDir,
    lib: Workspace,
    book: String,
    who: String,
    other: String,
}

fn fixture() -> Fixture {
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
    let lib = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    let home = call(
        &lib,
        &Actor::User,
        "entry.list",
        json!({"book":book,"all":true}),
    )
    .as_array()
    .unwrap()
    .iter()
    .find(|e| e["template"] == "tpl-category")
    .unwrap()["id"]
        .clone();
    let make = |title: &str| {
        call(
            &lib,
            &Actor::User,
            "entry.create",
            json!({"book":book,"parent":home,"template":"tpl-character","title":title}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (who, other) = (make("甲"), make("乙"));
    Fixture {
        _dir: dir,
        lib,
        book,
        who,
        other,
    }
}

fn links_its_name(ws: &Entity<Shell>, entry: &str, cx: &gpui::App) -> bool {
    dr_view_page::settlement::links_its_name(&ws.read(cx).book, entry)
}

impl Fixture {
    fn auto_link(&self, entry: &str, on: bool) {
        call(
            &self.lib,
            &Actor::User,
            "entry.set_auto_link",
            json!({"book":self.book,"id":entry,"auto_link":on}),
        );
    }

    fn title(&self) -> String {
        let read = call(
            &self.lib,
            &Actor::User,
            "entry.get",
            json!({"book":self.book,"id":self.who}),
        );
        read["title"].as_str().unwrap().to_owned()
    }

    fn summary(&self) -> Option<String> {
        let read = call(
            &self.lib,
            &Actor::User,
            "entry.get",
            json!({"book":self.book,"id":self.who}),
        );
        read["fields"][FIELDS]["summary"]
            .as_str()
            .map(str::to_owned)
    }

    fn open<'a>(&self, cx: &'a mut TestAppContext) -> (Entity<Shell>, &'a mut VisualTestContext) {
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
                    library: Some(self.lib.clone()),
                    book: Some(self.book.clone()),
                    ..Services::default()
                },
                SettingsFile::in_memory(),
                cx,
            );
            dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
            dr_view_page::init(cx);
            dr_view_elements::init(cx);
        });
        let (ws, cx) = cx.add_window_view(Shell::new);
        cx.update(|window, _| window.activate_window());
        cx.simulate_resize(size(px(1280.0), px(860.0)));
        wait(cx, "the book", |cx| {
            ws.read_with(cx, |w, _| w.book.v3().is_some() && w.book_memory_ready())
        });
        let target = Target::Entry {
            id: self.who.parse().unwrap(),
            module: None,
        };
        ws.update(cx, |w, cx| w.open(target, Open::KEEP, cx));
        wait(cx, "the entry's page", |cx| {
            cx.debug_bounds(TITLE).is_some() && summary_field(cx).is_some()
        });
        (ws, cx)
    }
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn wait(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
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

fn summary_field(cx: &mut VisualTestContext) -> Option<gpui::Bounds<gpui::Pixels>> {
    cx.debug_bounds("v3-written-mod-fields-summary-blank")
        .or_else(|| cx.debug_bounds("v3-written-mod-fields-summary"))
}

/// Types in the summary, the keyboard left in it.
fn type_summary(words: &str, cx: &mut VisualTestContext) {
    // Once it has stopped moving (a page turns in).
    let mut at = None;
    wait(cx, "the summary field standing still", |cx| {
        std::thread::sleep(Duration::from_millis(30));
        pump(cx);
        summary_field(cx).is_some()
    });
    for _ in 0..200 {
        let now = summary_field(cx);
        if now.is_some() && now == at {
            break;
        }
        at = now;
        std::thread::sleep(Duration::from_millis(30));
        pump(cx);
    }
    // Its first line: a blank paragraph is taller than its field.
    let at = at.unwrap().origin + point(px(12.0), px(12.0));
    cx.simulate_click(at, Modifiers::none());
    pump(cx);
    cx.simulate_input(words);
    pump(cx);
}

/// Types over the title, the keyboard left in it.
fn type_title(entry: &str, words: &str, cx: &mut VisualTestContext) {
    let head = cx.update(|_, cx| dr_view_page::entry_head::head_of(entry, cx).unwrap());
    let title = head.read_with(cx, |head, _| head.title().clone());
    title.update_in(cx, |title, window, cx| {
        title.focus_handle(cx).focus(window, cx);
        title.select_all_text(cx);
    });
    pump(cx);
    cx.simulate_input(words);
    pump(cx);
}

#[gpui::test]
fn a_title_and_a_field_are_stored_when_the_hands_rest(cx: &mut TestAppContext) {
    let f = fixture();
    let (ws, cx) = f.open(cx);
    type_summary("写到一半 ", cx);
    assert_eq!(f.summary(), None, "stored while the hands were on the keys");
    cx.executor().advance_clock(dr_view_page::settlement::REST);
    wait(cx, "the summary", |_| {
        f.summary().is_some_and(|s| s.trim() == "写到一半")
    });
    // The field keeps its words and its caret: typing goes on from there.
    cx.simulate_input("又一句");
    cx.executor().advance_clock(dr_view_page::settlement::REST);
    wait(cx, "the rest of the summary", |_| {
        f.summary().as_deref() == Some("写到一半 又一句")
    });
    f.auto_link(&f.who, false);
    wait(cx, "the switch", |cx| {
        !cx.update(|_, cx| links_its_name(&ws, &f.who, cx))
    });
    type_title(&f.who, "甲子 ", cx);
    cx.executor().advance_clock(dr_view_page::settlement::REST);
    wait(cx, "the title", |_| f.title() == "甲子");
    cx.simulate_input("丙");
    pump(cx);
    let head = cx.update(|_, cx| dr_view_page::entry_head::head_of(&f.who, cx).unwrap());
    let shown = head.read_with(cx, |head, cx| head.title().read(cx).text());
    assert_eq!(shown, "甲子 丙", "storing a pause moved the caret");
    cx.executor().advance_clock(dr_view_page::settlement::REST);
    wait(cx, "the whole title", |_| f.title() == "甲子 丙");
    // An emptied title is not an error while the author thinks of another.
    cx.simulate_keystrokes("secondary-a backspace");
    cx.executor().advance_clock(dr_view_page::settlement::REST);
    pump(cx);
    cx.simulate_input("丁");
    cx.executor().advance_clock(dr_view_page::settlement::REST);
    wait(cx, "another title", |_| f.title() == "丁");
}

/// A name that is linked wherever it stands in the book: half of it is in
/// many other words, so a pause does not store it. One that was refused is
/// tried again once it is another.
#[gpui::test]
fn half_a_name_that_is_linked_is_not_stored(cx: &mut TestAppContext) {
    let f = fixture();
    let (ws, cx) = f.open(cx);
    for who in [&f.who, &f.other] {
        f.auto_link(who, true);
        wait(cx, "the switch", |cx| {
            cx.update(|_, cx| links_its_name(&ws, who, cx))
        });
    }
    type_title(&f.who, "林", cx);
    for _ in 0..5 {
        cx.executor().advance_clock(dr_view_page::settlement::REST);
        pump(cx);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(f.title(), "甲", "stored while it was half typed");
    cx.simulate_input("晚");
    type_summary("写到一半", cx);
    wait(cx, "the whole name", |_| f.title() == "林晚");

    let head = cx.update(|_, cx| dr_view_page::entry_head::head_of(&f.who, cx).unwrap());
    type_title(&f.who, "乙", cx);
    cx.update(|window, cx| window.blur(cx));
    wait(cx, "the refused name", |cx| {
        head.read_with(cx, |head, _| head.failed())
    });
    type_title(&f.who, "乙二", cx);
    cx.update(|window, cx| window.blur(cx));
    wait(cx, "another name", |_| f.title() == "乙二");
    assert!(!head.read_with(cx, |head, _| head.failed()));
}

#[gpui::test]
fn closing_the_window_stores_the_field_being_typed_in(cx: &mut TestAppContext) {
    let f = fixture();
    let (ws, cx) = f.open(cx);
    type_title(&f.who, "甲改了一半", cx);
    let weak = ws.downgrade();
    drop(ws);
    let closes = cx.update(|window, cx| Shell::should_close_window(&weak, window, cx));
    assert!(closes);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    let deadline = Instant::now() + Duration::from_secs(10);
    while f.title() != "甲改了一半" {
        assert!(Instant::now() < deadline, "the title went with the window");
        std::thread::sleep(Duration::from_millis(5));
        cx.run_until_parked();
    }
}

/// The Dock's Quit, logging out: GPUI only runs the quit callbacks.
#[gpui::test]
fn a_quit_the_system_starts_stores_the_field_being_typed_in(cx: &mut TestAppContext) {
    let f = fixture();
    let (_ws, cx) = f.open(cx);
    type_summary("写到一半", cx);
    cx.update(|_, cx| cx.defer(|cx| cx.shutdown()));
    assert_eq!(f.summary().as_deref(), Some("写到一半"));
}

fn notice(ws: &Entity<Shell>, cx: &VisualTestContext) -> Option<String> {
    ws.read_with(cx, |w, _| w.toast.as_ref().map(|t| t.text.to_string()))
}

fn quits(cx: &mut VisualTestContext) -> std::rc::Rc<std::cell::Cell<bool>> {
    let gone = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = gone.clone();
    cx.update(|_, cx| dr_shell::quit::before_quit(cx, move |_| seen.set(true)));
    gone
}

/// A quit looks every few milliseconds whether the writes it waits for are
/// done.
fn tick(cx: &VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(5));
}

/// A title that is another entry's name, and a number that is none: what
/// could not be stored is named, with where it is, on another page too; and
/// the author may quit without it.
#[gpui::test]
fn a_quit_says_what_could_not_be_stored_and_can_go_without_it(cx: &mut TestAppContext) {
    let f = fixture();
    let (ws, cx) = f.open(cx);
    let gone = quits(cx);
    type_title(&f.who, "乙", cx);
    let other: Target = Target::Entry {
        id: f.other.parse().unwrap(),
        module: None,
    };
    ws.update(cx, |w, cx| w.open(other, Open::KEEP, cx));
    let head = cx.update(|_, cx| dr_view_page::entry_head::head_of(&f.who, cx).unwrap());
    wait(cx, "the refused title", |cx| {
        head.read_with(cx, |head, _| head.failed())
    });
    assert_eq!(
        head.read_with(cx, |head, _| head.refusal()).as_deref(),
        Some("没有存上：「乙」已经是「乙」的名字或别名。")
    );
    for _ in 0..2 {
        cx.update(|_, cx| dr_shell::quit::request(cx));
        wait(cx, "what holds the quit", |cx| {
            notice(&ws, cx).as_deref() == Some("没有退出：未能保存 · 甲 · 标题")
        });
        assert!(!gone.get());
    }
    ws.update(cx, |w, cx| w.press_toast_quit(cx));
    wait(cx, "the quit", |_| gone.get());
    assert_eq!(f.title(), "甲", "the refused title was stored");
}

/// Each thing that could not be stored is named before any is given up.
#[gpui::test]
fn a_quit_names_everything_it_could_not_store(cx: &mut TestAppContext) {
    let f = fixture();
    let (ws, cx) = f.open(cx);
    let gone = quits(cx);
    type_title(&f.who, "乙", cx);
    let other: Target = Target::Entry {
        id: f.other.parse().unwrap(),
        module: None,
    };
    ws.update(cx, |w, cx| w.open(other, Open::KEEP, cx));
    wait(cx, "the other page", |cx| {
        cx.update(|_, cx| dr_view_page::entry_head::head_of(&f.other, cx).is_some())
    });
    type_title(&f.other, "甲", cx);
    cx.update(|_, cx| dr_shell::quit::request(cx));
    wait(cx, "what holds the quit", |cx| {
        tick(cx);
        notice(&ws, cx).is_some_and(|said| {
            said.starts_with("没有退出：")
                && ["甲 · 标题", "乙 · 标题"]
                    .iter()
                    .all(|part| said.matches(part).count() == 1)
        })
    });
    assert!(!gone.get());
}

/// A full disk fails after every field has settled, in what the library
/// still has to write: that quit has a way out too.
#[gpui::test]
fn a_quit_the_library_stops_can_go_without_it(cx: &mut TestAppContext) {
    let f = fixture();
    let (ws, cx) = f.open(cx);
    let gone = quits(cx);
    cx.update(|_, cx| {
        dr_shell::release::after_drain(cx, |_| {
            Box::pin(async { Err("database or disk is full".to_owned()) })
        });
    });
    for _ in 0..2 {
        cx.update(|_, cx| dr_shell::quit::request(cx));
        wait(cx, "what holds the quit", |cx| {
            notice(&ws, cx).is_some_and(|said| said.starts_with("没有退出：磁盘满了"))
        });
        assert!(!gone.get());
    }
    ws.update(cx, |w, cx| w.press_toast_quit(cx));
    wait(cx, "the quit", |_| gone.get());
}

/// One more name typed and not entered: leaving the field stores it, and so
/// does a quit with the keyboard still in it.
#[gpui::test]
fn a_name_typed_and_not_entered_is_stored(cx: &mut TestAppContext) {
    let f = fixture();
    let (_ws, cx) = f.open(cx);
    let gone = quits(cx);
    let aliases = || {
        let input = json!({"book":f.book,"id":f.who});
        call(&f.lib, &Actor::User, "entry.get", input)["fields"][FIELDS]["aliases"].clone()
    };
    let typed = |words: &str, cx: &mut VisualTestContext| {
        let add = "v3-alias-add-mod-fields-aliases";
        wait(cx, "the plus", |cx| cx.debug_bounds(add).is_some());
        let at = cx.debug_bounds(add).unwrap().center();
        cx.simulate_click(at, Modifiers::none());
        pump(cx);
        cx.simulate_input(words);
        pump(cx);
    };
    typed("阿甲", cx);
    assert_eq!(aliases(), Value::Null, "stored while it was typed");
    type_summary("写到一半", cx);
    wait(cx, "the name left", |_| aliases() == json!(["阿甲"]));
    typed("老甲", cx);
    cx.update(|_, cx| dr_shell::quit::request(cx));
    wait(cx, "the quit", |cx| {
        tick(cx);
        gone.get()
    });
    assert_eq!(aliases(), json!(["阿甲", "老甲"]));
}

/// Y-r2c-12: a page closed, or its book left, in the middle of a word. The
/// field is not left first when the window is not in front.
#[gpui::test]
fn leaving_the_page_or_the_book_stores_what_is_typed(cx: &mut TestAppContext) {
    let f = fixture();
    let another = call(
        &f.lib,
        &Actor::User,
        "project.create",
        json!({"name":"另一本"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (ws, cx) = f.open(cx);
    let get = |field: &str| {
        let input = json!({"book":f.book,"id":f.who});
        call(&f.lib, &Actor::User, "entry.get", input)["fields"][FIELDS][field].clone()
    };
    let target = |id: &str| Target::Entry {
        id: id.parse().unwrap(),
        module: None,
    };
    let back = |cx: &mut VisualTestContext| {
        ws.update(cx, |w, cx| w.open(target(&f.who), Open::KEEP, cx));
        wait(cx, "the page again", |cx| {
            cx.debug_bounds(TITLE).is_some() && summary_field(cx).is_some()
        });
        cx.executor().advance_clock(Duration::from_secs(1));
        wait(cx, "the page still", |_| true);
    };
    f.auto_link(&f.who, false);
    ws.update(cx, |w, cx| w.open(target(&f.other), Open::KEEP, cx));
    for (round, front) in [true, false].into_iter().enumerate() {
        let word = |what: &str| format!("{what}{round}");
        if front {
            cx.update(|window, _| window.activate_window());
        } else {
            cx.deactivate_window();
        }
        back(cx);
        type_summary(&word("概"), cx);
        cx.dispatch_action(dr_shell::actions::CloseActiveTab);
        wait(cx, "the closed page's field", |_| {
            get("summary")
                .as_str()
                .is_some_and(|s| s.contains(&word("概")))
        });
        back(cx);
        let add = "v3-alias-add-mod-fields-aliases";
        let at = cx.debug_bounds(add).unwrap().center();
        cx.simulate_click(at, Modifiers::none());
        pump(cx);
        cx.simulate_input(&word("别"));
        pump(cx);
        cx.dispatch_action(dr_shell::actions::CloseActiveTab);
        wait(cx, "the closed page's other name", |_| {
            let names = get("aliases");
            names
                .as_array()
                .is_some_and(|names| names.contains(&json!(word("别"))))
        });
        back(cx);
        type_title(&f.who, &word("名"), cx);
        cx.dispatch_action(dr_shell::actions::CloseActiveTab);
        wait(cx, "the closed page's title", |_| f.title() == word("名"));
        back(cx);
        type_summary(&word("换"), cx);
        ws.update_in(cx, |w, window, cx| w.open_book(&another, window, cx));
        wait(cx, "the left book's field", |_| {
            get("summary")
                .as_str()
                .is_some_and(|s| s.contains(&word("换")))
        });
        ws.update_in(cx, |w, window, cx| w.open_book(&f.book, window, cx));
        wait(cx, "the book again", |cx| {
            ws.read_with(cx, |w, _| {
                w.book_id == f.book && w.book.v3().is_some() && w.book_memory_ready()
            })
        });
    }
}

#[gpui::test]
fn an_entry_deleted_while_its_field_is_typed_in_keeps_the_words(cx: &mut TestAppContext) {
    let f = fixture();
    let (_ws, cx) = f.open(cx);
    type_summary("写到一半", cx);
    let agent = Actor::agent("s", 1, "c");
    call(
        &f.lib,
        &agent,
        "entry.trash",
        json!({"book":f.book,"id":f.who}),
    );
    wait(cx, "the page closed", |cx| cx.debug_bounds(TITLE).is_none());
    call(
        &f.lib,
        &Actor::User,
        "entry.restore",
        json!({"book":f.book,"id":f.who}),
    );
    wait(cx, "the words", |_| {
        f.summary().as_deref() == Some("写到一半")
    });
}

struct Canvas(Entity<EntryPeek>);

impl Render for Canvas {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let canvas = div().size_full().into_any_element();
        dr_view_peek::with_sheet(canvas, Some(self.0.clone()), cx)
    }
}

/// The card beside a filled board: its page goes when another card is
/// pressed, without the field being left first.
#[gpui::test]
fn another_card_beside_a_canvas_stores_the_field_being_typed_in(cx: &mut TestAppContext) {
    let f = fixture();
    let (ws, shell_cx) = f.open(cx);
    let (host, who, other) = shell_cx.update(|_, cx| {
        let book = ws.read(cx).book.clone();
        let facts =
            |id: &str| Facts::of(&book, id, &Graph::default(), &|_| true).expect("the facts");
        let host = PageViewHost {
            workspace: ws.downgrade(),
            library: f.lib.clone(),
            book_id: f.book.clone(),
            book: book.clone(),
        };
        (host, facts(&f.who), facts(&f.other))
    });
    let (canvas, cx) =
        cx.add_window_view(|_, cx| Canvas(cx.new(|cx| EntryPeek::new(Some(host), cx))));
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1280.0), px(860.0)));
    let peek = canvas.read_with(cx, |c, _| c.0.clone());
    peek.update(cx, |peek, cx| peek.show_sheet(who, cx));
    wait(cx, "the card's page", |cx| summary_field(cx).is_some());
    type_summary("写到一半", cx);
    peek.update(cx, |peek, cx| peek.show_sheet(other, cx));
    wait(cx, "the words", |_| {
        f.summary().as_deref() == Some("写到一半")
    });
}
