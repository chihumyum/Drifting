//! Project Home and the pages it opens on a phone
//! (`docs/rust-rewrite/phone.md`), under a finger: nothing wider than the
//! window or under its rows, every line reaches its page, and what is
//! turned on or typed is written as the desktop writes it.
use std::time::{Duration, Instant};

use dr_shell::{
    Services, Settings, SettingsFile, ShellInfo, Workspace,
    pages::BottomPanel,
    settings::registry,
    v3::{self, Rendered},
    workspace::{Side, over::Over, phone::stand::Stand},
};
use dr_view_home::{HomeCard, HomePages, v3::Home};
use dr_workspace::{Actor, Workspace as Library};
use gpui::{
    AppContext as _, Bounds, Context, Entity, IntoElement, Pixels, PlatformInput, Point, Render,
    TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, Window, div, point, px,
    size,
};
use serde_json::{Value, json};

const W: f32 = 393.0;
const H: f32 = 852.0;

struct Part;
impl Render for Part {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn seed() -> (tempfile::TempDir, Library, String) {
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
    store.rebuild_stale_indexes().unwrap();
    store.close().unwrap();
    (dir, Library::open_dir(&root, "test").unwrap(), book)
}

fn call(lib: &Library, name: &str, input: Value) -> Value {
    lib.call(&Actor::User, name, input).unwrap()["output"].clone()
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn wait(cx: &mut VisualTestContext, stage: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.executor().advance_clock(Duration::from_millis(40));
        cx.update(|window, _| window.refresh());
        pump(cx);
        if done(cx) {
            break;
        }
        assert!(Instant::now() < deadline, "timed out: {stage}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

/// A phone's window on `book`'s Project Home, motion reduced.
fn open<'a>(
    cx: &'a mut TestAppContext,
    lib: &Library,
    book: &str,
) -> (Entity<Workspace>, Entity<Home>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "test",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(book.to_owned()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        dr_ui::touch::set_phone(true, cx);
        v3::set_custom_templates_enabled(true, cx);
        for display in ["list", "board", "grid", "island", "compact"] {
            v3::add_level_display(cx, display, |_, _, cx| Rendered::new(cx.new(|_| Part)));
        }
        v3::add_level_settings(cx, |_, _, cx| Rendered::new(cx.new(|_| Part)));
        dr_shell::pages::add_v3_bottom_panel(cx, |_, _, cx| {
            Some(BottomPanel::new(cx.new(|_| Part)))
        });
        dr_view_home::init(cx);
        dr_view_home::set_today(chrono::NaiveDate::from_ymd_opt(2026, 11, 15).unwrap(), cx);
        Settings::update(cx, |f| f.set(registry::REDUCE_MOTION, json!(true), None)).unwrap();
        // As a new project is opened: Home is asked to put the caret in the
        // name.
        dr_view_home::focus_project_title(book, cx);
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.simulate_resize(size(px(W), px(H)));
    cx.update(|window, _| window.activate_window());
    wait(cx, "the book", |cx| {
        ws.read_with(cx, |ws, _| ws.book.v3().is_some() && ws.v3_home.is_some())
    });
    ws.update(cx, |ws, cx| ws.open_home(cx));
    let home = ws.read_with(cx, |ws, _| {
        ws.v3_home.clone().unwrap().downcast::<Home>().unwrap()
    });
    wait(cx, "home's numbers", |cx| {
        home.read_with(cx, |h, _| h.loaded.is_some())
            && cx.debug_bounds("v3-home-continue").is_some()
    });
    (ws, home, cx)
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::Touch(TouchEvent {
                id: TouchId(1),
                phase,
                position: at,
                ..Default::default()
            }),
            cx,
        );
    });
    pump(cx);
}

/// A finger on `selector`, brought between the window's rows first.
fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let (head, foot) = room(cx);
    for _ in 0..20 {
        let at = seen(cx, selector);
        let over = f32::from(at.bottom()) - (H - foot);
        let under = head + 52.0 - f32::from(at.top());
        // A page's own foot is under where the foot row was.
        if over > 0.0 && at.top() < px(H - 120.0) {
            drag(cx, over + 40.0);
        } else if over > 0.0 {
            drag(cx, 300.0);
        } else if under > 0.0 && at.top() < px(0.0) {
            drag(cx, -(under + 40.0));
        } else {
            break;
        }
        if seen(cx, selector) == at {
            break;
        }
    }
    let at = seen(cx, selector).center();
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
    pump(cx);
}

