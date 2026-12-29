//! Getting about in settings: its rail, its search, its keys and what a
//! screen reader finds there (the release test's findings, 2026-12-28).

use dr_shell::settings::{
    SettingsFile,
    panel::SettingsPanel,
    registry::{self, Section},
};
use dr_shell::{Services, ShellInfo, Workspace};
use dr_testkit::seed::{self, Preset};
use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext, point, px, size};

const VERSION: &str = "0.2.0-dev";

fn init(services: Services, cx: &mut TestAppContext) {
    cx.update(|cx| {
        let _ = dr_ui::init(cx);
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: VERSION,
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            services,
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
    });
}

fn draw(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn bounds(vcx: &mut VisualTestContext, selector: String) -> Option<Bounds<Pixels>> {
    vcx.debug_bounds(Box::leak(selector.into_boxed_str()))
}

fn page(cx: &mut TestAppContext) -> (Entity<SettingsPanel>, &mut VisualTestContext) {
    init(Services::default(), cx);
    let (panel, vcx) = cx.add_window_view(SettingsPanel::new);
    vcx.simulate_resize(size(px(1440.0), px(900.0)));
    draw(vcx);
    (panel, vcx)
}

/// X-wnd-5: a section already in the window's lower part stayed there.
#[gpui::test]
fn a_section_pressed_comes_to_the_top(cx: &mut TestAppContext) {
    let (_panel, vcx) = page(cx);
    for section in [Section::Keys, Section::Language, Section::Editor] {
        let row = bounds(vcx, format!("settings-rail-{}", section.slug())).unwrap();
        vcx.simulate_click(row.center(), Modifiers::default());
        draw(vcx);
        draw(vcx);
        let slip = bounds(vcx, format!("settings-slip-{}", section.slug())).unwrap();
        // The editor's preview stands between its name and its slip.
        let most = if section == Section::Editor {
            700.0
        } else {
            180.0
        };
        assert!(
            slip.top() > px(0.0) && slip.top() < px(most),
            "{}: {slip:?}",
            section.slug()
        );
    }
}

/// X-agt2-4: the page was blank, and 「选择文件」 on a button is no word.
#[gpui::test]
fn the_search_reads_the_buttons_and_says_when_nothing_is_there(cx: &mut TestAppContext) {
    let (panel, vcx) = page(cx);
    let words = vcx.update(|_, cx| {
        let word = registry::button_words("agent.history")[0];
        dr_shell::strings::t(cx, word).to_string()
    });
    let found = vcx.update(|_, cx| {
        dr_shell::settings::panel::search(&words, dr_shell::strings::Strings::get(cx))
    });
    assert_eq!(found, [(Section::Agent, Some(vec!["agent.history"]))]);
    panel.update(vcx, |panel, cx| panel.set_query("没有这个设置", cx));
    draw(vcx);
    assert!(bounds(vcx, "settings-nothing".into()).is_some());
    panel.update(vcx, |panel, cx| panel.set_query("", cx));
    draw(vcx);
    assert!(bounds(vcx, "settings-nothing".into()).is_none());
}

/// SET-035: 「app::OpenSettings」 was what the page called it, and ⌘B was
/// taken without a word though the text keeps it.
#[gpui::test]
fn a_key_already_taken_is_said_by_its_name(cx: &mut TestAppContext) {
    let (panel, vcx) = page(cx);
    let main = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    for (key, name) in [
        (",", "「设置」"),
        ("b", "「粗体」"),
        ("shift-h", "「高亮」"),
    ] {
        panel.update(vcx, |panel, cx| panel.record("toggleBottomTimeline", cx));
        vcx.simulate_keystrokes(&format!("{main}-{key}"));
        let (id, said) = panel.read_with(vcx, |panel, _| panel.conflict()).unwrap();
        assert_eq!(id, "toggleBottomTimeline");
        assert!(said.contains(name), "{said}");
    }
    let stored = vcx.update(|_, cx| dr_shell::Settings::read(cx).key_bindings());
    assert!(stored.is_empty(), "{stored:?}");
}

/// SET-005: Esc in an open list closed the page with it. X-jny-10: Esc in a
/// number did nothing at all.
#[gpui::test]
fn esc_closes_the_list_then_the_page_and_a_number_lets_it_by(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let made = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
    let lib = dr_workspace::Workspace::open_dir(dir.path(), VERSION).unwrap();
    made.write_to(lib.library()).unwrap();
    init(
        Services {
            library: Some(lib),
            ..Services::default()
        },
        cx,
    );
    let (view, vcx) = cx.add_window_view(Workspace::new);
    vcx.simulate_resize(size(px(1440.0), px(900.0)));
    vcx.update(|window, _| window.activate_window());
    let open = |vcx: &mut VisualTestContext| {
        view.update_in(vcx, |ws, window, cx| ws.open_settings(window, cx));
        draw(vcx);
        draw(vcx);
    };
    let there = |vcx: &mut VisualTestContext| view.read_with(vcx, |ws, _| ws.settings.is_some());

    open(vcx);
    let rail = bounds(vcx, "settings-rail-language".into()).unwrap();
    vcx.simulate_click(rail.center(), Modifiers::default());
    draw(vcx);
    draw(vcx);
    let select = bounds(vcx, registry::UI_LOCALE.into()).unwrap();
    vcx.simulate_click(select.center(), Modifiers::default());
    draw(vcx);
    draw(vcx);
    assert!(bounds(vcx, "select-choice-scroll".into()).is_some());
    vcx.simulate_keystrokes("escape");
    draw(vcx);
    assert!(bounds(vcx, "select-choice-scroll".into()).is_none());
    assert!(there(vcx), "the page stays");
    vcx.simulate_keystrokes("escape");
    draw(vcx);
    assert!(!there(vcx));

    open(vcx);
    vcx.update(|_, cx| {
        view.update(cx, |ws, cx| {
            let panel = ws.settings.clone().unwrap();
            panel.update(cx, |panel, cx| panel.set_query("字号", cx));
        })
    });
    draw(vcx);
    draw(vcx);
    let number = bounds(vcx, format!("{}-field", registry::FONT_SIZE)).unwrap();
    vcx.simulate_click(
        point(number.left() + px(14.0), number.center().y),
        Modifiers::default(),
    );
    let select_all = if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    };
    vcx.simulate_keystrokes(select_all);
    // Out of range: nothing takes effect yet.
    vcx.simulate_input("999");
    draw(vcx);
    vcx.simulate_keystrokes("escape");
    draw(vcx);
    assert!(there(vcx), "the number that was there comes back first");
    vcx.simulate_keystrokes("escape");
    draw(vcx);
    assert!(!there(vcx));
}

