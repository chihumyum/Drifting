//! The bridge's methods. Each runs on GPUI's main thread.
//!
//! Input goes through the window the way the platform delivers it
//! (`Window::dispatch_keystroke` and `dispatch_event`), outside any
//! entity's update, so the handlers it reaches (the workspace's actions,
//! the editor's input handler) run as they would for a real key press.
//! Reads of the shell go through its public fields.

use std::time::{Duration, Instant};

use dr_debug_protocol::BridgeError;

use crate::a11y;
use dr_debug_protocol::wire::codes;
use dr_shell::nav::{Open, Page, Target};
use dr_shell::workspace::editors::PageView;
use dr_shell::workspace::{Layer, title_of};
use dr_shell::{Services, ShellInfo, Workspace};
use dr_workspace::Actor;
use gpui::{
    AnyWindowHandle, App, AsyncApp, Context, Entity, EntityInputHandler as _, Focusable as _,
    KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PlatformInput, Window, WindowHandle, WindowVisibility, point, px,
};
use serde_json::{Value, json};

pub(crate) type Out = Result<Value, BridgeError>;

/// How long a screenshot waits for motion to end: dr-ui's longest
/// transition (the structural one, sidebars) is 420 ms.
const SETTLE_MS: u64 = 500;

/// Every method and what it does (`methods` answers this).
pub const METHODS: &[(&str, &str)] = &[
    (
        "app.info",
        "version, profile, pid, whether there is a library, and each window: active, visible (a covered window draws no frames), bounds, and what the system covers of it (safeArea, keyboard)",
    ),
    (
        "app.quit",
        "quit through the shell's quit flow (as ⌘Q), after answering",
    ),
    (
        "window.focus",
        "bring the workspace window to the front and activate the app",
    ),
    (
        "window.close",
        "close the workspace window (on macOS the app keeps running)",
    ),
    (
        "window.open",
        "open the workspace window again, or bring it forward",
    ),
    (
        "command.call",
        "{name, input?, actor?}: an F3 command or query on the window's library, as the author unless actor is agent:<session>/<turn>; answers F3's outcome {output, effects, undo, journal}",
    ),
    ("action.list", "every registered GPUI action's name"),
    (
        "action.dispatch",
        "{name, params?}: dispatch an action on the focused element, as its shortcut would",
    ),
    (
        "input.type",
        "{text}: type through GPUI's input path into the focused text field (a newline presses Enter); fails with no_input when nothing takes it",
    ),
    (
        "input.mark",
        "{text}: set the focused prose editor's IME marked text, with the caret at its end; an empty string cancels the composition",
    ),
    (
        "input.key",
        "{keys, times?}: press keys, e.g. \"secondary-z\" or \"enter escape\" (space-separated; secondary is ⌘ on macOS, Ctrl elsewhere), the whole sequence `times` times",
    ),
    (
        "input.url",
        "{url}: deliver a URL through the same normalized F7 queue used by the operating system; returns how many URLs that queue accepted",
    ),
    (
        "input.click",
        "{x, y, button?, count?}: click at a window position, in logical pixels",
    ),
    (
        "input.move",
        "{x, y}: move the pointer to a window position (hover), in logical pixels",
    ),
    (
        "input.drag",
        "{from: [x, y], to: [x, y], steps?, alt?}: press the left button at from, move to to with it held (steps moves, default 8), let go there: selecting text with the mouse; alt: true holds ⌥ all the way (a card hung, not moved)",
    ),
    (
        "input.drop",
        "{paths: [file…], x, y}: files dragged in from outside and let go at a window position, as from Finder",
    ),
    (
        "input.scroll",
        "{x, y, dy, dx?, cmd?}: scroll at a window position by pixels (positive dy scrolls the content up, towards the end), as a trackpad would; `cmd: true` holds ⌘ (a canvas zooms)",
    ),
    (
        "input.touch",
        "{x, y | id/name/role (as ui.press), to_x?, to_y?, dx?, dy?, ms?, hold_ms?, rest_ms?, lift?}: one finger on the window as a touch screen reports it: down, held hold_ms, moved to a point (or by dx, dy) over ms, held rest_ms, lifted. A tap, a long press or a pan, as GPUI reads it. lift: false leaves the finger down (a picture of a pan under way); the next touch lifts it first, lift: true only lifts it",
    ),
    (
        "keyboard.state",
        "what the system's keyboard sees of the focused text: whether it is up, the document's length, the selection and marked text (UTF-16) with the text in them, the text around the caret and their rectangles; iOS",
    ),
    (
        "keyboard.insert / delete / mark / unmark / select",
        "{text} for insert and mark, {start, end} for select: the UITextInput message UIKit sends the focused text for a key (insertText:, \"\\n\" for Return), Delete, a composition's letters, accepting them as they stand, a new selection; answers keyboard.state; iOS",
    ),
    (
        "ui.find",
        "{label?, contains?, role?, within?, count?, absent?, timeout_ms?}: the window's accessibility nodes (role, label, value, bounds, centre) that match: label exactly, contains in the label, value or help, role without its AX prefix (Button, RadioButton, Slider, Group …), within (the same keys) inside the first node that matches it; waits until one does (with count, until exactly that many do; with absent, until none does); macOS",
    ),
    (
        "ui.press",
        "{label?, contains?, role?, within?, nth?, via?, dx?, dy?, hover_ms?, settle_ms?}: press the nth node that matches: by default the pointer moves to its centre (moved by dx, dy), rests there hover_ms (120) and clicks (hover, hit test and click as a mouse would); via \"a11y\" asks AccessKit to press it instead, \"increment\" or \"decrement\" to step a slider or a number; waits for the node first; macOS",
    ),
    (
        "ui.hover",
        "{label?, contains?, role?, within?, nth?, dx?, dy?}: move the pointer onto the nth node that matches (its centre moved by dx, dy); macOS",
    ),
    (
        "ui.focus",
        "{field, row?, select_all?}: give a text field the keyboard, as a click into it would (select_all: with its text selected, as a triple click), where dr-ui's fields are not yet in the accessibility tree: page.title, page.synopsis (novel prose page chrome), settings.search",
    ),
    (
        "nav.open",
        "{target} (a page key: entry:<id>[/<module>], material:<id>, template:<id>, book:<id>), {entry} (an id or a title: the first with it in the book's order) or {link} (a location link): open it as a kept tab ({preview: true} for a preview)",
    ),
    (
        "book.open",
        "{book} (an id) or {name} (a name or an id): open a book as the bookshelf does (its saved tabs come back)",
    ),
    (
        "shelf.show",
        "show the bookshelf (全部项目) over the window, as its button does",
    ),
    (
        "state.get",
        "the shell's state: book, bookshelf, page, tabs, sidebars, layers, focus (and whether the page's editor has it), the page's selection, the pages and editors open",
    ),
    (
        "page.text",
        "{target?}: the paragraphs a page shows (default: the page on the paper): a prose page's editor, or the whole book's rows",
    ),
    (
        "page.relations",
        "the active prose editor's painted link boxes, relation lines and open composer; read-only frame inspection for native pointer acceptance, in logical window pixels",
    ),
    (
        "ui.wait",
        "{until: \"ready\", text?, state?, page?, timeout_ms?}: wait until the window has a library (it has none for a moment while a restore replaces it), the book and the pages on screen are read, and the page shows text, and state.get (page.text) has the values at the JSON pointers in state (page); {until: \"time\", ms}: just wait (a covered window is drawn when it starts and when it ends); {until: \"file\", path, timeout_ms?}: until a file the app writes is there",
    ),
    (
        "panel.state",
        "the system's open and save panels: the answer armed for the next one, the last one the app asked for ({kind: open|save, directory, name, prompt, answer}), and whether a real one is on screen; macOS",
    ),
    (
        "panel.answer",
        "{path}: arm the answer for the next open or save panel the app begins (press the app's button after this): it is not shown, the app's handler gets path at once, as after the author's choice; macOS",
    ),
    (
        "panel.cancel",
        "arm Cancel for the next open or save panel the app begins; macOS",
    ),
    (
        "library.info",
        "the open library's folder and the copies a restore saved first (pre-restore backups, newest first)",
    ),
    (
        "ui.screenshot",
        "{settle_ms?}: the window as a PNG (base64), drawn from inside the app after the transitions settle (default 500 ms; the longest dr-ui motion is 420 ms); a covered window is drawn first",
    ),
    (
        "settings.get",
        "{keys?}: the settings' values as the shell reads them (default: every one the registry knows), and the interface language",
    ),
    (
        "import.v3.configure",
        "{source, choices?}: choose the real GUI reimport source and explicit MappingChoices, entering its reviewable new-target Ready state",
    ),
    (
        "import.v3.start",
        "start the configured GUI reimport worker; its normal dialog remains cancellable",
    ),
    (
        "import.v3.cancel",
        "ask the GUI worker to finish the current book and stop",
    ),
    (
        "import.v3.accept",
        "accept only the GUI freshness/sync gate, keeping the same MappingChoices",
    ),
    ("methods", "this list"),
];

pub(crate) fn bad(msg: impl Into<String>) -> BridgeError {
    BridgeError::new(codes::BAD_REQUEST, msg)
}

fn not_found(msg: impl Into<String>) -> BridgeError {
    BridgeError::new(codes::NOT_FOUND, msg)
}

fn string<'a>(p: &'a Value, key: &str) -> Result<&'a str, BridgeError> {
    p.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| bad(format!("params.{key}: a string is needed")))
}

fn window_error(e: impl std::fmt::Display) -> BridgeError {
    BridgeError::new(codes::NO_WINDOW, e.to_string())
}

fn workspace_window(cx: &App) -> Result<WindowHandle<Workspace>, BridgeError> {
    cx.windows()
        .into_iter()
        .find_map(|w| w.downcast::<Workspace>())
        .ok_or_else(|| BridgeError::new(codes::NO_WINDOW, "no workspace window is open"))
}

/// Runs `f` with the workspace window, outside any entity's update (input
/// and drawing reach the workspace's own handlers from here).
fn in_window<R>(
    cx: &mut App,
    f: impl FnOnce(Entity<Workspace>, &mut Window, &mut App) -> R,
) -> Result<R, BridgeError> {
    let handle = workspace_window(cx)?;
    let view = handle.entity(cx).map_err(window_error)?;
    let any: AnyWindowHandle = handle.into();
    any.update(cx, |_, window, cx| f(view, window, cx))
        .map_err(window_error)
}