/// A finger up the page by `by` (down it when negative), left to stand.
fn drag(cx: &mut VisualTestContext, by: f32) {
    let from = if by > 0.0 { 700.0 } else { 200.0 };
    let at = |y: f32| point(px(W / 2.0), px(from - y));
    touch(cx, TouchPhase::Started, at(0.0));
    let steps = (by.abs() / 20.0).ceil() as usize;
    for i in 1..=steps {
        touch(cx, TouchPhase::Moved, at(by * i as f32 / steps as f32));
    }
    touch(cx, TouchPhase::Ended, at(by));
    // GPUI times a flick by the real clock, whatever the test's says.
    cx.update(dr_ui::touch::stop_coasting);
    pump(cx);
}

/// To the end of the page.
fn to_the_end(cx: &mut VisualTestContext) {
    for _ in 0..6 {
        drag(cx, 500.0);
    }
}

fn seen(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    pump(cx);
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

fn room(cx: &mut VisualTestContext) -> (f32, f32) {
    cx.update(|_, cx| (dr_ui::touch::head(cx), dr_ui::touch::foot(cx)))
}

fn inside(cx: &mut VisualTestContext, selector: &'static str) {
    let at = seen(cx, selector);
    assert!(
        at.left() >= px(0.0) && at.right() <= px(W),
        "{selector} is wider than the window: {at:?}"
    );
}

/// No text field has the keyboard.
fn nothing_typed(home: &Entity<Home>, cx: &mut VisualTestContext) -> bool {
    use gpui::Focusable as _;
    cx.update(|window, cx| {
        let h = home.read(cx);
        ![
            h.title_input().focus_handle(cx),
            h.synopsis_input().focus_handle(cx),
            h.word_target_input().focus_handle(cx),
            h.daily_word_target_input().focus_handle(cx),
            h.agent_instructions_input().focus_handle(cx),
        ]
        .iter()
        .any(|f| f.is_focused(window))
    })
}

#[gpui::test]
fn home_is_one_column_inside_the_window_and_clear_of_its_rows(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    call(
        &lib,
        "fact.put",
        json!({ "book": book, "key": "叙事视角", "value": "第三人称，紧贴主角，一章一个人" }),
    );
    let (_, _, cx) = open(cx, &lib, &book);
    wait(cx, "its line", |cx| {
        cx.debug_bounds("v3-home-facts-slip").is_some()
    });
    let (head, foot) = room(cx);
    assert!(head > 0.0 && foot > 0.0);
    assert!(seen(cx, "v3-home-title").top() >= px(head));
    // In the prototype's order, each under the one before it.
    let order = [
        "v3-home-title",
        "v3-home-synopsis",
        "v3-home-numbers",
        "v3-home-continue",
        "v3-home-book",
        "v3-home-facts",
        "v3-home-project-template",
    ];
    let tops: Vec<_> = order.iter().map(|s| seen(cx, s).top()).collect();
    assert!(tops.is_sorted(), "{tops:?}");
    for part in order {
        inside(cx, part);
    }
    // The three numbers stand in one row.
    let words = seen(cx, "v3-home-words").top();
    assert_eq!(seen(cx, "v3-home-today-count").top(), words);
    assert_eq!(seen(cx, "v3-home-streak").top(), words);
    inside(cx, "v3-home-streak");
    assert_eq!(
        seen(cx, "v3-home-streak-今天还没写").left(),
        seen(cx, "v3-home-streak").left()
    );
    for row in [
        "v3-home-continue-0-row",
        "v3-home-open-whole-book",
        "v3-home-fact-add",
        "v3-home-template-open",
    ] {
        assert!(seen(cx, row).size.height >= px(44.0), "{row}");
        inside(cx, row);
    }
    to_the_end(cx);
    assert!(seen(cx, "v3-home-title").bottom() < px(head));
    assert!(seen(cx, "v3-home-template-open").bottom() <= px(H - foot));
    lib.close();
}

#[gpui::test]
fn opening_home_never_brings_the_keyboard_up(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    // `open` asks for the caret in the name, as a new project does.
    let (_, home, cx) = open(cx, &lib, &book);
    assert!(nothing_typed(&home, cx));
    assert!(cx.debug_bounds("v3-home-title-input").is_none());
    // The name is read here, not typed in.
    tap(cx, "v3-home-title");
    assert!(nothing_typed(&home, cx));
    lib.close();
}

#[gpui::test]
fn a_tile_opens_the_left_column_at_its_tab(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let (ws, _, cx) = open(cx, &lib, &book);
    let (entry, tab) = ws.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        v.roots
            .iter()
            .find_map(|root| {
                let tab = v.project.tabs.iter().find(|tab| {
                    matches!(&tab.mount,
                        dr_workspace::commands::v3::types::TabMount::Entry { entry } if entry == root)
                })?;
                Some((root.clone(), tab.id.clone()))
            })
            .expect("a top entry has a Tab")
    });
    let tile: &'static str = Box::leak(format!("v3-home-entry-{entry}").into_boxed_str());
    tap(cx, tile);
    pump(cx);
    assert_eq!(
        ws.read_with(cx, |ws, cx| ws.stand(cx)),
        Stand::Side(Side::Left)
    );
    let selected = ws.read_with(cx, |ws, cx| {
        ws.v3_sidebar.as_ref().unwrap().read(cx).state(cx)["selected"].clone()
    });
    assert_eq!(selected, json!(tab));
    lib.close();
}

