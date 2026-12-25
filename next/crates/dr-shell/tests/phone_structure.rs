//! 结构 on a phone (docs/rust-rewrite/phone.md): a page over the paper with
//! the levels and the templates, a level's settings as a page over that,
//! templates and modules as pages and never as papers. What a row writes is
//! what the desktop's settings write.
use std::time::{Duration, Instant};

use dr_shell::{
    Services, Settings, SettingsFile, ShellInfo, Workspace as Shell,
    book::v3::BookV3,
    nav::{Open, Target},
    settings::registry,
    v3::{self, Rendered},
    workspace::{FillPlace, over::Over, phone::stand::Stand},
};
use dr_workspace::Workspace;
use gpui::{
    AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement, Pixels,
    PlatformInput, Point, Render, Styled as _, TestAppContext, TouchEvent, TouchId, TouchPhase,
    VisualTestContext, Window, div, point, px, size,
};
use serde_json::json;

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

struct DummyPart;
impl Render for DummyPart {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Stands for the template editor (`dr-view-templates` draws it).
struct Editor;
impl Render for Editor {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .debug_selector(|| "template-editor".into())
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    id: &str,
    phone: bool,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        let _ = dr_ui::init(cx);
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(id.to_owned()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        for display in ["list", "board", "grid", "island", "compact"] {
            v3::add_level_display(cx, display, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
        }
        v3::add_level_settings(cx, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
        v3::set_custom_templates_enabled(true, cx);
        v3::add_template_creator(cx, |host, window, cx| {
            host.workspace
                .update(cx, |ws, cx| ws.new_template_in_structure(window, cx))
                .ok();
        });
        v3::add_compact_template_editor(cx, |_, _, cx| Some(Rendered::new(cx.new(|_| Editor))));
        dr_ui::touch::set_phone(phone, cx);
        Settings::update(cx, |f| f.set(registry::REDUCE_MOTION, json!(true), None)).unwrap();
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(if phone {
        size(px(393.0), px(852.0))
    } else {
        size(px(1600.0), px(1000.0))
    });
    wait(&view, cx, "the book", |v| !v.templates.is_empty());
    (view, cx)
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn wait(
    view: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&BookV3) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pump(cx);
        if view.read_with(cx, |ws, _| ws.book.v3().is_some_and(&done)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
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

fn swipe_up(cx: &mut VisualTestContext, from: f32) {
    let at = |t: f32| point(px(200.0), px(from - 300.0 * t));
    touch(cx, TouchPhase::Started, at(0.0));
    for i in 1..=8 {
        touch(cx, TouchPhase::Moved, at(i as f32 / 8.0));
    }
    // Resting before it lifts: nothing coasts on.
    std::thread::sleep(Duration::from_millis(120));
    touch(cx, TouchPhase::Moved, at(1.0));
    touch(cx, TouchPhase::Ended, at(1.0));
}

fn seen(cx: &mut VisualTestContext, selector: &str) -> Option<Bounds<Pixels>> {
    pump(cx);
    cx.debug_bounds(Box::leak(selector.to_owned().into_boxed_str()))
}

fn tap(cx: &mut VisualTestContext, selector: &str) {
    let at = seen(cx, selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
        .center();
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
    pump(cx);
}

fn structure(view: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.open_template_structure(window, cx)));
    pump(cx);
}

fn overs(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<Over> {
    view.read_with(cx, |ws, _| ws.overs().cloned().collect())
}

/// A level nothing lives in, and one something does, as the list has them.
fn levels(view: &Entity<Shell>, cx: &mut VisualTestContext) -> (String, String) {
    view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        let rows = v3::template_structure::level_rows(v);
        let find = |full: bool| {
            rows.iter()
                .find(|(id, _)| v.entry(id).unwrap().level && v.has_below(id) == full)
                .map(|(id, _)| id.clone())
        };
        let full = find(true).expect("a level with entries");
        (find(false).unwrap_or_else(|| full.clone()), full)
    })
}

#[gpui::test]
fn the_structure_is_a_page_over_the_paper(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id, true);
    let front = view.read_with(cx, |ws, _| ws.nav.current().cloned());
    structure(&view, cx);
    assert_eq!(overs(&view, cx), [Over::Structure]);
    let page = seen(cx, "phone-structure").expect("the page");
    assert_eq!(page.size, size(px(393.0), px(852.0)), "over the window");
    assert_eq!(
        view.read_with(cx, |ws, cx| (ws.stand(cx), ws.filled())),
        (Stand::Paper, None),
        "no column fills under it"
    );

    // One line for each level, those living in another further in.
    let rows = view.read_with(cx, |ws, _| {
        v3::template_structure::level_rows(ws.book.v3().unwrap())
    });
    assert!(!rows.is_empty());
    for (id, _) in &rows {
        let row = seen(cx, &format!("phone-structure-level-{id}")).expect("its line");
        assert!(row.size.height >= px(44.0), "a finger's height");
    }

    tap(cx, "phone-structure-back");
    assert!(overs(&view, cx).is_empty());
    assert!(seen(cx, "phone-structure").is_none());
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.current().cloned()),
        front,
        "the paper under it is the one that was there"
    );
}

#[gpui::test]
fn a_level_opens_its_settings_and_a_switch_writes_what_the_desktop_writes(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id, true);
    let (_, level) = levels(&view, cx);
    structure(&view, cx);
    tap(cx, &format!("phone-structure-level-{level}"));
    assert_eq!(
        overs(&view, cx),
        [Over::Structure, Over::Level(level.clone())]
    );