/// Runs `f` inside the workspace's update (navigation).
fn update_workspace<R>(
    cx: &mut App,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
) -> Result<R, BridgeError> {
    workspace_window(cx)?.update(cx, f).map_err(window_error)
}

/// Runs one method.
pub async fn call(method: &str, params: Value, cx: &mut AsyncApp) -> Out {
    let p = if params.is_null() { json!({}) } else { params };
    if let Some(op) = method.strip_prefix("keyboard.") {
        cx.update(pump)?;
        return crate::uikit::call(op, &p, cx).await;
    }
    match method {
        "methods" => Ok(json!(
            METHODS
                .iter()
                .map(|(m, about)| json!({ "method": m, "about": about }))
                .collect::<Vec<_>>()
        )),
        "app.info" => cx.update(info),
        "app.quit" => {
            cx.update(quit_soon);
            Ok(json!({ "quitting": true }))
        }
        "window.focus" => cx.update(focus),
        "window.close" => cx.update(|cx| {
            let handle = workspace_window(cx)?;
            dr_shell::menus::close_window(handle.into(), cx);
            Ok(json!({ "closed": true }))
        }),
        "window.open" => {
            let opened = cx.update(|cx| dr_shell::open_workspace(cx, |_, _| {}));
            let any: AnyWindowHandle = opened.await.map_err(window_error)?.into();
            Ok(json!({ "window": any.window_id().as_u64() }))
        }
        "command.call" => command(&p, cx).await,
        "action.list" => cx.update(|cx| Ok(json!(cx.all_action_names()))),
        "action.dispatch" => cx.update(|cx| dispatch(&p, cx)),
        // Input lands on the window as it is now: a covered window is drawn
        // first ([`pump`]), as a shown one is between any two events.
        "input.type" => cx.update(|cx| {
            pump(cx)?;
            type_text(&p, cx)
        }),
        "input.mark" => cx.update(|cx| {
            pump(cx)?;
            mark_text(&p, cx)
        }),
        "input.key" => cx.update(|cx| {
            pump(cx)?;
            press(&p, cx)
        }),
        "input.url" => cx.update(|cx| {
            let url = p
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| bad("give params.url"))?;
            let links = cx
                .try_global::<Services>()
                .and_then(|s| s.deep_links.clone())
                .ok_or_else(|| not_found("this application has no deep-link queue"))?;
            Ok(json!({"accepted":links.push_all([url])}))
        }),
        "input.click" => cx.update(|cx| {
            pump(cx)?;
            click(&p, cx)
        }),
        "input.move" => cx.update(|cx| {
            let (x, y) = (coord(&p, "x")?, coord(&p, "y")?);
            pump(cx)?;
            in_window(cx, |_, window, cx| hover_at(x, y, window, cx))?;
            Ok(json!({ "moved": [x, y] }))
        }),
        "input.drag" => cx.update(|cx| {
            pump(cx)?;
            drag(&p, cx)
        }),
        "input.drop" => cx.update(|cx| {
            pump(cx)?;
            drop_files(&p, cx)
        }),
        "input.scroll" => cx.update(|cx| {
            let (x, y) = (coord(&p, "x")?, coord(&p, "y")?);
            // The wheel goes to what is under the pointer in the frame drawn
            // last; on a covered window that is drawn here, not at the vsync.
            pump(cx)?;
            let dy = coord(&p, "dy")?;
            let dx = p.get("dx").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            let event = scroll_event((x, y), (dx, dy), scroll_modifiers(&p)?);
            in_window(cx, |_, window, cx| {
                hover_at(x, y, window, cx);
                window.dispatch_event(PlatformInput::Scroll(event), cx);
            })?;
            Ok(json!({ "scrolled": [dx, dy] }))
        }),
        "input.touch" => touch(&p, cx).await,
        "ui.find" => find(&p, cx).await,
        "ui.press" => press_node(&p, cx).await,
        "ui.hover" => {
            let node = wait_for_node(&p, cx).await?;
            let (x, y) = offset(node.center(), &p);
            cx.update(|cx| in_window(cx, |_, window, cx| hover_at(x, y, window, cx)))?;
            Ok(json!({ "hovered": node.to_json() }))
        }
        "ui.focus" => cx.update(|cx| focus_field(&p, cx)),
        "settings.get" => cx.update(|cx| {
            let file = dr_shell::Settings::read(cx);
            let keys: Vec<String> = match p.get("keys").and_then(Value::as_array) {
                Some(keys) => keys
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                None => dr_shell::settings::registry::REGISTRY
                    .iter()
                    .map(|d| d.key.to_owned())
                    .collect(),
            };
            let values: serde_json::Map<String, Value> = keys
                .into_iter()
                .map(|k| {
                    let v = file.get(&k);
                    (k, v)
                })
                .collect();
            Ok(json!({
                "values": values,
                "locale": dr_shell::Settings::locale(cx).code(),
            }))
        }),
        "nav.open" => cx.update(|cx| open(&p, cx)),
        "book.open" => open_book(&p, cx).await,
        "shelf.show" => cx.update(|cx| {
            update_workspace(cx, |ws, window, cx| ws.show_shelf(window, cx))
                .map(|shown| json!({ "shown": shown }))
        }),
        "panel.state" => cx.update(|cx| Ok(crate::panel::state(cx))),
        "panel.answer" => cx.update(|cx| {
            let path = std::path::PathBuf::from(string(&p, "path")?);
            if !path.is_absolute() {
                return Err(bad("params.path: an absolute path is needed"));
            }
            arm(Some(crate::panel::Answer::Path(path)), cx)
        }),
        "panel.cancel" => cx.update(|cx| arm(Some(crate::panel::Answer::Cancel), cx)),
        "library.info" => cx.update(|cx| {
            let lib = cx
                .try_global::<Services>()
                .and_then(|s| s.library.clone())
                .ok_or_else(|| not_found("no library is open"))?;
            let root = lib.library().paths().root.clone();
            let pre: Vec<String> = dr_store::Library::pre_restore_backups(&root)
                .unwrap_or_default()
                .iter()
                .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .collect();
            Ok(json!({ "root": root.to_string_lossy(), "preRestore": pre }))
        }),
        "import.v3.configure" | "import.v3.start" | "import.v3.cancel" | "import.v3.accept" => {
            cx.update(|cx| import_v3(method, &p, cx))
        }
        "state.get" => cx.update(state),
        "page.text" => cx.update(|cx| page_text(&p, cx)),
        "page.relations" => cx.update(page_relations),
        "ui.wait" => wait(&p, cx).await,
        "ui.screenshot" => {
            // Let page turns, sidebars and pills finish moving first.
            let settle = p
                .get("settle_ms")
                .and_then(Value::as_u64)
                .unwrap_or(SETTLE_MS);
            if settle > 0 {
                pause(settle, cx).await;
            }
            cx.update(screenshot)
        }
        other => Err(BridgeError::new(
            codes::UNKNOWN_METHOD,
            format!("no method {other}; `methods` lists them"),
        )),
    }
}

fn import_v3(method: &str, p: &Value, cx: &mut App) -> Out {
    let entity =
        dr_view_import::importer(cx).ok_or_else(|| not_found("GUI importer is not initialized"))?;
    in_window(cx, |_, window, cx| {
        entity.update(cx, |import, cx| {
            match method {
                "import.v3.configure" => {
                    let path = p
                        .get("source")
                        .and_then(Value::as_str)
                        .ok_or_else(|| bad("source path required"))?;
                    import.start(std::path::PathBuf::from(path), window, cx);
                    if let Some(choices) = p.get("choices") {
                        import
                            .set_mapping_choices(
                                serde_json::from_value(choices.clone())
                                    .map_err(|e| bad(e.to_string()))?,
                            )
                            .map_err(bad)?;
                    }
                    cx.notify();
                }
                "import.v3.start" => import.start_configured(window, cx),
                "import.v3.cancel" => import.cancel(cx),
                "import.v3.accept" => import.import_anyway(window, cx),
                _ => return Err(bad("unknown import action")),
            }
            Ok(import_state(import))
        })
    })?
}
fn import_state(import: &dr_view_import::LegacyImport) -> Value {
    use dr_view_import::State;
    let mut state = match import.state() {
        State::Idle => json!({"phase":"idle"}),
        State::Picking => json!({"phase":"picking"}),
        State::Found(_) => json!({"phase":"found"}),
        State::Ready(r) => {
            json!({"phase":"ready","pending":r.pending,"explicitChoices":r.explicit_choices})
        }
        State::Running(r) => json!({"phase":"running","cancelling":r.cancelling}),
        State::Blocked(_) => json!({"phase":"blocked"}),
        State::Unreadable(u) => {
            json!({"phase":"unreadable","bodies":u.bodies.iter().map(|b|&b.title).collect::<Vec<_>>()})
        }
        State::Switching(_) => json!({"phase":"switching"}),
        State::Done(d) => {
            // What differs from 0.1: the dialog's total, whether its list is
            // open, and each book's lines (sentence key, count, codes).
            json!({"phase":"done","cancelled":d.cancelled,"differences":{"total":d.differences(),"open":import.differences_open()},"books":d.books.iter().map(|b|json!({"id":b.id,"status":b.status,"words":b.words,"differing":b.differences.iter().map(|l|l.count).sum::<usize>(),"differences":b.differences.iter().map(|l|json!({"sentence":l.sentence.name(),"count":l.count,"counted":l.counted,"codes":l.codes})).collect::<Vec<_>>()})).collect::<Vec<_>>()})
        }
        State::Failed(f) => json!({"phase":"failed","message":f.message,"detail":f.detail}),
    };
    state["target"] = import
        .destination()
        .map(|d| d.target().display().to_string())
        .into();
    state
}

