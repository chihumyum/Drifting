//! Production Hosted Sync v2 supervisor for the desktop app (`M36`).
//!
//! Connects `dr_sync::SyncRuntime` to:
//! - `dr_view_account::Service` (Hosted configuration, session status, bearer token,
//!   and isolated per-account library root);
//! - `dr_shell::Services.library` (`dr_workspace::Workspace` over `dr_store::Library`);
//! - `dr_shell::release` (best-effort upload drain and clean handle detach before
//!   switching libraries or quitting the app);
//! - `dr_shell::sync` (lower-left paper sync corner mark, 220ms hover card,
//!   bell danger seal, pinned severe notices, holder-release wakeups,
//!   pre-sign-out drain, and the sync part of the diagnostic summary that
//!   feedback attaches).

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dr_account::{AccountService, HostedConfig, LibraryRegistry, SessionStatus, SessionTokenStore};
use dr_platform::diagnostics::SyncSnapshot;
use dr_platform::{Channel, Identity, SecretStore};
use dr_shell::settings::{self, registry::Section};
use dr_shell::strings::Strings;
use dr_shell::sync::{
    MarkAction, MarkActionCallback, MarkSpec, MarkVisual, SyncControl, SyncUiStatus, SyncUsage,
};
use dr_sync::{
    CancelToken, SYNC_FAILING_FOR_MS, SYNC_MARK_SHOW_AFTER_MS, SYNC_RETRY_SHOW_AFTER_MS,
    SyncCornerState, SyncProblem, SyncRuntime, SyncRuntimeSnapshot, SyncScheduleConfig,
    SyncSessionMode, SyncStatusAction, SyncStatusVisual, attach_workspace_target,
    evaluate_paper_sync_mark,
};
use dr_ui::sand::Icon;
use dr_view_account::{
    Service as AccountUiService, apply_account_state, open_auth_dialog,
    reconcile_sync_problem_notifications, session_refused, sync_action_label, sync_status_copy,
    sync_status_reading,
};
use futures::FutureExt as _;
use gpui::{App, BorrowAppContext as _, Global, SharedString, Subscription, Task};

/// Development-only switch (`Channel::Development`): `1` keeps secrets in memory
/// so automated multi-window smoke tests never read or write the OS keychain.
pub const DEV_EPHEMERAL_SECRETS_ENV: &str = "DRIFTING_DEV_EPHEMERAL_SECRETS";

/// Development-only switch (`Channel::Development`): seeds a synthetic bearer
/// token for a loopback `http://127.0.0.1` / `localhost` fake sync server.
pub const DEV_SYNTHETIC_TOKEN_ENV: &str = "DRIFTING_DEV_SYNTHETIC_TOKEN";

/// Development-only switch (`Channel::Development`): overrides the background
/// sync poll interval in milliseconds (minimum 100 ms).
pub const DEV_SYNC_POLL_MS_ENV: &str = "DRIFTING_DEV_SYNC_POLL_MS";

/// The upload before a sign-out, for as long as somebody waits for it.
struct SignOutUpload {
    runtime: Arc<SyncRuntime>,
    wanted: CancelToken,
}

impl Drop for SignOutUpload {
    fn drop(&mut self) {
        self.runtime.give_up_drain(&self.wanted);
    }
}

/// Development-only switch (`Channel::Development`): overrides the local-edit
/// trailing debounce window in milliseconds (minimum 50 ms).
pub const DEV_SYNC_DEBOUNCE_MS_ENV: &str = "DRIFTING_DEV_SYNC_DEBOUNCE_MS";

struct Supervisor {
    runtime: Arc<SyncRuntime>,
    snapshot: SyncRuntimeSnapshot,
    cycle_start_pending: usize,
    last_configured: Option<(Option<PathBuf>, SyncSessionMode)>,
    last_account_target_dir: Option<PathBuf>,
    pending_library_switch: Option<(PathBuf, u8)>,
    switch_retry_task: Option<Task<()>>,
    threshold_task: Option<Task<()>>,
    /// The account's library it was found out for whether the samples go
    /// into it ([`dr_view_account::seed_account_samples`]).
    samples_settled: Option<PathBuf>,
    _account_sub: Option<Subscription>,
}

impl Global for Supervisor {}

/// Builds `dr_view_account::Service` for `platform`, honouring development-only
/// ephemeral loopback test switches when `platform.channel == Channel::Development`.
pub fn account_service_for_build(platform: &Identity, data_dir: Option<&Path>) -> AccountUiService {
    if platform.channel == Channel::Development {
        let ephemeral = std::env::var(DEV_EPHEMERAL_SECRETS_ENV)
            .ok()
            .is_some_and(|v| matches!(v.trim(), "1" | "true" | "yes"));
        if ephemeral {
            let config = HostedConfig::for_build(platform);
            let dir = data_dir
                .map(Path::to_path_buf)
                .unwrap_or_else(std::env::temp_dir);
            let secrets = Arc::new(SecretStore::in_memory());
            if let (Some(origin), Ok(raw_token)) =
                (config.origin(), std::env::var(DEV_SYNTHETIC_TOKEN_ENV))
            {
                let token = raw_token.trim();
                let is_loopback = origin.as_str().starts_with("http://127.0.0.1")
                    || origin.as_str().starts_with("http://localhost")
                    || origin.as_str().starts_with("http://[::1]");
                if !token.is_empty() && is_loopback {
                    let store = SessionTokenStore::new(Arc::clone(&secrets));
                    let _ = store.write(origin, token);
                }
            }
            if let Ok(svc) = AccountService::new(config, dir, platform.url_scheme, secrets) {
                return AccountUiService::with_service(Arc::new(svc));
            }
        }
    }
    AccountUiService::for_build(platform, data_dir)
}

fn schedule_for_build(platform: &Identity) -> SyncScheduleConfig {
    let mut cfg = SyncScheduleConfig::default();
    if platform.channel == Channel::Development {
        if let Some(ms) = std::env::var(DEV_SYNC_POLL_MS_ENV)
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
        {
            cfg.periodic_interval = Duration::from_millis(ms.max(100));
            cfg.initial_backoff = Duration::from_millis(ms.clamp(100, 2_000));
        }
        if let Some(ms) = std::env::var(DEV_SYNC_DEBOUNCE_MS_ENV)
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
        {
            cfg.edit_debounce = Duration::from_millis(ms.max(50));
            cfg.max_debounce_wait = Duration::from_millis((ms * 4).max(200));
        }
    }
    cfg
}