    let accept = |v: &BookV3| v.levels[&level].settings.accept;
    let before = view.read_with(cx, |ws, _| accept(ws.book.v3().unwrap()));
    tap(cx, "phone-level-accept");
    wait(&view, cx, "the switch", |v| accept(v) != before);
    view.read_with(cx, |ws, _| {
        let entry = ws.book.v3().unwrap().entry(&level).unwrap().clone();
        assert_eq!(
            entry.overrides.unwrap().accept,
            Some(!before),
            "the level's own setting, over its template"
        );
    });

    let link = |v: &BookV3| v.levels[&level].settings.auto_link;
    let before = view.read_with(cx, |ws, _| link(ws.book.v3().unwrap()));
    tap(cx, "phone-level-autolink");
    wait(&view, cx, "the links below", |v| link(v) != before);

    // What it shows as: picked from a card, and given back to the template.
    let display = |v: &BookV3| v.levels[&level].settings.display.clone();
    let of_template = view.read_with(cx, |ws, _| display(ws.book.v3().unwrap()));
    tap(cx, "phone-level-display");
    assert!(seen(cx, "phone-level-choice-card").is_some());
    let other = if of_template == "grid" {
        "list"
    } else {
        "grid"
    };
    tap(
        cx,
        &format!("phone-level-choice-{}", usize::from(other == "grid")),
    );
    wait(&view, cx, "the display", |v| display(v) == other);
    assert!(
        seen(cx, "phone-level-choice-card").is_none(),
        "picked, it goes"
    );
    tap(cx, "phone-level-display");
    tap(cx, "phone-level-choice-4");
    wait(&view, cx, "the template's again", |v| {
        display(v) == of_template
            && v.entry(&level)
                .unwrap()
                .overrides
                .as_ref()
                .is_none_or(|o| o.display.is_none())
    });
    assert_eq!(overs(&view, cx).len(), 2, "still on the level's page");
}

#[gpui::test]
fn templates_and_modules_open_as_pages_and_not_as_papers(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id, true);
    let papers = view.read_with(cx, |ws, _| ws.nav.tabs().len());
    let (_, level) = levels(&view, cx);
    let template = view.read_with(cx, |ws, _| {
        ws.book
            .v3()
            .unwrap()
            .template_of(&level)
            .unwrap()
            .id
            .clone()
    });

    // From the level's page.
    structure(&view, cx);
    tap(cx, &format!("phone-structure-level-{level}"));
    tap(cx, "phone-level-template");
    assert_eq!(
        overs(&view, cx).last(),
        Some(&Over::Template(Some(template.clone())))
    );
    assert!(seen(cx, "template-editor").is_some());

    // From anywhere that opens a template.
    cx.update(|window, cx| {
        view.update(cx, |ws, cx| {
            while ws.over_back(window, cx) {}
            let target = Target::from_key(&format!("template:{template}")).unwrap();
            ws.open(target, Open::KEEP, cx);
        })
    });
    pump(cx);
    assert_eq!(overs(&view, cx), [Over::Template(Some(template))]);
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.tabs().len()),
        papers,
        "no paper of its own"
    );

    // Opening a paper takes the pages away: it is the paper one asked for.
    let entry = Target::from_key(&format!("entry:{level}")).unwrap();
    cx.update(|_, cx| view.update(cx, |ws, cx| ws.open(entry.clone(), Open::KEEP, cx)));
    pump(cx);
    assert!(overs(&view, cx).is_empty());
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.current().cloned()),
        Some(entry)
    );
}

