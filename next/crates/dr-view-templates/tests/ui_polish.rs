//! UP (visual polish): the full template editor clears the title bar's
//! band, and every module kind has a name in the interface's language.
use std::time::{Duration, Instant};

use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace as Shell,
    nav::{Open, Target},
    v3::{self, Rendered},
};
use dr_workspace::Workspace;
use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, VisualTestContext,
    Window, div, px, size,
};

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

fn open<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    id: &str,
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
                forced_appearance: Some(dr_ui::Appearance::Light),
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
        // Panels open and fill at once: the clicks land where they are drawn.
        dr_shell::Settings::update(cx, |f| {
            f.set(
                dr_shell::settings::registry::REDUCE_MOTION,
                serde_json::json!(true),
                None,
            )
        })
        .unwrap();
        for display in ["list", "board", "grid", "island", "compact"] {
            v3::add_level_display(cx, display, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
        }
        v3::add_level_settings(cx, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
        dr_view_templates::init(cx);
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1600.0), px(1000.0)));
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
    done: impl Fn(&Shell, &App) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pump(cx);
        if view.read_with(cx, |ws, cx| done(ws, cx)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[gpui::test]
fn the_full_template_editor_starts_below_the_title_bar(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let template = view.read_with(cx, |ws, _| {
        ws.book.v3().unwrap().templates.first().unwrap().id.clone()
    });
    view.update(cx, |ws, cx| {
        ws.open(Target::Template(template.parse().unwrap()), Open::KEEP, cx)
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let head = loop {
        pump(cx);
        if let Some(head) = cx.debug_bounds("k5-head") {
            break head;
        }
        assert!(Instant::now() < deadline, "the template editor's head");
    };
    // The Tab dock's marks and pills sit in the title bar's band over the
    // paper; the head's name, 已保存, 还原 and 保存 sat in it too.
    assert!(
        head.top() >= px(dr_shell::workspace::TITLEBAR_HEIGHT),
        "the head starts at {:?}",
        head.top()
    );
}

#[gpui::test]
fn every_module_kind_has_a_name(cx: &mut TestAppContext) {
    cx.update(|cx| {
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        for kind in dr_model::v3::ModuleKind::KNOWN {
            let label = dr_view_templates::type_label(kind, cx);
            assert_ne!(label.as_ref(), *kind, "{kind} shows as its code");
        }
        assert_eq!(dr_view_templates::type_label("media", cx).as_ref(), "媒体");
    });
}

/// Drawn in the template editor: a field's type and the level's settings are
/// selects of words, with the one fold at their end and no chevron before
/// the name (they read 「v 别名 v」).
#[gpui::test]
fn the_template_editors_word_selects_draw_one_fold(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let (level, (fields_tpl, module, field)) = view.read_with(cx, |ws, _| {
        let v = ws.book.v3().unwrap();
        let level = v.templates.iter().find(|t| t.level).unwrap().id.clone();
        let field = v
            .templates
            .iter()
            .find_map(|t| {
                t.modules
                    .iter()
                    .find(|m| m.kind == "fields" && !m.config.defs.is_empty())
                    .map(|m| (t.id.clone(), m.id.clone(), m.config.defs[0].id.clone()))
            })
            .unwrap();
        (level, field)
    });
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    for (template, select) in [
        (fields_tpl, leak(format!("k5-field-type-{module}-{field}"))),
        (level, "k5-home"),
    ] {
        view.update(cx, |ws, cx| {
            ws.open(Target::Template(template.parse().unwrap()), Open::KEEP, cx)
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        while cx.debug_bounds(select).is_none() {
            pump(cx);
            assert!(Instant::now() < deadline, "{select} drawn");
        }
        assert!(
            cx.debug_bounds(leak(format!("{select}-mark"))).is_none(),
            "{select} draws a mark before its name"
        );
    }
}

/// Clicking the template editor's colour swatch invokes the colour picker,
/// syncs the hex value into the draft and reveals the reset button; clicking
/// reset clears the colour again.
#[gpui::test]
fn the_template_editor_color_swatch_picks_and_resets_the_color(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    cx.update(|_, cx| {
        dr_ui::components::color::set_color_picker(cx, |_, on_pick, window, cx| {
            on_pick(dr_ui::tokens::color::Rgb::hex(0x336699), window, cx);
        });
    });
    let template = view.read_with(cx, |ws, _| {
        ws.book
            .v3()
            .unwrap()
            .templates
            .iter()
            .find(|t| t.color.is_none())
            .or_else(|| ws.book.v3().unwrap().templates.first())
            .unwrap()
            .id
            .clone()
    });
    view.update(cx, |ws, cx| {
        ws.open(Target::Template(template.parse().unwrap()), Open::KEEP, cx)
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let swatch = loop {
        pump(cx);
        if let Some(bounds) = cx.debug_bounds("k5-color-swatch") {
            break bounds;
        }
        assert!(Instant::now() < deadline, "k5-color-swatch drawn");
    };
    cx.simulate_click(swatch.center(), gpui::Modifiers::none());
    pump(cx);
    let reset = cx
        .debug_bounds("k5-color-reset")
        .expect("picking a colour should reveal k5-color-reset");
    // Save the picked colour and verify it reaches the book.
    let save = cx
        .debug_bounds("k5-save")
        .expect("k5-save should be rendered");
    cx.simulate_click(save.center(), gpui::Modifiers::none());
    wait(&view, cx, "saved template colour", |ws, _| {
        ws.book
            .v3()
            .and_then(|v| v.template(&template))
            .and_then(|t| t.color.as_deref())
            == Some("#336699")
    });
    // Reset clears the colour and hides the reset button.
    cx.simulate_click(reset.center(), gpui::Modifiers::none());
    pump(cx);
    assert!(
        cx.debug_bounds("k5-color-reset").is_none(),
        "resetting the colour should hide k5-color-reset"
    );
    let save = cx
        .debug_bounds("k5-save")
        .expect("k5-save should stay rendered");
    cx.simulate_click(save.center(), gpui::Modifiers::none());
    wait(&view, cx, "cleared template colour", |ws, _| {
        ws.book
            .v3()
            .and_then(|v| v.template(&template))
            .is_some_and(|t| t.color.is_none())
    });
    // X-ent2-2: the same thing changed elsewhere meanwhile: 保存 says so
    // beside itself, where it was pressed.
    let stored = view.read_with(cx, |ws, _| {
        ws.book.v3().unwrap().template(&template).unwrap().clone()
    });
    cx.simulate_click(swatch.center(), gpui::Modifiers::none());
    pump(cx);
    let mut theirs = stored.clone();
    theirs.color = Some("#112233".into());
    dr_view_templates::model::save(&lib, &id, Some(&stored), &theirs).unwrap();
    cx.simulate_click(save.center(), gpui::Modifiers::none());
    let deadline = Instant::now() + Duration::from_secs(10);
    let refused = loop {
        pump(cx);
        if let Some(bounds) = cx.debug_bounds("k5-refused") {
            break bounds;
        }
        assert!(Instant::now() < deadline, "k5-refused drawn");
    };
    let head = cx.debug_bounds("k5-head").unwrap();
    assert!(refused.top() >= head.top() && refused.bottom() <= head.bottom());
}
