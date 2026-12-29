//! Settings: the registry ([`registry`]), the file ([`store`]), the panel
//! ([`panel`]), and the global that ties them to the app.
//!
//! Changing a setting goes through [`Settings::update`]: the file changes,
//! the change takes effect (theme, text size, reduced motion, language,
//! crash reports, the keymap), every window repaints, and the file is written 300 ms later.

pub mod fonts;
pub mod panel;
pub(crate) use panel::{Row, row};
pub mod registry;
pub mod store;
/// The 0.1 client's settings and shortcuts, as this client takes them over.
pub mod v1;

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use dr_i18n::Locale;
use dr_ui::tokens::TextSize;
use gpui::{AnyElement, App, BorrowAppContext as _, Global, SharedString, Task, Window};

pub use store::SettingsFile;

use crate::{ShellInfo, Strings, appearance};

/// How long after a change the file is written.
pub const SAVE_DELAY: Duration = Duration::from_millis(300);

/// `None`: the row is left out for now (label and all).
type MakeModuleRow = Rc<dyn Fn(&mut Window, &mut App) -> Option<AnyElement>>;

#[derive(Default)]
struct ModuleRows(HashMap<&'static str, MakeModuleRow>);
impl Global for ModuleRows {}

/// A section's heading on the desk, from a module (`None`: its name).
type MakeSectionHead = Rc<dyn Fn(&mut Window, &mut App) -> Option<AnyElement>>;

#[derive(Default)]
struct SectionHeads(HashMap<registry::Section, MakeSectionHead>);
impl Global for SectionHeads {}

/// Lets a module draw `section`'s heading while `make` returns an element
/// (the Skill page's 「‹ Skill」 while a Skill is open): it takes the
/// section's name's place on the line above the slip.
pub fn set_section_head(
    cx: &mut App,
    section: registry::Section,
    make: impl Fn(&mut Window, &mut App) -> Option<AnyElement> + 'static,
) {
    cx.default_global::<SectionHeads>()
        .0
        .insert(section, Rc::new(make));
}

pub(crate) fn section_head(
    section: registry::Section,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let make = cx.try_global::<SectionHeads>()?.0.get(&section)?.clone();
    make(window, cx)
}

type PanelClosed = Rc<dyn Fn(gpui::WindowId, &mut App)>;

#[derive(Default)]
struct PanelClosedHooks(Vec<PanelClosed>);
impl Global for PanelClosedHooks {}

type SettingsChanged = Rc<dyn Fn(&mut App)>;

#[derive(Default)]
struct SettingsChangedHooks(Vec<SettingsChanged>);
impl Global for SettingsChangedHooks {}

/// Runs `hook` after each [`Settings::update`] applies its changes.
pub fn on_changed(cx: &mut App, hook: impl Fn(&mut App) + 'static) {
    cx.default_global::<SettingsChangedHooks>()
        .0
        .push(Rc::new(hook));
}

/// Cancels work owned by a settings surface when it is dismissed. Module
/// controls may remain cached, so dropping their view is not a close signal.
pub fn on_panel_closed(cx: &mut App, hook: impl Fn(gpui::WindowId, &mut App) + 'static) {
    cx.default_global::<PanelClosedHooks>()
        .0
        .push(Rc::new(hook));
}

pub(crate) fn panel_closed(window: gpui::WindowId, cx: &mut App) {
    let hooks = cx
        .try_global::<PanelClosedHooks>()
        .map(|hooks| hooks.0.clone())
        .unwrap_or_default();
    for hook in hooks {
        hook(window, cx);
    }
}

/// Registers the control of a declared module row. The declaration remains
/// the single source for type validation, account scope, ordering and search.
pub fn set_module_row(
    cx: &mut App,
    id: &'static str,
    make: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
) {
    set_module_row_when(cx, id, move |window, cx| Some(make(window, cx)));
}

/// Like [`set_module_row`], for a row that is not always there: while
/// `make` returns `None` the whole row, label included, is left out.
pub fn set_module_row_when(
    cx: &mut App,
    id: &'static str,
    make: impl Fn(&mut Window, &mut App) -> Option<AnyElement> + 'static,
) {
    assert!(
        registry::find(id).is_some_and(|def| matches!(def.kind, registry::Kind::Module(_)))
            || registry::INFO_ROWS
                .iter()
                .any(|row| row.id == id && row.action == registry::RowAction::Module),
        "a module settings row must be declared"
    );
    cx.default_global::<ModuleRows>()
        .0
        .insert(id, Rc::new(make));
}

pub(crate) fn module_row(id: &str, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let make = cx.try_global::<ModuleRows>()?.0.get(id)?.clone();
    make(window, cx)
}

pub(crate) fn has_module_section(section: registry::Section, cx: &App) -> bool {
    let Some(rows) = cx.try_global::<ModuleRows>() else {
        return false;
    };
    registry::in_section(section).any(|def| rows.0.contains_key(def.key))
        || registry::info_in(section).any(|row| rows.0.contains_key(row.id))
}

/// A section to scroll to at the panel's next frame, and whether the
/// search is cleared first.
#[derive(Default)]
struct RequestedSection(Option<(gpui::WindowId, registry::Section, bool)>);
impl Global for RequestedSection {}

/// Opens a settings section, including when the panel is already open.
pub fn open_section(section: registry::Section, window: &mut Window, cx: &mut App) {
    cx.default_global::<RequestedSection>().0 =
        Some((window.window_handle().window_id(), section, true));
    window.dispatch_action(Box::new(crate::actions::OpenSettings), cx);
    window.refresh();
}

/// Scrolls the open panel to a section it shows (its head comes into view
/// when it is above), keeping the search: for a module whose page changes
/// in place, as the Skill page opening one Skill.
pub fn reveal_section(section: registry::Section, window: &mut Window, cx: &mut App) {
    cx.default_global::<RequestedSection>().0 =
        Some((window.window_handle().window_id(), section, false));
    window.refresh();
}

/// The section asked for in this window, and whether to clear the search.
pub(crate) fn take_requested_section(
    window: &Window,
    cx: &mut App,
) -> Option<(registry::Section, bool)> {
    let requested = &mut cx.default_global::<RequestedSection>().0;
    if requested.is_some_and(|(id, ..)| id == window.window_handle().window_id()) {
        requested.take().map(|(_, section, clear)| (section, clear))
    } else {
        None
    }
}

/// The update row of 关于 (M42, `dr-view-update`): the words under its
/// label (what the last check found), optional release notes, and its button.
pub struct UpdatesRow {
    pub description: Option<SharedString>,
    pub notes: Option<SharedString>,
    pub control: Option<AnyElement>,
}

type MakeUpdatesRow = Rc<dyn Fn(&mut Window, &mut App) -> UpdatesRow>;

struct UpdatesHook(MakeUpdatesRow);

impl Global for UpdatesHook {}

/// Registers the update row of 关于. Without it (tests, captures, a
/// platform with no updates) the row is left out.
pub fn set_updates_row(cx: &mut App, make: impl Fn(&mut Window, &mut App) -> UpdatesRow + 'static) {
    cx.set_global(UpdatesHook(Rc::new(make)));
}

pub(crate) fn updates_row(window: &mut Window, cx: &mut App) -> Option<UpdatesRow> {
    let make = cx.try_global::<UpdatesHook>()?.0.clone();
    Some(make(window, cx))
}

/// Whether this build can send crash reports at all: one built without an
/// address to send them to has no switch for them and does not speak of them.
pub fn can_send_crash_reports(cx: &App) -> bool {
    cx.try_global::<crate::Services>()
        .and_then(|services| services.crash_reports.as_ref())
        .is_some_and(|reports| reports.status() != Err(dr_platform::crash::Disabled::NoDsn))
}

pub(crate) fn has_updates_row(cx: &App) -> bool {
    cx.has_global::<UpdatesHook>()
}

pub struct Settings {
    file: SettingsFile,
    save: Option<Task<()>>,
    applied: Applied,
}

impl Global for Settings {}

/// What has been applied, so only changes are applied again.
#[derive(Clone, Default, PartialEq)]
struct Applied {
    theme: Option<String>,
    accent: Option<String>,
    caret: Option<String>,
    text_size: Option<String>,
    density: Option<String>,
    reduce_motion: Option<bool>,
    locale: Option<Locale>,
    crash_reports: Option<bool>,
}

impl Settings {
    pub fn read(cx: &App) -> &SettingsFile {
        &cx.global::<Settings>().file
    }

    /// What `def` is in this shape of the client: what the author set, else
    /// its default here, which on a phone can be the phone's own
    /// ([`registry::phone_default`]).
    pub fn in_use(def: &registry::SettingDef, cx: &App) -> serde_json::Value {
        let file = Settings::read(cx);
        file.stored(def, None)
            .or_else(|| {
                dr_ui::touch::is_phone(cx)
                    .then(|| registry::phone_default(def))
                    .flatten()
            })
            .unwrap_or_else(|| def.default_value())
    }

    /// What a module keeps on this device under `key`
    /// ([`SettingsFile::device_memory`]); `None` without the settings
    /// (a module's own tests).
    pub fn device_memory(cx: &App, key: &str) -> Option<serde_json::Value> {
        cx.try_global::<Settings>()?
            .file
            .device_memory(key)
            .cloned()
    }

    /// Keeps `value` on this device under `key` (`None` forgets it); the
    /// file is written a moment later. Does nothing without the settings.
    pub fn set_device_memory(cx: &mut App, key: &str, value: Option<serde_json::Value>) {
        if cx.has_global::<Settings>() {
            Settings::update(cx, |file| file.set_device_memory(key, value));
        }
    }

    /// Changes the file, applies the change and schedules the write.
    pub fn update<R>(cx: &mut App, f: impl FnOnce(&mut SettingsFile) -> R) -> R {
        let result = cx.update_global::<Settings, _>(|settings, _| f(&mut settings.file));
        if Settings::read(cx).is_dirty() {
            schedule_save(cx);
        }
        apply(cx);
        let hooks = cx
            .try_global::<SettingsChangedHooks>()
            .map(|hooks| hooks.0.clone())
            .unwrap_or_default();
        for hook in hooks {
            hook(cx);
        }
        result
    }

    /// Writes the file now, if anything changed.
    pub fn flush(cx: &mut App) {
        cx.update_global::<Settings, _>(|settings, _| {
            settings.save = None;
            if let Err(error) = settings.file.save() {
                log::error!("could not write the settings file: {error}");
            }
        });
    }

    /// The interface language: the stored choice, else the system's.
    pub fn locale(cx: &App) -> Locale {
        Settings::read(cx)
            .str(registry::UI_LOCALE)
            .map(|code| Locale::from_code(&code))
            .unwrap_or_else(|| system_locale(cx))
    }
}

/// The system's language, said by a test instead of the machine.
pub struct SystemLanguage(pub Locale);
impl Global for SystemLanguage {}

fn system_locale(cx: &App) -> Locale {
    cx.try_global::<SystemLanguage>()
        .map_or_else(Locale::from_system, |system| system.0)
}

/// Takes up the system's language when it changed since: while the author
/// follows it, the windows go over to the new one. Called when a window
/// comes to the front.
pub(crate) fn follow_system_language(cx: &mut App) {
    if cx.has_global::<Settings>() {
        apply(cx);
    }
}

/// The languages an author can choose from, in every menu that lists them:
/// 「跟随系统」 (nothing stored) first, then the nine in their own names.
pub fn language_names(cx: &App) -> Vec<SharedString> {
    let follow = crate::strings::t(cx, dr_i18n::keys::settings::appearance::SYSTEM);
    let own = Locale::ALL.iter().map(|l| l.native_name().into());
    std::iter::once(follow).chain(own).collect()
}

/// Which of [`language_names`] is chosen.
pub fn language_index(cx: &App) -> usize {
    Settings::read(cx)
        .str(registry::UI_LOCALE)
        .and_then(|code| Locale::ALL.iter().position(|l| l.code() == code))
        .map_or(0, |at| at + 1)
}

/// Chooses the `index`th of [`language_names`]. Following the system is
/// having chosen none, on this device and for the account: each device then
/// goes by its own system.
pub fn choose_language(index: usize, cx: &mut App) {
    let locale = index.checked_sub(1).and_then(|at| Locale::ALL.get(at));
    Settings::update(cx, |file| match locale {
        Some(locale) => {
            file.set(registry::UI_LOCALE, locale.code().into(), None)
                .ok();
        }
        None => {
            file.reset(registry::UI_LOCALE, None);
        }
    });
}

fn schedule_save(cx: &mut App) {
    let task = cx.spawn(async move |cx| {
        cx.background_executor().timer(SAVE_DELAY).await;
        cx.update(Settings::flush);
    });
    cx.global_mut::<Settings>().save = Some(task);
}

pub(crate) fn install(file: SettingsFile, cx: &mut App) {
    cx.set_global(Settings {
        file,
        save: None,
        applied: Applied::default(),
    });
    fonts::load_persisted_custom_font(cx);
    apply(cx);
}

/// Makes the stored values take effect where they changed.
fn apply(cx: &mut App) {
    let file = Settings::read(cx);
    let now = Applied {
        theme: file.str(registry::THEME),
        accent: file.str(registry::ACCENT_COLOR),
        caret: file.str(registry::CARET_COLOR),
        text_size: file.str(registry::TEXT_SIZE),
        density: file.str(registry::DENSITY),
        reduce_motion: Some(file.bool(registry::REDUCE_MOTION)),
        locale: Some(Settings::locale(cx)),
        crash_reports: Some(file.bool(registry::CRASH_REPORTS)),
    };
    let before = cx.global::<Settings>().applied.clone();
    if now == before {
        return;
    }
    if now.theme != before.theme {
        let forced = cx
            .try_global::<ShellInfo>()
            .and_then(|info| info.forced_appearance)
            .or_else(|| now.theme.as_deref().and_then(appearance::from_setting));
        appearance::apply(forced, cx);
    }
    if now.accent != before.accent {
        let rgb = now
            .accent
            .as_deref()
            .and_then(dr_ui::components::color::parse_hex);
        dr_ui::theme::set_accent_color(rgb, cx);
    }
    if now.caret != before.caret {
        let rgb = now
            .caret
            .as_deref()
            .and_then(dr_ui::components::color::parse_hex);
        dr_ui::theme::set_caret_color(rgb, cx);
    }
    if now.text_size != before.text_size {
        dr_ui::theme::set_text_size(text_size(now.text_size.as_deref()), cx);
    }
    if now.density != before.density {
        dr_ui::theme::set_density(
            dr_ui::tokens::Density::from_value(now.density.as_deref().unwrap_or_default()),
            cx,
        );
    }
    if now.reduce_motion != before.reduce_motion {
        // Off hands the choice back to the system's 减少动态效果.
        dr_ui::theme::set_reduce_motion(reduce_motion(now.reduce_motion), cx);
    }
    if now.locale != before.locale
        && let Some(locale) = now.locale
    {
        Strings::install(locale, cx);
        crate::tray::sync_locale(locale, cx);
        crate::menus::install(cx);
    }
    if now.crash_reports != before.crash_reports
        && before.crash_reports.is_some()
        && let Some(reports) = cx
            .try_global::<crate::Services>()
            .and_then(|s| s.crash_reports.as_ref())
    {
        // The launch already passed the stored consent to `crash::init`.
        reports.set_consent(now.crash_reports.unwrap_or(true));
    }
    cx.global_mut::<Settings>().applied = now;
    cx.refresh_windows();
}

/// What the 关闭动态效果 switch asks of the theme: on forces every movement
/// off, off follows the platform.
pub fn reduce_motion(switch: Option<bool>) -> Option<bool> {
    switch.unwrap_or(false).then_some(true)
}

pub fn text_size(value: Option<&str>) -> TextSize {
    match value {
        Some("smallest") => TextSize::Smallest,
        Some("small") => TextSize::Small,
        Some("large") => TextSize::Large,
        Some("largest") => TextSize::Largest,
        _ => TextSize::Standard,
    }
}