#[gpui::test]
fn the_switch_lists_the_templates_and_a_new_one_is_at_the_foot(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id, true);
    structure(&view, cx);
    tap(cx, "phone-structure-face-templates");
    let templates: Vec<String> = view.read_with(cx, |ws, _| {
        ws.book
            .v3()
            .unwrap()
            .templates
            .iter()
            .filter(|t| t.deleted_at.is_none())
            .map(|t| t.id.clone())
            .collect()
    });
    for id in &templates {
        assert!(
            seen(cx, &format!("phone-structure-template-{id}")).is_some(),
            "every template has a line"
        );
    }
    let foot = seen(cx, "phone-structure-new-template").unwrap().top();
    let first = templates
        .iter()
        .find(|id| {
            let row = seen(cx, &format!("phone-structure-template-{id}")).unwrap();
            row.bottom() < foot
        })
        .expect("one above the button");
    tap(cx, &format!("phone-structure-template-{first}"));
    assert_eq!(
        overs(&view, cx).last(),
        Some(&Over::Template(Some(first.clone())))
    );
    cx.update(|window, cx| view.update(cx, |ws, cx| ws.over_back(window, cx)));
    // The button stays where it is while the list moves under it.
    let at = seen(cx, "phone-structure-new-template").unwrap();
    swipe_up(cx, 500.0);
    assert_eq!(seen(cx, "phone-structure-new-template").unwrap(), at);
    tap(cx, "phone-structure-new-template");
    assert_eq!(
        overs(&view, cx),
        [Over::Structure, Over::Template(None)],
        "a new one, stored once something is changed in it"
    );
}

#[gpui::test]
fn a_page_whose_thing_is_gone_goes_with_it(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id, true);
    let (level, _) = levels(&view, cx);
    structure(&view, cx);
    tap(cx, &format!("phone-structure-level-{level}"));
    assert_eq!(overs(&view, cx).len(), 2);
    lib.call(
        &dr_workspace::Actor::User,
        "entry.trash",
        json!({ "book": id, "id": level }),
    )
    .unwrap();
    wait(&view, cx, "the level to go", |v| v.entry(&level).is_none());
    assert_eq!(overs(&view, cx), [Over::Structure]);
}

#[gpui::test]
fn on_a_desktop_the_structure_fills_the_left_column(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id, false);
    structure(&view, cx);
    assert!(view.read_with(cx, |ws, _| ws.is_filled(FillPlace::Left)));
    assert!(overs(&view, cx).is_empty());
    assert!(seen(cx, "phone-structure").is_none());
    // 「返回」 leads back out. The panel is still held while its button is
    // pressed, and leaving the fill reads it: this used to crash.
    let back = seen(cx, "v5-templates-back").expect("the way back");
    cx.simulate_click(back.center(), gpui::Modifiers::default());
    pump(cx);
    assert!(!view.read_with(cx, |ws, _| ws.is_filled(FillPlace::Left)));
    structure(&view, cx);
    let template = view.read_with(cx, |ws, _| ws.book.v3().unwrap().templates[0].id.clone());
    let target = Target::from_key(&format!("template:{template}")).unwrap();
    cx.update(|_, cx| view.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx)));
    pump(cx);
    assert!(overs(&view, cx).is_empty());
    assert_eq!(
        view.read_with(cx, |ws, _| ws.nav.current().cloned()),
        Some(target),
        "a paper of its own, as before"
    );
}
