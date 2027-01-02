//! Lower-left paper sync status mark, hover card and notification-bell bridge
//! (`docs/hosted-sync/sync-status.md`, M36).
//!
//! The corner on the paper is `dr_shell::sync::paper_corner`, drawn from the
//! `MarkSpec` the app's sync supervisor builds with the copy here
//! ([`sync_status_copy`], [`sync_status_reading`], [`sync_action_label`]);
//! [`render_paper_sync_mark`] and [`paper_sync_mark_for`] are not mounted.

use std::collections::BTreeMap;
use std::rc::Rc;

use dr_i18n::{I18n, Locale, Platform, keys};
use dr_shell::notifications::{NoticeAction, Notifications, Source};
use dr_shell::settings::{self, registry::Section};
use dr_shell::strings::{Strings, tf};
use dr_shell::t;
use dr_sync::{
    PaperSyncMarkPresentation, SyncCornerState, SyncHealthSnapshot, SyncProblem, SyncStatusAction,
    SyncStatusVisual, evaluate_paper_sync_mark, sync_problems_of,
};
use dr_ui::{
    Theme,
    components::paper,
    fonts::Role,
    sand::{self, Icon},
    style::DrStyled,
    tokens::{radius, space, surface},
};
use gpui::{
    AnyElement, App, Global, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};

use crate::open_auth_dialog;

/// Inset from the lower-left corner of the paper, matching `corner::CORNER_INSET`.
pub const PAPER_SYNC_CORNER_INSET: f32 = 18.0;

/// Callback invoked when a retry button is clicked.
pub type SyncRetryCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Callback invoked when any [`SyncStatusAction`] button is clicked.
pub type SyncActionCallback = Rc<dyn Fn(SyncStatusAction, &mut Window, &mut App)>;

/// Localized copy for the paper sync hover card and notification bell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncStatusCopy {
    pub title: SharedString,
    /// Empty where the title says it all.
    pub detail: SharedString,
}

/// Resolve localized title and detail copy for a [`SyncCornerState`].
pub fn sync_status_copy(state: SyncCornerState, locale: Locale) -> SyncStatusCopy {
    use keys::notifications::cloud_sync as cs;
    use keys::paper_sync as ps;
    use keys::settings::hosted as h;

    let i18n = I18n::new(locale, Platform::current());
    match state {
        SyncCornerState::Syncing => SyncStatusCopy {
            title: i18n.t(cs::SYNCING).into(),
            detail: i18n.t(h::PENDING).into(),
        },
        SyncCornerState::Retrying => SyncStatusCopy {
            title: i18n.t(ps::RETRYING).into(),
            detail: i18n.t(ps::RETRYING_DETAIL).into(),
        },
        SyncCornerState::Offline => SyncStatusCopy {
            title: i18n.t(ps::OFFLINE).into(),
            detail: i18n.t(ps::OFFLINE_DETAIL).into(),
        },
        SyncCornerState::Paused => SyncStatusCopy {
            title: i18n.t(h::PAUSED).into(),
            detail: SharedString::default(),
        },
        SyncCornerState::Problem(SyncProblem::NotStarted) => SyncStatusCopy {
            title: i18n.t(ps::NOT_STARTED).into(),
            detail: i18n.t(ps::NOT_STARTED_DETAIL).into(),
        },
        SyncCornerState::Problem(SyncProblem::Reauth) => SyncStatusCopy {
            title: i18n.t(ps::REAUTH).into(),
            detail: i18n.t(ps::REAUTH_DETAIL).into(),
        },
        SyncCornerState::Problem(SyncProblem::Quota) => SyncStatusCopy {
            title: i18n.t(ps::QUOTA).into(),
            detail: i18n.t(h::QUOTA_BLOCKED).into(),
        },
        SyncCornerState::Problem(SyncProblem::Failing) => SyncStatusCopy {
            title: i18n.t(ps::FAILING).into(),
            detail: i18n.t(h::RETRYING).into(),
        },
    }
}

/// Localized label for a [`SyncStatusAction`] button.
pub fn sync_action_label(action: SyncStatusAction, locale: Locale) -> SharedString {
    use keys::paper_sync as ps;

    let i18n = I18n::new(locale, Platform::current());
    match action {
        SyncStatusAction::Retry => i18n.t(ps::RETRY).into(),
        SyncStatusAction::SignIn => i18n.t(ps::SIGN_IN).into(),
        SyncStatusAction::OpenSettings => i18n.t(ps::OPEN_SETTINGS).into(),
    }
}

