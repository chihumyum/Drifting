//! Whole-library backup and restore (the 0.1 client's
//! `LibraryBackupSettings`, on F2's `dr_store::backup`).
//!
//! - 「导出备份…」 ([`backup`]): the save panel (`Drifting-<date>.drifting`),
//!   then 「正在备份…」 while the package is written off the main thread (the
//!   library stays in use), then what it holds: 「已保存「…」。」, the books,
//!   asset files and size, and the asset files this device does not have.
//! - 「选择备份…」 ([`restore`]): the open panel, then 「正在核对…」 while the
//!   package is checked and extracted beside the library (still in use),
//!   then the 0.1 question: the file, when it was made, what it holds and
//!   which books, and that the current library is saved first. 「替换并恢复」
//!   hands the checked copy to the shell's [`Replace`], which closes the
//!   library, replaces it and opens it again; 「取消」 lets the copy go.
//! - A Drifting 0.1 backup chosen there (2026-12-17 作者定：0.1 的整库备份
//!   走 0.1 导入) is checked as 0.1 did and extracted, still 「正在校验…」,
//!   into `<library>/legacy-backup/<the backup's name>/` as a 0.1 library
//!   (an earlier one there removed first); the dialog goes and the 0.1
//!   import (M10, [`set_import_legacy`]) takes that folder, as 「导入 ·
//!   Drifting 0.1」 takes a chosen folder: its dialogs, its receipt, a new
//!   library. The backup file is only read.
//!
//! A failure says why and leaves the library as it was.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use dr_i18n::keys;
use dr_store::StoreError;
use dr_store::backup::{self as store_backup, BackupSummary, Progress, StagedBackup, Step};
use dr_ui::files::{Chosen, Destination};
use dr_workspace::commands::EntityIn;
use dr_workspace::commands::book::{BookList, ListBooksIn};
use dr_workspace::commands::v3::entry::EntryGet;
use dr_workspace::{Actor, Workspace};
use futures::StreamExt as _;
use gpui::{App, Entity, PathPromptOptions, Task};

use crate::book::start_dir;
use crate::dialog::{State, TransferDialog};

use keys::settings::sync::backup as k;

/// Replaces the library with a checked backup: the shell closes the library
/// (everything holding it), calls `Library::restore_staged` and opens the
/// restored one (dr-store leaves the old one as it was on failure). The
/// dialog shows 「正在恢复…」 until the task ends; `Err` is said in it.
pub type Replace = Rc<dyn Fn(StagedBackup, ReportProgress, &mut App) -> Task<Result<(), String>>>;

/// Reports the store's current step from its worker thread. Keep this only
/// for the operation's lifetime; dropping it lets the dialog drain the last
/// reports before displaying the outcome. Losing a window does not cancel
/// the backup or interrupt a library replacement.
pub type ReportProgress = Box<dyn FnMut(&Progress) -> bool + Send>;

/// One receiver per operation. Completion waits for this task, so an old
/// inspection report cannot overwrite the subsequent restore's progress.
fn report_to(dialog: &Entity<TransferDialog>, cx: &mut App) -> (ReportProgress, Task<()>) {
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<Progress>();
    let shown = dialog.downgrade();
    let updates = cx.spawn(async move |cx| {
        while let Some(p) = rx.next().await {
            shown
                .update(cx, |d, cx| {
                    if let State::Working { name, progress, .. } = &mut d.state {
                        let key = match p.step {
                            Step::Snapshot | Step::Pack | Step::SaveCurrent => k::EXPORTING,
                            Step::Extract | Step::Verify => k::INSPECTING,
                            Step::CopyAssets | Step::Replace => k::RESTORING,
                        };
                        *name = d.i18n.t(key).to_owned();
                        // The total belongs to this step, not the whole
                        // operation. Snapshot/verification/replacement have
                        // no byte total and remain indeterminate.
                        *progress = (p.total > 0)
                            .then(|| (p.done as f64 / p.total as f64).clamp(0.0, 1.0) as f32);
                        cx.notify();
                    }
                })
                .ok();
        }
    });
    let report = Box::new(move |p: &Progress| {
        let _ = tx.unbounded_send(*p);
        true
    });
    (report, updates)
}

