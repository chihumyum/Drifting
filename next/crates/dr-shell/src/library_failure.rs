//! The page the window shows when the library could not be opened at
//! start-up (the author, 2026-11-21: 「按推荐做」, the prototype's fourth
//! page 「资料库打不开时」 with every recommended option).
//!
//! The storage layer refuses and leaves the file as it was; the app logs
//! and reports `library-open-failed:<code>` and hands the shell no library
//! but a [`LibraryFailure`] (`Services::library_failure`): which of nine
//! [`Cause`]s it is and the stable code. The window then shows one quiet
//! page instead of the bookshelf (no 「0 个项目」, no first run, no import
//! offer, nothing else of the workspace):
//!
//! - three lines ([`lines`]): 「没能打开资料库」; 「资料库没有改动。」 (for
//!   [`Cause::UpgradedUnopenable`] 「升级前的资料库另外存了一份。」, for
//!   [`Cause::Unknown`] nothing); and what to do, by cause;
//! - a row of buttons ([`buttons`]): 「检查更新」 (only for
//!   [`Cause::Newer`], first; it follows the update service's states as the
//!   Settings row does, [`set_update_button`]), 「在访达中打开」 (the
//!   library's folder, or the data folder when that is missing), 「提交反馈」
//!   (the feedback dialog with 「没能打开资料库（<code>）」 written in it) and
//!   「退出 Drifting」 (the tray menu's words; the ordinary quit).
//!
//! The code is never on the page: only in the feedback's first line, the log
//! and the report.
//!
//! 2026-12-17 作者定：0.1 的 「重试升级」「恢复安全副本」「导出安全副本」 come
//! over, before 「在访达中打开」 ([`set_recovery`]; the app registers what
//! they do):
//!
//! - 「重试升级」, for the two upgrade causes: the library is opened again,
//!   in this run; opened, every window takes it up as after a restore
//!   (`crate::library::open_after_failure`);
//! - 「恢复安全副本」, when the failure names a safety snapshot the storage
//!   layer has checked ([`LibraryFailure::safety_copy`]): the library as it
//!   is now is set aside first (`safety-snapshots/set-aside/`), then the
//!   snapshot takes its place and is opened. Nothing is lost, so the button
//!   asks nothing first;
//! - 「导出安全副本」, with the same snapshot: a save dialog, and the copy
//!   written there.
//!
//! 2026-12-28, for a library that is damaged or missing, before them:
//!
//! - 「从备份恢复」: the open panel, then the chosen `.drifting` backup is
//!   checked and takes the library's place, as in Settings; what is left of
//!   the library is kept with the pre-restore copies. A backup that cannot
//!   be used is said in the line under the buttons;
//! - 「另建新资料库，旧的留着」: the library's folder is moved aside whole
//!   (`dr_store::Library::move_aside`) and a new library opened in its place.
//!
//! While one of them runs its button turns and the others wait. Under the
//! buttons one line says 「安全副本已导出。」 or, when one could not finish,
//! 0.1's 「恢复操作未能完成；未激活任何未经校验的数据库。」; a retry or a
//! restore that ends in another failure shows that failure's page.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use dr_i18n::keys::library_open_failed as k;
use dr_ui::{
    Theme,
    components::Button,
    fonts::{Role, weight},
    style::DrStyled,
    tokens::radius,
    touch,
};
use gpui::{
    AnyElement, App, Global, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use crate::Services;
use crate::strings::{Strings, t, tf};

/// Why the library could not be opened, as the page tells the author.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cause {
    /// A newer build wrote it (`schema-newer`).
    Newer,
    /// The file is damaged (SQLite: corrupt, not a database; cut short).
    Damaged,
    /// The file is gone from the library's folder, or empty
    /// (`library-missing`).
    Missing,
    /// An upgrade was attempted and did not finish; the library is exactly
    /// as it was (a migration failure before the replacement).
    UpgradeUnfinished,
    /// The upgraded library replaced the old one and does not open; the one
    /// from before the upgrade is kept as a safety snapshot.
    UpgradedUnopenable,
    /// The folder or the file cannot be read or written.
    NoPermission,
    /// The disk is full.
    DiskFull,
    /// Another Drifting has the library open (`library-in-use`).
    InUse,
    /// Anything else (a schema this build does not recognise, a panic while
    /// opening, no data folder …).
    Unknown,
}

