//! 界面紧凑度 (外观, right after 界面字号; r1206, the author: 「左栏各种cell
//! 整体spacing 有些宽松。出个设置选项，提供一档compact spacing」): 标准 or
//! 较密. It is a device setting, kept in the settings file, and changes the
//! room the left column leaves round its rows, tiles and frames; the text
//! keeps its size.

use dr_i18n::{I18n, Locale, Platform};
use dr_shell::settings::{panel, registry};
use dr_shell::{Services, Settings, SettingsFile, ShellInfo};
use dr_ui::Theme;
use dr_ui::tokens::{ColumnSpace, Density};
use gpui::{Context, IntoElement, Render, TestAppContext, Window, div};
use serde_json::{Value, json};

struct Probe;

impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn init(file: SettingsFile, cx: &mut TestAppContext) {
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services::default(),
            file,
            cx,
        );
    });
}

#[test]
fn the_setting_is_two_choices_right_after_the_text_size() {
    let def = registry::find(registry::DENSITY).unwrap();
    assert_eq!(registry::DENSITY, "appearance.interface_density");
    let registry::Kind::Choice(options) = def.kind else {
        panic!("a choice: {:?}", def.kind);
    };
    let values: Vec<_> = options.iter().map(|o| o.value).collect();
    assert_eq!(values, ["standard", "dense"]);
    assert_eq!(def.default_value(), json!("standard"));
    assert_eq!(def.scope, registry::Scope::Device);
    assert_eq!(def.section, registry::Section::Appearance);
    assert_eq!(def.description, None, "no description");
    let keys: Vec<_> = registry::in_section(registry::Section::Appearance)
        .map(|d| d.key)
        .collect();
    let at = keys.iter().position(|k| *k == registry::TEXT_SIZE).unwrap();
    assert_eq!(keys.get(at + 1), Some(&registry::DENSITY));

    let zh = I18n::new(Locale::ZhCn, Platform::Mac);
    assert_eq!(zh.t(def.label), "界面紧凑度");
    assert_eq!(
        options.iter().map(|o| zh.t(o.label)).collect::<Vec<_>>(),
        ["标准", "较密"]
    );
    let en = I18n::new(Locale::En, Platform::Mac);
    assert_eq!(en.t(def.label), "Interface density");
    for query in ["紧凑", "density"] {
        assert_eq!(
            panel::search(query, &zh)
                .into_iter()
                .find(|(section, _)| *section == registry::Section::Appearance)
                .and_then(|(_, keys)| keys)
                .is_some_and(|keys| keys.contains(&registry::DENSITY)),
            true,
            "{query}"
        );
    }
}

#[test]
fn the_denser_room_is_the_prototypes() {
    assert_eq!(Density::default(), Density::Standard);
    assert_eq!(Density::from_value("dense"), Density::Dense);
    assert_eq!(Density::from_value("standard"), Density::Standard);
    assert_eq!(Density::from_value("anything"), Density::Standard);
    assert_eq!(Density::Standard.column(), ColumnSpace::STANDARD);
    assert_eq!(Density::Dense.column(), ColumnSpace::DENSE);
}

#[gpui::test]
fn the_theme_follows_the_setting_and_it_survives_a_restart(
    cx: &mut TestAppContext,
    again: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    init(SettingsFile::open(dir.path()), cx);
    let (_, cx) = cx.add_window_view(|_, _| Probe);
    let density =
        |cx: &mut gpui::VisualTestContext| cx.update(|window, cx| Theme::of(window, cx).density);
    assert_eq!(density(cx), Density::Standard, "标准 by default");
    cx.update(|_, cx| {
        Settings::update(cx, |f| f.set(registry::DENSITY, json!("dense"), None)).unwrap();
    });
    assert_eq!(density(cx), Density::Dense);
    cx.update(|_, cx| {
        Settings::update(cx, |f| f.set(registry::DENSITY, json!("standard"), None)).unwrap();
    });
    assert_eq!(density(cx), Density::Standard);
    cx.update(|_, cx| {
        Settings::update(cx, |f| f.set(registry::DENSITY, json!("dense"), None)).unwrap();
        Settings::flush(cx);
    });
    let raw: Value = serde_json::from_slice(
        &std::fs::read(dir.path().join(dr_shell::settings::store::FILE_NAME)).unwrap(),
    )
    .unwrap();
    assert_eq!(
        raw["device"][registry::DENSITY],
        "dense",
        "kept for this device only"
    );
    assert!(raw["account"].get(registry::DENSITY).is_none());

    init(SettingsFile::open(dir.path()), again);
    let (_, again) = again.add_window_view(|_, _| Probe);
    assert_eq!(density(again), Density::Dense, "back after a restart");
}
