//! Files on the phone: `dr_ui::files` over iOS's document picker and share
//! sheet (`dr_platform::file_sheets`).

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use dr_i18n::keys;
use dr_platform::file_sheets::{self, Picked, Request};
use dr_ui::files::{Ask, Sheets};
use futures::channel::oneshot;
use gpui::{AnyWindowHandle, App, AsyncApp, px};

/// Every view's file panels are iOS's own sheets from now on.
pub fn init(cx: &mut App) {
    let folder = std::env::temp_dir().join("drifting-files");
    dr_ui::files::set_sheets(Rc::new(IosSheets), folder, cx);
}

struct IosSheets;

impl Sheets for IosSheets {
    fn choose(&self, ask: Ask, into: PathBuf, cx: &mut App) -> oneshot::Receiver<Vec<PathBuf>> {
        let (tx, rx) = oneshot::channel();
        cx.spawn(async move |cx| {
            let request = Request {
                files: ask.files,
                folders: ask.folders,
                multiple: ask.multiple,
                extensions: ask.reads,
            };
            let picked = shown(cx, move |done| file_sheets::pick(request, done))
                .await
                .unwrap_or_default();
            let only = if ask.files { &[] } else { ask.reads };
            let (copies, left_out) = cx
                .background_executor()
                .spawn(async move { copy(&picked, &into, only) })
                .await;
            if !left_out.is_empty() {
                cx.update(|cx| tell_of(&left_out, cx));
            }
            tx.send(copies).ok();
        })
        .detach();
        rx
    }

    fn share(&self, file: PathBuf, cx: &mut App) -> oneshot::Receiver<bool> {
        let (tx, rx) = oneshot::channel();
        cx.spawn(async move |cx| {
            let taken = shown(cx, move |done| file_sheets::share(&file, done)).await;
            tx.send(taken.unwrap_or(false)).ok();
        })
        .detach();
        rx
    }
}

/// Copies what was picked into `into`, each in a folder of its own (two can
/// have one name); gives the copies, and the names of what could not be read.
fn copy(picked: &[Picked], into: &std::path::Path, only: &[&str]) -> (Vec<PathBuf>, Vec<String>) {
    let (mut copies, mut left_out) = (Vec::new(), Vec::new());
    for (n, file) in picked.iter().enumerate() {
        match file.copy_into(&into.join(n.to_string()), only) {
            Ok(copy) => copies.push(copy),
            Err(why) => {
                log::warn!("a picked file could not be read: {why}");
                left_out.push(file.name());
            }
        }
    }
    (copies, left_out)
}

fn tell_of(left_out: &[String], cx: &mut App) {
    let text = dr_shell::strings::tf(
        cx,
        keys::memo_material::error::PICK_FAILED,
        &[("error", &left_out.join("、"))],
    );
    dr_shell::workspace::with_workspace(cx, move |ws, _, cx| ws.toast_error(text, cx));
}

/// How long to wait for the sheet before this one to be gone.
const TURN: Duration = Duration::from_millis(50);
const TURNS: usize = 60;

/// Shows a sheet and waits for its answer; `None` when it could not be shown
/// or went without one. The keyboard is put away for it, and comes back
/// afterwards for whoever was writing.
///
/// Everything UIKit is asked for happens between GPUI's updates: showing a
/// sheet lays the window out and moves the first responder, and GPUI hears
/// of both at once.
pub(crate) async fn shown<T: 'static>(
    cx: &mut AsyncApp,
    show: impl FnOnce(Box<dyn FnOnce(T)>) -> Result<(), &'static str>,
) -> Option<T> {
    gone(cx).await;
    let writing = cx.update(put_keyboard_away);
    let (tx, rx) = oneshot::channel();
    if let Err(why) = show(Box::new(move |answer| {
        tx.send(answer).ok();
    })) {
        log::warn!("a sheet could not be shown: {why}");
    }
    let answer = rx.await.ok();
    if let Some(window) = writing {
        gone(cx).await;
        window
            .update(cx, |_, window, _| window.request_virtual_keyboard())
            .ok();
    }
    answer
}

/// Waits, not for ever, until nothing is shown over the window.
async fn gone(cx: &AsyncApp) {
    for _ in 0..TURNS {
        if !file_sheets::busy() {
            return;
        }
        cx.background_executor().timer(TURN).await;
    }
}

/// The app's one window, when the keyboard was up in it. (GPUI names no
/// active window on iOS.)
fn put_keyboard_away(cx: &mut App) -> Option<AnyWindowHandle> {
    let window = cx.windows().into_iter().next()?;
    window
        .update(cx, |_, window, _| {
            let up = window.insets().ime.bottom > px(0.0);
            if up {
                window.dismiss_virtual_keyboard();
            }
            up
        })
        .ok()?
        .then_some(window)
}
