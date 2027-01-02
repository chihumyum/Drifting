//! Device settings and lifecycle for the format 5 Markdown folder.

use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use dr_i18n::{Key, keys};
use dr_mirror::{Issue, Mirror, Options, Problem};
use dr_ui::{
    Theme,
    components::{Button, Dialog},
};
use futures::{FutureExt, StreamExt, future::Shared};
use gpui::{
    App, AppContext as _, Context, FocusHandle, Focusable, Global, IntoElement, ParentElement as _,
    Render, Styled as _, Task, Window, div, px,
};

use crate::{
    Services, Settings, ShellInfo, left_over,
    notifications::{NoticeAction, Notifications, Source},
    release, settings,
    strings::{Strings, t, tf, tp},
};

pub const FOLDER_KEY: &str = "markdown.folder";
pub const OFF_KEY: &str = "markdown.disabled";
/// The projects with a folder of their own on this device, book id → the
/// folder their project folder goes in (0.1's 「为本项目单独选择」,
/// 2026-12-17 作者定).
pub const PROJECT_FOLDERS_KEY: &str = "markdown.project_folders";

type Drain = Shared<Task<Result<(), String>>>;
type IssueKey = (PathBuf, Problem, Option<PathBuf>);

fn issue_key(issue: &Issue) -> IssueKey {
    (issue.path.clone(), issue.problem, issue.kept.clone())
}

#[derive(Default)]
struct State {
    running: Option<Mirror>,
    pending: Option<Drain>,
    _pump: Option<Task<()>>,
    told: HashMap<IssueKey, u64>,
    active_issues: Vec<Issue>,
    last_synced: Option<chrono::DateTime<chrono::Local>>,
    syncing: bool,
    last_error: Option<String>,
    copied_until: Option<Instant>,
    preserved_count: usize,
    composing: Arc<AtomicUsize>,
}

impl Global for State {}

enum Heard {
    Issues(Vec<Issue>),
    Kept(usize),
    Synced,
}

pub fn init(cx: &mut App) {
    let composing = cx.default_global::<State>().composing.clone();
    cx.observe_new::<gpui_prose::ProseEditor>(move |editor, _, cx| {
        let active = editor.composition().is_some();
        if active {
            composing.fetch_add(1, Ordering::Relaxed);
        }
        let counted = Rc::new(Cell::new(active));
        let observed = counted.clone();
        let counter = composing.clone();
        cx.observe_self(move |editor, _| {
            let active = editor.composition().is_some();
            if observed.replace(active) != active {
                if active {
                    counter.fetch_add(1, Ordering::Release);
                } else {
                    counter.fetch_sub(1, Ordering::Release);
                }
            }
        })
        .detach();
        let counter = composing.clone();
        cx.on_release(move |_, _| {
            if counted.get() {
                counter.fetch_sub(1, Ordering::Release);
            }
        })
        .detach();
    })
    .detach();
    // M40 may write after the editor and field drains, so it runs before
    // checkpoints and the Hosted outbound drain take their frontiers.
    release::after_drain(cx, |cx| {
        let pending = drain(cx);
        let app = cx.to_async();
        async move {
            if let Err(error) = pending.await {
                app.update(|cx| report_drain_failure(error, cx));
            }
            // The library already owns the durable prose. An unavailable
            // Markdown copy must not prevent checkpoints or Hosted's drain.
            Ok(())
        }
        .boxed_local()
    });
    release::after_release(cx, start);
    settings::set_module_row(cx, "local.markdown_folder", setting);
    left_over::register(
        cx,
        keys::left_over::FOLDER,
        |cx| {
            let there = folder(cx).is_some() || !project_folders(cx).is_empty();
            async move { there }.boxed_local()
        },
        let_go,
    );
    left_over::on_hold(cx, |_, cx| start(cx));
    cx.observe_global::<Strings>(|cx| reconfigure(cx, |_| {}))
        .detach();
    start(cx);
}