impl Cause {
    pub const ALL: [Cause; 9] = [
        Cause::Newer,
        Cause::Damaged,
        Cause::Missing,
        Cause::UpgradeUnfinished,
        Cause::UpgradedUnopenable,
        Cause::NoPermission,
        Cause::DiskFull,
        Cause::InUse,
        Cause::Unknown,
    ];

    /// A name for logs and the debug bridge.
    pub fn slug(self) -> &'static str {
        match self {
            Cause::Newer => "newer",
            Cause::Damaged => "damaged",
            Cause::Missing => "missing",
            Cause::UpgradeUnfinished => "upgrade-unfinished",
            Cause::UpgradedUnopenable => "upgraded-unopenable",
            Cause::NoPermission => "no-permission",
            Cause::DiskFull => "disk-full",
            Cause::InUse => "in-use",
            Cause::Unknown => "unknown",
        }
    }
}

/// The library could not be opened at start-up: what the page needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryFailure {
    pub cause: Cause,
    /// The stable code (`schema-newer`, `sqlite:not-a-database`, …), as in
    /// the log and the report: only ever in the feedback's first line.
    pub code: String,
    /// What 「在访达中打开」 opens: the library's folder, or the app's data
    /// folder when that one does not exist. `None` (no data folder at all):
    /// the button is left out.
    pub folder: Option<PathBuf>,
    /// The recovery id of the safety snapshot the failure left, once the
    /// storage layer checked it (hash and size): 「恢复安全副本」 and
    /// 「导出安全副本」 use it. `None`: neither button.
    pub safety_copy: Option<String>,
}

/// The page's three lines in the interface language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lines {
    /// 「没能打开资料库」, always.
    pub heading: SharedString,
    /// 「资料库没有改动。」, or for the upgraded library that does not open
    /// 「升级前的资料库另外存了一份。」; none for an unknown cause and for a
    /// library that is missing.
    pub second: Option<SharedString>,
    /// What to do, by cause.
    pub what_to_do: SharedString,
}

pub fn lines(cause: Cause, cx: &App) -> Lines {
    let second = match cause {
        Cause::Unknown | Cause::Missing => None,
        Cause::UpgradedUnopenable => Some(t(cx, k::KEPT_BEFORE_UPGRADE)),
        _ => Some(t(cx, k::UNCHANGED)),
    };
    let what_to_do = match cause {
        Cause::Newer => k::cause::NEWER,
        // A phone shows no folder to delete.
        Cause::Damaged if touch::is_phone(cx) => k::cause::DAMAGED_ON_PHONE,
        Cause::Damaged => k::cause::DAMAGED,
        Cause::Missing => k::cause::MISSING,
        Cause::UpgradeUnfinished => k::cause::UPGRADE_UNFINISHED,
        Cause::UpgradedUnopenable => k::cause::UPGRADED_UNOPENABLE,
        Cause::NoPermission => k::cause::NO_PERMISSION,
        Cause::DiskFull => k::cause::DISK_FULL,
        Cause::InUse => k::cause::IN_USE,
        Cause::Unknown => k::cause::UNKNOWN,
    };
    Lines {
        heading: t(cx, k::TITLE),
        second,
        what_to_do: t(cx, what_to_do),
    }
}

/// The feedback dialog's message as it opens from the page: the first line
/// and the code, 「没能打开资料库（schema-newer）」.
pub fn feedback_message(failure: &LibraryFailure, cx: &App) -> String {
    tf(
        cx,
        k::FEEDBACK_MESSAGE,
        &[("title", &t(cx, k::TITLE)), ("code", &failure.code)],
    )
    .to_string()
}

/// One button of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageButton {
    /// 「检查更新」 and the update service's states after it.
    Update,
    /// 「重试升级」.
    Retry,
    /// 「恢复安全副本」.
    Restore,
    /// 「导出安全副本」.
    Export,
    /// 「从备份恢复」.
    Backup,
    /// 「另建新资料库，旧的留着」.
    StartOver,
    /// 「在访达中打开」 (Windows: 「在文件资源管理器中打开」).
    Reveal,
    /// 「提交反馈」.
    Feedback,
    /// 「退出 Drifting」.
    Quit,
}

impl PageButton {
    /// The button's element id (and debug selector).
    pub fn id(self) -> &'static str {
        match self {
            PageButton::Update => "library-failure-update",
            PageButton::Retry => "library-failure-retry",
            PageButton::Restore => "library-failure-restore",
            PageButton::Export => "library-failure-export",
            PageButton::Backup => "library-failure-backup",
            PageButton::StartOver => "library-failure-start-over",
            PageButton::Reveal => "library-failure-reveal",
            PageButton::Feedback => "library-failure-feedback",
            PageButton::Quit => "library-failure-quit",
        }
    }
}

