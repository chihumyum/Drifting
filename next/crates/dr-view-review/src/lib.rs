//! dr-view-review: Review (M18).
//!
//! - The right sidebar's Review tab ([`panel`]): the book's comments and
//!   TODOs, filtered (全部 / 批注 / TODO), scoped (当前 or the whole
//!   project), grouped by where they are; opened as an in-place expanded card
//!   or side sheet with auto-saving edits; a TODO completed
//!   with a check stroke drawn in its round button; jumping to the text.
//! - The comment composer ([`CommentComposer`]) that comes up beside the
//!   selected text ([`NewComment`], ⌘⌥M in the prose).
//! - The prose side (sand under the anchored words, multi-paragraph anchors
//!   drawn as dry sand along every row, the ticks, `TODO:` / `待办:`
//!   markers projected into TODOs) is dr-editor's (`decor`); the two meet in
//!   [`dr_editor::decor::ReviewFocus`].
//!
//! The shell wires it in (see docs/rust-rewrite/modules/m18-review.md):
//! [`init`] at start-up, [`panel`] in the Review tab (with an [`Opener`]
//! for the arrows), [`NewComment`] handled by the workspace, the composer
//! drawn over the stage.

pub mod agent_bridge;
pub mod composer;
pub mod model;
pub mod panel;
pub mod rich_text;
mod sheet;
pub mod v3;
pub mod v3_panel;

use std::collections::HashMap;

use dr_store::LocalChangeKind;
use dr_workspace::{Workspace, WsEvent, events::Subscription};
use gpui::{App, AppContext, Entity, Global, KeyBinding, SharedString, actions};

pub use composer::{Anchor, CommentComposer, ComposerEvent};
pub use dr_editor::decor::ReviewFocus;
pub use model::{Filter, Group, GroupMode, Listing, OriginFilter, Place, SortOrder, StatusFilter};
pub use panel::{AUTOSAVE_AFTER, ReviewView};
pub use rich_text::{comment_rich_text, to_ui_rich_doc};

actions!(
    review,
    [
        /// Comment on the selected text: the composer comes up beside it.
        NewComment
    ]
);

/// The key context the composer's shortcut lives in (gpui-prose's editor).
pub const EDITOR_CONTEXT: &str = gpui_prose::input::KEY_CONTEXT;

/// The composer's shortcut: ⌘⌥M (Ctrl+Alt+M on Windows).
pub const NEW_COMMENT_KEYS: &str = if cfg!(target_vendor = "apple") {
    "cmd-alt-m"
} else {
    "ctrl-alt-m"
};

/// The shortcuts of this module.
pub fn bindings() -> Vec<KeyBinding> {
    vec![KeyBinding::new(
        NEW_COMMENT_KEYS,
        NewComment,
        Some(EDITOR_CONTEXT),
    )]
}

struct Hub {
    lib: Option<Workspace>,
    subscription: Option<Subscription>,
    views: HashMap<SharedString, Entity<ReviewView>>,
}

impl Global for Hub {}

/// Routes the library's comment changes to the Review tabs. Call once, at
/// start-up.
pub fn init(lib: Option<Workspace>, cx: &mut App) {
    let _ = agent_bridge::ensure_tracker(cx);
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<(String, bool)>();
    let subscription = lib.as_ref().map(|lib| {
        lib.subscribe(move |e| {
            // Comments, their targets and the entries they hang on are the
            // book's content. (Writing days and saved checkpoints live beside
            // the book document and have events of their own.)
            match e {
                WsEvent::Book(b) => {
                    let _ = tx.unbounded_send((b.book.to_string(), true));
                }
                // A conversation deleted: the comments it was about no
                // longer have one. Which book it was of is not told.
                WsEvent::Local(c)
                    if c.table == "doc"
                        && c.kind == LocalChangeKind::Delete
                        && c.key.starts_with("conversation:") =>
                {
                    let _ = tx.unbounded_send((String::new(), false));
                }
                _ => {}
            }
        })
    });
    cx.set_global(Hub {
        lib,
        subscription,
        views: HashMap::new(),
    });
    cx.spawn(async move |cx| {
        use futures::StreamExt as _;
        while let Some(first) = rx.next().await {
            let mut books = vec![first];
            while let Ok(more) = rx.try_recv() {
                books.push(more);
            }
            cx.update(|cx| {
                let views: Vec<Entity<ReviewView>> = cx
                    .try_global::<Hub>()
                    .map(|h| h.views.values().cloned().collect())
                    .unwrap_or_default();
                for view in views {
                    view.update(cx, |v, cx| {
                        if books.iter().any(|(book, legacy)| {
                            book.is_empty() || book == &v.book && (*legacy || v.is_v3())
                        }) {
                            v.schedule(cx);
                        }
                    });
                }
            });
        }
    })
    .detach();
}

/// The author's 「自动要素链接」 changed and the shell passed it on to the
/// library: every Review tab reads its comments again, so their automatic
/// links show, or read as text, at once (`kernel-v5.md` §16).
pub fn auto_links_changed(cx: &mut App) {
    let views: Vec<Entity<ReviewView>> = cx
        .try_global::<Hub>()
        .map(|h| h.views.values().cloned().collect())
        .unwrap_or_default();
    for view in views {
        view.update(cx, |v, cx| v.reload_now(cx));
    }
}