pub fn folder(cx: &App) -> Option<PathBuf> {
    Settings::device_memory(cx, FOLDER_KEY)?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

/// Every project with a folder of its own ([`PROJECT_FOLDERS_KEY`]).
pub fn project_folders(cx: &App) -> BTreeMap<String, PathBuf> {
    Settings::device_memory(cx, PROJECT_FOLDERS_KEY)
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(book, folder)| {
            let folder = folder.as_str().filter(|s| !s.is_empty())?.to_owned();
            Some((book, PathBuf::from(folder)))
        })
        .collect()
}

/// `book`'s own folder, when it has one.
pub fn project_folder(book: &str, cx: &App) -> Option<PathBuf> {
    project_folders(cx).remove(book)
}

/// Gives `book` a folder of its own (`Some`), or has it follow all
/// projects again (`None`). As when the folder for all projects changes:
/// the last pass runs where the project was, and the copy there stays.
pub fn set_project_folder(book: String, folder: Option<PathBuf>, cx: &mut App) {
    reconfigure(cx, move |cx| {
        let mut all = project_folders(cx);
        match folder {
            Some(folder) => all.insert(book, folder),
            None => all.remove(&book),
        };
        let value = (!all.is_empty()).then(|| {
            serde_json::Value::Object(
                all.into_iter()
                    .map(|(book, folder)| (book, folder.to_string_lossy().into_owned().into()))
                    .collect(),
            )
        });
        Settings::set_device_memory(cx, PROJECT_FOLDERS_KEY, value);
    });
}

/// 「为本项目单独选择」: asks for the folder `book`'s project folder goes in.
pub fn choose_for_project(book: String, cx: &mut App) {
    let prompt = t(cx, keys::settings::sync::projection::CHOOSE_PROJECT);
    let pending = dr_ui::files::choose(
        gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt),
        },
        &[],
        cx,
    );
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = pending.await else {
            return;
        };
        if let Some(folder) = paths.first().cloned() {
            cx.update(|cx| set_project_folder(book, Some(folder), cx));
        }
    })
    .detach();
}

pub fn is_on(cx: &App) -> bool {
    Settings::device_memory(cx, OFF_KEY).and_then(|v| v.as_bool()) != Some(true)
}

pub fn choose(cx: &mut App) {
    let prompt = t(cx, keys::settings::sync::projection::CHOOSE);
    let pending = dr_ui::files::choose(
        gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt),
        },
        &[],
        cx,
    );
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = pending.await else {
            return;
        };
        if let Some(folder) = paths.first().cloned() {
            cx.update(|cx| set_folder(folder, cx));
        }
    })
    .detach();
}

pub fn set_folder(folder: PathBuf, cx: &mut App) {
    reconfigure(cx, move |cx| {
        Settings::set_device_memory(
            cx,
            FOLDER_KEY,
            Some(folder.to_string_lossy().into_owned().into()),
        );
    });
}

/// No folder any more, for all projects or for one of them; whether that is
/// so. What is in them stays.
fn let_go(cx: &mut App) -> futures::future::LocalBoxFuture<'static, bool> {
    let (done, gone) = futures::channel::oneshot::channel();
    reconfigure(cx, move |cx| {
        Settings::set_device_memory(cx, FOLDER_KEY, None);
        Settings::set_device_memory(cx, PROJECT_FOLDERS_KEY, None);
        let _ = done.send(());
    });
    gone.map(|gone| gone.is_ok()).boxed_local()
}

fn drain(cx: &mut App) -> Drain {
    if let Some(pending) = cx.default_global::<State>().pending.clone() {
        return pending;
    }
    let state = cx.default_global::<State>();
    let old = state.running.take();
    let failed = t(cx, keys::k4_pages::SAVE_FAILED).to_string();
    cx.background_executor()
        .spawn(async move {
            let Some(mirror) = old else { return Ok(()) };
            let result = wait_for_settled(|| mirror.finish(LAST_PASS), &failed);
            mirror.stop();
            result
        })
        .shared()
}