/// Starts the Hosted Sync v2 runtime supervisor and wires it into `dr-shell` and
/// `dr-view-account`. Call once during startup after `dr_shell::init` and
/// `dr_view_account::init`.
pub fn init(platform: &Identity, cx: &mut App) {
    let runtime = Arc::new(SyncRuntime::start(schedule_for_build(platform)));
    let initial_snapshot = runtime.snapshot();

    let (tx, mut rx) = futures::channel::mpsc::unbounded::<SyncRuntimeSnapshot>();
    runtime.set_on_state_change(Some(Arc::new(move |snap: &SyncRuntimeSnapshot| {
        let _ = tx.unbounded_send(snap.clone());
    })));

    let account_sub = cx
        .has_global::<AccountUiService>()
        .then(|| cx.observe_global::<AccountUiService>(reconcile));

    let initial_account_target = cx
        .try_global::<AccountUiService>()
        .map(|s| s.state.active_library_dir.clone())
        .filter(|p| !p.as_os_str().is_empty());

    cx.set_global(Supervisor {
        runtime: Arc::clone(&runtime),
        snapshot: initial_snapshot,
        cycle_start_pending: 0,
        last_configured: None,
        last_account_target_dir: initial_account_target,
        pending_library_switch: None,
        switch_retry_task: None,
        threshold_task: None,
        samples_settled: None,
        _account_sub: account_sub,
    });

    // Phase 1 of library release / quit: freeze automatic background sync and
    // settle any in-flight pull before `after_drain` checkpoints capture final
    // frontiers. Phase 2 (`register_final_drain`, registered after `dr_view_page`)
    // uploads all settled local changes and detaches the `Library` handle.
    dr_shell::release::before_release(cx, {
        let runtime = Arc::clone(&runtime);
        move |cx| {
            if cx.has_global::<Supervisor>() {
                cx.update_global::<Supervisor, _>(|sup, _| {
                    sup.last_configured = None;
                });
            }
            let rt = Arc::clone(&runtime);
            let bg = cx.background_executor().spawn(async move {
                rt.pause_for_release();
            });
            async move {
                bg.await;
                Ok(())
            }
            .boxed_local()
        }
    });

    crate::take_over::init(cx);

    // Re-attach after a library replacement finishes (or if release was aborted).
    dr_shell::release::after_release(cx, reconcile);

    // Pre-sign-out drain (invoked by `dr_view_account` from both the
    // sidebar account menu and Settings › Account) while the bearer token is still valid.
    dr_shell::sync::set_before_account_action(cx, {
        let runtime = Arc::clone(&runtime);
        move |cx| {
            let connected = cx
                .try_global::<Supervisor>()
                .and_then(|s| s.last_configured.as_ref())
                .is_some_and(|(_, mode)| matches!(mode, SyncSessionMode::Connected { .. }));
            if !connected {
                return None;
            }
            let upload = SignOutUpload {
                runtime: Arc::clone(&runtime),
                wanted: CancelToken::default(),
            };
            let (rt, wanted) = (Arc::clone(&runtime), upload.wanted.clone());
            let left = cx
                .background_executor()
                .spawn(async move { rt.drain_before_sign_out(&wanted) });
            Some(
                async move {
                    let _upload = upload;
                    left.await
                }
                .boxed_local(),
            )
        }
    });

    // Wake the runtime immediately if an open document or active book that was
    // blocking a remote `DocPurge` (`StoreError::AlreadyOpen`) is closed. What
    // was written there goes up now, not when the typing would have paused.
    dr_shell::sync::set_holder_released_hook(cx, {
        let runtime = Arc::clone(&runtime);
        move |_| {
            runtime.notify_holder_released();
            runtime.flush_edits();
        }
    });
    follow_foreground(&runtime, cx);

    // Paper corner mark & hover card evaluator.
    dr_shell::sync::set_mark_hook(cx, build_mark_spec);

    // Settings › Account & SignOut dialog control hooks.
    dr_shell::sync::set_control_hook(
        cx,
        SyncControl {
            status: Rc::new(build_ui_status),
            sync_now: Rc::new(trigger_manual_retry),
            set_paused: Rc::new({
                let runtime = Arc::clone(&runtime);
                move |paused, cx| {
                    remember_paused(paused, cx);
                    runtime.set_user_paused(paused);
                }
            }),
            fetch_usage: Rc::new({
                let runtime = Arc::clone(&runtime);
                move |cx| {
                    let attached = cx
                        .try_global::<Supervisor>()
                        .is_some_and(|s| s.snapshot.attached);
                    if !attached {
                        return None;
                    }
                    let rt = Arc::clone(&runtime);
                    let bg = cx.background_executor().spawn(async move {
                        rt.fetch_usage()
                            .map(|u| SyncUsage {
                                used_bytes: u.used_bytes,
                                quota_bytes: u.quota_bytes,
                                hard_limit_bytes: u.hard_limit_bytes,
                            })
                            .map_err(|e| e.to_string())
                    });
                    Some(bg.boxed_local())
                }
            }),
        },
    );

    // The sync part of the diagnostic summary feedback attaches (M39).
    dr_shell::sync::set_diagnostics_hook(cx, diagnostics_snapshot);

    // Foreground receiver for `SyncRuntime` state transitions.
    cx.spawn(async move |cx| {
        use futures::StreamExt as _;
        while let Some(mut snap) = rx.next().await {
            while let Ok(newer) = rx.try_recv() {
                snap = newer;
            }
            cx.update(|cx| on_runtime_snapshot(snap, cx));
        }
    })
    .detach();

    // An asset the author adds that Hosted's quota turns away (dr-sync's
    // `quota_gate`, on the importing thread): told once, in the window in
    // front (2026-12-17 作者定, 0.1's `hostedQuota.exceeded`).
    let (refused_tx, mut refused_rx) = futures::channel::mpsc::unbounded::<(u64, u64)>();
    runtime.set_on_asset_refused(Some(Arc::new(move |used, quota| {
        let _ = refused_tx.unbounded_send((used, quota));
    })));
    cx.spawn(async move |cx| {
        use futures::StreamExt as _;
        while let Some((used, quota)) = refused_rx.next().await {
            cx.update(|cx| dr_shell::sync::show_quota_refusal(used, quota, cx));
        }
    })
    .detach();

    reconcile(cx);
}

/// Registers the final outbound sync drain after all `before_release` writers and
/// `dr_view_page`'s final snapshot checkpoint have settled, right before the shell
/// closes the outgoing `Library` or quits. Best-effort when offline so quitting or
/// switching libraries never hangs or aborts.
pub fn register_final_drain(cx: &mut App) {
    let Some(runtime) = cx
        .try_global::<Supervisor>()
        .map(|s| Arc::clone(&s.runtime))
    else {
        return;
    };
    dr_shell::release::after_drain(cx, move |cx| {
        let rt = Arc::clone(&runtime);
        let bg = cx.background_executor().spawn(async move {
            if let Err(err) = rt.drain_and_detach() {
                log::warn!("sync drain before library release finished best-effort: {err}");
            }
        });
        async move {
            bg.await;
            Ok(())
        }
        .boxed_local()
    });
}

/// Other devices' changes are listened for while the App is in front. Left for
/// another one, it uploads what is waiting and keeps still.
fn follow_foreground(runtime: &Arc<SyncRuntime>, cx: &mut App) {
    cx.observe_new::<dr_shell::Workspace>({
        let runtime = Arc::clone(runtime);
        move |_, window, cx| {
            let Some(window) = window else { return };
            let runtime = Arc::clone(&runtime);
            cx.observe_window_activation(window, move |_, window, cx| {
                // Another window of the App may be the one in front.
                runtime.set_foreground(window.is_window_active() || cx.active_window().is_some());
            })
            .detach();
        }
    })
    .detach();
    let runtime = Arc::clone(runtime);
    cx.on_window_closed(move |cx, _| runtime.set_foreground(cx.active_window().is_some()))
        .detach();
}

/// The phone's system says there is a network, or another one than before:
/// what waits for one is tried now. Nothing says so on the desktop.
pub fn network_is_back(cx: &App) {
    if let Some(sup) = cx.try_global::<Supervisor>() {
        sup.runtime.network_is_back();
    }
}

fn retry_action_callback() -> MarkActionCallback {
    Rc::new(|_window, cx| {
        trigger_manual_retry(cx);
    })
}

/// Device memory: the ids of the accounts whose sync the author paused here.
const PAUSED_KEY: &str = "sync.paused_accounts";

fn is_paused(account: &str, cx: &App) -> bool {
    settings::Settings::device_memory(cx, PAUSED_KEY)
        .as_ref()
        .and_then(|ids| ids.as_array())
        .is_some_and(|ids| ids.iter().any(|id| id == account))
}

/// Paused stays paused through a restart and a sign-out, until 继续 or
/// 立即同步 (SYN-026). Only on this device.
fn remember_paused(paused: bool, cx: &mut App) {
    let Some(account) = cx
        .try_global::<AccountUiService>()
        .and_then(|svc| Some(svc.state.user.as_ref()?.id.clone()))
    else {
        return;
    };
    if is_paused(&account, cx) == paused {
        return;
    }
    let mut ids = settings::Settings::device_memory(cx, PAUSED_KEY)
        .and_then(|ids| ids.as_array().cloned())
        .unwrap_or_default();
    ids.retain(|id| id != &account);
    if paused {
        ids.push(account.into());
    }
    let ids = (!ids.is_empty()).then(|| ids.into());
    settings::Settings::set_device_memory(cx, PAUSED_KEY, ids);
}