struct Replacer(Replace);

impl gpui::Global for Replacer {}

/// Registers what replaces the library ([`Replace`]): the shell's swap
/// (close everything that holds the library, `Library::restore_staged`,
/// open the restored one), wired by the app once the shell has it.
pub fn set_replace(cx: &mut App, replace: Replace) {
    cx.set_global(Replacer(replace));
}

/// The registered [`Replace`]; without one a restore checks and asks, then
/// says it could not replace the library (nothing changes).
pub fn replacer(cx: &App) -> Replace {
    cx.try_global::<Replacer>()
        .map(|r| r.0.clone())
        .unwrap_or_else(|| {
            Rc::new(|_, _, cx| {
                cx.background_executor().spawn(async {
                    Err("this build cannot replace the open library yet".to_owned())
                })
            })
        })
}

/// Hands the folder a 0.1 backup was extracted into to the 0.1 import
/// (M10): `false` when it cannot take it now (an import is open, or this
/// build has none).
pub type ImportLegacy = Rc<dyn Fn(PathBuf, &mut App) -> bool>;

struct LegacyImporter(ImportLegacy);

impl gpui::Global for LegacyImporter {}

/// Registers the 0.1 import's entry for 0.1 backups ([`ImportLegacy`]),
/// wired by the app. Without one a 0.1 backup is refused as before.
pub fn set_import_legacy(cx: &mut App, import: ImportLegacy) {
    cx.set_global(LegacyImporter(import));
}

/// Where a 0.1 backup is extracted for the import, inside the library's
/// folder.
pub const LEGACY_DIR: &str = "legacy-backup";

/// Extracts the 0.1 backup `package` into `<root>/legacy-backup/<its
/// name>/` (what was there before removed first): the folder the 0.1
/// import reads.
pub fn extract_legacy(
    root: &Path,
    package: &Path,
    report: &mut ReportProgress,
) -> Result<PathBuf, StoreError> {
    let base = root.join(LEGACY_DIR);
    match std::fs::remove_dir_all(&base) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let name = package
        .file_stem()
        .map(|s| s.to_string_lossy().trim().to_owned())
        .filter(|s| !s.is_empty() && !s.starts_with('.'))
        .unwrap_or_else(|| "Drifting 0.1".to_owned());
    let folder = base.join(name);
    match dr_import_v1::backup::extract(package, &folder, &mut |p| report(p)) {
        Ok(summary) => {
            log::info!(
                "a 0.1 backup from {} ({} projects) extracted for the import",
                summary.app_version,
                summary.projects.len()
            );
            Ok(folder)
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&base);
            Err(e)
        }
    }
}

/// `1.5 MB`, as 0.1 wrote sizes in these sentences.
pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    if b < 1024.0 * 1024.0 {
        format!("{} KB", ((b / 1024.0).round() as u64).max(1))
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", b / 1024.0 / 1024.0)
    } else {
        format!("{:.2} GB", b / 1024.0 / 1024.0 / 1024.0)
    }
}

/// `Drifting-2026-11-08.drifting`.
pub fn backup_filename(now: chrono::DateTime<chrono::Local>) -> String {
    format!(
        "Drifting-{}.{}",
        now.format("%Y-%m-%d"),
        store_backup::EXTENSION
    )
}

fn summary_text(dialog: &TransferDialog, s: &BackupSummary) -> String {
    dialog.i18n.fmt(
        k::SUMMARY,
        &[
            ("projects", &s.books.len()),
            ("assets", &s.asset_files),
            ("size", &size(s.package_bytes)),
        ],
    )
}