/// How long the author, who quits or changes the folder, waits for files to
/// be written. What is left is written the next time.
const LAST_PASS: Duration = Duration::from_secs(5);

fn wait_for_settled(
    mut pass: impl FnMut() -> Result<dr_mirror::Report, String>,
    failed: &str,
) -> Result<(), String> {
    let since = Instant::now();
    loop {
        let result = pass()?;
        if result
            .issues
            .iter()
            .any(|i| matches!(i.problem, Problem::Disk | Problem::Unwritable))
        {
            return Err(failed.into());
        }
        if result.cut_short {
            log::info!("Markdown folder: the files left are written the next time");
            return Ok(());
        }
        if !result.waiting {
            return Ok(());
        }
        if since.elapsed() >= LAST_PASS {
            return Err(failed.into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn reconfigure(cx: &mut App, apply: impl FnOnce(&mut App) + 'static) {
    if release::is_releasing(cx) || cx.default_global::<State>().pending.is_some() {
        return;
    }
    if cx.default_global::<State>().running.is_none() {
        apply(cx);
        start(cx);
        cx.refresh_windows();
        return;
    }
    let pending = drain(cx);
    cx.default_global::<State>().pending = Some(pending.clone());
    cx.spawn(async move |cx| {
        let result = pending.await;
        cx.update(|cx| {
            cx.default_global::<State>().pending = None;
            if let Err(error) = result {
                report_drain_failure(error, cx);
            }
            apply(cx);
            start(cx);
            cx.refresh_windows();
        });
    })
    .detach();
}

fn report_drain_failure(error: String, cx: &mut App) {
    log::warn!("Markdown folder could not finish its final pass: {error}");
    Notifications::post(Source::MarkdownFolder, error, cx);
}

fn projection_names(cx: &App) -> dr_mirror::layout::Names {
    dr_mirror::layout::Names {
        contents: t(cx, keys::mirror_v5::CONTENTS).to_string(),
        assets: t(cx, keys::v5_files::LIBRARY_ROOT).to_string(),
        untitled: t(cx, keys::common::UNTITLED).to_string(),
    }
}

fn start(cx: &mut App) {
    if release::is_releasing(cx)
        || left_over::held(cx)
        || cx.default_global::<State>().pending.is_some()
        || cx.default_global::<State>().running.is_some()
    {
        return;
    }
    let (Some(root), true) = (folder(cx), is_on(cx)) else {
        return;
    };
    let Some(ws) = cx
        .try_global::<Services>()
        .and_then(|services| services.library.clone())
    else {
        return;
    };
    let Some(installation) = ws
        .library()
        .options()
        .device
        .as_ref()
        .map(|device| device.installation_id())
    else {
        return;
    };
    let app = cx
        .try_global::<ShellInfo>()
        .map_or("cc.drifting.next.dev", |info| info.bundle_id);
    let shown = root.display().to_string();
    let mut options = Options::new(root, installation, app);
    options.book_roots = project_folders(cx)
        .into_iter()
        .filter_map(|(book, folder)| Some((dr_model::id::BookId::parse(&book).ok()?, folder)))
        .collect();
    options.names = projection_names(cx);
    options.author = t(cx, keys::notifications::markdown_folder::SOURCE).to_string();
    options.conflict = t(cx, keys::notifications::markdown_folder::OVERLAP).to_string();
    use keys::editor_top_bar::status;
    options.labels.options = [
        ("draft", status::DRAFT),
        ("finished", status::FINISHED),
        ("discarded", status::DISCARDED),
        ("drifting", status::DRIFTING),
        ("resting", status::RESTING),
    ]
    .into_iter()
    .map(|(raw, key)| (raw.to_owned(), t(cx, key).to_string()))
    .collect();
    options.marker = |text| dr_editor::todo::parse(text).map(|(_, task)| task);
    let composing = cx.default_global::<State>().composing.clone();
    options.composing = Arc::new(move || composing.load(Ordering::Acquire) > 0);
    let mirror = match Mirror::start(ws, options) {
        Ok(mirror) => mirror,
        Err(error) => {
            log::warn!("Markdown folder could not start: {error}");
            let text = format!("{shown}\n{}", t(cx, problem_key(Problem::Disk)));
            Notifications::post(Source::MarkdownFolder, text, cx);
            return;
        }
    };
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<Heard>();
    let keep = tx.clone();
    let done = tx.clone();
    mirror.on_issues(move |issues| {
        let _ = tx.unbounded_send(Heard::Issues(issues.to_vec()));
    });
    mirror.on_preserved(move |files| {
        let _ = keep.unbounded_send(Heard::Kept(files.len()));
    });
    mirror.on_synced(move || {
        let _ = done.unbounded_send(Heard::Synced);
    });
    let pump = cx.spawn(async move |cx| {
        while let Some(next) = rx.next().await {
            cx.update(|cx| tell(next, cx));
        }
    });
    let state = cx.default_global::<State>();
    state.running = Some(mirror);
    state.last_error = None;
    state.active_issues.clear();
    state._pump = Some(pump);
}

fn tell(heard: Heard, cx: &mut App) {
    match heard {
        Heard::Synced => {
            let first = cx
                .default_global::<State>()
                .last_synced
                .replace(chrono::Local::now())
                .is_none();
            if first {
                cx.refresh_windows();
            }
        }
        Heard::Kept(0) => {}
        Heard::Kept(count) => {
            cx.default_global::<State>().preserved_count += count;
            let text = tp(
                cx,
                keys::notifications::markdown_folder::PRESERVED,
                count as u64,
                &[],
            );
            Notifications::post(Source::MarkdownFolder, text, cx);
            cx.refresh_windows();
        }
        Heard::Issues(issues) => {
            cx.default_global::<State>().active_issues = issues.clone();
            let mut before = std::mem::take(&mut cx.default_global::<State>().told);
            let active: HashSet<_> = issues.iter().map(issue_key).collect();
            // Free resolved notices before adding new ones: the notification
            // center is bounded, including pinned notices.
            before.retain(|key, id| {
                if active.contains(key) {
                    true
                } else {
                    Notifications::remove(*id, cx);
                    false
                }
            });
            let mut next = HashMap::new();
            for issue in issues {
                let key = issue_key(&issue);
                if next.contains_key(&key) {
                    continue;
                }
                let id = before
                    .remove(&key)
                    .filter(|id| {
                        Notifications::items(cx)
                            .iter()
                            .any(|notice| notice.id == *id)
                    })
                    .unwrap_or_else(|| {
                        let text =
                            format!("{}\n{}", issue.title, t(cx, problem_key(issue.problem)));
                        let opens = issue.doc.clone().map(|doc| (issue.book.clone(), doc));
                        let action = cx
                            .default_global::<State>()
                            .running
                            .as_ref()
                            .is_some_and(|mirror| mirror.can_acknowledge(&issue))
                            .then(|| NoticeAction {
                                label: t(cx, keys::mirror_v5::ACKNOWLEDGE_PRESERVED),
                                run: Rc::new(move |_, _, cx| {
                                    if let Some(mirror) = &cx.default_global::<State>().running {
                                        mirror.acknowledge(issue.clone());
                                    }
                                }),
                            });
                        Notifications::post_opening(Source::MarkdownFolder, text, opens, action, cx)
                    });
                Notifications::set_pinned(id, true, cx);
                next.insert(key, id);
            }
            for (_, id) in before {
                Notifications::remove(id, cx);
            }
            cx.default_global::<State>().told = next;
        }
    }
}

fn problem_key(problem: Problem) -> Key {
    use keys::{mirror_v5, notifications::markdown_folder::issue};
    match problem {
        Problem::Frontmatter => issue::FRONTMATTER,
        Problem::WrongId => mirror_v5::IDENTITY,
        Problem::Emptied => issue::EMPTY,
        Problem::StaleBase => mirror_v5::LINEAGE,
        Problem::NotUtf8 => issue::ENCODING,
        Problem::TooLarge => issue::TOO_LARGE,
        Problem::OwnedElsewhere => mirror_v5::OWNED,
        Problem::UnsafePath => mirror_v5::UNSAFE_PATH,
        Problem::Occupied => mirror_v5::OCCUPIED,
        Problem::Duplicate => mirror_v5::DUPLICATE,
        Problem::Moved => mirror_v5::MOVED,
        Problem::ReadOnly => mirror_v5::READ_ONLY,
        Problem::MalformedTable => mirror_v5::MALFORMED_TABLE,
        Problem::UnknownImage => mirror_v5::UNKNOWN_IMAGE,
        Problem::FieldConflict => mirror_v5::FIELD_CONFLICT,
        Problem::Disk => issue::UNREADABLE,
        Problem::Unwritable => mirror_v5::UNWRITABLE,
        Problem::KeyCollision => mirror_v5::KEY_COLLISION,
    }
}

/// The project open in the front window: its id and name.
fn active_project(window: &Window, cx: &App) -> Option<(String, String)> {
    // During render the host window is checked out of App. Use its root
    // directly. A separate settings window still follows the front workspace.
    let root = window.root::<crate::workspace::Workspace>().flatten();
    let ws = match &root {
        Some(root) => root.read(cx),
        None => crate::workspace::active_workspace(cx)?.read(cx).ok()?,
    };
    (!ws.shelf_open && !ws.book_id.is_empty())
        .then(|| (ws.book_id.clone(), ws.book.name.trim().to_owned()))
}

fn active_project_folder(root: &std::path::Path, window: &Window, cx: &App) -> PathBuf {
    if let Some((book, name)) = active_project(window, cx) {
        let root = project_folder(&book, cx).unwrap_or_else(|| root.to_path_buf());
        if !name.is_empty() {
            let sub = root.join(&name);
            if sub.is_dir() {
                return sub;
            }
        }
        return root;
    }
    root.to_path_buf()
}

pub fn sync_now(cx: &mut App) {
    let state = cx.default_global::<State>();
    if state.syncing || state.pending.is_some() {
        return;
    }
    if state.running.is_none() {
        return;
    }
    state.syncing = true;
    state.last_error = None;
    cx.refresh_windows();
    let pending = drain(cx);
    cx.default_global::<State>().pending = Some(pending.clone());
    cx.spawn(async move |cx| {
        let result = pending.await;
        cx.update(|cx| {
            let st = cx.default_global::<State>();
            st.pending = None;
            st.syncing = false;
            match result {
                Ok(()) => {
                    st.last_synced = Some(chrono::Local::now());
                    st.last_error = None;
                }
                Err(err) => {
                    st.last_error = Some(err);
                }
            }
            start(cx);
            cx.refresh_windows();
        });
    })
    .detach();
}

/// How the folder is doing, beside its path.
fn status(cx: &mut App) -> String {
    use keys::settings::sync::projection as k;
    let state = cx.default_global::<State>();
    let waiting = state.syncing || state.pending.is_some();
    let failed = state.last_error.is_some() || state.active_issues.iter().any(Issue::stops);
    match state.last_synced {
        _ if waiting => t(cx, k::PENDING).to_string(),
        _ if failed => t(cx, k::ERROR).to_string(),
        Some(at) => format!("{} · {}", t(cx, k::READY), at.format("%H:%M")),
        None => t(cx, k::PENDING).to_string(),
    }
}

fn setting(window: &mut Window, cx: &mut App) -> gpui::AnyElement {
    use dr_ui::style::DrStyled as _;
    use keys::settings::sync::projection as k;
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let s = theme.scale;
    let folder = folder(cx);
    let on = is_on(cx);
    let (busy, syncing, active_issues, copied_until, preserved_count) = {
        let st = cx.default_global::<State>();
        (
            st.pending.is_some(),
            st.syncing,
            st.active_issues.clone(),
            st.copied_until,
            st.preserved_count,
        )
    };
    let reveal_target = folder
        .as_deref()
        .map(|root| active_project_folder(root, window, cx));
    let copy_path = reveal_target.clone();
    let copied_recently = copied_until.is_some_and(|until| Instant::now() < until);
    let top = settings::row(
        "local.markdown_folder",
        t(cx, k::TITLE),
        Some(if on {
            t(cx, keys::mirror_v5::INTRO)
        } else {
            t(cx, k::OFF_HINT)
        }),
        if on {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(
                    Button::new("markdown-refresh", t(cx, k::REFRESH))
                        .small()
                        .disabled(folder.is_none() || busy || syncing)
                        .on_click(|_, _, cx| sync_now(cx)),
                )
                .child(
                    Button::new(
                        "markdown-copy-path",
                        t(cx, if copied_recently { k::COPIED } else { k::COPY }),
                    )
                    .small()
                    .disabled(copy_path.is_none())
                    .on_click(move |_, _, cx| {
                        if let Some(path) = &copy_path {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                path.display().to_string(),
                            ));
                            cx.default_global::<State>().copied_until =
                                Some(Instant::now() + Duration::from_secs(2));
                            cx.refresh_windows();
                        }
                    }),
                )
                .child(
                    Button::new("markdown-reveal", t(cx, k::REVEAL))
                        .small()
                        .disabled(reveal_target.is_none())
                        .on_click(move |_, _, cx| {
                            if let Some(path) = &reveal_target {
                                cx.open_with_system(path);
                            }
                        }),
                )
                .into_any_element()
        } else {
            Button::new("markdown-on", t(cx, k::TURN_ON))
                .primary()
                .small()
                .disabled(busy)
                .on_click(|_, _, cx| {
                    reconfigure(cx, |cx| Settings::set_device_memory(cx, OFF_KEY, None))
                })
                .into_any_element()
        },
        &theme,
    );
    let Some(location) = on.then(|| {
        let choose_button = Button::new("markdown-choose", t(cx, k::CHOOSE))
            .small()
            .disabled(busy);
        let choose_button = if folder.is_none() {
            choose_button.primary()
        } else {
            choose_button
        };
        let controls = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(choose_button.on_click(|_, _, cx| choose(cx)))
            .child(
                Button::new("markdown-off", t(cx, k::TURN_OFF))
                    .danger()
                    .small()
                    .disabled(busy)
                    .on_click(|_, _, cx| ask_turn_off_then(cx, |_| {})),
            );
        let status_summary: Option<gpui::SharedString> = folder
            .as_ref()
            .map(|path| format!("{} — {}", path.display(), status(cx)).into());
        // A second row on the settings slip, under a hairline.
        let mut location = settings::Row::new(
            "local.markdown_location",
            t(
                cx,
                if folder.is_some() {
                    k::ALL_PROJECTS
                } else {
                    k::ALL_PROJECTS_UNSET
                },
            ),
            controls.into_any_element(),
        );
        location.description = status_summary;
        location.rule = true;
        location.render(&theme)
    }) else {
        return top;
    };
    let mut out = div().flex().flex_col().child(top).child(location);
    // The open project's own location (0.1's 「为本项目单独选择」 /
    // 「跟随所有项目」), once there is one for all projects.
    if folder.is_some()
        && let Some((book, name)) = active_project(window, cx)
    {
        let own = project_folder(&book, cx);
        let label = tf(
            cx,
            if own.is_some() {
                k::PROJECT_CUSTOM
            } else {
                k::PROJECT_DEFAULT
            },
            &[("project", &name)],
        );
        let choose_book = book.clone();
        let controls = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                Button::new("markdown-project-choose", t(cx, k::CHOOSE_PROJECT))
                    .small()
                    .disabled(busy)
                    .on_click(move |_, _, cx| choose_for_project(choose_book.clone(), cx)),
            )
            .child(
                Button::new("markdown-project-reset", t(cx, k::RESET_PROJECT))
                    .small()
                    .disabled(busy || own.is_none())
                    .on_click(move |_, _, cx| set_project_folder(book.clone(), None, cx)),
            );
        let mut project = settings::Row::new(
            "local.markdown_project_location",
            label,
            controls.into_any_element(),
        );
        project.description = own.map(|path| path.display().to_string().into());
        project.rule = true;
        out = out.child(project.render(&theme));
    }
    if on && preserved_count > 0 {
        out = out.child(
            div()
                .px(px(16.0))
                .py(px(4.0))
                .font_role(dr_ui::fonts::Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(3).solid())
                .child(tp(
                    cx,
                    keys::notifications::markdown_folder::PRESERVED,
                    preserved_count as u64,
                    &[],
                )),
        );
    }
    if on && !active_issues.is_empty() {
        let mut issues_box = div()
            .px(px(16.0))
            .py(px(6.0))
            .flex()
            .flex_col()
            .gap(px(4.0));
        for (idx, issue) in active_issues.into_iter().enumerate() {
            let can_ack = cx
                .default_global::<State>()
                .running
                .as_ref()
                .is_some_and(|mirror| mirror.can_acknowledge(&issue));
            let line = format!(
                "{}: {}",
                issue.path.display(),
                t(cx, problem_key(issue.problem))
            );
            let mut row_el = div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .font_role(dr_ui::fonts::Role::Ui)
                .type_px(s.caption, s.line_caption)
                .text_color(p.danger.solid())
                .child(div().flex_1().min_w_0().child(line));
            if can_ack {
                row_el = row_el.child(
                    Button::new(
                        gpui::ElementId::Name(format!("markdown-ack-{idx}").into()),
                        t(cx, keys::mirror_v5::ACKNOWLEDGE_PRESERVED),
                    )
                    .text()
                    .small()
                    .on_click(move |_, _, cx| {
                        if let Some(mirror) = &cx.default_global::<State>().running {
                            mirror.acknowledge(issue.clone());
                        }
                    }),
                );
            }
            issues_box = issues_box.child(row_el);
        }
        out = out.child(issues_box);
    }
    out.into_any_element()
}

struct TurnOff {
    focus: FocusHandle,
    focused_once: bool,
    after: Rc<dyn Fn(&mut App)>,
}

impl Focusable for TurnOff {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TurnOff {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui::InteractiveElement as _;
        use keys::settings::sync::projection as k;
        if !self.focused_once {
            self.focused_once = true;
            window.focus(&self.focus, cx);
        }
        let me = cx.entity_id();
        let after = self.after.clone();
        div()
            .track_focus(&self.focus)
            .on_key_down(move |e: &gpui::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    crate::dialogs::hide(cx, me);
                }
            })
            .child(
                Dialog::new("markdown-off", t(cx, k::OFF_TITLE))
                    .body(div().child(t(cx, keys::mirror_v5::OFF_WARNING)))
                    .action(
                        Button::new("markdown-off-cancel", t(cx, keys::common::CANCEL))
                            .primary()
                            .on_click(move |_, _, cx| crate::dialogs::hide(cx, me)),
                    )
                    .action(
                        Button::new("markdown-off-confirm", t(cx, k::TURN_OFF))
                            .danger()
                            .on_click(move |_, _, cx| {
                                let after = after.clone();
                                crate::dialogs::hide(cx, me);
                                reconfigure(cx, move |cx| {
                                    Settings::set_device_memory(cx, OFF_KEY, Some(true.into()));
                                    after(cx);
                                });
                            }),
                    )
                    .on_close(move |_, cx| crate::dialogs::hide(cx, me)),
            )
    }
}

pub fn ask_turn_off_then(cx: &mut App, after: impl Fn(&mut App) + 'static) {
    let view = cx.new(|cx| TurnOff {
        focus: cx.focus_handle(),
        focused_once: false,
        after: Rc::new(after),
    });
    crate::dialogs::show(cx, view.into());
}

#[cfg(test)]
mod tests;