/// Triggers an immediate retry: re-runs supervisor activation if startup had
/// failed, refreshes an offline Hosted session, and wakes `SyncRuntime`.
pub fn trigger_manual_retry(cx: &mut App) {
    let Some(runtime) = cx
        .try_global::<Supervisor>()
        .map(|s| Arc::clone(&s.runtime))
    else {
        return;
    };
    remember_paused(false, cx);
    let had_init_failure = cx
        .try_global::<Supervisor>()
        .is_some_and(|s| s.snapshot.health.init_failed);
    if had_init_failure {
        cx.update_global::<Supervisor, _>(|sup, _| {
            sup.last_configured = None;
        });
        reconcile(cx);
    }
    if let Some(svc) = cx.try_global::<AccountUiService>()
        && matches!(svc.state.status, SessionStatus::Offline)
    {
        let inner = Arc::clone(&svc.inner);
        cx.spawn(async move |cx| {
            let next_state = cx
                .background_executor()
                .spawn(async move { inner.bootstrap() })
                .await;
            cx.update(|cx| apply_account_state(next_state, cx));
        })
        .detach();
    }
    runtime.trigger_retry();
}

fn build_mark_spec(
    book_id: Option<&str>,
    is_trailing_pane: bool,
    last_typing_ms: Option<u64>,
    now_ms: u64,
    cx: &App,
) -> Option<MarkSpec> {
    let sup = cx.try_global::<Supervisor>()?;
    let pres = evaluate_paper_sync_mark(
        &sup.snapshot.health,
        book_id,
        is_trailing_pane,
        last_typing_ms,
        now_ms,
    );
    let corner_state = pres.corner?;
    let visual = match pres.visual {
        SyncStatusVisual::Hidden => return None,
        SyncStatusVisual::BreathingCloud => MarkVisual::BreathingCloud,
        SyncStatusVisual::BlinkingCloud => MarkVisual::BlinkingCloud,
        SyncStatusVisual::LooseSandCloud => MarkVisual::LooseSandCloud,
        SyncStatusVisual::StillCloud => MarkVisual::StillCloud,
        SyncStatusVisual::DangerExclamation => MarkVisual::DangerExclamation,
    };

    let locale = Strings::get(cx).locale();
    let copy = sync_status_copy(corner_state, locale);

    let pending_total =
        sup.snapshot.pending_docs + sup.snapshot.pending_assets + sup.snapshot.pending_purges;
    let meta = if matches!(
        corner_state,
        SyncCornerState::Offline | SyncCornerState::Problem(SyncProblem::Failing)
    ) {
        sync_status_reading(
            corner_state,
            &sup.snapshot.health,
            book_id,
            pending_total,
            cx,
        )
    } else if corner_state == SyncCornerState::Paused {
        None
    } else if pending_total > 0 {
        Some(SharedString::from(format!(
            "↑ {} · seq {}",
            pending_total, sup.snapshot.cursor
        )))
    } else if matches!(corner_state, SyncCornerState::Problem(_)) {
        sup.snapshot
            .health
            .last_error
            .as_deref()
            .map(|e| SharedString::from(truncate_error(e, 72)))
    } else if matches!(corner_state, SyncCornerState::Syncing) {
        Some(SharedString::from(format!("seq {}", sup.snapshot.cursor)))
    } else {
        None
    };

    let progress = matches!(corner_state, SyncCornerState::Syncing).then(|| {
        if sup.cycle_start_pending > 0 {
            let done = sup.cycle_start_pending.saturating_sub(pending_total);
            (done as f32 / sup.cycle_start_pending as f32).clamp(0.08, 0.96)
        } else if pending_total > 0 {
            0.25
        } else {
            0.92
        }
    });

    let retry_cb = retry_action_callback();
    let actions = pres
        .actions
        .iter()
        .map(|act| match act {
            SyncStatusAction::Retry => {
                let cb = retry_cb.clone();
                MarkAction {
                    id: "retry",
                    icon: Icon::Rotate,
                    label: sync_action_label(*act, locale),
                    run: cb,
                }
            }
            SyncStatusAction::SignIn => MarkAction {
                id: "sign-in",
                icon: Icon::GateIn,
                label: sync_action_label(*act, locale),
                run: Rc::new(open_auth_dialog),
            },
            SyncStatusAction::OpenSettings => MarkAction {
                id: "open-settings",
                icon: Icon::DharmaWheel,
                label: sync_action_label(*act, locale),
                run: Rc::new(|window, cx| {
                    settings::open_section(Section::Account, window, cx);
                }),
            },
        })
        .collect();

    Some(MarkSpec {
        visual,
        faded_for_typing: pres.faded_for_typing,
        title: copy.title,
        detail: copy.detail,
        meta,
        progress,
        actions,
    })
}

/// The runtime's latest state as the diagnostic summary's sync part
/// (`dr_sync::diagnostics`). At startup, while a signed-in author's session
/// is still being checked, the runtime waits signed out on the account
/// library: the summary says `loading` then, not `local`.
fn diagnostics_snapshot(cx: &App) -> SyncSnapshot {
    let Some(sup) = cx.try_global::<Supervisor>() else {
        return SyncSnapshot::local();
    };
    let open_root = cx
        .try_global::<dr_shell::Services>()
        .and_then(|s| s.library.as_ref())
        .map(|w| w.library().paths().root.clone());
    let session_checking = cx.try_global::<AccountUiService>().is_some_and(|svc| {
        svc.state.status == SessionStatus::Checking
            && svc.state.is_account_library
            && open_root.as_ref() == Some(&svc.state.active_library_dir)
    });
    dr_sync::diagnostics_snapshot(
        &sup.snapshot,
        session_checking,
        dr_shell::sync::current_time_ms(),
    )
}