/// 「导出备份…」: the save panel, then [`backup_path`].
pub fn backup(cx: &mut App) {
    dr_shell::workspace::with_workspace(cx, |ws, _, cx| {
        let Some(lib) = ws.library.clone() else {
            return;
        };
        let path = dr_ui::files::choose_new(
            &start_dir(),
            Some(&backup_filename(chrono::Local::now())),
            cx,
        );
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(to))) = path.await {
                cx.update(|cx| {
                    backup_path(lib, to, cx);
                });
            }
        })
        .detach();
    });
}

/// Writes a backup of `lib` to `to` (whole or not at all). On a phone the
/// author is then asked where it goes; not taken, the dialog just closes.
pub fn backup_path(
    lib: Workspace,
    to: impl Into<Destination>,
    cx: &mut App,
) -> Entity<TransferDialog> {
    let to = to.into();
    let (file, path) = (to.name(), to.path().to_owned());
    let dialog = TransferDialog::show(
        State::Working {
            title: k::EXPORT_TITLE,
            name: dr_shell::t(cx, k::EXPORTING).to_string(),
            progress: None,
        },
        cx,
    );
    let (mut report, updates) = report_to(&dialog, cx);
    // The words of the last minute are counted, not stored yet.
    dr_view_stats::flush(cx);
    let job = cx.background_executor().spawn(async move {
        let names = book_names(&lib);
        let summary = lib
            .library()
            .export_backup_with(&path, &names, &mut report)?;
        let left_out = names_of(&lib, &summary.unreadable, &names);
        Ok::<_, StoreError>((summary, left_out))
    });
    let shown = dialog.clone();
    cx.spawn(async move |cx| {
        let result = job.await;
        updates.await;
        if result.is_ok() && !cx.update(|cx| to.finish(cx)).await {
            shown.update(cx, |d, cx| d.done(cx));
            return;
        }
        shown.update(cx, |d, cx| match result {
            Ok((summary, left_out)) => {
                let mut text = format!(
                    "{}\n{}",
                    d.i18n.fmt(k::EXPORTED, &[("file", &file)]),
                    summary_text(d, &summary)
                );
                if summary.missing_assets > 0 {
                    text.push('\n');
                    text.push_str(
                        &d.i18n
                            .fmt(k::MISSING_ASSETS, &[("count", &summary.missing_assets)]),
                    );
                }
                if !left_out.is_empty() {
                    let names = few(&left_out, &d.i18n);
                    text.push('\n');
                    text.push_str(&d.i18n.fmt(
                        k::UNREADABLE,
                        &[("count", &left_out.len()), ("names", &names)],
                    ));
                }
                d.set(
                    State::Done {
                        title: k::EXPORT_TITLE,
                        text,
                    },
                    cx,
                );
            }
            Err(e) => d.fail(k::EXPORT_TITLE, reason(&e), e.to_string(), cx),
        });
    })
    .detach();
    dialog
}

pub(crate) fn book_names(lib: &Workspace) -> HashMap<String, String> {
    lib.run::<BookList>(&Actor::User, ListBooksIn { trashed: true })
        .map(|o| o.output.into_iter().map(|b| (b.id, b.name)).collect())
        .unwrap_or_default()
}

/// The first five of `names` ([`names_of`]), and whether there are more.
pub(crate) fn few(names: &[String], i18n: &dr_i18n::I18n) -> String {
    let named = |name: &String| match name.as_str() {
        "" => i18n.t(keys::all_projects::transfer::NAMELESS).to_owned(),
        _ => name.clone(),
    };
    let shown: Vec<String> = names.iter().take(5).map(named).collect();
    let shown = i18n.list(&shown);
    if names.len() > 5 {
        shown + "……"
    } else {
        shown
    }
}