/// The page's buttons, in their order: 「检查更新」 first for a library a
/// newer version wrote (when this build can update); with the app's
/// recovery registered, 「重试升级」 for the two upgrade causes and
/// 「恢复安全副本」「导出安全副本」 when there is a checked safety snapshot,
/// 「从备份恢复」「另建新资料库，旧的留着」 for a library damaged or missing;
/// 「在访达中打开」 when there is a folder to open, 「提交反馈」,
/// 「退出 Drifting」.
pub fn buttons(failure: &LibraryFailure, cx: &App) -> Vec<PageButton> {
    let mut out = Vec::with_capacity(9);
    // A phone has no folder to open, is updated by its store, and is left
    // by its own gesture.
    let phone = touch::is_phone(cx);
    if !phone && failure.cause == Cause::Newer && update_button(cx).is_some() {
        out.push(PageButton::Update);
    }
    if cx.has_global::<RecoveryHook>() {
        if matches!(
            failure.cause,
            Cause::UpgradeUnfinished | Cause::UpgradedUnopenable
        ) {
            out.push(PageButton::Retry);
        }
        if failure.safety_copy.is_some() {
            out.push(PageButton::Restore);
            out.push(PageButton::Export);
        }
        if matches!(failure.cause, Cause::Damaged | Cause::Missing) {
            out.push(PageButton::Backup);
            out.push(PageButton::StartOver);
        }
    }
    if !phone && failure.folder.is_some() {
        out.push(PageButton::Reveal);
    }
    out.push(PageButton::Feedback);
    if !phone {
        out.push(PageButton::Quit);
    }
    out
}

/// A button's words, as drawn and as its name for assistive technology.
pub fn button_label(button: PageButton, cx: &App) -> SharedString {
    match button {
        PageButton::Update => update_button(cx)
            .map(|b| b.label)
            .unwrap_or_else(|| t(cx, dr_i18n::keys::settings::update::CHECK_ACTION)),
        PageButton::Retry => t(cx, k::RETRY_UPGRADE),
        PageButton::Restore => t(cx, dr_i18n::keys::database_recovery::RESTORE),
        PageButton::Export => t(cx, dr_i18n::keys::database_recovery::EXPORT),
        PageButton::Backup => t(cx, dr_i18n::keys::settings::sync::backup::RESTORE_TITLE),
        PageButton::StartOver => t(cx, k::START_OVER),
        PageButton::Reveal => t(cx, dr_i18n::keys::settings::sync::projection::REVEAL),
        PageButton::Feedback => t(cx, dr_i18n::keys::feedback::TITLE),
        PageButton::Quit => quit_label(cx),
    }
}

/// The tray menu's 「退出 Drifting」 in the interface language
/// (`dr_platform::tray::TrayLabels`).
fn quit_label(cx: &App) -> SharedString {
    dr_platform::tray::TrayLabels::for_locale(Strings::get(cx).locale().code())
        .quit
        .into()
}

/// What a click on the page's update button does.
pub type RunUpdate = Rc<dyn Fn(&mut App)>;

/// Opens the feedback dialog from the page.
pub type OpenFeedback = Rc<dyn Fn(&mut Window, &mut App)>;

/// What the page's update button says and does now: what the update row in
/// Settings › 关于 would (M42 registers it, [`set_update_button`]).
#[derive(Clone)]
pub struct UpdateButton {
    pub label: SharedString,
    /// A check or a download is under way: the button turns and does
    /// nothing.
    pub busy: bool,
    /// What a click does; `None` while busy.
    pub run: Option<RunUpdate>,
}

type MakeUpdateButton = Rc<dyn Fn(&App) -> Option<UpdateButton>>;

struct UpdateHook(MakeUpdateButton);

impl Global for UpdateHook {}

/// Registers the page's update button. `make` answers `None` when this
/// build cannot update (no update row control and no state to follow);
/// without a registered maker the page has no update button either.
pub fn set_update_button(cx: &mut App, make: impl Fn(&App) -> Option<UpdateButton> + 'static) {
    cx.set_global(UpdateHook(Rc::new(make)));
}

pub(crate) fn update_button(cx: &App) -> Option<UpdateButton> {
    let make = cx.try_global::<UpdateHook>()?.0.clone();
    make(cx)
}