/// XPL-002: with only a keyboard, Tab did nothing in settings and none of
/// them could be changed.
#[gpui::test]
fn a_setting_is_changed_with_only_the_keyboard(cx: &mut TestAppContext) {
    use dr_shell::Settings;
    use gpui::AppContext as _;
    use serde_json::Value;

    init(Services::default(), cx);
    let (view, vcx) = cx.add_window_view(Workspace::new);
    vcx.simulate_resize(size(px(1440.0), px(900.0)));
    vcx.update(|window, _| window.activate_window());
    draw(vcx);
    // A key comes up too: GPUI presses what has the keyboard then.
    let key = |vcx: &mut VisualTestContext, key: &'static str| {
        vcx.simulate_keystrokes(key);
        draw(vcx);
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        vcx.simulate_event(gpui::KeyUpEvent { keystroke });
        draw(vcx);
        draw(vcx);
    };
    let value = |vcx: &mut VisualTestContext, key: &'static str| -> Value {
        let def = registry::find(key).unwrap();
        vcx.update(|_, cx| Settings::in_use(def, cx))
    };
    let on = |vcx: &mut VisualTestContext, selector: &str| {
        let ring = vcx.debug_bounds("keyboard-here");
        let at = bounds(vcx, selector.to_owned());
        matches!((ring, at), (Some(ring), Some(at)) if at.contains(&ring.center()))
    };
    let open = if cfg!(target_os = "macos") {
        "cmd-,"
    } else {
        "ctrl-,"
    };
    key(vcx, open);
    assert!(view.read_with(vcx, |ws, _| ws.settings.is_some()));

    // From the search, down the rail; Enter goes into the section.
    key(vcx, "tab");
    assert!(on(vcx, "settings-rail-appearance"));
    key(vcx, "enter");
    assert!(!on(vcx, "settings-rail-appearance"));
    let theme = value(vcx, registry::THEME);
    key(vcx, "right");
    assert_ne!(value(vcx, registry::THEME), theme, "the arrows choose");

    // On through the page: a switch far down comes into sight, and Space
    // turns it.
    let row = format!("settings-row-{}-control", registry::JUSTIFY);
    let mut steps = 0;
    while !on(vcx, &row) {
        key(vcx, "tab");
        steps += 1;
        assert!(steps < 120, "Tab never came to {row}");
    }
    let switch = bounds(vcx, row).unwrap();
    assert!(
        switch.top() > px(0.0) && switch.bottom() < px(900.0),
        "{switch:?}"
    );
    let was = value(vcx, registry::JUSTIFY);
    key(vcx, "space");
    assert_ne!(value(vcx, registry::JUSTIFY), was);

    // A dialog over the page is walked as the page is, and Esc closes it
    // alone: the keyboard is back on what opened it.
    let from = vcx.update(|window, cx| window.focused(cx));
    let asks = vcx.update(|_, cx| {
        let asks = cx.new(|_| Asks);
        dr_shell::dialogs::show(cx, asks.clone().into());
        asks.entity_id()
    });
    draw(vcx);
    draw(vcx);
    let mut seen = Vec::new();
    for _ in 0..3 {
        seen.extend(["asks-no", "asks-yes"].into_iter().find(|b| on(vcx, b)));
        key(vcx, "tab");
    }
    assert!(
        seen.contains(&"asks-no") && seen.contains(&"asks-yes"),
        "{seen:?}"
    );
    assert_ne!(vcx.update(|window, cx| window.focused(cx)), from);
    key(vcx, "escape");
    assert!(view.read_with(vcx, |ws, _| ws.dialog.is_none()), "{asks:?}");
    assert!(view.read_with(vcx, |ws, _| ws.settings.is_some()));
    assert_eq!(vcx.update(|window, cx| window.focused(cx)), from);

    // Esc closes the page.
    key(vcx, "escape");
    assert!(view.read_with(vcx, |ws, _| ws.settings.is_none()));
}