/// What the author calls these documents: the entry whose prose one is, or
/// its book; empty for a book whose own document, and so its name, is among
/// them.
pub(crate) fn names_of(
    lib: &Workspace,
    docs: &[String],
    books: &HashMap<String, String>,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for doc in docs {
        let book = lib
            .library()
            .doc_info(doc)
            .ok()
            .flatten()
            .and_then(|i| i.book_id);
        let entry = doc
            .strip_prefix("body:")
            .and_then(|body| body.split('/').next())
            .zip(book.clone())
            .and_then(|(id, book)| {
                let id = id.to_owned();
                lib.run::<EntryGet>(&Actor::User, EntityIn { book, id })
                    .ok()
            })
            .map(|o| o.output.title)
            .filter(|title| !title.is_empty());
        let name = entry
            .or_else(|| book.and_then(|b| books.get(&b).cloned()))
            .unwrap_or_default();
        if name.is_empty() || !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The sentence for a failed backup, check or restore (0.1's codes, and
/// 0.1's own backups).
fn reason(e: &StoreError) -> dr_i18n::Key {
    match e {
        e if e.is_disk_full() => k::errors::NO_SPACE,
        StoreError::Backup { code, .. } if *code == store_backup::NEWER => k::errors::NEWER,
        StoreError::Backup { code, .. } if *code == store_backup::LEGACY => k::errors::LEGACY,
        StoreError::Backup { .. } => k::errors::INVALID,
        _ => k::errors::UNKNOWN,
    }
}

/// 「选择备份…」: the open panel, then [`restore_path`].
pub fn restore(replace: Replace, cx: &mut App) {
    dr_shell::workspace::with_workspace(cx, move |ws, _, cx| {
        let Some(lib) = ws.library.clone() else {
            return;
        };
        let paths = dr_ui::files::choose(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(dr_shell::t(cx, k::RESTORE_BUTTON)),
            },
            &[store_backup::EXTENSION],
            cx,
        );
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(path))) = paths.await {
                cx.update(|cx| {
                    restore_path(lib, path, replace, cx);
                });
            }
        })
        .detach();
    });
}