#[gpui::test]
fn a_line_of_the_project_is_written_and_removed_from_a_card(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let (_, home, cx) = open(cx, &lib, &book);
    let facts = |lib: &Library| {
        call(lib, "fact.list", json!({ "book": book }))
            .as_array()
            .unwrap()
            .clone()
    };
    let before = facts(&lib).len();
    tap(cx, "v3-home-fact-add");
    assert_eq!(
        home.read_with(cx, |h, _| h.card().cloned()),
        Some(HomeCard::AddFact)
    );
    // It opens to be typed in.
    cx.simulate_input("语言");
    pump(cx);
    let card = seen(cx, "v3-home-card-card");
    let (_, foot) = room(cx);
    assert!(card.left() >= px(0.0) && card.right() <= px(W) && card.bottom() <= px(H - foot));
    tap(cx, "v3-home-fact-put");
    wait(cx, "written", |_| facts(&lib).len() == before + 1);
    assert!(home.read_with(cx, |h, _| h.card().is_none()));
    let id = facts(&lib)
        .iter()
        .find(|f| f["key"] == "语言")
        .expect("the line")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let line: &'static str = Box::leak(format!("v3-home-fact-{id}").into_boxed_str());
    wait(cx, "shown", |cx| cx.debug_bounds(line).is_some());
    tap(cx, line);
    tap(cx, "v3-home-fact-remove");
    wait(cx, "removed", |_| facts(&lib).len() == before);
    assert!(home.read_with(cx, |h, _| h.card().is_none()));
    lib.close();
}

fn template_page(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    tap(cx, "v3-home-template-open");
    wait(cx, "the page", |cx| {
        cx.debug_bounds("v3-home-template-page").is_some()
    });
    assert!(ws.read_with(cx, |ws, _| {
        ws.dialog
            .clone()
            .is_some_and(|d| d.downcast::<HomePages>().is_ok())
    }));
}

#[gpui::test]
fn the_template_line_opens_a_page_whose_switches_and_goals_write(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let (ws, home, cx) = open(cx, &lib, &book);
    template_page(&ws, cx);
    assert!(nothing_typed(&home, cx));
    let (head, _) = room(cx);
    for row in [
        "v3-home-has-book",
        "v3-home-daily-target",
        "v3-home-word-target",
        "v3-home-proactive",
        "v3-home-structure",
        "v3-home-for-agent",
        "v3-home-save-project-template",
    ] {
        let at = seen(cx, row);
        assert!(at.size.height >= px(44.0) && at.top() >= px(head), "{row}");
        inside(cx, row);
    }

    // 每日目标, typed in a card: what is typed replaces the old goal.
    let project = |lib: &Library| call(lib, "project.get", json!({ "book": book }));
    let old = project(&lib)["book"]["daily_word_target"].clone();
    tap(cx, "v3-home-daily-target");
    cx.simulate_input("777");
    pump(cx);
    let card = seen(cx, "v3-home-goal-card");
    assert!(card.left() >= px(0.0) && card.right() <= px(W) && card.bottom() <= px(H));
    tap(cx, "v3-home-goal-cancel");
    assert!(cx.debug_bounds("v3-home-goal-input").is_none());
    assert_eq!(project(&lib)["book"]["daily_word_target"], old);
    tap(cx, "v3-home-daily-target");
    cx.simulate_input("2400");
    tap(cx, "v3-home-goal-save");
    wait(cx, "the daily goal", |_| {
        project(&lib)["book"]["daily_word_target"] == 2_400
    });
    // Leaving the card stores too, as leaving the desktop's field does.
    tap(cx, "v3-home-word-target");
    cx.simulate_input("90000");
    pump(cx);
    let veil = point(px(W / 2.0), px(80.0));
    touch(cx, TouchPhase::Started, veil);
    touch(cx, TouchPhase::Ended, veil);
    wait(cx, "the book's goal", |_| {
        project(&lib)["book"]["word_target"] == 90_000
    });
    assert!(nothing_typed(&home, cx));

    // 成书 off takes the goals' lines away.
    tap(cx, "v3-home-has-book");
    wait(cx, "no book", |cx| {
        project(&lib)["book"].is_null() && cx.debug_bounds("v3-home-word-target").is_none()
    });
    tap(cx, "v3-home-has-book");
    wait(cx, "a book again", |cx| {
        project(&lib)["book"]["word_target"] == 90_000
            && cx.debug_bounds("v3-home-word-target").is_some()
    });

    // 主动建议 is the setting the Agent's page has.
    let on = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| Settings::read(cx).bool(registry::AGENT_PROACTIVE))
    };
    let was = on(cx);
    tap(cx, "v3-home-proactive");
    assert_eq!(on(cx), !was);
    tap(cx, "v3-home-proactive");
    assert_eq!(on(cx), was);

    // Back is Home.
    tap(cx, "v3-home-template-page-back");
    wait(cx, "home", |cx| {
        ws.read_with(cx, |ws, _| ws.dialog.is_none())
    });
    lib.close();
}