/// A dialog another crate shows ([`dr_shell::dialogs`]).
struct Asks;

impl gpui::Render for Asks {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use dr_ui::components::{Button, Dialog};
        let id = cx.entity_id();
        Dialog::new("asks", "?")
            .on_close(move |_, cx| dr_shell::dialogs::hide(cx, id))
            .action(Button::new("asks-no", "No").text())
            .action(Button::new("asks-yes", "Yes").primary())
    }
}

/// SET-004: the node with the setting's name could not be pressed, and the
/// one that could had no name.
#[gpui::test]
fn a_screen_reader_finds_one_switch_with_its_name(cx: &mut TestAppContext) {
    let (_panel, vcx) = page(cx);
    vcx.simulate_accessibility_activation();
    draw(vcx);
    draw(vcx);
    let label = vcx.update(|_, cx| {
        dr_shell::strings::t(cx, registry::find(registry::JUSTIFY).unwrap().label).to_string()
    });
    let tree = vcx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("the tree");
    let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
    let mut named = Vec::new();
    fn walk(v: &serde_json::Value, label: &str, out: &mut Vec<serde_json::Value>) {
        match v {
            serde_json::Value::Object(map) => {
                if map.get("label").and_then(|l| l.as_str()) == Some(label) {
                    out.push(v.clone());
                }
                map.values().for_each(|v| walk(v, label, out));
            }
            serde_json::Value::Array(all) => all.iter().for_each(|v| walk(v, label, out)),
            _ => {}
        }
    }
    walk(&tree, &label, &mut named);
    let switch: Vec<_> = named
        .iter()
        .filter(|n| n.to_string().contains("CheckBox") || n.to_string().contains("checkBox"))
        .collect();
    assert_eq!(switch.len(), 1, "{named:?}");
    assert!(switch[0].to_string().to_lowercase().contains("click"));
    // What is chosen from a few, and from a list, is named too (SET-039).
    for (key, role) in [
        (registry::THEME, "radiogroup"),
        (registry::UI_LOCALE, "combobox"),
    ] {
        let label = vcx.update(|_, cx| {
            dr_shell::strings::t(cx, registry::find(key).unwrap().label).to_string()
        });
        fn says(v: &serde_json::Value, label: &str, role: &str) -> bool {
            match v {
                serde_json::Value::Object(map) => {
                    let is = |k: &str, w: &str| {
                        map.get(k)
                            .and_then(|v| v.as_str())
                            .is_some_and(|v| v.eq_ignore_ascii_case(w))
                    };
                    (is("role", role) && (is("label", label) || is("description", label)))
                        || map.values().any(|v| says(v, label, role))
                }
                serde_json::Value::Array(all) => all.iter().any(|v| says(v, label, role)),
                _ => false,
            }
        }
        assert!(says(&tree, &label, role), "{key} is not named {label}");
    }
}