/// Checks the backup at `path` beside `lib`, asks, then replaces the
/// library through `replace`.
pub fn restore_path(
    lib: Workspace,
    path: impl Into<Chosen>,
    replace: Replace,
    cx: &mut App,
) -> Entity<TransferDialog> {
    let chosen = path.into();
    let file = chosen.first().map(|p| file_name(p)).unwrap_or_default();
    let dialog = TransferDialog::show(
        State::Working {
            title: k::RESTORE_TITLE,
            name: dr_shell::t(cx, k::INSPECTING).to_string(),
            progress: None,
        },
        cx,
    );
    let root = lib.library().paths().root.clone();
    let synced = dr_workspace::sync::belongs_to_account(lib.library()).unwrap_or(false);
    let version = lib.library().options().app_version.clone();
    let (mut report, updates) = report_to(&dialog, cx);
    let legacy = cx.try_global::<LegacyImporter>().map(|i| i.0.clone());
    let can_import = legacy.is_some();
    let job = cx.background_executor().spawn(async move {
        let path = chosen.first().map_or(Path::new(""), PathBuf::as_path);
        match store_backup::stage_with(&root, path, &version, &mut report) {
            // A 0.1 backup goes to the 0.1 import.
            Err(e) if is_legacy(&e) && can_import => {
                extract_legacy(&root, path, &mut report).map(Staged::Legacy)
            }
            staged => {
                let mut staged = staged?;
                let names = book_names(&lib);
                staged.name_current(names.clone());
                Ok(Staged::Backup(Box::new(staged), names))
            }
        }
    });
    let shown = dialog.clone();
    cx.spawn(async move |cx| {
        let staged = job.await;
        updates.await;
        let staged = match staged {
            Ok(Staged::Legacy(folder)) => {
                shown.update(cx, |d, cx| {
                    let import = legacy.expect("extracted only with an import");
                    if import(folder, cx) {
                        d.done(cx);
                    } else {
                        d.fail(
                            k::RESTORE_TITLE,
                            k::errors::LEGACY,
                            "the 0.1 import could not take the backup now".into(),
                            cx,
                        );
                    }
                });
                return;
            }
            Ok(Staged::Backup(staged, here)) => Ok((*staged, here)),
            Err(e) => Err(e),
        };
        shown.update(cx, |d, cx| match staged {
            Ok((staged, here)) => {
                let s = staged.summary();
                // A copy an earlier version saved before a restore names no
                // book; most of them are here still.
                let names: Vec<String> = s
                    .books
                    .iter()
                    .map(|b| {
                        b.name
                            .as_ref()
                            .or_else(|| here.get(&b.id))
                            .filter(|name| !name.trim().is_empty())
                            .cloned()
                            .unwrap_or_else(|| d.i18n.t(keys::common::UNTITLED).to_owned())
                    })
                    .collect();
                let names = if names.is_empty() {
                    d.i18n.t(k::NO_PROJECTS).to_owned()
                } else {
                    few(&names, &d.i18n)
                };
                let date = chrono::DateTime::from_timestamp_millis(s.created_at_ms)
                    .map(|t| {
                        t.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default();
                // 「打开恢复前副本」 is not on a phone, so its question does
                // not send anyone there.
                let question = if dr_ui::touch::is_phone(cx) {
                    keys::phone_settings::RESTORE_CONFIRM
                } else {
                    k::RESTORE_CONFIRM
                };
                let mut text = d.i18n.fmt(
                    question,
                    &[
                        ("file", &file),
                        ("date", &date),
                        ("summary", &summary_text(d, s)),
                        ("projects", &names),
                    ],
                );
                if synced {
                    text.push_str("\n\n");
                    text.push_str(d.i18n.t(k::RESTORE_SYNCED));
                }
                d.ask(
                    State::Confirm {
                        title: k::RESTORE_TITLE,
                        text,
                        confirm: k::RESTORE_CONFIRM_BUTTON,
                    },
                    Box::new(move |dialog, cx| run_replace(dialog, staged, replace, cx)),
                    cx,
                );
            }
            Err(e) => d.fail(k::RESTORE_TITLE, reason(&e), e.to_string(), cx),
        });
    })
    .detach();
    dialog
}

/// What checking a chosen file gave.
enum Staged {
    /// One of this build's backups, ready to replace the library, and what
    /// the books here are called.
    Backup(Box<StagedBackup>, HashMap<String, String>),
    /// A 0.1 backup, extracted for the 0.1 import into this folder.
    Legacy(PathBuf),
}

fn is_legacy(e: &StoreError) -> bool {
    matches!(e, StoreError::Backup { code, .. } if *code == store_backup::LEGACY)
}

fn run_replace(
    dialog: Entity<TransferDialog>,
    staged: StagedBackup,
    replace: Replace,
    cx: &mut App,
) {
    let restoring = dr_shell::t(cx, k::RESTORING).to_string();
    dialog.update(cx, |d, cx| {
        d.set(
            State::Working {
                title: k::RESTORE_TITLE,
                name: restoring,
                progress: None,
            },
            cx,
        )
    });
    let (report, updates) = report_to(&dialog, cx);
    let task = replace(staged, report, cx);
    cx.spawn(async move |cx| {
        let result = task.await;
        updates.await;
        dialog.update(cx, |d, cx| match result {
            Ok(()) => d.done(cx),
            Err(e) => d.fail(k::RESTORE_TITLE, k::errors::UNKNOWN, e, cx),
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use dr_i18n::{I18n, Locale, Platform};

    use super::few;

    #[test]
    fn what_was_left_out_is_named_in_the_authors_language() {
        let names: Vec<String> = ["One", "Two", ""].map(str::to_owned).into();
        let en = I18n::new(Locale::En, Platform::Mac);
        let nameless = "a project whose name can’t be read either";
        assert_eq!(few(&names, &en), format!("One, Two, {nameless}"));
        let zh = I18n::new(Locale::ZhCn, Platform::Mac);
        assert_eq!(few(&names, &zh), "One、Two、一个连名字也读不出来的项目");
    }
}