#[gpui::test]
fn without_the_agent_the_template_page_has_nothing_of_it(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let (ws, _home, cx) = open(cx, &lib, &book);
    cx.update(|_, cx| dr_ui::agent::set_shown(false, cx));
    template_page(&ws, cx);
    seen(cx, "v3-home-has-book");
    seen(cx, "v3-home-structure");
    for gone in ["v3-home-proactive", "v3-home-for-agent"] {
        assert!(cx.debug_bounds(gone).is_none(), "{gone}");
    }
    lib.close();
}

#[gpui::test]
fn what_the_agent_is_told_is_a_page_of_its_own(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    call(
        &lib,
        "project.update",
        json!({ "book": book, "agent": { "name": "阿砚", "description": "校对", "instructions": "" } }),
    );
    let (ws, home, cx) = open(cx, &lib, &book);
    template_page(&ws, cx);
    tap(cx, "v3-home-for-agent");
    seen(cx, "v3-home-agent-page");
    // Opened to be read: the keyboard comes with a tap in the field.
    assert!(nothing_typed(&home, cx));
    let save = seen(cx, "v3-home-agent-save");
    assert!(save.bottom() <= px(H) && save.left() >= px(0.0) && save.right() <= px(W));
    tap(cx, "v3-home-agent-instructions-input");
    assert!(!nothing_typed(&home, cx));
    cx.simulate_input("别替我改对白。");
    tap(cx, "v3-home-agent-save");
    let agent = |lib: &Library| call(lib, "project.get", json!({ "book": book }))["agent"].clone();
    wait(cx, "told", |_| {
        agent(&lib)["instructions"] == "别替我改对白。"
    });
    // The two lines the page does not show stay as they were.
    assert_eq!(agent(&lib)["name"], "阿砚");
    assert_eq!(agent(&lib)["description"], "校对");
    // It went back to 项目模板.
    wait(cx, "back", |cx| {
        cx.debug_bounds("v3-home-agent-page").is_none()
            && cx.debug_bounds("v3-home-template-page").is_some()
    });
    lib.close();
}

#[gpui::test]
fn the_structure_line_opens_the_page_over_the_workspace(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let (ws, _, cx) = open(cx, &lib, &book);
    template_page(&ws, cx);
    let stood = ws.read_with(cx, |ws, cx| ws.stand(cx));
    tap(cx, "v3-home-structure");
    wait(cx, "the structure", |cx| {
        ws.read_with(cx, |ws, _| {
            ws.dialog.is_none() && ws.overs().eq([&Over::Structure])
        })
    });
    // The way back leads to Project Home, which stood still under it.
    ws.update_in(cx, |ws, window, cx| ws.over_back(window, cx));
    wait(cx, "Project Home", |cx| {
        ws.read_with(cx, |ws, _| !ws.has_over() && ws.dialog.is_none())
    });
    assert_eq!(ws.read_with(cx, |ws, cx| ws.stand(cx)), stood);
    lib.close();
}

#[gpui::test]
fn a_template_is_saved_from_a_page_and_leads_back(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed();
    let (ws, _, cx) = open(cx, &lib, &book);
    let templates = |lib: &Library| {
        call(lib, "project_template.list", json!({}))
            .as_array()
            .map_or(0, Vec::len)
    };
    let before = templates(&lib);
    template_page(&ws, cx);
    tap(cx, "v3-home-save-project-template");
    wait(cx, "the project read", |cx| {
        cx.debug_bounds("v3-save-template-page").is_some()
            && cx
                .debug_bounds("v3-save-tpl-tree")
                .is_some_and(|t| t.size.height > px(80.0))
    });
    for part in [
        "v3-save-tpl-name",
        "v3-save-tpl-description",
        "v3-save-tpl-tree",
        "v3-save-tpl-submit",
        "v3-save-tpl-overwrite",
    ] {
        inside(cx, part);
    }
    assert!(seen(cx, "v3-save-tpl-submit").bottom() <= px(H));
    tap(cx, "v3-save-tpl-submit");
    wait(cx, "saved", |cx| {
        templates(&lib) == before + 1 && cx.debug_bounds("v3-save-template-page").is_none()
    });
    // Back over 项目模板, not at Home.
    seen(cx, "v3-home-template-page");
    lib.close();
}