fn info(cx: &mut App) -> Out {
    let shell = cx.try_global::<ShellInfo>().copied();
    let identity = dr_platform::Identity::current();
    let library = cx
        .try_global::<Services>()
        .is_some_and(|s| s.library.is_some());
    let mut windows = Vec::new();
    for handle in cx.windows() {
        let id = handle.window_id().as_u64();
        let workspace = handle.downcast::<Workspace>().is_some();
        let w = handle.update(cx, |_, window, cx| {
            let b = window.bounds();
            let insets = window.insets();
            let edges = |e: gpui::Edges<gpui::Pixels>| {
                json!({
                    "top": f32::from(e.top), "right": f32::from(e.right),
                    "bottom": f32::from(e.bottom), "left": f32::from(e.left),
                })
            };
            let on_primary = window
                .display(cx)
                .zip(cx.primary_display())
                .map(|(window_display, primary)| window_display.id() == primary.id());
            json!({
                "id": id,
                "workspace": workspace,
                "title": window.window_title(),
                "active": window.is_window_active(),
                "visible": window.visibility() == WindowVisibility::Visible,
                "bounds": {
                    "x": f32::from(b.origin.x), "y": f32::from(b.origin.y),
                    "width": f32::from(b.size.width), "height": f32::from(b.size.height),
                },
                "scale": window.scale_factor(),
                "safeArea": edges(insets.safe_area),
                "keyboard": edges(insets.ime),
                "appearance": format!("{:?}", window.appearance()),
                "primaryDisplay": on_primary,
            })
        });
        if let Ok(w) = w {
            windows.push(w);
        }
    }
    Ok(json!({
        "app": shell.map(|s| s.app_name),
        "version": shell.map(|s| s.version),
        "bundleId": shell.map(|s| s.bundle_id),
        "instance": identity.instance_name(),
        "profile": identity.profile(),
        "pid": std::process::id(),
        "os": std::env::consts::OS,
        "library": library,
        "screenshots": cfg!(feature = "screenshot"),
        "windows": windows,
    }))
}

fn quit_soon(cx: &mut App) {
    // Answer first; then the shell's quit flow (hooks, layouts, settings).
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
        cx.update(dr_shell::quit::request);
    })
    .detach();
}

fn focus(cx: &mut App) -> Out {
    cx.activate(true);
    in_window(cx, |_, window, _| {
        window.activate_window();
        json!({ "active": window.is_window_active() })
    })
}

fn actor(s: Option<&str>) -> Result<Actor, BridgeError> {
    match s.unwrap_or("user") {
        "user" => Ok(Actor::User),
        other => {
            let rest = other
                .strip_prefix("agent:")
                .ok_or_else(|| bad(format!("actor {other}: user or agent:<session>/<turn>")))?;
            let (session, turn) = rest
                .split_once('/')
                .ok_or_else(|| bad("an agent actor is agent:<session>/<turn>"))?;
            let turn: u32 = turn.parse().map_err(|_| bad("the turn is a number"))?;
            Ok(Actor::agent(session, turn, "debug-bridge"))
        }
    }
}

async fn command(p: &Value, cx: &mut AsyncApp) -> Out {
    let name = string(p, "name")?.to_owned();
    let input = p.get("input").cloned().unwrap_or_else(|| json!({}));
    let actor = actor(p.get("actor").and_then(Value::as_str))?;
    let lib = cx
        .update(|cx| cx.try_global::<Services>().and_then(|s| s.library.clone()))
        .ok_or_else(|| BridgeError::new(codes::NO_LIBRARY, "the app runs without a library"))?;
    // F3 waits on its document holders; keep the main thread free.
    cx.background_executor()
        .spawn(async move { lib.call(&actor, &name, input) })
        .await
        .map_err(|e| BridgeError::new(e.code(), e.to_string()))
}

fn dispatch(p: &Value, cx: &mut App) -> Out {
    let name = string(p, "name")?;
    let action = cx
        .build_action(name, p.get("params").cloned())
        .map_err(|e| not_found(format!("{name}: {e:?}")))?;
    in_window(cx, |_, window, cx| window.dispatch_action(action, cx))?;
    Ok(json!({ "dispatched": name }))
}

/// The key a character is typed with; its text goes to the input handler.
fn keystroke_for(c: char) -> Keystroke {
    let (key, shift) = match c {
        '\n' => ("enter".to_owned(), false),
        '\t' => ("tab".to_owned(), false),
        ' ' => ("space".to_owned(), false),
        c if c.is_ascii_uppercase() => (c.to_ascii_lowercase().to_string(), true),
        c => (c.to_string(), false),
    };
    Keystroke {
        modifiers: Modifiers {
            shift,
            ..Modifiers::none()
        },
        key,
        key_char: Some(c.to_string()),
    }
}

fn type_text(p: &Value, cx: &mut App) -> Out {
    let text = string(p, "text")?.to_owned();
    in_window(cx, move |_, window, cx| {
        let mut typed = 0usize;
        for c in text.chars() {
            if !window.dispatch_keystroke(keystroke_for(c), cx) {
                return Err(BridgeError::new(
                    codes::NO_INPUT,
                    format!(
                        "nothing took {c:?} after {typed} characters: no text field has the focus"
                    ),
                ));
            }
            typed += 1;
        }
        Ok(json!({ "typed": typed }))
    })?
}

fn mark_text(p: &Value, cx: &mut App) -> Out {
    let text = string(p, "text")?;
    let caret = text.encode_utf16().count();
    in_window(cx, |view, window, cx| {
        let ws = view.read(cx);
        let editor = ws
            .nav
            .current()
            .and_then(|target| ws.page_view(target))
            .map(|page| page.prose(cx))
            .filter(|editor| editor.focus_handle(cx).is_focused(window));
        let editor = editor
            .ok_or_else(|| BridgeError::new(codes::NO_INPUT, "no prose editor has the focus"))?;
        let marked = editor.update(cx, |editor, cx| {
            editor.replace_and_mark_text_in_range(None, text, Some(caret..caret), window, cx);
            editor.composition().is_some()
        });
        Ok(json!({ "marked": marked }))
    })?
}

fn press(p: &Value, cx: &mut App) -> Out {
    let keys = string(p, "keys")?.to_owned();
    let os = cx.platform_info().os;
    let strokes = keys
        .split_whitespace()
        .map(|k| Keystroke::parse_with_os(k, os).map_err(|e| bad(format!("{k}: {e:?}"))))
        .collect::<Result<Vec<_>, _>>()?;
    if strokes.is_empty() {
        return Err(bad("params.keys: no key"));
    }
    let times = p
        .get("times")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .clamp(1, 500) as usize;
    let strokes: Vec<Keystroke> = std::iter::repeat_n(strokes, times).flatten().collect();
    in_window(cx, move |_, window, cx| {
        let handled: Vec<bool> = strokes
            .into_iter()
            .map(|keystroke| {
                let handled = window.dispatch_keystroke(keystroke.clone(), cx);
                // It comes up again, as a key does: a control that has the
                // keyboard is pressed only then.
                window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
                handled
            })
            .collect();
        json!({ "handled": handled })
    })
}

fn coord(p: &Value, k: &str) -> Result<f32, BridgeError> {
    p.get(k)
        .and_then(Value::as_f64)
        .map(|v| v as f32)
        .ok_or_else(|| bad(format!("params.{k}: a number is needed")))
}

fn hover_at(x: f32, y: f32, window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(x), px(y)),
            pressed_button: None,
            modifiers: Modifiers::none(),
        }),
        cx,
    );
}

fn click(p: &Value, cx: &mut App) -> Out {
    let (x, y) = (coord(p, "x")?, coord(p, "y")?);
    let button = match p.get("button").and_then(Value::as_str).unwrap_or("left") {
        "left" => MouseButton::Left,
        "right" => MouseButton::Right,
        other => return Err(bad(format!("button {other}: left or right"))),
    };
    let count = p.get("count").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
    in_window(cx, move |_, window, cx| {
        click_at(x, y, button, count, window, cx);
        json!({ "clicked": [x, y], "count": count })
    })
}

/// Files dropped from outside the app at a window position (M41's
/// `.driftingtemplate` onto 全部项目).
fn drop_files(p: &Value, cx: &mut App) -> Out {
    let paths: Vec<std::path::PathBuf> = p
        .get("paths")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| bad("params.paths: [file…]"))?
        .iter()
        .map(|v| {
            v.as_str()
                .map(std::path::PathBuf::from)
                .ok_or_else(|| bad("params.paths: strings"))
        })
        .collect::<Result<_, _>>()?;
    let n = |k: &str| {
        p.get(k)
            .and_then(Value::as_f64)
            .map(|v| v as f32)
            .ok_or_else(|| bad(format!("params.{k}: a number")))
    };
    let at = point(px(n("x")?), px(n("y")?));
    in_window(cx, move |_, window, cx| {
        window.dispatch_event(
            PlatformInput::FileDrop(gpui::FileDropEvent::Entered {
                position: at,
                paths: gpui::ExternalPaths(paths.into_iter().collect()),
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::FileDrop(gpui::FileDropEvent::Submit { position: at }),
            cx,
        );
        window.dispatch_event(PlatformInput::FileDrop(gpui::FileDropEvent::Ended), cx);
        json!({ "dropped": [f32::from(at.x), f32::from(at.y)] })
    })
}

/// A window position given as `[x, y]`.
fn pair(p: &Value, k: &str) -> Result<(f32, f32), BridgeError> {
    let a = p
        .get(k)
        .and_then(Value::as_array)
        .filter(|a| a.len() == 2)
        .ok_or_else(|| bad(format!("params.{k}: [x, y]")))?;
    let n = |v: &Value| {
        v.as_f64()
            .map(|v| v as f32)
            .ok_or_else(|| bad(format!("params.{k}: numbers")))
    };
    Ok((n(&a[0])?, n(&a[1])?))
}

fn drag(p: &Value, cx: &mut App) -> Out {
    let (from, to) = (pair(p, "from")?, pair(p, "to")?);
    let steps = p
        .get("steps")
        .and_then(Value::as_u64)
        .unwrap_or(8)
        .clamp(1, 100) as usize;
    let modifiers = drag_modifiers(p)?;
    in_window(cx, move |_, window, cx| {
        hover_at(from.0, from.1, window, cx);
        for event in drag_events(from, to, steps, modifiers) {
            window.dispatch_event(event, cx);
        }
        json!({
            "dragged": [[from.0, from.1], [to.0, to.1]],
            "steps": steps,
            "alt": modifiers.alt,
        })
    })
}

/// The keys a drag holds: none, or ⌥ with `alt: true` (a board card hung,
/// not moved). Held in the events alone: no key is pressed on the system.
fn drag_modifiers(p: &Value) -> Result<Modifiers, BridgeError> {
    let alt = match p.get("alt") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(alt)) => *alt,
        Some(_) => return Err(bad("params.alt: true or false")),
    };
    Ok(Modifiers {
        alt,
        ..Modifiers::none()
    })
}

