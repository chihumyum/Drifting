//! Once a 0.1 import is the open library (`m10-import.md`, 「0.1 的设置、
//! 快捷键和工作记忆（2026-11-21）」): the settings and shortcuts 0.1 kept on
//! this device come into this client's, once per device, into the keys the
//! author has not set here (nor this client's preference sync changed).
//! What became of each 0.1 value is recorded beside the import's receipt.
//! Each book's working memory came over before, in the import's worker
//! (`dr_import_v1::carry::carry_working_memory`).

use std::collections::BTreeSet;
use std::path::Path;

use dr_import_v1::carry::{self, Row};
use dr_import_v1::{handoff, locate};
use dr_shell::settings::{registry, v1};
use dr_shell::{Settings, SettingsFile};
use gpui::{App, SharedString};

/// Device value: this device took over the 0.1 settings and shortcuts.
pub const ADOPTED: &str = "import.v1_settings_adopted";

/// Before the crash reporter starts: an author who turned crash reports off
/// in 0.1 keeps them off here, whether or not that library is ever
/// imported. `v1_data` is the 0.1 client's data folder; of its libraries
/// the one whose settings were captured last tells (the setting is the
/// device's, and each library kept a copy of it). A choice made here stands.
pub fn keep_crash_reports_off(file: &mut SettingsFile, v1_data: &Path) {
    let def = registry::find(registry::CRASH_REPORTS).expect("a registry key");
    if file.stored(def, None).is_some() || file.device_memory(ADOPTED).is_some() {
        return;
    }
    let Ok(libraries) = locate::discover(v1_data) else {
        return;
    };
    let chosen = libraries
        .iter()
        .filter(|library| library.exists)
        .filter_map(|library| handoff::read_in_place(&library.database).ok()?)
        .filter_map(|stamp| {
            Some((
                stamp.settings_captured_at,
                v1::crash_reports(&stamp.settings)?,
            ))
        })
        .max();
    if chosen.is_some_and(|(_, on)| !on)
        && file
            .set(
                registry::CRASH_REPORTS,
                serde_json::Value::Bool(false),
                None,
            )
            .is_ok()
        && let Err(error) = file.save()
    {
        log::warn!("the choice of crash reports is not saved: {error}");
    }
}

fn row(r: v1::Carried) -> Row {
    let json = |v: Option<serde_json::Value>| v.map(|v| v.to_string());
    Row {
        kind: r.kind.into(),
        old_key: r.old_key,
        new_key: r.new_key,
        outcome: r.outcome.as_str().into(),
        old_value: json(r.old_value),
        new_value: json(r.new_value),
        detail: r.detail,
        label: None,
    }
}

/// Takes over the 0.1 settings and shortcuts the import of the library at
/// `root` kept, unless this device has done so already. A library whose
/// 0.1 hand-over captured none leaves it for a later import. Returns what
/// the author would otherwise find changed without a word, a sentence each.
pub fn adopt_settings(root: &Path, cx: &mut App) -> Vec<SharedString> {
    if !cx.has_global::<Settings>() || Settings::device_memory(cx, ADOPTED).is_some() {
        return Vec::new();
    }
    let entries = match carry::captured_settings(root) {
        Ok(entries) => entries,
        Err(error) => {
            log::warn!("the 0.1 settings the import kept cannot be read: {error}");
            return Vec::new();
        }
    };
    if !v1::has_captured(&entries) {
        return Vec::new();
    }
    let os = cx.platform_info().os;
    let system = dr_i18n::Locale::from_system().code();
    let carried = Settings::update(cx, |file| {
        let read: &dr_shell::SettingsFile = file;
        let stamped: BTreeSet<&str> = dr_view_account::synced_preference_keys()
            .into_iter()
            .filter(|key| dr_view_account::has_synced_change(read, key))
            .collect();
        let here = v1::Here {
            os,
            system_locale: system,
            stamped: &|key: &str| stamped.contains(key),
        };
        let carried = v1::adopt(file, &entries, &here);
        file.set_device_memory(ADOPTED, Some(serde_json::Value::Bool(true)));
        carried
    });
    let bindings = Settings::read(cx).key_bindings();
    dr_shell::keymap::apply(&bindings, cx);
    let adopted = carried
        .iter()
        .filter(|r| matches!(r.outcome, v1::Outcome::Adopted | v1::Outcome::Clamped))
        .count();
    log::info!(
        "took over {adopted} of the 0.1 settings and shortcuts ({} looked at)",
        carried.len()
    );
    let changed = carried.iter().filter_map(|r| changed(r, cx)).collect();
    let rows: Vec<Row> = carried.into_iter().map(row).collect();
    if let Err(error) = carry::record(root, &rows) {
        log::warn!("what the 0.1 settings became is not recorded: {error}");
    }
    changed
}

/// What the import's last dialog says of a setting that is not as it was.
fn changed(r: &v1::Carried, cx: &App) -> Option<SharedString> {
    use dr_i18n::keys::import::v1::settings as k;
    if r.detail.as_deref() == Some(v1::IMPORTED_FONT_WHY) {
        return Some(dr_shell::t(cx, k::FONT));
    }
    if r.outcome != v1::Outcome::Clamped {
        return None;
    }
    let setting = registry::find(r.new_key.as_deref()?)?;
    let (old, new) = (r.old_value.as_ref()?, r.new_value.as_ref()?);
    let name = dr_shell::t(cx, setting.label);
    Some(dr_shell::strings::tf(
        cx,
        k::CLAMPED,
        &[("name", &name), ("old", old), ("new", new)],
    ))
}