/// The system ends the app (`dr_shell::release::before_exit`): the drafts are
/// kept, the open sheets' bodies are sent, and the future waits for those
/// writes alone.
pub fn settle_before_exit(cx: &mut App) -> futures::future::BoxFuture<'static, ()> {
    use futures::FutureExt as _;

    composer::keep_drafts(cx);
    let views: Vec<Entity<ReviewView>> = cx
        .try_global::<Hub>()
        .map(|h| h.views.values().cloned().collect())
        .unwrap_or_default();
    let mut writes = Vec::new();
    for view in views {
        view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
        writes.extend(view.read(cx).sheet_write.clone());
    }
    let executor = cx.background_executor().clone();
    async move {
        while writes
            .iter()
            .any(|writing| writing.load(std::sync::atomic::Ordering::SeqCst))
        {
            executor.timer(std::time::Duration::from_millis(2)).await;
        }
    }
    .boxed()
}

/// Flushes any dirty comment drafts across all live Review views and awaits
/// in-flight writes before the library is released.
///
/// Safe to call from `dr_shell::release::before_release` without checking out
/// any `Window`.
pub fn settle_for_release(
    cx: &mut App,
) -> futures::future::LocalBoxFuture<'static, Result<(), String>> {
    use futures::FutureExt as _;

    composer::keep_drafts(cx);
    let views: Vec<Entity<ReviewView>> = cx
        .try_global::<Hub>()
        .map(|h| h.views.values().cloned().collect())
        .unwrap_or_default();

    let mut targets = Vec::with_capacity(views.len());
    for view in views {
        view.update(cx, |v, cx| {
            v.flush_sheet_edit(false, cx);
        });
        targets.push(view.downgrade());
    }

    let app = cx.to_async();
    async move {
        let mut first_err: Option<String> = None;
        loop {
            let drains: Vec<futures::future::LocalBoxFuture<'static, Result<(), String>>> = app
                .update(|cx| {
                    let mut out = Vec::new();
                    for weak in &targets {
                        if let Some(view) = weak.upgrade()
                            && view.read(cx).has_in_flight_writes()
                        {
                            out.push(view.read(cx).drain_writes_checked());
                        }
                    }
                    out
                });
            if drains.is_empty() {
                break;
            }
            for drain in drains {
                if let Err(err) = drain.await
                    && first_err.is_none()
                {
                    first_err = Some(err);
                }
            }
        }

        if let Some(err) = first_err {
            return Err(err);
        }

        app.update(|cx| {
            for weak in &targets {
                if let Some(view) = weak.upgrade()
                    && let Some(err) = view.read(cx).open_draft_error()
                {
                    return Err(err);
                }
            }
            Ok(())
        })
    }
    .boxed_local()
}

/// Lets go of the library before quitting.
pub fn release(cx: &mut App) {
    agent_bridge::reset_library_state(cx);
    if cx.has_global::<Hub>() {
        let hub = cx.global_mut::<Hub>();
        hub.subscription = None;
        hub.views.clear();
        hub.lib = None;
    }
}

/// Reveal a specific comment in the named pane. The request survives the
/// pane's initial asynchronous load and does not affect other Review panes.
/// Acknowledges only after loading, scrolling and painting the target visibly. Missing/failed
/// reads return false; a replacement, book switch or view release closes it.
pub fn reveal_comment(
    id: &str,
    book: &str,
    comment: &str,
    cx: &mut App,
) -> Option<futures::channel::oneshot::Receiver<bool>> {
    let view = ensure_view(id, cx)?;
    Some(view.update(cx, |view, cx| view.reveal_comment(book, comment, cx)))
}

fn ensure_view(id: &str, cx: &mut App) -> Option<Entity<ReviewView>> {
    let id = SharedString::from(id.to_owned());
    let (view, lib) = {
        let hub = cx.try_global::<Hub>()?;
        (hub.views.get(&id).cloned(), hub.lib.clone())
    };
    let view = match view {
        Some(v) => v,
        None => {
            let tracker = agent_bridge::ensure_tracker(cx);
            let v = cx.new(|cx| ReviewView::new(id.clone(), lib, cx));
            let observed = v.downgrade();
            // Pointing at sand in the prose lights its card and scrolls it into view.
            cx.observe_global::<dr_editor::decor::ReviewFocus>(move |cx| {
                if let Some(v) = observed.upgrade() {
                    v.update(cx, |view, cx| view.sync_prose_focus(cx));
                }
            })
            .detach();
            let observed_agent = v.downgrade();
            cx.observe(&tracker, move |_, cx| {
                if let Some(v) = observed_agent.upgrade() {
                    v.update(cx, |_, cx| cx.notify());
                }
            })
            .detach();
            cx.global_mut::<Hub>().views.insert(id, v.clone());
            v
        }
    };
    Some(view)
}

/// Lets go of the Review view `id` that drew a closing page's cards (a
/// material page's column): an edit under way is saved first, and the
/// view stays until its writes have landed.
pub fn forget(id: &str, cx: &mut App) {
    let key = SharedString::from(id.to_owned());
    let Some(view) = cx
        .try_global::<Hub>()
        .and_then(|h| h.views.get(&key).cloned())
    else {
        return;
    };
    view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
    let drain = view
        .read(cx)
        .has_in_flight_writes()
        .then(|| view.read(cx).drain_writes_checked());
    let drop_view = move |cx: &mut App| {
        if let Some(hub) = cx.try_global::<Hub>()
            && hub.views.get(&key).is_some_and(|v| v == &view)
        {
            cx.global_mut::<Hub>().views.remove(&key);
        }
    };
    match drain {
        None => drop_view(cx),
        Some(drain) => cx
            .spawn(async move |cx| {
                if let Err(e) = drain.await {
                    log::warn!("review: a closing page's comment did not save: {e}");
                }
                cx.update(drop_view);
            })
            .detach(),
    }
}

/// The Review tab shown as `id`, once [`panel`] has drawn it.
pub fn view(id: &str, cx: &App) -> Option<Entity<ReviewView>> {
    cx.try_global::<Hub>()
        .and_then(|h| h.views.get(&SharedString::from(id.to_owned())).cloned())
}