/// What 「重试升级」 or 「恢复安全副本」 asks the app for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recover {
    /// Open the library again.
    Retry,
    /// Set the library aside, put the safety snapshot with this recovery id
    /// in its place and open it.
    Restore(String),
    /// Check the backup at this path, put it in the library's place (what
    /// is left there kept with the pre-restore copies) and open it.
    Backup(PathBuf),
    /// Move the library's folder aside and open a new library.
    StartOver,
}

/// Why a chosen backup was not restored; the library is as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not a backup, or damaged.
    Invalid,
    /// A newer Drifting made it.
    Newer,
    /// The disk has no room for it.
    NoSpace,
    /// Anything else; the log has it.
    Other,
}

/// Opens the library for [`Recover`], off the main thread: the workspace,
/// or the failure to show instead.
pub type OpenLibrary =
    Arc<dyn Fn(Recover) -> Result<dr_workspace::Workspace, LibraryFailure> + Send + Sync>;

/// Puts the backup at the path in the library's place ([`Recover::Backup`])
/// and opens it, off the main thread.
pub type RestoreBackup =
    Arc<dyn Fn(&Path) -> Result<dr_workspace::Workspace, Refused> + Send + Sync>;

/// Writes the safety snapshot with this recovery id to the path, off the
/// main thread.
pub type ExportCopy = Arc<dyn Fn(&str, &Path) -> Result<(), String> + Send + Sync>;

/// What the page's recovery buttons do: the app's (it knows where the
/// library lives and how it is opened).
#[derive(Clone)]
pub struct Recovery {
    pub open: OpenLibrary,
    pub export: ExportCopy,
    pub backup: RestoreBackup,
}

struct RecoveryHook(Recovery);

impl Global for RecoveryHook {}

/// Registers the page's 「重试升级」「恢复安全副本」「导出安全副本」; without
/// it the page has none of them.
pub fn set_recovery(cx: &mut App, recovery: Recovery) {
    cx.set_global(RecoveryHook(recovery));
}

/// What the line under the buttons says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// 「安全副本已导出。」
    Exported,
    /// 「恢复操作未能完成；未激活任何未经校验的数据库。」
    Failed,
    /// Why the chosen backup was not restored, as Settings says it.
    Refused(Refused),
}

/// The recovery buttons' state: which one runs, and the line under them.
#[derive(Default)]
struct Progress {
    busy: Option<PageButton>,
    said: Option<Said>,
}

impl Global for Progress {}

/// The line under the buttons now, if any.
pub fn said(cx: &App) -> Option<Said> {
    cx.try_global::<Progress>().and_then(|p| p.said)
}

/// The recovery button running now, if any.
pub fn busy(cx: &App) -> Option<PageButton> {
    cx.try_global::<Progress>().and_then(|p| p.busy)
}

fn set_progress(cx: &mut App, busy: Option<PageButton>, said: Option<Said>) {
    let progress = cx.default_global::<Progress>();
    progress.busy = busy;
    progress.said = said;
    cx.refresh_windows();
}

/// 「重试升级」 or 「恢复安全副本」: the app opens the library (off the main
/// thread) and the windows take it up; another failure replaces this one.
pub fn recover(how: Recover, cx: &mut App) {
    let Some(recovery) = cx.try_global::<RecoveryHook>().map(|h| h.0.clone()) else {
        return;
    };
    if busy(cx).is_some() {
        return;
    }
    let button = match how {
        Recover::Retry => PageButton::Retry,
        Recover::Restore(_) => PageButton::Restore,
        Recover::Backup(_) => PageButton::Backup,
        Recover::StartOver => PageButton::StartOver,
    };
    let Some(shown) = current(cx) else {
        return;
    };
    set_progress(cx, Some(button), None);
    let refused = Arc::new(std::sync::Mutex::new(None));
    let why = refused.clone();
    crate::library::open_after_failure(
        cx,
        move || match how {
            Recover::Backup(from) => (recovery.backup)(&from).map_err(|e| {
                *why.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                shown
            }),
            how => (recovery.open)(how),
        },
        move |failure, cx| {
            let failed = failure.is_some();
            if let Some(failure) = failure
                && cx.has_global::<Services>()
            {
                log::error!(
                    "the library still could not be opened: {} ({})",
                    failure.cause.slug(),
                    failure.code
                );
                cx.global_mut::<Services>().library_failure = Some(failure);
            }
            let said = match *refused.lock().unwrap_or_else(|e| e.into_inner()) {
                Some(why) => Said::Refused(why),
                None => Said::Failed,
            };
            set_progress(cx, None, failed.then_some(said));
        },
    );
}