/// The keys a wheel holds: none, or ⌘ with `cmd: true` (a canvas zooms
/// instead of moving). Held in the event alone: no key is pressed on the
/// system.
fn scroll_modifiers(p: &Value) -> Result<Modifiers, BridgeError> {
    let cmd = match p.get("cmd") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(cmd)) => *cmd,
        Some(_) => return Err(bad("params.cmd: true or false")),
    };
    Ok(Modifiers {
        platform: cmd,
        ..Modifiers::none()
    })
}

/// A trackpad's wheel at `at`, moving the content by `by` (positive y
/// towards the end), `modifiers` held.
fn scroll_event(at: (f32, f32), by: (f32, f32), modifiers: Modifiers) -> gpui::ScrollEvent {
    gpui::ScrollEvent {
        position: point(px(at.0), px(at.1)),
        delta: gpui::ScrollDelta::Pixels(point(px(-by.0), px(-by.1))),
        modifiers,
        ..Default::default()
    }
}

/// A drag's events: the left button pressed at `from`, `steps` moves with
/// it held to `to`, let go there; `modifiers` held on every one of them.
fn drag_events(
    from: (f32, f32),
    to: (f32, f32),
    steps: usize,
    modifiers: Modifiers,
) -> Vec<PlatformInput> {
    let mut events = vec![PlatformInput::MouseDown(MouseDownEvent {
        button: MouseButton::Left,
        position: point(px(from.0), px(from.1)),
        modifiers,
        click_count: 1,
        first_mouse: false,
    })];
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        events.push(PlatformInput::MouseMove(MouseMoveEvent {
            position: point(
                px(from.0 + (to.0 - from.0) * t),
                px(from.1 + (to.1 - from.1) * t),
            ),
            pressed_button: Some(MouseButton::Left),
            modifiers,
        }));
    }
    events.push(PlatformInput::MouseUp(MouseUpEvent {
        button: MouseButton::Left,
        position: point(px(to.0), px(to.1)),
        modifiers,
        click_count: 1,
    }));
    events
}

/// A pointer moving to (`x`, `y`) and clicking `count` times there.
fn click_at(x: f32, y: f32, button: MouseButton, count: usize, window: &mut Window, cx: &mut App) {
    let position = point(px(x), px(y));
    let modifiers = Modifiers::none();
    hover_at(x, y, window, cx);
    for click_count in 1..=count {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button,
                position,
                modifiers,
                click_count,
                first_mouse: false,
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button,
                position,
                modifiers,
                click_count,
            }),
            cx,
        );
    }
}

fn open(p: &Value, cx: &mut App) -> Out {
    let p = p.clone();
    update_workspace(cx, move |ws, window, cx| {
        if let Some(link) = p.get("link").and_then(Value::as_str) {
            return if ws.open_link(link, window, cx) {
                Ok(json!({ "opened": ws.nav.current().map(Target::key) }))
            } else {
                Err(not_found(format!("{link} names nothing in this book")))
            };
        }
        let target = if let Some(key) = p.get("target").and_then(Value::as_str) {
            Target::from_key(key).ok_or_else(|| {
                bad(format!(
                    "{key} is not a page key (entry:<id>[/<module>], material:<id>, template:<id>, book:<id>)"
                ))
            })?
        } else if let Some(name) = p.get("entry").and_then(Value::as_str) {
            let entries = ws.book.v3().map_or(&[][..], |b| &b.entries);
            let id = entries
                .iter()
                .find(|e| e.id == name)
                .or_else(|| entries.iter().find(|e| e.title == name))
                .and_then(|e| e.id.parse().ok())
                .ok_or_else(|| not_found(format!("no entry {name} in this book")))?;
            Target::Entry { id, module: None }
        } else {
            return Err(bad("give params.target, params.entry or params.link"));
        };
        if !ws.book.exists(&target) {
            return Err(not_found(format!("{} is not in this book", target.key())));
        }
        let how = if p.get("preview") == Some(&json!(true)) {
            Open::PREVIEW
        } else {
            Open::KEEP
        };
        ws.open(target.clone(), how, cx);
        if let Some(start) = p.get("line").and_then(Value::as_u64) {
            ws.nav.open_at(
                target.clone(),
                Some(dr_shell::nav::Lines {
                    start: start as u32,
                    end: p.get("end_line").and_then(Value::as_u64).map(|v| v as u32),
                }),
            );
        }
        Ok(json!({ "opened": target.key() }))
    })?
}

/// Opens a book as the bookshelf does, by id or by name.
async fn open_book(p: &Value, cx: &mut AsyncApp) -> Out {
    let id = match (
        p.get("book").and_then(Value::as_str),
        p.get("name").and_then(Value::as_str),
    ) {
        (Some(id), _) => id.to_owned(),
        (None, Some(name)) => {
            let books = command(&json!({ "name": "book.list", "input": {} }), cx).await?;
            books["output"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|b| b["name"] == json!(name) || b["id"] == json!(name))
                .and_then(|b| b["id"].as_str())
                .map(str::to_owned)
                .ok_or_else(|| not_found(format!("no book named {name}")))?
        }
        (None, None) => return Err(bad("give params.book (an id) or params.name")),
    };
    command(&json!({"name":"book.get","input":{"book":id}}), cx).await?;
    cx.update(|cx| {
        update_workspace(cx, |ws, window, cx| ws.open_book(&id, window, cx))?;
        Ok(json!({ "opened": id }))
    })
}

fn layer_name(l: Layer) -> &'static str {
    match l {
        Layer::AccountMenu => "account_menu",
        Layer::CornerMenu => "corner_menu",
        Layer::Notifications => "notifications",
        Layer::Projects => "projects",
        Layer::Search => "search",
        Layer::Settings => "settings",
        Layer::Fill => "fill",
    }
}