/// The hover card's reading line under the copy (2026-12-17 作者定, as
/// 0.1's card): offline, 「N 项待同步」 while anything waits to go up;
/// failing, 「错误代码：… · 连续 N 次」 (the failure's stable code, the
/// longer run of the library's and the open book's failed cycles). `None`
/// for every other state.
pub fn sync_status_reading(
    state: SyncCornerState,
    health: &SyncHealthSnapshot,
    book_id: Option<&str>,
    pending: usize,
    cx: &App,
) -> Option<SharedString> {
    use keys::paper_sync as ps;
    match state {
        SyncCornerState::Offline => {
            (pending > 0).then(|| tf(cx, ps::OFFLINE_PENDING, &[("count", &pending)]))
        }
        SyncCornerState::Problem(SyncProblem::Failing) => {
            let book = book_id
                .and_then(|id| health.books.get(id))
                .map_or(0, |b| b.consecutive_failed_cycles);
            let count = health.library_failed_cycles.max(book);
            let code = health
                .last_error_code
                .as_deref()
                .unwrap_or("SYNC_CYCLE_FAILED");
            Some(tf(
                cx,
                ps::FAILING_CODE,
                &[("code", &code), ("count", &count)],
            ))
        }
        _ => None,
    }
}

/// Global tracking pinned notification-bell notice IDs for active [`SyncProblem`]s.
#[derive(Default)]
pub struct PinnedSyncNotices {
    by_problem: BTreeMap<SyncProblem, u64>,
    /// The last 「同步已恢复」.
    restored: Option<u64>,
}

impl Global for PinnedSyncNotices {}

/// Synchronize active severe [`SyncProblem`]s into `dr_shell::notifications::Notifications`
/// (`Source::Sync`).
///
/// - Severe problems (`NotStarted`, `Reauth`, `Quota`, `Failing`) post one notice
///   per problem and stay pinned until resolved; then an ordinary
///   「同步已恢复」 takes its place (2026-12-17 作者定, as 0.1), unless Hosted
///   is off or paused by then.
/// - Ordinary transfers (`Syncing`, `Retrying`, `Offline`) never post to the
///   notification center.
pub fn reconcile_sync_problem_notifications(
    snapshot: &SyncHealthSnapshot,
    now_ms: u64,
    on_retry: Option<SyncRetryCallback>,
    cx: &mut App,
) {
    if !cx.has_global::<PinnedSyncNotices>() {
        cx.set_global(PinnedSyncNotices::default());
    }
    let active = sync_problems_of(snapshot, now_ms);
    let locale = Strings::get(cx).locale();

    let existing: BTreeMap<SyncProblem, u64> = cx.global::<PinnedSyncNotices>().by_problem.clone();

    // A resolved problem's row gives way to 「同步已恢复」, once however many
    // resolved together.
    let mut restored = false;
    for (problem, notice_id) in &existing {
        if !active.contains(problem) {
            Notifications::remove(*notice_id, cx);
            cx.global_mut::<PinnedSyncNotices>()
                .by_problem
                .remove(problem);
            restored = true;
        }
    }
    if restored && snapshot.hosted_enabled && !snapshot.paused {
        // The latest takes the place of the one before: on a network that
        // comes and goes they would fill the bell (X-r4a-4).
        if let Some(before) = cx.global_mut::<PinnedSyncNotices>().restored.take() {
            Notifications::remove(before, cx);
        }
        let id = Notifications::post(Source::Sync, t(cx, keys::paper_sync::RESTORED), cx);
        cx.global_mut::<PinnedSyncNotices>().restored = Some(id);
    }

    let active_book_name = dr_shell::workspace::active_workspace(cx)
        .and_then(|weak| weak.read(cx).ok())
        .map(|ws| ws.book.name.trim().to_owned())
        .filter(|name| !name.is_empty());

    // Post notices for newly active severe problems.
    for problem in active {
        if cx
            .global::<PinnedSyncNotices>()
            .by_problem
            .contains_key(&problem)
        {
            continue;
        }
        let copy = sync_status_copy(SyncCornerState::Problem(problem), locale);
        let text: SharedString = match (problem, &active_book_name) {
            (SyncProblem::Quota | SyncProblem::Failing, Some(book)) => {
                format!("{book} · {} — {}", copy.title, copy.detail).into()
            }
            _ => format!("{} — {}", copy.title, copy.detail).into(),
        };
        let action = match problem {
            SyncProblem::Reauth => Some(NoticeAction {
                label: sync_action_label(SyncStatusAction::SignIn, locale),
                run: Rc::new(|notice_id, window, cx| {
                    Notifications::remove(notice_id, cx);
                    open_auth_dialog(window, cx);
                }),
            }),
            SyncProblem::Quota => Some(NoticeAction {
                label: sync_action_label(SyncStatusAction::OpenSettings, locale),
                run: Rc::new(|_notice_id, window, cx| {
                    settings::open_section(Section::Account, window, cx);
                }),
            }),
            SyncProblem::NotStarted | SyncProblem::Failing => {
                let retry_cb = on_retry.clone();
                Some(NoticeAction {
                    label: sync_action_label(SyncStatusAction::Retry, locale),
                    run: Rc::new(move |_notice_id, window, cx| {
                        if let Some(cb) = &retry_cb {
                            cb(window, cx);
                        }
                    }),
                })
            }
        };

        let id = match action {
            Some(act) => Notifications::post_with(Source::Sync, text, act, cx),
            None => Notifications::post(Source::Sync, text, cx),
        };
        Notifications::set_pinned(id, true, cx);
        cx.global_mut::<PinnedSyncNotices>()
            .by_problem
            .insert(problem, id);
    }
}