/// 「从备份恢复」: the open panel, then [`recover`] with the chosen file.
pub fn choose_backup(cx: &mut App) {
    if busy(cx).is_some() {
        return;
    }
    let chosen = dr_ui::files::choose(
        gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t(cx, dr_i18n::keys::settings::sync::backup::RESTORE_BUTTON)),
        },
        &[dr_store::backup::EXTENSION],
        cx,
    );
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(files))) = chosen.await
            && let Some(path) = files.first().cloned()
        {
            cx.update(|cx| recover(Recover::Backup(path), cx));
            // A phone's copy of the file lasts as long as `files`.
            while cx.update(|cx| busy(cx).is_some()) {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(200))
                    .await;
            }
        }
    })
    .detach();
}

/// The name 「导出安全副本」 offers, 0.1's: `Drifting-database-safety-<the
/// first 16 characters of the recovery id>.sqlite`.
pub fn export_name(recovery_id: &str) -> String {
    let short: String = recovery_id.chars().take(16).collect();
    format!("Drifting-database-safety-{short}.sqlite")
}

/// 「导出安全副本」: a save dialog in the home folder, then the copy written
/// there off the main thread.
pub fn export(cx: &mut App) {
    let Some(recovery) = cx.try_global::<RecoveryHook>().map(|h| h.0.clone()) else {
        return;
    };
    let Some(id) = current(cx).and_then(|f| f.safety_copy) else {
        return;
    };
    if busy(cx).is_some() {
        return;
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let chosen = dr_ui::files::choose_new(&home, Some(&export_name(&id)), cx);
    set_progress(cx, Some(PageButton::Export), None);
    cx.spawn(async move |cx| {
        let to = match chosen.await {
            Ok(Ok(Some(to))) => to,
            _ => {
                cx.update(|cx| set_progress(cx, None, None));
                return;
            }
        };
        let path = to.path().to_owned();
        let written = cx
            .background_executor()
            .spawn(async move { (recovery.export)(&id, &path) })
            .await;
        if written.is_ok() && !cx.update(|cx| to.finish(cx)).await {
            cx.update(|cx| set_progress(cx, None, None));
            return;
        }
        cx.update(|cx| {
            let said = match written {
                Ok(()) => Said::Exported,
                Err(why) => {
                    log::error!("the safety copy could not be exported: {why}");
                    Said::Failed
                }
            };
            set_progress(cx, None, Some(said));
        });
    })
    .detach();
}

/// The failure the app started with, while no library has been taken up
/// since.
pub fn current(cx: &App) -> Option<LibraryFailure> {
    let services = cx.try_global::<Services>()?;
    if services.library.is_some() {
        return None;
    }
    services.library_failure.clone()
}

/// The prototype's measures: the column is 520 wide and sits a little
/// above the middle; 14 under the heading, 6 between the lines, 28 above
/// the buttons, 8 between them.
const WIDTH: f32 = 520.0;
const RAISE: f32 = 70.0;
const HEADING_GAP: f32 = 14.0;
const LINE_GAP: f32 = 6.0;
const BUTTONS_GAP: f32 = 28.0;
const BUTTON_GAP: f32 = 8.0;
/// The line under the buttons: as far under them as the lines are apart.
const SAID_GAP: f32 = 14.0;
/// The heading: the structure face, a little larger than 「全部项目」.
const HEADING_SIZE: f32 = 24.0;
const HEADING_LINE: f32 = 32.0;
/// On a phone: how far the page's words stand in, and its buttons, one under
/// the other.
const PHONE_INSET: f32 = 16.0;
const PHONE_PAD: f32 = 14.0;
const PHONE_BUTTON_GAP: f32 = 10.0;
const PHONE_VEIL: f32 = 0.88;

/// The page's column: the lines and the buttons, centred in the window.
/// `on_feedback` opens the feedback dialog with [`feedback_message`].
pub(crate) fn page(
    failure: &LibraryFailure,
    on_feedback: OpenFeedback,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let s = theme.scale;
    let lines = lines(failure.cause, cx);
    let line = |id: &'static str, text: SharedString| {
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .child(dr_ui::text::wrapped(text))
    };
    let running = busy(cx);
    let phone = theme.touch();
    let row = buttons(failure, cx)
        .into_iter()
        .enumerate()
        .map(|(i, which)| {
            let label = button_label(which, cx);
            let button = Button::new(which.id(), label)
                .map(|b| if phone { b.wide() } else { b })
                // The first way to get the library back is what the page is for.
                .map(|b| {
                    if phone && i == 0 && which != PageButton::Feedback {
                        b.primary()
                    } else {
                        b
                    }
                });
            match which {
                PageButton::Retry
                | PageButton::Restore
                | PageButton::Export
                | PageButton::Backup
                | PageButton::StartOver => {
                    let copy = failure.safety_copy.clone();
                    button
                        .busy(running == Some(which))
                        .disabled(running.is_some())
                        .on_click(move |_, _, cx| match which {
                            PageButton::Retry => recover(Recover::Retry, cx),
                            PageButton::Backup => choose_backup(cx),
                            PageButton::StartOver => recover(Recover::StartOver, cx),
                            PageButton::Restore => {
                                if let Some(id) = copy.clone() {
                                    recover(Recover::Restore(id), cx)
                                }
                            }
                            _ => export(cx),
                        })
                }
                PageButton::Update => match update_button(cx) {
                    Some(update) => button
                        .busy(update.busy)
                        .disabled(update.run.is_none())
                        .when_some(update.run, |b, run| b.on_click(move |_, _, cx| run(cx))),
                    None => button.disabled(true),
                },
                PageButton::Reveal => {
                    let folder = failure.folder.clone();
                    button.on_click(move |_, _, cx| {
                        if let Some(folder) = &folder {
                            cx.open_with_system(folder);
                        }
                    })
                }
                PageButton::Feedback => {
                    let open = on_feedback.clone();
                    button.on_click(move |_, window, cx| open(window, cx))
                }
                PageButton::Quit => button.text().on_click(|_, _, cx| crate::quit::request(cx)),
            }
            .into_any_element()
        });
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .px(px(if phone { PHONE_INSET } else { 32.0 }))
        .when(phone, |el| {
            el.pt(px(touch::head(cx))).pb(px(touch::edge(cx)))
        })
        .child(
            div()
                .id("library-failure")
                .debug_selector(|| "library-failure".into())
                .w(px(WIDTH))
                .max_w_full()
                .when(!phone, |el| el.mt(px(-RAISE)))
                // On a phone the sea is under it: the words lie on a veil.
                .when(phone, |el| {
                    el.w_full()
                        .p(px(PHONE_PAD))
                        .rounded(px(radius::SM))
                        .bg(p.desk.alpha(PHONE_VEIL))
                })
                .flex()
                .flex_col()
                .child(
                    line("library-failure-heading", lines.heading)
                        .font_role(Role::Structure)
                        .weight(weight::BOLD)
                        .type_px(HEADING_SIZE, HEADING_LINE)
                        .text_color(p.ink(1).solid()),
                )
                .child(
                    div()
                        .mt(px(HEADING_GAP))
                        .flex()
                        .flex_col()
                        .gap(px(LINE_GAP))
                        .font_role(Role::Ui)
                        .map(|el| {
                            if phone {
                                el.type_px(s.body, 25.0)
                            } else {
                                el.type_px(s.secondary, s.line_body + 2.0)
                            }
                        })
                        .text_color(p.ink(2).solid())
                        .when_some(lines.second, |el, second| {
                            el.child(line("library-failure-second", second))
                        })
                        .child(line("library-failure-what-to-do", lines.what_to_do)),
                )
                .child(
                    div()
                        .mt(px(BUTTONS_GAP))
                        .flex()
                        .map(|el| {
                            if phone {
                                el.flex_col().gap(px(PHONE_BUTTON_GAP))
                            } else {
                                el.flex_row().flex_wrap().gap(px(BUTTON_GAP))
                            }
                        })
                        .children(row),
                )
                .when_some(said(cx), |el, said| {
                    use dr_i18n::keys::{database_recovery, settings::sync::backup::errors};
                    let words = match said {
                        Said::Exported => database_recovery::EXPORTED,
                        Said::Failed | Said::Refused(Refused::Other) => {
                            database_recovery::ACTION_FAILED
                        }
                        Said::Refused(Refused::Invalid) => errors::INVALID,
                        Said::Refused(Refused::Newer) => errors::NEWER,
                        Said::Refused(Refused::NoSpace) => errors::NO_SPACE,
                    };
                    el.child(
                        line("library-failure-said", t(cx, words))
                            .mt(px(SAID_GAP))
                            .font_role(Role::Ui)
                            .type_px(s.secondary, s.line_body + 2.0)
                            .text_color(p.ink(2).solid()),
                    )
                }),
        )
        .into_any_element()
}