fn state_of(owner: gpui::EntityId, ws: &Workspace, window: &Window, cx: &App) -> Value {
    let book = &ws.book;
    let tabs: Vec<Value> = ws
        .nav
        .tabs()
        .iter()
        .map(|t| {
            json!({
                "key": t.key(),
                "leaves": t.leaves().map(|l| json!({
                    "target": l.target.key(),
                    "title": title_of(book, &l.target, cx).to_string(),
                    "preview": l.preview,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let (page, title) = match ws.nav.page() {
        Page::Home => (json!("home"), Value::Null),
        Page::New => (json!("new"), Value::Null),
        Page::Target(t) => (json!(t.key()), json!(title_of(book, &t, cx).to_string())),
    };
    // Every page is an editor (F6): one document's, or the whole book's.
    let mut pages: Vec<Value> = ws
        .editors
        .iter()
        .map(|(k, e)| {
            let kind = match &e.view {
                _ if e.v3.is_some() => "v3",
                Some(PageView::Book(_)) => "book",
                _ if e.doc.is_none() => "book",
                _ => "editor",
            };
            let (ready, loading, failed) = ws.page_status(owner, k, e, cx);
            json!({
                "key": k, "kind": kind, "doc": e.doc,
                "ready": ready,
                "loading": loading, "failed": failed,
            })
        })
        .collect();
    pages.sort_by_key(|v| v["key"].to_string());
    let prose = ws
        .nav
        .current()
        .and_then(|t| ws.page_view(t))
        .map(|v| v.prose(cx));
    let editor_focused = prose.as_ref().is_some_and(|p| {
        let handle = p.focus_handle(cx);
        window.focused(cx).is_some_and(|f| f == handle)
    });
    // dr-editor's selection bar (F4e), shown over the page's selection.
    let selection_bar = ws
        .nav
        .current()
        .and_then(|t| ws.page_view(t))
        .is_some_and(|v| match v {
            PageView::Doc(e) => e.read(cx).assist().read(cx).bar().is_some(),
            PageView::Book(e) => e.read(cx).assist().read(cx).bar().is_some(),
        });
    let selection = prose.as_ref().map(|p| {
        let s = p.read(cx).selection();
        json!({ "anchor": s.anchor, "head": s.head })
    });
    let ime = prose.as_ref().and_then(|p| { let p = p.read(cx); p.composition().map(|c| json!({"chapter":c.chapter,"text":c.text,"range":{"start":c.at,"end":c.at+c.replaced},"selected":{"start":c.selected.start,"end":c.selected.end}})) });
    let v3_page = ws
        .nav
        .current()
        .and_then(|t| ws.editors.get(&t.key()))
        .and_then(|p| p.v3.as_ref())
        .map(|p| {
            let page = p.read(cx);
            let focus = page.preferred_focus();
            let within = focus.contains_focused(window, cx);
            let mut state = page.state();
            state["focus"] =
                json!({"within": within, "child": within && !focus.is_focused(window)});
            state
        });
    json!({
        "library": ws.library.is_some(),
        // The library could not be opened at start-up: the page that says
        // so shows instead of the bookshelf.
        "libraryFailure": ws.library_failure(cx).map(|f| json!({"cause": f.cause.slug(), "code": f.code})),
        "import": dr_view_import::importer(cx).map(|i|import_state(i.read(cx))),
        "book": {
            "id": ws.book_id, "name": book.name,
            "chapters": book.v3().map_or(0, |b| b.manuscript.iter().map(|m| &m.entry).collect::<std::collections::BTreeSet<_>>().len()), "loaded": !book.is_empty(),
            "version": book.v3().map(|_| dr_doc::schema::BOOK_SCHEMA_VERSION),
        },
        "v3": book.v3(),
        "v3Sidebar": ws.v3_sidebar.as_ref().map(|s| {
            let s = s.read(cx);
            let mut state = s.state(cx);
            // KB: where the keyboard is in the left column.
            state["keyboard"] = s.keyboard_state(window, cx);
            state
        }),
        "v3Page": v3_page,
        "v3Appearance": ws.nav.current().and_then(|t| match t { Target::Entry { id, .. } => book.v3()?.appearance(id.as_str()), _ => None }).map(|a| json!({ "mark": a.mark, "color": a.color })),
        "shelf": ws.shelf_open,
        "projects": ws.projects_open,
        "page": page,
        "pageTitle": title,
        "tabs": tabs,
        "activeTab": ws.nav.active_index(),
        "layer": ws.top_layer().map(layer_name),
        "search": ws.search_state(cx),
        "recent": ws.recent_state(),
        "fill": ws.filled().map(|place| place.slug()),
        "fillWidth": ws.fill_width(),
        "left": {
            "open": ws.left.open, "width": ws.left.width, "drawn": ws.left.drawn,
            "panes": serde_json::to_value(&ws.left.panes).unwrap_or(Value::Null),
        },
        "right": {
            "open": ws.right.open, "width": ws.right.width, "drawn": ws.right.drawn,
            "panes": serde_json::to_value(&ws.right.panes).unwrap_or(Value::Null),
        },
        // The Bottom Panel under the paper (M14's timeline).
        "bottom": {
            "pane": ws.bottom_open(cx).then_some("timeline"),
            "height": ws.bottom_height(),
        },
        "focus": {
            "workspace": ws.focus_handle().contains_focused(window, cx),
            "search": ws.search.as_ref().is_some_and(|p| p.focus_handle(cx).is_focused(window)),
            "editor": editor_focused,
            "any": window.focused(cx).is_some(),
        },
        "selection": selection,
        "ime": ime,
        "selectionBar": selection_bar,
        // What covers the page: a dialog (M10's import, M39's feedback, M41's
        // export), the snapshot history (M09), the comment composer (M18),
        // the ⋯ menu.
        "dialog": ws.dialog.is_some(),
        "history": ws.history.is_some(),
        "composer": ws.composer.is_some(),
        "cornerMenu": ws.corner_menu.is_some(),
        // M41's dialog when it is the one up, and the system's open or save
        // panel (a window of AppKit's over the app's).
        "transfer": transfer_of(ws, cx),
        "panel": crate::panel::state(cx),
        "window": {
            "active": window.is_window_active(),
            "visible": window.visibility() == WindowVisibility::Visible,
        },
        "pages": pages,
    })
}

fn state(cx: &mut App) -> Out {
    in_window(cx, |view, window, cx| {
        state_of(view.entity_id(), view.read(cx), window, cx)
    })
}

fn page_text(p: &Value, cx: &mut App) -> Out {
    let wanted = p.get("target").and_then(Value::as_str).map(str::to_owned);
    in_window(cx, move |view, window, cx| {
        let owner = view.entity_id();
        let ws = view.read(cx);
        let target = match wanted {
            Some(k) => Target::from_key(&k).ok_or_else(|| bad(format!("{k} is not a page key")))?,
            None => ws
                .nav
                .current()
                .cloned()
                .ok_or_else(|| not_found("the paper shows the Project Home, not a page"))?,
        };
        let title = title_of(&ws.book, &target, cx).to_string();
        // What the page's editor holds (every keystroke is already in it;
        // F3's prose.read reads the same once persisted). The whole book
        // lists each chapter's title as a section before its paragraphs.
        let key = target.key();
        let page = ws
            .editors
            .get(&key)
            .ok_or_else(|| not_found(format!("{key} is not open on screen")))?;
        let (ready, loading, failed) = ws.page_status(owner, &key, page, cx);
        if page.view.is_none()
            && let Some(view) = &page.v3
        {
            let view = view.read(cx);
            return Ok(
                json!({ "target": key, "title": title, "ready": ready, "loading": loading, "failed": failed, "source": "v3", "composition": view.state(), "text": view.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("\n"), "paragraphs": [] }),
            );
        }
        let Some(view) = &page.view else {
            return Ok(json!({
                "target": key, "title": title, "ready": false,
                "loading": loading, "failed": failed,
                "paragraphs": [], "text": "", "source": "editor",
            }));
        };
        let sections = match view {
            PageView::Book(b) => json!(
                b.read(cx)
                    .sections()
                    .iter()
                    .map(|s| json!({
                        "entry": s.entry,
                        "title": s.title,
                        "depth": s.depth,
                        "doc": s.doc,
                    }))
                    .collect::<Vec<_>>()
            ),
            PageView::Doc(_) => Value::Null,
        };
        let whole_book = matches!(view, PageView::Book(_));
        let prose = view.prose(cx);
        let prose = prose.read(cx);
        let mut paragraphs = Vec::new();
        let mut lines = Vec::new();
        for chapter in &prose.book().chapters {
            if whole_book {
                paragraphs.push(json!({ "section": chapter.title.as_ref() }));
            }
            let doc = &chapter.doc;
            for ix in 0..doc.visible_lines() {
                let line = doc.line(ix);
                paragraphs.push(json!({
                    "heading": line.kind.level().unwrap_or(0),
                    "text": line.text.as_ref(),
                }));
                lines.push(line.text.to_string());
            }
        }
        let sel = prose.selection();
        let head = page
            .doc
            .as_deref()
            .map(|doc| head_of(&target, doc, window, cx))
            .unwrap_or(Value::Null);
        Ok(json!({
            "target": key, "title": title,
            "ready": ready, "loading": loading,
            "paragraphs": paragraphs, "text": lines.join("\n"),
            "sections": sections,
            "selection": { "anchor": sel.anchor, "head": sel.head },
            "ime": prose.composition().map(|c| json!({"chapter":c.chapter,"text":c.text,"range":{"start":c.at,"end":c.at+c.replaced},"selected":{"start":c.selected.start,"end":c.selected.end}})),
            "source": if whole_book { "book" } else { "editor" },
            "doc": page.doc,
            "composition": page.v3.as_ref().map(|v| v.read(cx).state()),
            "head": head,
        }))
    })?
}

/// What a page shows around its text and which of its fields has the
/// keyboard: a chapter page's title and synopsis (M03), an element
/// page's name, aliases input, summary and field rows (M11).
/// Inspect the frame that ordinary mouse input will hit. This does not open
/// a hover card, select a counterpart or submit a relation: acceptance must
/// still move, click and type through the platform input methods.
fn page_relations(cx: &mut App) -> Out {
    pump(cx)?;
    in_window(cx, |owner, _, cx| {
        let (prose, assist) = {
            let ws = owner.read(cx);
            let view = ws
                .nav
                .current()
                .and_then(|target| ws.page_view(target))
                .ok_or_else(|| not_found("no prose editor is open"))?;
            let assist = match view {
                PageView::Doc(editor) => editor.read(cx).assist().clone(),
                PageView::Book(editor) => editor.read(cx).assist().clone(),
            };
            (view.prose(cx), assist)
        };
        let rect = |b: gpui::Bounds<gpui::Pixels>| {
            json!({"x": f32::from(b.left()), "y": f32::from(b.top()),
                "width": f32::from(b.size.width), "height": f32::from(b.size.height)})
        };
        let links: Vec<Value> = prose
            .read(cx)
            .painted_group("links")
            .iter()
            .map(|d| {
                json!({"chapter": d.chapter, "line": d.line, "id": d.key.id.as_ref(),
                "boxes": d.boxes.iter().copied().map(rect).collect::<Vec<_>>()})
            })
            .collect();
        let compose = assist.update(cx, |a, _| a.compose_state()).map(|c| {
            json!({"src": c.src, "dst": c.dst, "name": c.name,
                "direction": c.dir.glyph(), "directionLocked": c.dir_locked,
                "candidates": c.candidates, "names": c.names, "ready": c.ready})
        });
        let a = assist.read(cx);
        let drawn = a.relation_drawn().map(|d| {
            json!({
                "lines": d.lines.iter().map(|l| json!({
                    "from": l.a.entry, "to": l.b.entry,
                    "fromBox": rect(l.a.rect), "toBox": rect(l.b.rect),
                    "labels": l.labels.iter().map(|label| json!({"name": label.name, "to": label.to})).collect::<Vec<_>>(),
                    "labelAt": l.label_at,
                })).collect::<Vec<_>>(),
                "picks": d.picks.iter().map(|n| json!({"entry": n.entry, "box": rect(n.rect)})).collect::<Vec<_>>(),
                "pending": d.pending.as_ref().map(|(a,b)| json!([a.entry, b.entry])),
            })
        });
        Ok(json!({"links": links, "drawn": drawn, "compose": compose}))
    })?
}

fn head_of(target: &Target, doc: &str, window: &Window, cx: &App) -> Value {
    let focused = |h: gpui::FocusHandle| h.is_focused(window);
    match target {
        Target::Entry { .. } => {
            let Some((head, end)) = dr_view_page::page_views(doc, cx) else {
                return Value::Null;
            };
            let (h, e) = (head.read(cx), end.read(cx));
            let Some(title) = title_field(target, doc, cx) else {
                return Value::Null;
            };
            let (title, synopsis) = (title.read(cx), h.synopsis().read(cx));
            let focus = if focused(title.focus_handle(cx)) {
                json!("title")
            } else if focused(h.synopsis().focus_handle(cx)) {
                json!("synopsis")
            } else {
                Value::Null
            };
            json!({
                "title": title.text(), "synopsis": synopsis.text(),
                "status": e.page().status, "finished": e.page().finished(),
                "focus": focus,
            })
        }
        _ => Value::Null,
    }
}

/// A page's title field (`dr_view_page::title_field`).
fn title_field(target: &Target, doc: &str, cx: &App) -> Option<Entity<dr_view_page::TitleField>> {
    let entry = match target {
        Target::Entry { id, .. } => Some(id.as_str()),
        _ => None,
    };
    dr_view_page::title_field(doc, entry, cx)
}

/// A covered or minimized window, or one on a display that has gone to
/// sleep, draws no frames (GPUI stops its display link), and the shell
/// starts reading a page when it renders it: draw it here (without
/// presenting), and mark it for a real frame once it shows again. Reads
/// (`ui.wait`, `ui.find`, a screenshot), input (hit tests and key routing
/// use the frame drawn last) and pauses ([`pause`]) draw a covered window
/// first, so a scenario sees and drives it as it would on screen.
fn pump(cx: &mut App) -> Result<bool, BridgeError> {
    in_window(cx, |_, window, cx| {
        let hidden = window.visibility() != WindowVisibility::Visible;
        if hidden {
            window.refresh();
            window.draw(cx).clear(cx);
            window.refresh();
        }
        hidden
    })
}

/// A pause of `ms` (`ui.wait` until a time, the settle before a press or a
/// screenshot). A shown window draws all through it; a covered one is drawn
/// when it starts and when it ends ([`pump`]): a motion something started
/// since the last frame (a menu dropping in, a page turning, a panel
/// closing) begins with the pause, as at the next vsync, and is where it
/// stays once the pause is over. Drawn only at the end, a covered window
/// would show such a motion at its first frame, as if no time had passed.
/// With no window open (between `window.close` and `window.open`) there is
/// nothing to draw, and the pause is only a pause.
async fn pause(ms: u64, cx: &mut AsyncApp) {
    let _ = cx.update(pump);
    cx.background_executor()
        .timer(Duration::from_millis(ms))
        .await;
    let _ = cx.update(pump);
}

/// Whether the wait is over, and if not, what it is waiting for.
fn settled(
    text: Option<&str>,
    want: &[(String, Value)],
    page_want: &[(String, Value)],
    cx: &mut App,
) -> Result<Option<String>, BridgeError> {
    pump(cx)?;
    let s = state(cx)?;
    if s["library"] != json!(true) {
        // Between letting the library go and taking the next one up (M41's
        // restore swaps it under the window), or none could be opened.
        return Ok(Some(
            "the window has no library (being replaced, or none opened)".into(),
        ));
    }
    // The bookshelf covers the window: nothing of a book to wait for (the
    // tabs under it keep their pages, which have no editors while it is up:
    // after a restore swapped the library, say).
    let covered = s["shelf"] == json!(true);
    if !covered && s["book"]["loaded"] != json!(true) {
        return Ok(Some("the book's lists have not arrived".into()));
    }
    if !covered && in_window(cx, |view, _, cx| view.read(cx).sea.waiting())? {
        return Ok(Some("the sea wait still covers the workspace".into()));
    }
    let shown: Vec<String> = s["activeTab"]
        .as_u64()
        .filter(|_| !covered)
        .and_then(|i| s["tabs"].get(i as usize))
        .map(|t| {
            t["leaves"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l["target"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    for key in &shown {
        let page = s["pages"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["key"] == json!(key));
        if page.is_some_and(|p| p["failed"] == json!(true)) {
            return Err(BridgeError::new(
                codes::IO,
                format!("{key}: the editor could not open it (see the app's log)"),
            ));
        }
        let ready = page.is_some_and(|p| p["ready"] == json!(true) && p["loading"] == json!(false));
        if !ready {
            return Ok(Some(format!("{key} is being read")));
        }
    }
    if let Some(text) = text {
        let shows = page_text(&json!({}), cx)
            .map(|t| t["text"].as_str().is_some_and(|x| x.contains(text)))?;
        if !shows {
            return Ok(Some(format!("the page does not show {text:?} yet")));
        }
    }
    for (pointer, value) in want {
        let got = s.pointer(pointer).cloned().unwrap_or(Value::Null);
        if &got != value {
            return Ok(Some(format!("{pointer} is {got}, not {value}")));
        }
    }
    if !page_want.is_empty() {
        let page = page_text(&json!({}), cx)?;
        for (pointer, value) in page_want {
            let got = page.pointer(pointer).cloned().unwrap_or(Value::Null);
            if &got != value {
                return Ok(Some(format!("page {pointer} is {got}, not {value}")));
            }
        }
    }
    Ok(None)
}

async fn wait(p: &Value, cx: &mut AsyncApp) -> Out {
    let until = p.get("until").and_then(Value::as_str).unwrap_or("ready");
    match until {
        "ready" => {}
        // A pause (a history point waits for its commit, a toast for its
        // timer): nothing on screen says when it is over.
        "time" => {
            let ms = p
                .get("ms")
                .and_then(Value::as_u64)
                .unwrap_or(500)
                .min(60_000);
            pause(ms, cx).await;
            return Ok(json!({ "waitedMs": ms }));
        }
        // A file the app writes in the background with nothing on screen
        // when it is done (M41's book export: written whole, then renamed
        // into place).
        "file" => {
            let path = std::path::PathBuf::from(string(p, "path")?);
            let timeout = Duration::from_millis(
                p.get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(10_000),
            );
            let started = Instant::now();
            while !path.exists() {
                if started.elapsed() >= timeout {
                    return Err(BridgeError::new(
                        codes::TIMEOUT,
                        format!(
                            "{} is not there after {} ms",
                            path.display(),
                            timeout.as_millis()
                        ),
                    ));
                }
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
            let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            return Ok(json!({ "waitedMs": started.elapsed().as_millis() as u64, "bytes": bytes }));
        }
        other => {
            return Err(bad(format!(
                "until {other}: \"ready\", \"time\" or \"file\""
            )));
        }
    }
    let text = p.get("text").and_then(Value::as_str).map(str::to_owned);
    let pairs = |key: &str| -> Vec<(String, Value)> {
        p.get(key)
            .and_then(Value::as_object)
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default()
    };
    let (want, page_want) = (pairs("state"), pairs("page"));
    let timeout = Duration::from_millis(
        p.get("timeout_ms")
            .and_then(Value::as_u64)
            .unwrap_or(10_000),
    );
    let started = Instant::now();
    let mut polls = 0u32;
    loop {
        polls += 1;
        let pending = cx.update(|cx| settled(text.as_deref(), &want, &page_want, cx))?;
        let Some(why) = pending else {
            return Ok(json!({ "waitedMs": started.elapsed().as_millis() as u64, "polls": polls }));
        };
        if started.elapsed() >= timeout {
            return Err(BridgeError::new(
                codes::TIMEOUT,
                format!("still waiting after {} ms: {why}", timeout.as_millis()),
            ));
        }
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
}

/// What `ui.find`, `ui.press` and `ui.hover` look for.
struct Query {
    label: Option<String>,
    contains: Option<String>,
    role: Option<String>,
    /// Only nodes inside the first node this matches (their centre within
    /// its bounds): one book card's buttons among every card's.
    within: Option<Box<Query>>,
}

impl Query {
    fn of(p: &Value) -> Query {
        let s = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_owned);
        Query {
            label: s("label"),
            contains: s("contains"),
            role: s("role").map(|r| r.trim_start_matches("AX").to_lowercase()),
            within: p
                .get("within")
                .filter(|w| w.is_object())
                .map(|w| Box::new(Query::of(w))),
        }
    }

    /// The nodes of `all` that match, in the tree's order.
    fn select(&self, all: &[a11y::Node]) -> Vec<a11y::Node> {
        let inside = match &self.within {
            None => None,
            Some(w) => match w.select(all).into_iter().next() {
                Some(container) => Some(container),
                None => return Vec::new(),
            },
        };
        all.iter()
            .filter(|n| self.matches(n))
            .filter(|n| {
                inside.as_ref().is_none_or(|c| {
                    let (x, y) = n.center();
                    let [cx, cy, w, h] = c.bounds;
                    *n != c && x >= cx && x <= cx + w && y >= cy && y <= cy + h
                })
            })
            .cloned()
            .collect()
    }

    fn is_empty(&self) -> bool {
        self.label.is_none() && self.contains.is_none() && self.role.is_none()
    }

    fn matches(&self, n: &a11y::Node) -> bool {
        if let Some(label) = &self.label
            && n.label.as_deref() != Some(label.as_str())
        {
            return false;
        }
        if let Some(part) = &self.contains {
            let has = |s: &Option<String>| s.as_deref().is_some_and(|s| s.contains(part.as_str()));
            if !(has(&n.label) || has(&n.value) || has(&n.help)) {
                return false;
            }
        }
        if let Some(role) = &self.role
            && n.role.to_lowercase() != *role
        {
            return false;
        }
        true
    }

    fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(l) = &self.label {
            parts.push(format!("label {l:?}"));
        }
        if let Some(c) = &self.contains {
            parts.push(format!("containing {c:?}"));
        }
        if let Some(r) = &self.role {
            parts.push(format!("role {r}"));
        }
        if let Some(w) = &self.within {
            parts.push(format!("inside ({})", w.describe()));
        }
        parts.join(", ")
    }
}

fn unsupported_a11y() -> Out {
    Err(BridgeError::new(
        codes::UNSUPPORTED,
        "finding elements by their accessible name is macOS only so far",
    ))
}

/// The nodes that match now (drawing a covered window first, so a tree
/// that only now connected gets its first frame), and how many nodes the
/// tree has; `None` while the tree is still connecting.
fn matching(q: &Query, cx: &mut App) -> Result<Option<(Vec<a11y::Node>, usize)>, BridgeError> {
    pump(cx)?;
    in_window(cx, |_, window, _| {
        let (all, current) = a11y::nodes(window);
        current.then(|| {
            let total = all.len();
            (q.select(&all), total)
        })
    })
}

async fn find(p: &Value, cx: &mut AsyncApp) -> Out {
    if !a11y::SUPPORTED {
        return unsupported_a11y();
    }
    let q = Query::of(p);
    let absent = p.get("absent") == Some(&json!(true));
    let count = p.get("count").and_then(Value::as_u64).map(|c| c as usize);
    let timeout =
        Duration::from_millis(p.get("timeout_ms").and_then(Value::as_u64).unwrap_or(3_000));
    let started = Instant::now();
    loop {
        let (found, current) = match cx.update(|cx| matching(&q, cx))? {
            Some((found, _)) => (found, true),
            None => (Vec::new(), false),
        };
        let done = current
            && match count {
                Some(n) => found.len() == n,
                None => q.is_empty() || absent == found.is_empty(),
            };
        if done {
            return Ok(json!({
                "count": found.len(),
                "nodes": found.iter().map(a11y::Node::to_json).collect::<Vec<_>>(),
            }));
        }
        if started.elapsed() >= timeout {
            return Err(BridgeError::new(
                if absent || count.is_some() {
                    codes::TIMEOUT
                } else {
                    codes::NOT_FOUND
                },
                if let Some(n) = count {
                    format!(
                        "{} node(s) match {} after {} ms, not {n}",
                        found.len(),
                        q.describe(),
                        timeout.as_millis()
                    )
                } else if absent {
                    format!(
                        "still shown after {} ms: {}",
                        timeout.as_millis(),
                        q.describe()
                    )
                } else {
                    format!(
                        "nothing on screen matches {} after {} ms",
                        q.describe(),
                        timeout.as_millis()
                    )
                },
            ));
        }
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
    }
}

/// The `nth` node that matches, once it shows (up to `timeout_ms`, 3 s).
async fn wait_for_node(p: &Value, cx: &mut AsyncApp) -> Result<a11y::Node, BridgeError> {
    if !a11y::SUPPORTED {
        return unsupported_a11y().map(|_| unreachable!());
    }
    let q = Query::of(p);
    if q.is_empty() {
        return Err(bad("give params.label, params.contains or params.role"));
    }
    let nth = p.get("nth").and_then(Value::as_u64).unwrap_or(0) as usize;
    let timeout =
        Duration::from_millis(p.get("timeout_ms").and_then(Value::as_u64).unwrap_or(3_000));
    let started = Instant::now();
    loop {
        let found = cx
            .update(|cx| matching(&q, cx))?
            .map(|(found, _)| found)
            .unwrap_or_default();
        if let Some(node) = found.get(nth) {
            return Ok(node.clone());
        }
        if started.elapsed() >= timeout {
            return Err(not_found(format!(
                "{} node(s) match {} after {} ms; wanted number {}",
                found.len(),
                q.describe(),
                timeout.as_millis(),
                nth + 1
            )));
        }
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
    }
}

/// A node's centre moved by `dx`, `dy` (a row's empty part beside its
/// button, say).
fn offset((x, y): (f32, f32), p: &Value) -> (f32, f32) {
    let d = |k: &str| p.get(k).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    (x + d("dx"), y + d("dy"))
}

/// Where a press on `node` lands in a window `size` wide and high: its centre
/// (moved by `dx` / `dy`). A node larger than what the window shows whose
/// centre is outside it (a body as tall as its text, on a page that scrolls)
/// is pressed at the centre of its part inside the window, as a hand would
/// press what it sees. A node wholly outside is not pressed.
fn press_point(node: &a11y::Node, p: &Value, size: (f32, f32)) -> Result<(f32, f32), BridgeError> {
    let (width, height) = size;
    let inside = |(x, y): (f32, f32)| x >= 0.0 && y >= 0.0 && x < width && y < height;
    let at = offset(node.center(), p);
    if inside(at) {
        return Ok(at);
    }
    let [x, y, w, h] = node.bounds;
    let (left, top) = (x.max(0.0), y.max(0.0));
    let (right, bottom) = ((x + w).min(width), (y + h).min(height));
    if right > left && bottom > top {
        let seen = offset(((left + right) / 2.0, (top + bottom) / 2.0), p);
        if inside(seen) {
            return Ok(seen);
        }
    }
    Err(BridgeError::new(
        codes::NOT_FOUND,
        format!(
            "{} is at ({:.0}, {:.0}), outside the window ({width:.0} × {height:.0}): scroll it into view first",
            node.label.as_deref().unwrap_or(&node.role),
            at.0,
            at.1,
        ),
    ))
}

/// One finger on the window, as a touch screen reports it: down at a point
/// (`x`, `y`, or the middle of the node asked for as `ui.press` asks), held
/// there `hold_ms`, moved to `to_x`, `to_y` (or by `dx`, `dy`) over `ms`,
/// held again `rest_ms`, lifted. GPUI makes of it what it would of a real
/// one: a tap, a long press, a pan. `lift: false` leaves the finger down,
/// for a picture of a pan under way; the next touch lifts it first.
async fn touch(p: &Value, cx: &mut AsyncApp) -> Out {
    use std::cell::Cell;
    thread_local! {
        static DOWN: Cell<Option<(u64, f32, f32)>> = const { Cell::new(None) };
        static NEXT: Cell<u64> = const { Cell::new(1) };
    }
    fn send(
        id: u64,
        phase: gpui::TouchPhase,
        at: (f32, f32),
        cx: &mut App,
    ) -> Result<(), BridgeError> {
        in_window(cx, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::Touch(gpui::TouchEvent {
                    id: gpui::TouchId(id),
                    phase,
                    position: point(px(at.0), px(at.1)),
                    ..Default::default()
                }),
                cx,
            );
        })
    }
    if let Some((id, x, y)) = DOWN.take() {
        cx.update(|cx| send(id, gpui::TouchPhase::Ended, (x, y), cx))?;
        if p.get("lift").and_then(Value::as_bool) == Some(true) {
            return Ok(json!({ "lifted": [x, y] }));
        }
    }
    let from = if p.get("x").is_some() {
        (coord(p, "x")?, coord(p, "y")?)
    } else {
        offset(wait_for_node(p, cx).await?.center(), p)
    };
    let number = |k: &str| p.get(k).and_then(Value::as_f64).map(|v| v as f32);
    let to = (
        number("to_x").unwrap_or(from.0 + number("dx").unwrap_or(0.0)),
        number("to_y").unwrap_or(from.1 + number("dy").unwrap_or(0.0)),
    );
    let ms = p.get("ms").and_then(Value::as_u64).unwrap_or(160);
    let wait = |k: &str| p.get(k).and_then(Value::as_u64).unwrap_or(0);
    let id = NEXT.get();
    NEXT.set(id + 1);
    cx.update(|cx| {
        pump(cx)?;
        send(id, gpui::TouchPhase::Started, from, cx)
    })?;
    if wait("hold_ms") > 0 {
        pause(wait("hold_ms"), cx).await;
    }
    if to != from {
        let steps = (ms / 12).max(4);
        for i in 1..=steps {
            pause(ms / steps, cx).await;
            let t = i as f32 / steps as f32;
            let at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            cx.update(|cx| send(id, gpui::TouchPhase::Moved, at, cx))?;
        }
    }
    if wait("rest_ms") > 0 {
        pause(wait("rest_ms"), cx).await;
    }
    if p.get("lift").and_then(Value::as_bool) == Some(false) {
        DOWN.set(Some((id, to.0, to.1)));
        return Ok(json!({ "down": [to.0, to.1] }));
    }
    cx.update(|cx| send(id, gpui::TouchPhase::Ended, to, cx))?;
    Ok(json!({ "touched": [from.0, from.1], "to": [to.0, to.1] }))
}

async fn press_node(p: &Value, cx: &mut AsyncApp) -> Out {
    // Let a menu or a dialog finish moving in, so the node is where it
    // stays (dr-ui's motions are 420 ms at most).
    let settle = p.get("settle_ms").and_then(Value::as_u64).unwrap_or(300);
    if settle > 0 {
        pause(settle, cx).await;
    }
    let node = wait_for_node(p, cx).await?;
    let via = p.get("via").and_then(Value::as_str).unwrap_or("pointer");
    match via {
        "pointer" => {
            let size = cx.update(|cx| {
                in_window(cx, |_, window, _| {
                    let size = window.viewport_size();
                    (f32::from(size.width), f32::from(size.height))
                })
            })?;
            let (x, y) = press_point(&node, p, size)?;
            // The pointer rests there a moment first, as a hand does: a
            // control that only shows while its row is hovered (an alias's
            // ×) is drawn, and so can be hit, from the next frame on.
            let rest = p.get("hover_ms").and_then(Value::as_u64).unwrap_or(120);
            if rest > 0 {
                cx.update(|cx| {
                    in_window(cx, |_, window, cx| hover_at(x, y, window, cx))?;
                    pump(cx).map(|_| ())
                })?;
                cx.background_executor()
                    .timer(Duration::from_millis(rest))
                    .await;
                cx.update(pump)?;
            }
            cx.update(|cx| {
                in_window(cx, |_, window, cx| {
                    // The window may have changed size while the pointer rested.
                    let size = window.viewport_size();
                    let size = (f32::from(size.width), f32::from(size.height));
                    let (x, y) = press_point(&node, p, size)?;
                    click_at(x, y, MouseButton::Left, 1, window, cx);
                    Ok::<_, BridgeError>(())
                })?
            })?;
        }
        "a11y" | "increment" | "decrement" => {
            let action = match via {
                "increment" => a11y::Action::Increment,
                "decrement" => a11y::Action::Decrement,
                _ => a11y::Action::Press,
            };
            let q = Query::of(p);
            let pressed = cx.update(|cx| {
                in_window(cx, |_, window, _| {
                    // The node found above (`nth` and `within` chose it).
                    a11y::perform(window, 0, action, |n| {
                        q.matches(n) && n.bounds == node.bounds
                    })
                })
            })?;
            if pressed.is_none() {
                return Err(not_found(format!(
                    "{} went away before the press",
                    q.describe()
                )));
            }
        }
        other => {
            return Err(bad(format!(
                "via {other}: pointer, a11y, increment or decrement"
            )));
        }
    }
    Ok(json!({ "pressed": node.to_json(), "via": via }))
}

/// Gives a text field the keyboard, as clicking into it would.
fn focus_field(p: &Value, cx: &mut App) -> Out {
    let field = string(p, "field")?.to_owned();
    let row = p.get("row").and_then(Value::as_u64).map(|r| r as usize);
    let select_all = p.get("select_all") == Some(&json!(true));
    in_window(cx, move |view, window, cx| {
        let ws = view.read(cx);
        // Settings' search field: the panel's own focus call.
        if field == "settings.search" {
            let panel = ws
                .settings
                .clone()
                .ok_or_else(|| not_found("Settings is not open"))?;
            panel.update(cx, |panel, cx| panel.focus(window, cx));
            return Ok(json!({ "focused": field }));
        }
        let target = ws
            .nav
            .current()
            .cloned()
            .ok_or_else(|| not_found("the paper shows the Project Home, not a page"))?;
        let handle = match field.as_str() {
            "page.title" | "page.synopsis" => {
                let doc = ws
                    .editors
                    .get(&target.key())
                    .and_then(|e| e.doc.clone())
                    .ok_or_else(|| not_found(format!("{} has no editor open", target.key())))?;
                let (head, _) = dr_view_page::page_views(&doc, cx).ok_or_else(|| {
                    not_found(format!(
                        "{doc}: no page head drawn (a chapter page has one)"
                    ))
                })?;
                if field == "page.title" {
                    title_field(&target, &doc, cx)
                        .ok_or_else(|| not_found(format!("{doc}: no title drawn")))?
                        .focus_handle(cx)
                } else {
                    head.read(cx).synopsis().focus_handle(cx)
                }
            }
            other => return Err(bad(format!("no field {other}"))),
        };
        window.focus(&handle, cx);
        if select_all {
            select_all_in(&field, &target, row, window, cx);
        }
        Ok(json!({ "focused": field }))
    })?
}

/// Selects a field's whole text, as a triple click would (⌘A in a field is
/// the menu's Select All while the shell binds it without a context).
fn select_all_in(field: &str, target: &Target, _row: Option<usize>, _: &mut Window, cx: &mut App) {
    match field {
        "page.title" | "page.synopsis" => {
            let doc = doc_key(target);
            let area = if field == "page.title" {
                title_field(target, &doc, cx)
            } else {
                dr_view_page::page_views(&doc, cx).map(|(head, _)| head.read(cx).synopsis().clone())
            };
            if let Some(area) = area {
                area.update(cx, |a, cx| a.select_all_text(cx));
            }
        }
        _ => {}
    }
}

/// The prose document of a chapter page (`node:<id>`).
fn doc_key(target: &Target) -> String {
    match target {
        Target::Entry {
            id,
            module: Some(module),
        } => format!("body:{id}/{module}"),
        other => other.key(),
    }
}

#[cfg(feature = "screenshot")]
fn screenshot(cx: &mut App) -> Out {
    use base64::Engine as _;
    let hidden = pump(cx)?;
    let image = in_window(cx, |_, window, _| window.render_to_image())?
        .map_err(|e| BridgeError::new(codes::IO, format!("render_to_image: {e:#}")))?;
    let (width, height) = (image.width(), image.height());
    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| BridgeError::new(codes::IO, e.to_string()))?;
        writer
            .write_image_data(image.as_raw())
            .map_err(|e| BridgeError::new(codes::IO, e.to_string()))?;
    }
    Ok(json!({
        "png": base64::engine::general_purpose::STANDARD.encode(&png_bytes),
        "width": width,
        "height": height,
        "drawnWhileHidden": hidden,
    }))
}

#[cfg(not(feature = "screenshot"))]
fn screenshot(_: &mut App) -> Out {
    let _ = base64::engine::general_purpose::STANDARD;
    Err(BridgeError::new(
        codes::UNSUPPORTED,
        "this build has no screenshots (the app's debug-bridge feature turns on dr-debug-bridge/screenshot)",
    ))
}

/// Arms the answer for the next system panel.
fn arm(answer: Option<crate::panel::Answer>, cx: &App) -> Out {
    if !crate::panel::arm(answer, cx) {
        return Err(BridgeError::new(
            codes::UNSUPPORTED,
            "the system's open and save panels require the native macOS main thread",
        ));
    }
    Ok(crate::panel::state(cx))
}

/// M41's dialog (book import, backup, restore) when it is the one over the
/// window: its state, title and sentences.
fn transfer_of(ws: &Workspace, cx: &App) -> Value {
    use dr_view_transfer::{State, TransferDialog};
    let Some(dialog) = ws
        .dialog
        .clone()
        .and_then(|v| v.downcast::<TransferDialog>().ok())
    else {
        return Value::Null;
    };
    let t = |k: dr_i18n::Key| dr_shell::t(cx, k).to_string();
    match &dialog.read(cx).state {
        State::Working {
            title,
            name,
            progress,
        } => json!({ "state": "working", "title": t(*title), "text": name, "progress": progress }),
        State::Done { title, text } => json!({ "state": "done", "title": t(*title), "text": text }),
        State::Confirm {
            title,
            text,
            confirm,
        } => {
            json!({ "state": "confirm", "title": t(*title), "text": text, "confirm": t(*confirm) })
        }
        State::Failed {
            title,
            reason,
            text,
        } => {
            json!({ "state": "failed", "title": t(*title), "reason": reason.name(), "text": text })
        }
        State::FailedFiles { title, files } => json!({
            "state": "failed",
            "title": t(*title),
            "files": files
                .iter()
                .map(|(name, reason, text)| json!({ "name": name, "reason": reason.name(), "text": text }))
                .collect::<Vec<_>>(),
        }),
    }
}

#[cfg(test)]
mod query_tests {
    use super::*;

    fn node(role: &str, label: &str, bounds: [f32; 4]) -> a11y::Node {
        a11y::Node {
            role: role.into(),
            label: Some(label.into()),
            value: None,
            help: None,
            bounds,
            focused: false,
            enabled: true,
            depth: 0,
        }
    }

    #[test]
    fn a_press_lands_on_the_part_of_a_node_the_window_shows() {
        let window = (1440.0, 900.0);
        // Inside: the centre, moved by dx / dy.
        let button = node("Button", "Close", [100.0, 100.0, 40.0, 20.0]);
        assert_eq!(
            press_point(&button, &json!({}), window).unwrap(),
            (120.0, 110.0)
        );
        assert_eq!(
            press_point(&button, &json!({ "dx": 5.0, "dy": -4.0 }), window).unwrap(),
            (125.0, 106.0)
        );
        // A body as tall as its text, its centre below the window: the
        // middle of what the window shows of it.
        let body = node("TextArea", "", [240.0, 300.0, 960.0, 5184.0]);
        assert_eq!(
            press_point(&body, &json!({}), window).unwrap(),
            (720.0, 600.0)
        );
        // Wholly outside: not pressed, with the error as before.
        let below = node("Button", "Restore", [100.0, 935.0, 80.0, 24.0]);
        let err = press_point(&below, &json!({}), window).unwrap_err();
        assert_eq!(err.code, codes::NOT_FOUND);
        assert!(err.message.contains("outside the window"), "{err:?}");
        // A centre moved out of the window is not brought back.
        let err = press_point(&button, &json!({ "dy": 2000.0 }), window).unwrap_err();
        assert_eq!(err.code, codes::NOT_FOUND);
    }

    #[test]
    fn within_picks_the_buttons_inside_one_card() {
        let all = vec![
            node("Button", "Open 夜车", [0.0, 0.0, 200.0, 300.0]),
            node("Button", "Export", [150.0, 10.0, 20.0, 20.0]),
            node("Button", "Open 慢钟", [220.0, 0.0, 200.0, 300.0]),
            node("Button", "Export", [370.0, 10.0, 20.0, 20.0]),
        ];
        let q = Query::of(&json!({ "label": "Export", "within": { "label": "Open 慢钟" } }));
        let found = q.select(&all);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].bounds[0], 370.0);
        assert_eq!(
            q.describe(),
            "label \"Export\", inside (label \"Open 慢钟\")"
        );
        // Without the card nothing is inside it; without `within`, both.
        let none = Query::of(&json!({ "label": "Export", "within": { "label": "Open 无书" } }));
        assert!(none.select(&all).is_empty());
        assert_eq!(
            Query::of(&json!({ "label": "Export" })).select(&all).len(),
            2
        );
        // The card itself is not inside itself.
        let cards = Query::of(&json!({ "role": "Button", "within": { "label": "Open 慢钟" } }));
        assert_eq!(cards.select(&all).len(), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The modifiers on each of a drag's events, in order.
    fn held(p: Value) -> Result<Vec<Modifiers>, BridgeError> {
        let events = drag_events((10.0, 20.0), (50.0, 80.0), 4, drag_modifiers(&p)?);
        assert_eq!(events.len(), 6, "a press, four moves, a release");
        Ok(events
            .iter()
            .map(|e| match e {
                PlatformInput::MouseDown(e) => e.modifiers,
                PlatformInput::MouseMove(e) => e.modifiers,
                PlatformInput::MouseUp(e) => e.modifiers,
                other => panic!("not a drag's event: {other:?}"),
            })
            .collect())
    }

    /// `input.drag` holds no key unless asked; `alt: true` holds ⌥ from the
    /// press through every move to the release (r1205 B, for the board's
    /// 「按住 ⌥ 放下=挂上去」); anything else for `alt` is refused.
    #[test]
    fn a_drag_holds_alt_all_the_way_only_when_asked() {
        let none = held(json!({})).unwrap();
        assert!(none.iter().all(|m| *m == Modifiers::none()));
        assert!(
            held(json!({"alt": false}))
                .unwrap()
                .iter()
                .all(|m| *m == Modifiers::none())
        );
        let alt = held(json!({"alt": true})).unwrap();
        assert!(alt.iter().all(|m| *m == Modifiers::alt()), "{alt:?}");
        for wrong in [json!({"alt": "yes"}), json!({"alt": 1})] {
            let err = held(wrong).unwrap_err();
            assert_eq!(err.code, codes::BAD_REQUEST);
        }
    }

    /// `input.scroll` holds no key unless asked; `cmd: true` holds ⌘ on
    /// the wheel (r1206 P, for zooming the islands' canvas); anything else
    /// for `cmd` is refused.
    #[test]
    fn a_wheel_holds_cmd_only_when_asked() {
        let wheel =
            |p: Value| scroll_modifiers(&p).map(|m| scroll_event((10.0, 20.0), (0.0, 56.0), m));
        let plain = wheel(json!({})).unwrap();
        assert_eq!(plain.modifiers, Modifiers::none());
        assert!(matches!(
            plain.delta,
            gpui::ScrollDelta::Pixels(d) if d == point(px(0.0), px(-56.0))
        ));
        assert_eq!(plain.position, point(px(10.0), px(20.0)));
        assert_eq!(
            wheel(json!({"cmd": false})).unwrap().modifiers,
            Modifiers::none()
        );
        assert_eq!(
            wheel(json!({"cmd": true})).unwrap().modifiers,
            Modifiers::command()
        );
        for wrong in [json!({"cmd": "yes"}), json!({"cmd": 1})] {
            let err = wheel(wrong).unwrap_err();
            assert_eq!(err.code, codes::BAD_REQUEST);
        }
    }

    #[test]
    fn characters_become_key_presses_with_their_text() {
        let k = keystroke_for('灯');
        assert_eq!((k.key.as_str(), k.key_char.as_deref()), ("灯", Some("灯")));
        let k = keystroke_for('A');
        assert!(k.modifiers.shift);
        assert_eq!((k.key.as_str(), k.key_char.as_deref()), ("a", Some("A")));
        assert_eq!(keystroke_for('\n').key, "enter");
        assert!(actor(Some("agent:s1/3")).is_ok());
        assert!(actor(Some("import")).is_err());
        assert_eq!(METHODS.len(), {
            let mut names: Vec<&str> = METHODS.iter().map(|(m, _)| *m).collect();
            names.sort();
            names.dedup();
            names.len()
        });
    }
}