/// Render the lower-left paper corner sync mark (`PaperSyncMarkPresentation`).
///
/// Positioned at `left(px(PAPER_SYNC_CORNER_INSET)).bottom(px(PAPER_SYNC_CORNER_INSET))`
/// on the leading paper pane. Returns an empty invisible element when
/// `presentation.visual == SyncStatusVisual::Hidden`.
pub fn render_paper_sync_mark(
    presentation: &PaperSyncMarkPresentation,
    hovered: bool,
    locale: Locale,
    on_action: Option<SyncActionCallback>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let Some(corner_state) = presentation.corner else {
        return div().id("paper-sync-mark-hidden").into_any_element();
    };
    if presentation.visual == SyncStatusVisual::Hidden {
        return div().id("paper-sync-mark-hidden").into_any_element();
    }

    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let s = theme.scale;
    let opacity = if presentation.faded_for_typing {
        0.0
    } else {
        1.0
    };

    let (icon, icon_color) = match presentation.visual {
        SyncStatusVisual::Hidden => return div().id("paper-sync-mark-hidden").into_any_element(),
        SyncStatusVisual::BreathingCloud => (Icon::Cloud, p.muted().solid()),
        SyncStatusVisual::BlinkingCloud => (Icon::Cloud, p.ink(2).solid()),
        SyncStatusVisual::LooseSandCloud => (Icon::Cloud, p.muted().alpha(0.52)),
        SyncStatusVisual::StillCloud => (Icon::Cloud, p.muted().solid()),
        SyncStatusVisual::DangerExclamation => (Icon::StatusWarning, p.danger.solid()),
    };

    let copy = sync_status_copy(corner_state, locale);

    let mut root = div()
        .id("paper-sync-mark")
        .absolute()
        .left(px(PAPER_SYNC_CORNER_INSET))
        .bottom(px(PAPER_SYNC_CORNER_INSET))
        .opacity(opacity)
        .flex()
        .flex_col()
        .gap(px(space::S2));

    if hovered && !presentation.faded_for_typing {
        let mut card = div()
            .id("paper-sync-hover-card")
            .w(px(236.0))
            .p(px(space::S3))
            .rounded(px(radius::MD))
            .border(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .flex()
            .flex_col()
            .gap(px(space::S2))
            .child(
                div()
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(1).solid())
                    .child(copy.title),
            )
            .children((!copy.detail.is_empty()).then(|| {
                div()
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.muted().solid())
                    .child(copy.detail)
            }));

        if !presentation.actions.is_empty() {
            let mut row = div().flex().items_center().gap(px(space::S2));
            for action in &presentation.actions {
                let action_val = *action;
                let label = sync_action_label(action_val, locale);
                let cb = on_action.clone();
                row = row.child(
                    div()
                        .id(SharedString::from(format!("sync-action-{action_val:?}")))
                        .px(px(space::S2))
                        .py(px(space::S1))
                        .rounded(px(radius::SM))
                        .bg(p.paper.solid())
                        .font_role(Role::Ui)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(1).solid())
                        .cursor_pointer()
                        .on_click(move |_, window, cx| {
                            match action_val {
                                SyncStatusAction::SignIn => open_auth_dialog(window, cx),
                                SyncStatusAction::OpenSettings => {
                                    settings::open_section(Section::Account, window, cx)
                                }
                                SyncStatusAction::Retry => {}
                            }
                            if let Some(cb) = &cb {
                                cb(action_val, window, cx);
                            }
                        })
                        .child(label),
                );
            }
            card = card.child(row);
        }
        root = root.child(paper::flat_surface(p.page, card));
    }

    let seal = div()
        .id("paper-sync-seal")
        .w(px(22.0))
        .h(px(22.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .child(sand::icon(icon, 16.0, icon_color));

    root.child(seal).into_any_element()
}

/// Evaluate and build the paper sync mark for `book_id` at `now_ms`.
#[allow(clippy::too_many_arguments)]
pub fn paper_sync_mark_for(
    snapshot: &SyncHealthSnapshot,
    book_id: Option<&str>,
    is_trailing_pane: bool,
    last_typing_ms: Option<u64>,
    now_ms: u64,
    hovered: bool,
    locale: Locale,
    on_action: Option<SyncActionCallback>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let presentation =
        evaluate_paper_sync_mark(snapshot, book_id, is_trailing_pane, last_typing_ms, now_ms);
    render_paper_sync_mark(&presentation, hovered, locale, on_action, window, cx)
}