fn truncate_error(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn reconcile(cx: &mut App) {
    if !cx.has_global::<Supervisor>() || dr_shell::release::is_releasing(cx) {
        return;
    }

    let ws = cx
        .try_global::<dr_shell::Services>()
        .and_then(|s| s.library.clone());
    let ws_root = ws.as_ref().map(|w| w.library().paths().root.clone());
    if let Some(ws) = &ws {
        crate::rescued::watch(ws, cx);
    }

    if let Some(target_dir) = cx
        .try_global::<AccountUiService>()
        .map(|s| s.state.active_library_dir.clone())
        .filter(|p| !p.as_os_str().is_empty())
    {
        let changed =
            cx.global::<Supervisor>().last_account_target_dir.as_ref() != Some(&target_dir);
        if changed {
            let sup = cx.global_mut::<Supervisor>();
            sup.last_account_target_dir = Some(target_dir.clone());
            if ws_root.as_ref() != Some(&target_dir) {
                sup.pending_library_switch = Some((target_dir.clone(), 0));
            } else {
                sup.pending_library_switch = None;
                sup.switch_retry_task = None;
            }
        } else if ws_root.as_ref() == Some(&target_dir) {
            let sup = cx.global_mut::<Supervisor>();
            sup.pending_library_switch = None;
            sup.switch_retry_task = None;
        }
    }

    if let Some((pending_dir, attempts)) = cx.global::<Supervisor>().pending_library_switch.clone()
        && ws_root.as_ref() != Some(&pending_dir)
    {
        let still_active_in_registry = cx
            .try_global::<AccountUiService>()
            .and_then(|svc| {
                let data_dir = svc.inner.data_dir();
                LibraryRegistry::load_or_init(data_dir)
                    .ok()
                    .map(|r| r.active_library_dir(data_dir) == pending_dir)
            })
            .unwrap_or(false);
        if still_active_in_registry && attempts < 30 {
            schedule_library_switch_retry(pending_dir, attempts + 1, cx);
            return;
        }
        let sup = cx.global_mut::<Supervisor>();
        sup.pending_library_switch = None;
        sup.switch_retry_task = None;
    }

    let desired_mode = match cx.try_global::<AccountUiService>() {
        None => SyncSessionMode::LocalOnly,
        Some(svc) if !svc.state.hosted_configured => SyncSessionMode::LocalOnly,
        Some(svc) if svc.state.status == SessionStatus::Checking => {
            // Keep any open workspace wired to the status controller while
            // cold-start session bootstrap resolves in the background.
            if let Some(w) = &ws {
                let runtime = Arc::clone(&cx.global::<Supervisor>().runtime);
                let already_set = cx.global::<Supervisor>().last_configured.is_some();
                if !already_set {
                    let target = attach_workspace_target(w, &runtime);
                    runtime.configure_async(Some(target), SyncSessionMode::SignedOut);
                }
            }
            return;
        }
        Some(svc)
            if !svc.state.is_account_library || svc.state.status == SessionStatus::SignedOut =>
        {
            SyncSessionMode::SignedOut
        }
        Some(svc)
            if ws_root
                .as_ref()
                .is_none_or(|current_root| *current_root != svc.state.active_library_dir) =>
        {
            // Another local library (e.g. an M10 `reimport-v4-*` destination) is
            // currently open instead of the account library: keep Hosted Sync
            // paused in `SignedOut` mode on this workspace.
            if ws_root.is_none() {
                return;
            }
            SyncSessionMode::SignedOut
        }
        Some(svc) if svc.state.status == SessionStatus::NeedsReauth => {
            SyncSessionMode::NeedsReauth {
                library_root: svc.state.active_library_dir.clone(),
            }
        }
        Some(svc) => {
            let Some(current_root) = &ws_root else {
                return;
            };
            let base_url = svc
                .state
                .origin
                .as_ref()
                .map(|o| o.as_str().to_owned())
                .unwrap_or_default();
            let user_id = svc
                .state
                .user
                .as_ref()
                .map(|u| u.id.clone())
                .unwrap_or_default();
            match svc.inner.current_token() {
                Some(access_token) if !base_url.is_empty() && !user_id.is_empty() => {
                    SyncSessionMode::Connected {
                        base_url,
                        user_id,
                        access_token,
                        library_root: current_root.clone(),
                    }
                }
                _ => SyncSessionMode::OfflineAccount {
                    library_root: current_root.clone(),
                },
            }
        }
    };

    let key = (ws_root, desired_mode.clone());
    if cx.global::<Supervisor>().last_configured.as_ref() == Some(&key) {
        return;
    }

    let runtime = Arc::clone(&cx.global::<Supervisor>().runtime);
    let paused = match &desired_mode {
        SyncSessionMode::Connected { user_id, .. } => is_paused(user_id, cx),
        _ => false,
    };
    let target = ws.as_ref().map(|w| {
        let open = w.downgrade();
        attach_workspace_target(w, &runtime)
            .paused(paused)
            .housekeeping(move |library| look_after_samples(library, open.upgrade().as_ref()))
    });
    let local = matches!(
        desired_mode,
        SyncSessionMode::SignedOut | SyncSessionMode::LocalOnly
    );
    runtime.configure_async(target, desired_mode);
    cx.global_mut::<Supervisor>().last_configured = Some(key);
    // Without the library's own handles: what a deleted account left to do in it.
    drop(ws);
    if local {
        crate::take_over::begin(&runtime, cx);
    }
}

/// Retries an account-library `dr_shell::library::replace` when an earlier
/// cold-start or first-run sign-in switch raced a short-lived background
/// `Workspace` clone (such as `first_run::write_samples`).
fn schedule_library_switch_retry(target_dir: PathBuf, next_attempt: u8, cx: &mut App) {
    if cx.global::<Supervisor>().switch_retry_task.is_some() {
        return;
    }
    cx.global_mut::<Supervisor>().pending_library_switch = Some((target_dir.clone(), next_attempt));
    let task = cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(250))
            .await;
        cx.update(|cx| {
            if !cx.has_global::<Supervisor>() {
                return;
            }
            cx.global_mut::<Supervisor>().switch_retry_task = None;
            if dr_shell::release::is_releasing(cx) {
                return;
            }
            let current_root = cx
                .try_global::<dr_shell::Services>()
                .and_then(|s| s.library.as_ref())
                .map(|w| w.library().paths().root.clone());
            if current_root.as_ref() == Some(&target_dir) {
                cx.global_mut::<Supervisor>().pending_library_switch = None;
                reconcile(cx);
                return;
            }
            let still_wanted = cx
                .try_global::<AccountUiService>()
                .is_some_and(|s| s.state.active_library_dir == target_dir);
            if !still_wanted {
                cx.global_mut::<Supervisor>().pending_library_switch = None;
                reconcile(cx);
                return;
            }
            let open_dir = target_dir.clone();
            dr_shell::library::replace(
                cx,
                move |_old_root, options| {
                    dr_store::Library::open(&open_dir, options).map_err(|e| e.to_string())
                },
                move |res, cx| {
                    if res.is_ok() && cx.has_global::<Supervisor>() {
                        cx.global_mut::<Supervisor>().pending_library_switch = None;
                    }
                    reconcile(cx);
                },
            );
        });
    });
    cx.global_mut::<Supervisor>().switch_retry_task = Some(task);
}

fn build_ui_status(cx: &App) -> SyncUiStatus {
    let Some(sup) = cx.try_global::<Supervisor>() else {
        return SyncUiStatus::default();
    };
    let snap = &sup.snapshot;
    let h = &snap.health;
    SyncUiStatus {
        hosted_build: sup
            .last_configured
            .as_ref()
            .is_some_and(|(_, mode)| *mode != SyncSessionMode::LocalOnly),
        hosted_enabled: h.hosted_enabled,
        connected: snap.attached,
        paused: snap.user_paused || h.paused,
        syncing: h.library_busy,
        retrying: h.library_failed_cycles > 0
            && !h.offline
            && !h.reauth_required
            && !h.quota_exceeded,
        offline: h.offline,
        reauth_required: h.reauth_required,
        quota_blocked: h.quota_exceeded,
        init_failed: h.init_failed || h.stopped,
        pending_count: snap.pending_docs + snap.pending_assets + snap.pending_purges,
        completed_cycles: snap.completed_cycles,
        cursor: snap.cursor,
        last_sync_ok_ms: snap.last_sync_ok_ms,
        last_error: h.last_error.clone(),
        restore: snap.pull.map(|p| dr_shell::sync::RestoreProgress {
            done_bytes: p.done_bytes,
            total_bytes: p.total_bytes,
        }),
        first_read_open: snap.first_read_open,
        set_aside: snap.set_aside,
    }
}

