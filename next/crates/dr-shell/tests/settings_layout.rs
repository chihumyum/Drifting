//! The settings page's layout (2026-12-06, 作者: 「设置页面选项Label和实际
//! 控件是左右对齐的，中间空白很大，大屏上距离太远了。让两者更接近一点。
//! 可以参考编辑器。让设置页的不同选项Section各自落在不同的整框里」; r1206
//! Q3 第 3 题 甲 + 纸片): one column at most 760 wide, centred; each section
//! on its own slip; a row's name in a column 200 wide, the control 24 after
//! it, the description under the control.

use dr_shell::settings::{
    SettingsFile,
    panel::{self, SettingsPanel},
    registry::{self, Kind, Section},
};
use dr_shell::{Services, Settings, ShellInfo};
use gpui::{Bounds, Pixels, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn init(cx: &mut TestAppContext) {
    init_with(Services::default(), cx);
}

fn init_with(services: Services, cx: &mut TestAppContext) {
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
            services,
            SettingsFile::in_memory(),
            cx,
        );
    });
}

fn draw_at(vcx: &mut VisualTestContext, width: f32, height: f32) {
    vcx.simulate_resize(size(px(width), px(height)));
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn bounds(vcx: &mut VisualTestContext, selector: String) -> Bounds<Pixels> {
    let leaked: &'static str = Box::leak(selector.into_boxed_str());
    vcx.debug_bounds(leaked)
        .unwrap_or_else(|| panic!("{leaked} is drawn"))
}

fn name(vcx: &mut VisualTestContext, key: &str) -> Bounds<Pixels> {
    bounds(vcx, format!("settings-row-{key}-name"))
}

fn control(vcx: &mut VisualTestContext, key: &str) -> Bounds<Pixels> {
    bounds(vcx, format!("settings-row-{key}-control"))
}

/// From the end of 「主题」 to its control: the same at 1440 and at 2560
/// (it was 891 and 2010 px in the prototype's measure of the old page).
#[gpui::test]
fn the_name_and_its_control_stay_as_close_at_any_width(cx: &mut TestAppContext) {
    init(cx);
    let (_panel, vcx) = cx.add_window_view(SettingsPanel::new);
    let mut gaps = Vec::new();
    for (width, height) in [(1440.0, 900.0), (2560.0, 1440.0)] {
        draw_at(vcx, width, height);
        let n = name(vcx, registry::THEME);
        let c = control(vcx, registry::THEME);
        // The control starts a name column and a gap after the name's.
        assert_eq!(
            c.left() - n.left(),
            px(panel::NAME_W + panel::NAME_GAP),
            "at {width}"
        );
        assert!(n.size.width <= px(panel::NAME_W), "at {width}");
        gaps.push(c.left() - n.right());
        // The slip is the column's widest, centred in what the rail leaves.
        let slip = bounds(vcx, "settings-slip-appearance".into());
        assert_eq!(slip.size.width, px(panel::COLUMN_MAX), "at {width}");
        let rail = px(dr_ui::tokens::menu::WIDTH_STANDARD);
        let room_left = slip.left() - rail;
        let room_right = px(width) - slip.right();
        assert!(
            (room_left - room_right).abs() <= px(1.0),
            "centred at {width}: {room_left:?} | {room_right:?}"
        );
    }
    assert_eq!(gaps[0], gaps[1], "the same at 1440 and 2560");
    assert!(gaps[0] < px(panel::NAME_W + panel::NAME_GAP));
}

/// A narrow window: the column takes what is left after 40 px at each side.
#[gpui::test]
fn a_narrow_window_leaves_the_column_its_sides(cx: &mut TestAppContext) {
    init(cx);
    let (_panel, vcx) = cx.add_window_view(SettingsPanel::new);
    draw_at(vcx, 900.0, 700.0);
    let slip = bounds(vcx, "settings-slip-appearance".into());
    let rail = px(dr_ui::tokens::menu::WIDTH_STANDARD);
    assert!(slip.size.width < px(panel::COLUMN_MAX));
    assert!(slip.left() - rail >= px(panel::COLUMN_INSET));
    assert!(px(900.0) - slip.right() >= px(panel::COLUMN_INSET));
}

/// The description goes under the control, not under the name; 界面字号
/// comes right after 主题 (it sat after 强调色 and read as part of it).
#[gpui::test]
fn the_description_is_under_the_control_and_the_text_size_follows_the_theme(
    cx: &mut TestAppContext,
) {
    init(cx);
    let (_panel, vcx) = cx.add_window_view(SettingsPanel::new);
    draw_at(vcx, 1440.0, 900.0);
    let c = control(vcx, registry::THEME);
    let d = bounds(vcx, format!("settings-row-{}-description", registry::THEME));
    assert_eq!(d.left(), c.left());
    assert!(d.top() >= c.bottom());
    let theme = bounds(vcx, format!("settings-row-{}", registry::THEME));
    let size = bounds(vcx, format!("settings-row-{}", registry::TEXT_SIZE));
    let accent = bounds(vcx, format!("settings-row-{}", registry::ACCENT_COLOR));
    assert_eq!(size.top(), theme.bottom(), "界面字号 right under 主题");
    assert!(accent.top() > size.bottom(), "强调色 after them");
}

/// Every control of a section starts at the same place, in the language
/// with the longest names too; a name longer than its column wraps in it.
#[gpui::test]
fn the_controls_line_up_and_a_long_name_wraps_in_its_column(cx: &mut TestAppContext) {
    init(cx);
    cx.update(|cx| {
        Settings::update(cx, |file| {
            file.set(registry::UI_LOCALE, json!("de"), None).unwrap()
        });
    });
    let (_panel, vcx) = cx.add_window_view(SettingsPanel::new);
    draw_at(vcx, 1440.0, 900.0);
    let mut lefts = Vec::new();
    let mut wrapped = false;
    for section in [Section::Appearance, Section::Editor] {
        for def in registry::in_section(section) {
            if def.key == registry::FONT_FAMILY || matches!(def.kind, Kind::ColorMap(_)) {
                continue;
            }
            let n = name(vcx, def.key);
            assert!(n.size.width <= px(panel::NAME_W), "{}", def.key);
            wrapped |= n.size.height > control(vcx, def.key).size.height;
            lefts.push((def.key, control(vcx, def.key).left()));
        }
    }
    let first = lefts[0].1;
    for (key, left) in &lefts {
        assert_eq!(*left, first, "{key}");
    }
    assert!(
        wrapped,
        "some German name is longer than the column and wraps"
    );
}

/// SET-028: at the largest text the longest languages' choices ran off the
/// slip. One that does not fit side by side is a drop-down.
#[gpui::test]
fn no_choice_runs_off_its_slip(cx: &mut TestAppContext) {
    init(cx);
    let (_panel, vcx) = cx.add_window_view(SettingsPanel::new);
    for locale in ["zh-CN", "de", "fr", "es", "pt-BR"] {
        for text in ["standard", "largest"] {
            vcx.update(|_, cx| {
                Settings::update(cx, |file| {
                    file.set(registry::UI_LOCALE, json!(locale), None).unwrap();
                    file.set(registry::TEXT_SIZE, json!(text), None).unwrap();
                });
            });
            for width in [1440.0, 900.0] {
                draw_at(vcx, width, 900.0);
                let slip = bounds(vcx, "settings-slip-appearance".into());
                for section in [Section::Appearance, Section::Editor] {
                    for def in registry::in_section(section) {
                        let Kind::Choice(options) = def.kind else {
                            continue;
                        };
                        let c = bounds(vcx, def.key.to_owned());
                        assert!(
                            c.right() <= slip.right(),
                            "{} of {} in {locale}, {text}, at {width}: {c:?} {slip:?}",
                            def.key,
                            options.len()
                        );
                    }
                }
            }
        }
    }
}

/// The rail's title stands beside the way back where both fit (中文), and is
/// not there at all where they do not (Zurück, Einstellungen): it is never cut
/// off in the middle.
#[gpui::test]
fn the_title_beside_the_way_back_is_whole_or_not_there(cx: &mut TestAppContext) {
    init(cx);
    let (_panel, vcx) = cx.add_window_view(SettingsPanel::new);
    for (locale, there) in [("zh-CN", true), ("de", false), ("fr", false)] {
        vcx.update(|_, cx| {
            Settings::update(cx, |file| {
                file.set(registry::UI_LOCALE, json!(locale), None).unwrap()
            });
        });
        draw_at(vcx, 1440.0, 900.0);
        let (back, title) = (
            bounds(vcx, "settings-close".into()),
            bounds(vcx, "settings-title".into()),
        );
        let beside = title.top() < back.bottom();
        assert_eq!(beside, there, "{locale}: {title:?} by {back:?}");
        if beside {
            assert!(title.left() >= back.right() && title.right() <= px(240.0));
        } else {
            assert!(title.top() >= px(dr_shell::workspace::TITLEBAR_HEIGHT));
        }
    }
}

/// What an empty field says follows the language while the field stays open:
/// it used to keep the words of the language it was made in.
#[gpui::test]
fn an_empty_field_says_it_in_the_new_language(cx: &mut TestAppContext) {
    init(cx);
    let key = dr_i18n::keys::settings::SEARCH_PLACEHOLDER;
    let (field, vcx) = cx.add_window_view(|window, cx| {
        dr_ui::input::TextField::new("a-field", window, cx).placeholder(dr_shell::hint(key))
    });
    let mut said = std::collections::BTreeSet::new();
    for locale in ["zh-CN", "de", "ja"] {
        vcx.update(|_, cx| {
            Settings::update(cx, |file| {
                file.set(registry::UI_LOCALE, json!(locale), None).unwrap()
            });
        });
        let words = field.read_with(vcx, |field, cx| field.placeholder_text(cx));
        assert_eq!(words, vcx.update(|_, cx| dr_shell::t(cx, key)));
        said.insert(words);
    }
    assert_eq!(said.len(), 3);
}

/// A long line of words in the control's place (the version) wraps inside
/// the slip instead of running off its right edge.
#[gpui::test]
fn a_long_value_wraps_on_the_slip(cx: &mut TestAppContext) {
    init(cx);
    let (_panel, vcx) = cx.add_window_view(SettingsPanel::new);
    draw_at(vcx, 1440.0, 900.0);
    let slip = bounds(vcx, "settings-slip-about".into());
    let c = control(vcx, "about.version");
    let inner_right = slip.right() - px(dr_ui::components::paper::SLIP_PAD_X);
    assert!(
        c.right() <= inner_right,
        "{:?} ends inside {inner_right:?}",
        c.right()
    );
    let one_line = vcx.update(|window, cx| dr_ui::Theme::of(window, cx).scale.control_height);
    assert!(
        c.size.height > px(one_line),
        "it wraps onto a second line: {c:?} in {slip:?}"
    );
}

/// 2026-12-09: Settings moves its close/back button to the top-left, places
/// the Editor appearance preview outside the 760 px section slip so wider
/// `page_width` values expand freely, and applies `Density` (`标准` / `较密`)
/// to Settings spacing.
#[gpui::test]
fn settings_back_button_standalone_preview_and_density_space(cx: &mut TestAppContext) {
    init(cx);
    cx.update(|cx| {
        Settings::update(cx, |file| {
            file.set(registry::PAGE_WIDTH, json!(960), None).unwrap()
        });
    });
    let (_panel, vcx) = cx.add_window_view(SettingsPanel::new);
    draw_at(vcx, 1600.0, 960.0);

    // 1. Back button sits on the top-left beside traffic lights.
    let back = bounds(vcx, "settings-close".into());
    assert!(
        back.left() < px(240.0) && back.top() < px(42.0),
        "back button in top-left header: {back:?}"
    );

    // 2. Editor preview is outside the 760 px section slip and renders wider than COLUMN_MAX.
    let editor_slip = bounds(vcx, "settings-slip-editor".into());
    let preview = bounds(vcx, "settings-editor-preview".into());
    assert_eq!(editor_slip.size.width, px(panel::COLUMN_MAX));
    assert!(
        preview.size.width > px(panel::COLUMN_MAX + 100.0),
        "editor preview overflows section slip width: {preview:?} vs {editor_slip:?}"
    );
    assert!(
        preview.bottom() <= editor_slip.top(),
        "editor preview sits standalone outside the editor settings slip: {preview:?} vs {editor_slip:?}"
    );

    // 3. Interface density (`dense`) tightens Settings row height.
    let row_std = bounds(vcx, format!("settings-row-{}", registry::THEME));
    vcx.update(|_, cx| {
        Settings::update(cx, |file| {
            file.set(registry::DENSITY, json!("dense"), None).unwrap()
        });
    });
    draw_at(vcx, 1600.0, 960.0);
    let row_dense = bounds(vcx, format!("settings-row-{}", registry::THEME));
    assert!(
        row_dense.size.height < row_std.size.height,
        "dense mode tightens settings rows: std={row_std:?}, dense={row_dense:?}"
    );
}

/// The switch of the crash reports is there in a build that has an address
/// to send them to, on or off, and nowhere in one that has none (REL-030).
#[gpui::test]
fn a_build_that_sends_no_crash_reports_has_no_switch_for_them(cx: &mut TestAppContext) {
    let reports = |dsn: Option<&str>| {
        dr_platform::crash::init(dr_platform::crash::CrashConfig {
            dsn: dsn.map(str::to_owned),
            channel: dr_platform::Channel::Release,
            consent: false,
            dev_opt_in: false,
            crashes_dir: None,
            release: "drifting@0.2.0".into(),
            app_version: "0.2.0".into(),
            environment: "production",
            build_commit: None,
        })
    };
    init_with(
        Services {
            crash_reports: Some(reports(Some("https://public@example.invalid/1"))),
            ..Default::default()
        },
        cx,
    );
    let (_panel, vcx) = cx.add_window_view(SettingsPanel::new);
    draw_at(vcx, 1440.0, 6000.0);
    let row: &'static str = Box::leak(format!("settings-row-{}", registry::CRASH_REPORTS).into());
    assert!(vcx.debug_bounds(row).is_some());
    for none in [Some(reports(None)), None] {
        vcx.update(|_, cx| cx.global_mut::<Services>().crash_reports = none);
        draw_at(vcx, 1440.0, 6000.0);
        assert!(vcx.debug_bounds(row).is_none());
        assert!(
            vcx.debug_bounds("settings-row-local.diagnostics").is_some(),
            "the rest of the section stays"
        );
    }
}