/// X-jny-14: once a language was picked there was no way back to the
/// system's. SET-014: 「最小」 and 「较小」 were one size.
#[gpui::test]
fn the_language_can_follow_the_system_again(cx: &mut TestAppContext) {
    use dr_i18n::Locale;
    use dr_shell::settings::{SystemLanguage, choose_language, language_index, language_names};
    use dr_shell::{Settings, strings::Strings};

    init(Services::default(), cx);
    let (_view, vcx) = cx.add_window_view(Workspace::new);
    let shown = |vcx: &mut VisualTestContext| vcx.update(|_, cx| Strings::get(cx).locale());
    let system = |vcx: &mut VisualTestContext, locale: Locale| {
        vcx.update(|_, cx| cx.set_global(SystemLanguage(locale)));
        vcx.deactivate_window();
        vcx.update(|window, _| window.activate_window());
        vcx.run_until_parked();
    };
    system(vcx, Locale::De);
    assert_eq!(shown(vcx), Locale::De, "nothing is chosen yet");
    let names = vcx.update(|_, cx| language_names(cx));
    assert_eq!(names.len(), Locale::ALL.len() + 1);
    assert_eq!(names[0], "Systemeinstellung");
    assert_eq!(names[1], "简体中文");
    assert_eq!(vcx.update(|_, cx| language_index(cx)), 0);

    // A language of one's own stays, whatever the system's is.
    vcx.update(|_, cx| choose_language(1, cx));
    assert_eq!(shown(vcx), Locale::ZhCn);
    system(vcx, Locale::Fr);
    assert_eq!(shown(vcx), Locale::ZhCn);
    assert_eq!(vcx.update(|_, cx| language_index(cx)), 1);

    // The first choice goes back to it, and stays with it.
    vcx.update(|_, cx| choose_language(0, cx));
    assert_eq!(shown(vcx), Locale::Fr);
    system(vcx, Locale::Ja);
    assert_eq!(shown(vcx), Locale::Ja);
    let locale = registry::find(registry::UI_LOCALE).unwrap();
    assert!(vcx.update(|_, cx| Settings::read(cx).stored(locale, None).is_none()));
}