fn on_runtime_snapshot(snap: SyncRuntimeSnapshot, cx: &mut App) {
    if !cx.has_global::<Supervisor>() {
        return;
    }

    let (prev_ok_ms, prev_busy, books_came) = {
        let sup = cx.global::<Supervisor>();
        (
            sup.snapshot.last_sync_ok_ms,
            sup.snapshot.health.library_busy,
            sup.snapshot.pull.is_some(),
        )
    };
    let cur_pending = snap.pending_docs + snap.pending_assets + snap.pending_purges;
    cx.update_global::<Supervisor, _>(|sup, _| {
        if snap.health.library_busy {
            if !prev_busy || cur_pending > sup.cycle_start_pending {
                sup.cycle_start_pending = cur_pending;
            }
        } else {
            sup.cycle_start_pending = 0;
        }
        sup.snapshot = snap.clone();
    });

    // Propagate a refused session (expired, or its account deleted elsewhere) or
    // offline recovery back into `AccountUiService`.
    if snap.health.reauth_required
        && cx
            .try_global::<AccountUiService>()
            .is_some_and(|svc| svc.state.status == SessionStatus::Connected)
    {
        session_refused(cx);
    } else if ((snap.last_sync_ok_ms != prev_ok_ms && snap.last_sync_ok_ms.is_some())
        // A first download can take long: its start says it as well.
        || (snap.pull.is_some() && !books_came))
        && let Some(svc) = cx.try_global::<AccountUiService>()
        && svc.state.status == SessionStatus::Offline
    {
        let inner = Arc::clone(&svc.inner);
        cx.spawn(async move |cx| {
            let refreshed = cx
                .background_executor()
                .spawn(async move { inner.bootstrap() })
                .await;
            cx.update(|cx| apply_account_state(refreshed, cx));
        })
        .detach();
    }

    if snap.attached && snap.last_sync_ok_ms.is_some() {
        settle_samples(cx);
    }

    refresh_sync_ui(cx);
}

/// The samples of an account's library, around every sync of it
/// ([`dr_samples::settle_account_samples`]).
fn look_after_samples(library: &dr_store::Library, open: Option<&dr_workspace::Workspace>) {
    match dr_samples::settle_account_samples(library, open) {
        Ok(settled) if settled == Default::default() => {}
        Ok(settled) => log::info!(
            "of the account's samples {} are synced from now on, {} came from elsewhere",
            settled.released.len(),
            settled.replaced.len()
        ),
        Err(error) => log::warn!("the samples kept here could not be looked at: {error}"),
    }
}

/// A cycle of the open library came through: a new account gets the built-in
/// samples, once.
fn settle_samples(cx: &mut App) {
    let open = cx
        .try_global::<dr_shell::Services>()
        .and_then(|s| s.library.as_ref())
        .map(|ws| ws.library().paths().root.clone());
    if open.is_some()
        && cx.has_global::<AccountUiService>()
        && cx.global::<Supervisor>().samples_settled != open
        && dr_view_account::seed_account_samples(cx)
    {
        cx.global_mut::<Supervisor>().samples_settled = open;
    }
}

fn refresh_sync_ui(cx: &mut App) {
    if !cx.has_global::<Supervisor>() {
        return;
    }
    let now_ms = dr_shell::sync::current_time_ms();
    let health = cx.global::<Supervisor>().snapshot.health.clone();
    // Each active problem's row is pinned at the top of the notification
    // center (lighting the bell's danger seal) until it resolves.
    reconcile_sync_problem_notifications(&health, now_ms, Some(retry_action_callback()), cx);

    schedule_threshold_wakeup(&health, now_ms, cx);
    dr_shell::sync::notify_status_changed(cx);
    cx.refresh_windows();
}

fn schedule_threshold_wakeup(health: &dr_sync::SyncHealthSnapshot, now_ms: u64, cx: &mut App) {
    let mut candidates = Vec::with_capacity(4);
    if let Some(busy_since) = health.library_busy_since_ms {
        let show_at = busy_since.saturating_add(SYNC_MARK_SHOW_AFTER_MS);
        if show_at > now_ms {
            candidates.push(show_at);
        }
    }
    if let Some(linger_until) = health.library_busy_until_ms
        && linger_until > now_ms
    {
        candidates.push(linger_until);
    }
    if let Some(failed_since) = health.library_failing_since_ms {
        let retry_at = failed_since.saturating_add(SYNC_RETRY_SHOW_AFTER_MS);
        if retry_at > now_ms {
            candidates.push(retry_at);
        }
        let failing_at = failed_since.saturating_add(SYNC_FAILING_FOR_MS);
        if failing_at > now_ms {
            candidates.push(failing_at);
        }
    }

    let next_task = candidates.into_iter().min().map(|deadline_ms| {
        let wait_ms = deadline_ms.saturating_sub(now_ms).saturating_add(20);
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(wait_ms))
                .await;
            cx.update(refresh_sync_ui);
        })
    });
    cx.global_mut::<Supervisor>().threshold_task = next_task;
}

