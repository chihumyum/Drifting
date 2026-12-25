//! A template on a phone (`docs/rust-rewrite/phone.md`): a page over the
//! workspace, each of its modules a page over that. A switch, a field and
//! 「保存」 write what the desktop's editor writes; a new template is stored
//! once something is changed in it; one of my modules opens its workbench.
//! The modules are dr-testkit's samples.

use std::time::{Duration, Instant};

use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace as Shell,
    nav::{Open, Target},
    pages::PageViewHost,
    v3::Rendered,
    workspace::over::Over,
};
use dr_workspace::{Actor, Workspace};
use gpui::{
    AppContext as _, Context, Entity, IntoElement, Pixels, PlatformInput, Point, Render,
    TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, Window, div, px, size,
};
use serde_json::{Value, json};

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

struct Env {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: String,
    mine: String,
}

/// A book with a template of its own: prose, key-value fields and one of my
/// modules.
fn env() -> Env {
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
    let ws = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    let value: Value = dr_testkit::samples::MODULE_FILES
        .iter()
        .find(|(n, _)| *n == "foreshadowing")
        .map(|(_, raw)| serde_json::from_str(raw).unwrap())
        .unwrap();
    let mine = call(&ws, "custom_module.create", json!({"value": value}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &ws,
        "entry_template.put",
        json!({"book": book, "template": {
            "id": "tpl-phone", "name": "人物", "modules": [
                {"id": "m-prose", "kind": "prose", "name": "正文"},
                {"id": "m-kv", "kind": "kv", "name": "档案", "config": {"defs": [
                    {"id": "f-age", "name": "年龄", "field_type": "number"},
                    {"id": "f-side", "name": "阵营", "field_type": "select", "options": ["守", "攻"]}
                ]}},
                {"id": "m-mine", "kind": "custom", "name": "伏笔追踪", "config": {"module": mine}}
            ]
        }}),
    );
    Env {
        _dir: dir,
        ws,
        book,
        mine,
    }
}

fn stored(e: &Env, id: &str) -> Option<Value> {
    call(&e.ws, "entry_template.list", json!({"book": e.book}))
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .cloned()
}

fn count(e: &Env) -> usize {
    call(&e.ws, "entry_template.list", json!({"book": e.book}))
        .as_array()
        .unwrap()
        .len()
}

const HEIGHT: f32 = 1500.0;

struct Bench;
impl Render for Bench {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn open<'a>(cx: &'a mut TestAppContext, e: &Env) -> (Entity<Shell>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        let _ = dr_ui::init(cx);
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: Some(dr_ui::Appearance::Light),
            },
            Services {
                library: Some(e.ws.clone()),
                book: Some(e.book.clone()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_ui::touch::set_phone(true, cx);
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        dr_shell::Settings::update(cx, |f| {
            f.set(
                dr_shell::settings::registry::REDUCE_MOTION,
                serde_json::json!(true),
                None,
            )
        })
        .unwrap();
        dr_shell::v3::set_custom_templates_enabled(true, cx);
        dr_view_templates::init(cx);
        dr_shell::pages::add_phone_page(cx, |target, _: PageViewHost, _, _, cx| {
            matches!(target, Target::Module(_)).then(|| Rendered::new(cx.new(|_| Bench)))
        });
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    // Tall enough that nothing has to be scrolled to.
    cx.simulate_resize(size(px(390.0), px(HEIGHT)));
    until(cx, "the book", |cx| {
        view.read_with(cx, |ws, _| ws.book.v3().is_some())
    });
    (view, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> Option<gpui::Bounds<gpui::Pixels>> {
    let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
    cx.debug_bounds(selector)
}

fn shown(cx: &mut VisualTestContext, selector: &str) -> bool {
    bounds(cx, selector).is_some()
}

fn until(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        draw(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn finger(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    let touch = TouchEvent {
        id: TouchId(1),
        phase,
        position: at,
        ..Default::default()
    };
    cx.update(|window, cx| window.dispatch_event(PlatformInput::Touch(touch), cx));
    draw(cx);
}

fn center(cx: &mut VisualTestContext, selector: &str) -> Point<Pixels> {
    until(cx, selector, |cx| shown(cx, selector));
    let at = bounds(cx, selector).unwrap().center();
    assert!(at.y < px(HEIGHT), "{selector} is in the window");
    at
}

fn tap(cx: &mut VisualTestContext, selector: &str) {
    let at = center(cx, selector);
    finger(cx, TouchPhase::Started, at);
    finger(cx, TouchPhase::Ended, at);
    draw(cx);
}

fn hold(cx: &mut VisualTestContext, selector: &str) {
    let at = center(cx, selector);
    finger(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(700));
    draw(cx);
    finger(cx, TouchPhase::Ended, at);
}

fn template(view: &Entity<Shell>, cx: &mut VisualTestContext) {
    let target = Target::Template("tpl-phone".parse().unwrap());
    view.update(cx, |ws, cx| ws.open(target, Open::KEEP, cx));
    until(cx, "the template's page", |cx| shown(cx, "k5-template"));
}

fn overs(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<Over> {
    view.read_with(cx, |ws, _| ws.overs().cloned().collect())
}

#[gpui::test]
fn the_switches_and_a_module_store_what_the_desktop_stores(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    template(&view, cx);
    let before = stored(&e, "tpl-phone").unwrap();
    assert_ne!(before["level"], json!(true));

    for switch in ["k5-toggle-level", "k5-toggle-accept", "k5-toggle-linkable"] {
        tap(cx, switch);
    }
    // Nothing is stored before 「保存」 (or the way back).
    assert_eq!(stored(&e, "tpl-phone").unwrap(), before);

    // A module's page over the template's: its fields' types in a card.
    tap(cx, "k5-module-m-kv");
    assert!(shown(cx, "k5-module-page"));
    assert!(shown(cx, "k5-template"), "the page under it goes on");
    tap(cx, "k5-field-type-m-kv-f-age");
    // 文本 is the first of the field types.
    tap(cx, "k5-type-sheet-0");
    assert!(!shown(cx, "k5-type-sheet-card"));
    tap(cx, "k5-module-page-back");
    assert!(!shown(cx, "k5-module-page"));

    // Prose: out of the word count.
    tap(cx, "k5-module-m-prose");
    tap(cx, "k5-in-book-toggle-m-prose");
    tap(cx, "k5-module-page-back");

    tap(cx, "k5-save");
    until(cx, "the template stored and its page gone", |cx| {
        view.read_with(cx, |ws, _| !ws.has_over())
    });
    let now = stored(&e, "tpl-phone").unwrap();
    assert_eq!(now["level"], json!(true));
    assert_eq!(now["settings"]["accept"], json!(true));
    assert_eq!(now["linkable"], json!(false));
    let module = |id: &str| {
        now["modules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(
        module("m-kv")["config"]["defs"][0]["field_type"],
        json!("text")
    );
    let was = before["modules"][0]["config"]["in_book"].clone();
    assert_ne!(module("m-prose")["config"]["in_book"], was);
}

/// A page left without 「保存」 stores what was changed, as the structure's
/// floating panel does.
#[gpui::test]
fn the_way_back_stores_what_was_changed(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    template(&view, cx);
    tap(cx, "k5-toggle-level");
    tap(cx, "k5-template-back");
    assert!(overs(&view, cx).is_empty());
    until(cx, "the template stored", |_| {
        stored(&e, "tpl-phone").unwrap()["level"] == json!(true)
    });
}

#[gpui::test]
fn a_module_is_put_in_from_a_card_and_taken_out_from_a_held_row(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    template(&view, cx);
    tap(cx, "k5-add-module");
    // My module is in the template already, the built-in ones are offered.
    assert!(!shown(cx, &format!("k5-pick-module-{}", e.mine)));
    assert!(shown(cx, "k5-pick-prose") && shown(cx, "k5-pick-kv"));
    tap(cx, "k5-pick-patches");
    assert!(!shown(cx, "k5-add-sheet-card"));

    hold(cx, "k5-module-m-kv");
    assert!(
        !shown(cx, "k5-module-page"),
        "a hold is not a tap when the finger lifts"
    );
    tap(cx, "k5-remove-module");
    assert!(!shown(cx, "k5-module-m-kv"));
    assert!(!shown(cx, "k5-module-sheet-card"));

    tap(cx, "k5-save");
    until(cx, "the template stored", |_| {
        let kinds: Vec<Value> = stored(&e, "tpl-phone").unwrap()["modules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["kind"].clone())
            .collect();
        kinds == [json!("prose"), json!("custom"), json!("patches")]
    });
}

#[gpui::test]
fn one_of_my_modules_opens_its_workbench_over_the_template(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    template(&view, cx);
    tap(cx, "k5-module-m-mine");
    assert_eq!(
        overs(&view, cx),
        [
            Over::Template(Some("tpl-phone".into())),
            Over::Module(e.mine.parse().unwrap())
        ]
    );
}

#[gpui::test]
fn a_new_template_is_stored_once_something_is_changed_in_it(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    let before = count(&e);
    let new = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |ws, cx| ws.new_template_in_structure(window, cx)));
        until(cx, "the new template's page", |cx| shown(cx, "k5-template"));
    };
    new(&view, cx);
    tap(cx, "k5-template-back");
    draw(cx);
    assert_eq!(count(&e), before, "nothing was changed, nothing is stored");

    new(&view, cx);
    tap(cx, "k5-toggle-level");
    tap(cx, "k5-save");
    until(cx, "the new template stored", |_| count(&e) == before + 1);
}

/// 「写给 Agent」 is a page of its own over the template's.
#[gpui::test]
fn what_the_agent_reads_is_written_on_its_own_page(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = open(cx, &e);
    template(&view, cx);
    tap(cx, "k5-for-agent");
    assert!(shown(cx, "k5-agent-page"));
    tap(cx, "k5-input-AgentInstructions");
    cx.simulate_input("只写他自己知道的事");
    draw(cx);
    tap(cx, "k5-agent-page-back");
    tap(cx, "k5-template-back");
    until(cx, "the template stored", |_| {
        stored(&e, "tpl-phone").unwrap()["agent"]
            .to_string()
            .contains("只写他自己知道的事")
    });
}