#[cfg(test)]
mod samples_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    use dr_account::{HostedOrigin, LibraryRegistry};
    use dr_platform::Identity;
    use dr_shell::notifications::{Notifications, Source};
    use dr_shell::{Services, SettingsFile, ShellInfo};
    use dr_sync::FakeSyncServer;
    use dr_testkit::seed::{self, Preset};
    use dr_workspace::{Actor, Workspace};
    use gpui::TestAppContext;
    use serde_json::json;

    fn install_shell(ws: Workspace, cx: &mut App) {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-test",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(ws),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
    }

    #[gpui::test]
    fn local_only_supervisor_makes_zero_network_requests(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = FakeSyncServer::start("synthetic-local-only-token");
        let tmp = tempfile::tempdir().unwrap();
        let lib_dir = tmp.path().join("library");
        let ws = Workspace::open_dir(&lib_dir, "0.2.0-test").unwrap();
        seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED)
            .unwrap()
            .write_to(ws.library())
            .unwrap();

        let platform = Identity::current();
        let acct = AccountService::new(
            HostedConfig::local_only(),
            tmp.path(),
            platform.url_scheme,
            Arc::new(SecretStore::in_memory()),
        )
        .unwrap();

        cx.update(|cx| {
            install_shell(ws, cx);
            dr_view_account::init(AccountUiService::with_service(Arc::new(acct)), cx);
            init(platform, cx);
            register_final_drain(cx);
        });
        cx.run_until_parked();

        cx.update(|cx| {
            let ws = cx.global::<Services>().library.as_ref().unwrap();
            let status = ws.call(&Actor::User, "sync.status", json!({})).unwrap();
            assert_eq!(status["output"]["mode"], "local_only");
            assert!(dr_shell::sync::evaluate_mark(Some("b1"), false, None, 10_000, cx).is_none());
            assert!(!Notifications::has_pinned(cx));
            // The feedback summary says what it said before sync existed.
            assert_eq!(dr_shell::sync::diagnostics(cx), SyncSnapshot::local());
        });
        assert_eq!(server.sync_request_count(), 0);
    }

    #[gpui::test]
    fn the_feedback_summary_follows_the_runtime_from_checking_to_ready_to_reauth(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        let token = "synthetic-diagnostics-token-005".to_owned();
        let server = FakeSyncServer::start(&token);
        let origin = HostedOrigin::parse(server.base_url()).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(SecretStore::in_memory());
        SessionTokenStore::new(Arc::clone(&secrets))
            .write(&origin, &token)
            .unwrap();
        let platform = Identity::current();

        // An earlier launch signed in and settled the account library.
        let earlier = AccountService::new(
            HostedConfig::with_origin(origin.clone()),
            tmp.path(),
            platform.url_scheme,
            Arc::clone(&secrets),
        )
        .unwrap();
        let settled = earlier.bootstrap();
        assert_eq!(settled.status, SessionStatus::Connected);
        drop(earlier);
        let ws = Workspace::open_dir(&settled.active_library_dir, "0.2.0-test").unwrap();
        seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED)
            .unwrap()
            .write_to(ws.library())
            .unwrap();

        // This launch: the session is checked in the background.
        let acct = Arc::new(
            AccountService::new(
                HostedConfig::with_origin(origin),
                tmp.path(),
                platform.url_scheme,
                secrets,
            )
            .unwrap(),
        );
        assert_eq!(acct.state().status, SessionStatus::Checking);
        assert!(acct.state().is_account_library);

        cx.update(|cx| {
            install_shell(ws, cx);
            dr_view_account::init(AccountUiService::with_service(Arc::clone(&acct)), cx);
            init(platform, cx);
            register_final_drain(cx);
            assert_eq!(
                dr_shell::sync::diagnostics(cx),
                SyncSnapshot {
                    authority_status: "loading".into(),
                    provider_mode: "hosted".into(),
                    ..SyncSnapshot::local()
                },
                "not local while the session is being checked"
            );
        });

        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            cx.run_until_parked();
            let synced = cx.update(|cx| {
                let snap = &cx.global::<Supervisor>().snapshot;
                snap.completed_cycles >= 1 && snap.pending_docs == 0 && snap.pending_assets == 0
            });
            if synced {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for the first cycle"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
        cx.update(|cx| {
            let sync = dr_shell::sync::diagnostics(cx);
            assert_eq!(sync.authority_status, "cloud-ready");
            assert_eq!(sync.provider_mode, "hosted");
            assert!(sync.runtime_mounted);
            assert_eq!((sync.online, sync.suspended), (Some(true), Some(false)));
            assert_eq!(sync.pending.failed, 0);
            assert!(sync.error_codes.is_empty(), "{:?}", sync.error_codes);
        });

        // The server stops accepting the session: the next cycle is refused.
        server.set_expected_token("synthetic-diagnostics-other-token");
        cx.update(trigger_manual_retry);
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            cx.run_until_parked();
            let (sync, mode) = cx.update(|cx| {
                (
                    dr_shell::sync::diagnostics(cx),
                    cx.global::<Supervisor>().snapshot.mode.clone(),
                )
            });
            if !sync.error_codes.is_empty() {
                assert_eq!(sync.authority_status, "cloud-attention");
                assert_eq!(sync.provider_mode, "hosted");
                assert_eq!(sync.error_codes, ["sync.reauth-required"]);
            }
            // The account asks for a new sign-in and sync stops.
            if mode == "needs_reauth" {
                assert!(!sync.runtime_mounted);
                assert_eq!((sync.online, sync.suspended), (None, None));
                assert_eq!(sync.error_codes, ["sync.reauth-required"]);
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for the refused session to show"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Opened without a net: the account is asked about again as soon as the
    /// books come down, not when the last of them is here.
    #[gpui::test]
    fn books_coming_down_ask_about_the_account_again(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let token = "synthetic-opened-offline-token";
        let server = FakeSyncServer::start(token);
        let origin = HostedOrigin::parse(server.base_url()).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(SecretStore::in_memory());
        SessionTokenStore::new(Arc::clone(&secrets))
            .write(&origin, token)
            .unwrap();
        let platform = Identity::current();
        let acct = Arc::new(
            AccountService::new(
                HostedConfig::with_origin(origin),
                tmp.path(),
                platform.url_scheme,
                secrets,
            )
            .unwrap(),
        );
        server.set_offline(true);
        assert_eq!(acct.bootstrap().status, SessionStatus::Offline);
        server.set_offline(false);

        // No library is open: nothing but what is told here reaches it.
        cx.update(|cx| {
            dr_shell::init(
                ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "0.2.0-test",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(platform, cx);
            cx.set_global(AccountUiService::with_service(acct));
        });
        let told = |pull: Option<dr_sync::PullProgress>, cx: &mut TestAppContext| {
            cx.update(|cx| {
                let snap = SyncRuntimeSnapshot {
                    pull,
                    ..cx.global::<Supervisor>().snapshot.clone()
                };
                on_runtime_snapshot(snap, cx);
            });
            cx.run_until_parked();
            cx.update(|cx| cx.global::<AccountUiService>().state.status)
        };
        assert_eq!(told(None, cx), SessionStatus::Offline);
        let coming = dr_sync::PullProgress {
            total_records: 2,
            total_bytes: 2048,
            ..Default::default()
        };
        assert_eq!(told(Some(coming), cx), SessionStatus::Connected);
    }

    #[gpui::test]
    fn supervisor_auto_syncs_pins_severe_notices_and_drains_on_release(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let token = "synthetic-supervisor-token-001".to_owned();
        let server = FakeSyncServer::start(&token);
        let origin = HostedOrigin::parse(server.base_url()).unwrap();
        let config = HostedConfig::with_origin(origin.clone());

        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(SecretStore::in_memory());
        SessionTokenStore::new(Arc::clone(&secrets))
            .write(&origin, &token)
            .unwrap();

        // Pre-settle the isolated account library for `u_sup_test`.
        let platform = Identity::current();
        let acct = Arc::new(
            AccountService::new(config, tmp.path(), platform.url_scheme, secrets).unwrap(),
        );
        let settled = acct.bootstrap();
        assert_eq!(settled.status, SessionStatus::Connected);
        assert!(settled.is_account_library);

        let ws_a = Workspace::open_dir(&settled.active_library_dir, "0.2.0-test").unwrap();
        seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED)
            .unwrap()
            .write_to(ws_a.library())
            .unwrap();

        cx.update(|cx| {
            install_shell(ws_a, cx);
            dr_view_account::init(AccountUiService::with_service(Arc::clone(&acct)), cx);
            init(platform, cx);
            register_final_drain(cx);
        });

        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            cx.run_until_parked();
            let synced = cx.update(|cx| {
                cx.global::<Supervisor>().snapshot.completed_cycles >= 1
                    && cx.global::<Supervisor>().snapshot.pending_docs == 0
            });
            if synced {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for initial supervisor sync"
            );
            std::thread::sleep(Duration::from_millis(25));
        }

        // Verify mark visuals (syncing typing fade, trailing pane suppression, severe notice pinning).
        cx.update(|cx| {
            let mut snap = cx.global::<Supervisor>().snapshot.clone();
            snap.health.hosted_enabled = true;
            snap.health.library_busy = true;
            snap.health.library_busy_since_ms = Some(1_000);
            on_runtime_snapshot(snap.clone(), cx);

            // Leading pane after 3.5s shows breathing cloud; trailing pane stays hidden; typing fades it.
            let m_lead = dr_shell::sync::evaluate_mark(Some("b1"), false, None, 4_500, cx)
                .expect("leading syncing mark");
            assert_eq!(m_lead.visual, MarkVisual::BreathingCloud);
            assert!(!m_lead.faded_for_typing);
            assert!(dr_shell::sync::evaluate_mark(Some("b1"), true, None, 4_500, cx).is_none());
            let m_typing = dr_shell::sync::evaluate_mark(Some("b1"), false, Some(4_000), 4_500, cx)
                .expect("typing syncing mark");
            assert!(m_typing.faded_for_typing);

            // Quota problem displays DangerExclamation and pins a Source::Sync row.
            snap.health.library_busy = false;
            snap.health.library_busy_since_ms = None;
            snap.health.quota_exceeded = true;
            on_runtime_snapshot(snap.clone(), cx);
            let m_quota = dr_shell::sync::evaluate_mark(Some("b1"), false, None, 5_000, cx)
                .expect("quota problem mark");
            assert_eq!(m_quota.visual, MarkVisual::DangerExclamation);
            assert!(Notifications::has_pinned(cx));

            // Recovery clears the pinned notice; an ordinary 「同步已恢复」
            // takes its place (2026-12-17 作者定, as 0.1).
            snap.health.quota_exceeded = false;
            on_runtime_snapshot(snap.clone(), cx);
            assert!(!Notifications::has_pinned(cx));
            let sync_rows: Vec<bool> = Notifications::items(cx)
                .iter()
                .filter(|n| n.source == Source::Sync)
                .map(|n| n.pinned)
                .collect();
            assert_eq!(sync_rows, vec![false], "one ordinary row, 「同步已恢复」");

            // Paused by the author: a cloud that stands still, through typing
            // too, and a card that says so and nothing else.
            snap.health.paused = true;
            snap.pending_docs = 2;
            on_runtime_snapshot(snap.clone(), cx);
            let m_paused = dr_shell::sync::evaluate_mark(Some("b1"), false, Some(5_400), 5_500, cx)
                .expect("paused mark");
            assert_eq!(m_paused.visual, MarkVisual::StillCloud);
            assert!(!m_paused.faded_for_typing);
            let said = sync_status_copy(SyncCornerState::Paused, Strings::get(cx).locale());
            assert_eq!(m_paused.title, said.title);
            assert!(m_paused.detail.is_empty() && m_paused.meta.is_none());
            assert!(m_paused.progress.is_none() && m_paused.actions.is_empty());
            assert!(dr_shell::sync::evaluate_mark(Some("b1"), true, None, 5_500, cx).is_none());
            snap.health.paused = false;

            // Offline with changes waiting: the card says how many; failing,
            // the failure's code and how many cycles in a row.
            snap.health.offline = true;
            snap.pending_docs = 2;
            snap.pending_assets = 1;
            on_runtime_snapshot(snap.clone(), cx);
            let m_offline = dr_shell::sync::evaluate_mark(Some("b1"), false, None, 6_000, cx)
                .expect("offline mark");
            let offline_reading =
                sync_status_reading(SyncCornerState::Offline, &snap.health, Some("b1"), 3, cx);
            assert!(offline_reading.is_some());
            assert_eq!(m_offline.meta, offline_reading);

            snap.health.offline = false;
            snap.pending_docs = 0;
            snap.pending_assets = 0;
            snap.health.library_failed_cycles = 4;
            snap.health.library_failing_since_ms = Some(1_000);
            snap.health.last_error = Some("upstream answered 502".into());
            snap.health.last_error_code = Some("SERVER_ERROR".into());
            on_runtime_snapshot(snap.clone(), cx);
            let m_failing = dr_shell::sync::evaluate_mark(Some("b1"), false, None, 7_000, cx)
                .expect("failing mark");
            assert_eq!(m_failing.visual, MarkVisual::DangerExclamation);
            let failing_reading = sync_status_reading(
                SyncCornerState::Problem(SyncProblem::Failing),
                &snap.health,
                Some("b1"),
                0,
                cx,
            );
            assert!(failing_reading.is_some());
            assert_eq!(m_failing.meta, failing_reading);
        });

        // Write a new book right before switching back to the local library via `dr_shell::library::replace`
        // and verify `register_final_drain` uploads it and releases the handle cleanly.
        let created_book_id = cx.update(|cx| {
            let ws = cx.global::<Services>().library.as_ref().unwrap();
            let created = ws
                .call(
                    &Actor::User,
                    "project.create",
                    json!({ "name": "切库前排空验证" }),
                )
                .unwrap();
            created["output"]["id"].as_str().unwrap().to_owned()
        });

        let local_root = LibraryRegistry::load_or_init(tmp.path())
            .unwrap()
            .local_library_dir(tmp.path());
        let (done_tx, mut done_rx) = futures::channel::oneshot::channel();
        cx.update(|cx| {
            dr_shell::library::replace(
                cx,
                move |_, options| {
                    dr_store::Library::open(&local_root, options).map_err(|e| e.to_string())
                },
                move |res, _| {
                    let _ = done_tx.send(res);
                },
            );
        });

        let swap_deadline = Instant::now() + Duration::from_secs(15);
        let swap_res = loop {
            cx.run_until_parked();
            if let Ok(Some(res)) = done_rx.try_recv() {
                break res;
            }
            assert!(
                Instant::now() < swap_deadline,
                "timed out waiting for library::replace"
            );
            std::thread::sleep(Duration::from_millis(25));
        };
        assert_eq!(swap_res, Ok(()));

        // Verify a second peer receives `created_book_id` from `FakeSyncServer`!
        let peer_dir = tempfile::tempdir().unwrap();
        let ws_peer = Workspace::open_dir(peer_dir.path(), "0.2.0-test").unwrap();
        let mut peer_engine =
            dr_sync::SyncEngine::new(server.base_url(), ws_peer.library()).unwrap();
        peer_engine.sync_once(ws_peer.library(), &token).unwrap();
        let shelf = ws_peer.call(&Actor::User, "book.shelf", json!({})).unwrap();
        let ids: Vec<&str> = shelf["output"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|b| b["id"].as_str())
            .collect();
        assert!(
            ids.contains(&created_book_id.as_str()),
            "expected peer shelf {ids:?} to contain drained book {created_book_id}"
        );
    }

    #[gpui::test]
    fn an_app_left_for_another_uploads_at_once_and_stops_listening(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let token = "synthetic-foreground-token-006".to_owned();
        let server = FakeSyncServer::start(&token);
        let origin = HostedOrigin::parse(server.base_url()).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(SecretStore::in_memory());
        SessionTokenStore::new(Arc::clone(&secrets))
            .write(&origin, &token)
            .unwrap();
        let platform = Identity::current();
        let acct = Arc::new(
            AccountService::new(
                HostedConfig::with_origin(origin),
                tmp.path(),
                platform.url_scheme,
                secrets,
            )
            .unwrap(),
        );
        let settled = acct.bootstrap();
        let ws = Workspace::open_dir(&settled.active_library_dir, "0.2.0-test").unwrap();
        cx.update(|cx| {
            install_shell(ws.clone(), cx);
            dr_view_account::init(AccountUiService::with_service(acct), cx);
            init(platform, cx);
            register_final_drain(cx);
        });
        let (_shell, cx) = cx.add_window_view(dr_shell::Workspace::new);
        let until = |cx: &mut gpui::VisualTestContext, what: &str, done: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !done() {
                assert!(
                    start.elapsed() < Duration::from_secs(15),
                    "waiting for {what}"
                );
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(5));
            }
            start.elapsed()
        };
        cx.update(|window, _| window.activate_window());
        until(cx, "the listener", &|| server.waiting() == 1);

        ws.call(
            &Actor::User,
            "project.create",
            json!({ "name": "切走以前" }),
        )
        .unwrap();
        let before = server.stored_object_count();
        cx.deactivate_window();
        let took = until(cx, "the upload", &|| server.stored_object_count() > before);
        assert!(
            took < Duration::from_secs(3),
            "sooner than the pause: {took:?}"
        );
        until(cx, "the end of listening", &|| server.waiting() == 0);

        cx.update(|window, _| window.activate_window());
        until(cx, "the listener again", &|| server.waiting() == 1);
        drop(ws);
    }

    /// SYN-026: a pause is this device's memory of the account, so the next
    /// start is paused too; 继续 and 立即同步 end it.
    #[gpui::test]
    fn a_pause_outlives_the_app(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let token = "synthetic-paused-token-007".to_owned();
        let server = FakeSyncServer::start(&token);
        let origin = HostedOrigin::parse(server.base_url()).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(SecretStore::in_memory());
        SessionTokenStore::new(Arc::clone(&secrets))
            .write(&origin, &token)
            .unwrap();
        let platform = Identity::current();
        let acct = Arc::new(
            AccountService::new(
                HostedConfig::with_origin(origin),
                tmp.path(),
                platform.url_scheme,
                secrets,
            )
            .unwrap(),
        );
        let settled = acct.bootstrap();
        let account = settled.user.as_ref().unwrap().id.clone();
        let ws = Workspace::open_dir(&settled.active_library_dir, "0.2.0-test").unwrap();
        cx.update(|cx| {
            install_shell(ws.clone(), cx);
            settings::Settings::set_device_memory(cx, PAUSED_KEY, Some(json!([account.clone()])));
            dr_view_account::init(AccountUiService::with_service(acct), cx);
            init(platform, cx);
            register_final_drain(cx);
        });
        let until = |cx: &mut TestAppContext, what: &str, done: &dyn Fn(&App) -> bool| {
            let start = Instant::now();
            while !cx.read(|cx| done(cx)) {
                assert!(
                    start.elapsed() < Duration::from_secs(15),
                    "waiting for {what}"
                );
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let status = |cx: &App| dr_shell::sync::status(cx);
        until(cx, "the paused sync", &|cx| status(cx).connected);
        assert!(cx.read(|cx| status(cx).paused));
        ws.call(&Actor::User, "project.create", json!({ "name": "暂停时" }))
            .unwrap();
        until(cx, "what is waiting", &|cx| status(cx).pending_count > 0);
        assert_eq!(server.stored_object_count(), 0);

        cx.update(|cx| dr_shell::sync::set_paused(false, cx));
        assert!(!cx.read(|cx| is_paused(&account, cx)));
        until(cx, "the upload", &|_| server.stored_object_count() > 0);

        cx.update(|cx| dr_shell::sync::set_paused(true, cx));
        assert!(cx.read(|cx| is_paused(&account, cx)));
        until(cx, "the pause", &|cx| status(cx).paused);
        cx.update(dr_shell::sync::sync_now);
        assert!(!cx.read(|cx| is_paused(&account, cx)));
        until(cx, "syncing again", &|cx| !status(cx).paused);
        drop(ws);
    }

    #[gpui::test]
    fn cold_start_account_switch_retries_past_transient_workspace_clone(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let token = "synthetic-cold-retry-token-002".to_owned();
        let server = FakeSyncServer::start(&token);
        let origin = HostedOrigin::parse(server.base_url()).unwrap();
        let config = HostedConfig::with_origin(origin.clone());

        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(SecretStore::in_memory());
        SessionTokenStore::new(Arc::clone(&secrets))
            .write(&origin, &token)
            .unwrap();

        // Startup opens `<tmp>/library` before `bootstrap()` resolves the user id,
        // and holds a short-lived `Workspace` clone (simulating `first_run::write_samples`).
        let local_dir = tmp.path().join("library");
        let ws_local = Workspace::open_dir(&local_dir, "0.2.0-test").unwrap();
        let transient_clone = ws_local.clone();

        let platform = Identity::current();
        let acct = Arc::new(
            AccountService::new(config, tmp.path(), platform.url_scheme, secrets).unwrap(),
        );
        assert_eq!(acct.state().status, SessionStatus::Checking);
        assert!(!acct.state().is_account_library);

        cx.update(|cx| {
            install_shell(ws_local, cx);
            dr_view_account::init(AccountUiService::with_service(Arc::clone(&acct)), cx);
            init(platform, cx);
            register_final_drain(cx);
        });

        // Let initial `bootstrap()` fire while `transient_clone` is still alive, then release it.
        cx.run_until_parked();
        drop(transient_clone);

        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.executor().advance_clock(Duration::from_millis(300));
            cx.run_until_parked();
            let switched_and_connected = cx.update(|cx| {
                let Some(ws) = cx.global::<Services>().library.as_ref() else {
                    return false;
                };
                let wanted = cx
                    .global::<AccountUiService>()
                    .state
                    .active_library_dir
                    .clone();
                ws.library().paths().root == wanted
                    && cx.global::<Supervisor>().snapshot.mode == "connected"
            });
            if switched_and_connected {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for supervisor retry to switch to account library"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    #[gpui::test]
    fn settings_sign_out_drains_pending_uploads_before_token_revocation_and_returns_to_local(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        let token = "synthetic-settings-signout-token-003".to_owned();
        let server = FakeSyncServer::start(&token);
        server.set_revoke_token_on_sign_out(true);
        let origin = HostedOrigin::parse(server.base_url()).unwrap();
        let config = HostedConfig::with_origin(origin.clone());

        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(SecretStore::in_memory());
        SessionTokenStore::new(Arc::clone(&secrets))
            .write(&origin, &token)
            .unwrap();

        let platform = Identity::current();
        let acct = Arc::new(
            AccountService::new(config, tmp.path(), platform.url_scheme, secrets).unwrap(),
        );
        let settled = acct.bootstrap();
        assert_eq!(settled.status, SessionStatus::Connected);
        assert!(settled.is_account_library);

        let ws_acct = Workspace::open_dir(&settled.active_library_dir, "0.2.0-test").unwrap();
        seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED)
            .unwrap()
            .write_to(ws_acct.library())
            .unwrap();

        cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            install_shell(ws_acct, cx);
            dr_view_account::init(AccountUiService::with_service(Arc::clone(&acct)), cx);
            init(platform, cx);
            register_final_drain(cx);
        });

        let init_deadline = Instant::now() + Duration::from_secs(15);
        loop {
            cx.run_until_parked();
            let ready = cx.update(|cx| {
                cx.global::<Supervisor>().snapshot.completed_cycles >= 1
                    && cx.global::<Supervisor>().snapshot.pending_docs == 0
            });
            if ready {
                break;
            }
            assert!(
                Instant::now() < init_deadline,
                "timed out waiting for initial sync cycle before sign-out"
            );
            std::thread::sleep(Duration::from_millis(25));
        }

        let window = cx.add_window(dr_view_account::AccountSettingsView::new);
        let mut vcx = gpui::VisualTestContext::from_window(*window, cx);
        vcx.run_until_parked();

        // Create a new book right before clicking "Sign out" in Settings › Account.
        // Because `server.set_revoke_token_on_sign_out(true)` invalidates `token` as
        // soon as `POST /api/auth/sign-out` runs, this book can ONLY reach the server
        // if `dr_view_account` awaits `dr_shell::sync::run_before_sign_out`
        // BEFORE revoking the token!
        let created_book_id = vcx.update(|_window, cx| {
            let ws = cx.global::<Services>().library.as_ref().unwrap();
            let created = ws
                .call(
                    &Actor::User,
                    "project.create",
                    json!({ "name": "设置页退出前排空验证" }),
                )
                .unwrap();
            created["output"]["id"].as_str().unwrap().to_owned()
        });

        let signout_bounds = vcx
            .debug_bounds("settings-account-signout")
            .expect("Settings › Account sign-out button must render");
        vcx.simulate_click(signout_bounds.center(), gpui::Modifiers::none());

        let local_root = LibraryRegistry::load_or_init(tmp.path())
            .unwrap()
            .local_library_dir(tmp.path());
        let out_deadline = Instant::now() + Duration::from_secs(15);
        loop {
            vcx.run_until_parked();
            let signed_out_and_switched = vcx.update(|_window, cx| {
                let st = cx.global::<AccountUiService>();
                let lib_matches_local = cx
                    .global::<Services>()
                    .library
                    .as_ref()
                    .is_some_and(|ws| ws.library().paths().root == local_root);
                !st.signing_out
                    && st.state.status == SessionStatus::SignedOut
                    && !st.state.is_account_library
                    && lib_matches_local
                    && cx.global::<Supervisor>().snapshot.mode == "signed_out"
            });
            if signed_out_and_switched {
                break;
            }
            assert!(
                Instant::now() < out_deadline,
                "timed out waiting for Settings › Account sign-out + switch back to local library"
            );
            std::thread::sleep(Duration::from_millis(25));
        }

        assert!(
            server.is_token_revoked(&token),
            "POST /api/auth/sign-out must have revoked the session token"
        );

        // Rotate to a second device's fresh token and verify the book created right
        // before Settings › Account sign-out was uploaded prior to token revocation.
        let peer_token = "synthetic-peer-verify-token-004";
        server.set_expected_token(peer_token);
        let peer_dir = tempfile::tempdir().unwrap();
        let ws_peer = Workspace::open_dir(peer_dir.path(), "0.2.0-test").unwrap();
        let mut peer_engine =
            dr_sync::SyncEngine::new(server.base_url(), ws_peer.library()).unwrap();
        peer_engine
            .sync_once(ws_peer.library(), peer_token)
            .unwrap();
        let shelf = ws_peer.call(&Actor::User, "book.shelf", json!({})).unwrap();
        let ids: Vec<&str> = shelf["output"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|b| b["id"].as_str())
            .collect();
        assert!(
            ids.contains(&created_book_id.as_str()),
            "expected peer shelf {ids:?} to contain book {created_book_id} drained before sign-out"
        );
    }
}
