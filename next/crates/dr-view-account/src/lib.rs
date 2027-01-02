//! Hosted account sign-in, first-run welcome step, profile editor, password change,
//! and per-account library switching (M35, `dr-view-account`).

pub mod consent;
pub mod deletion;
pub mod dialog;
pub mod left_over;
pub mod notices;
pub mod settings_view;
pub mod shares;
pub mod sync_mark;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dr_account::{
    AccountError, AccountService, AccountState, HostedConfig, OAuthProvider, PreferenceLedger,
    SessionStatus, decode_avatar_rgba,
};
use dr_i18n::keys;
use dr_platform::{Identity, SecretStore, web_sign_in};
use dr_shell::{
    Services, Settings,
    account::{AccountMenuAction, AccountViewInfo},
    settings::registry::{self, Section},
    strings::tf,
    t,
};
use dr_ui::{
    Theme,
    assets::Brand,
    components::{Button, Dialog},
    fonts::{Role, weight},
    style::DrStyled,
    tokens::space,
};
use dr_view_sea::first_run::{self, Done, Step};
use futures::channel::oneshot;
use gpui::{
    AnyElement, App, AppContext as _, BorrowAppContext as _, Context, Entity, Global,
    InteractiveElement as _, IntoElement, ParentElement, Render, RenderImage, SharedString, Styled,
    Window, div, px,
};
use image::{Frame, RgbaImage};
use smallvec::SmallVec;

pub use consent::consent_line;
pub use deletion::{DeletionDialog, DeletionStep, open_deletion, session_refused};
pub use dialog::{AuthDialog, AuthMode};
pub use settings_view::AccountSettingsView;
pub use sync_mark::{
    PAPER_SYNC_CORNER_INSET, PinnedSyncNotices, SyncStatusCopy, paper_sync_mark_for,
    reconcile_sync_problem_notifications, render_paper_sync_mark, sync_action_label,
    sync_status_copy, sync_status_reading,
};

/// Device-memory key remembering that the first-run account choice has been answered.
pub const FIRST_RUN_ACCOUNT_SEEN_KEY: &str = "account.first_run_seen";

/// Debounce delay before pushing local preference edits to Hosted.
pub const PREFERENCE_SYNC_DEBOUNCE: Duration = Duration::from_secs(1);

/// Periodic background preference pull interval while connected (matches 0.1's 5m poll).
pub const PREFERENCE_PULL_INTERVAL: Duration = Duration::from_secs(300);
/// A window coming to the front pulls again only this long after the last
/// round (0.1's).
pub const PREFERENCE_FOCUS_INTERVAL: Duration = Duration::from_secs(30);

const PREFERENCE_RETRY_BACKOFFS: [Duration; 4] = [
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(45),
    Duration::from_secs(120),
];

/// Global state for `dr-view-account`.
pub struct Service {
    pub inner: Arc<AccountService>,
    pub state: AccountState,
    pub avatar_cache: Option<(String, Arc<RenderImage>)>,
    pub signing_out: bool,
    /// What the account bar and Settings › Account showed when they began
    /// waiting for a library swap (one started, one deferred behind a
    /// release under way, or one that failed): `Some` only while they wait.
    /// Otherwise they show `state` ([`shown_account_state`]).
    held: Option<(AccountState, Option<Arc<RenderImage>>)>,
    // A first-run write owns the local workspace until both samples settle.
    sample_writer: Option<gpui::Task<()>>,
    preference_sync_task: Option<gpui::Task<()>>,
    preference_pull_task: Option<gpui::Task<()>>,
    preference_retry_task: Option<gpui::Task<()>>,
    preference_retry_failures: u32,
    /// When the last preference round began.
    preference_last_run: Option<std::time::Instant>,
    /// Hosted sync was paused when last looked at.
    preference_paused: bool,
    /// How many times [`schedule_preference_sync`] queued a round.
    preference_sync_scheduled_count: usize,
    /// A sync round is writing what the server answered into the settings:
    /// that is not the author changing a setting, and schedules nothing.
    applying_remote_preferences: bool,
    /// Recording per-key offline edit timestamps into device memory.
    recording_preference_timestamps: bool,
    /// The account-scoped settings as they were when last looked at, to tell
    /// a change to one of them from a change to a device-only setting.
    last_observed_synced: BTreeMap<String, Option<serde_json::Value>>,
    /// Why the last browser sign-in came back without a session (the
    /// callback deep link), for the sign-in dialog waiting on it to say.
    oauth_error: Option<AccountError>,
}

impl Global for Service {}

impl Service {
    /// Construct the account service for this build (`HostedConfig::for_build` + `SecretStore::for_identity`).
    pub fn for_build(identity: &Identity, data_dir: Option<&Path>) -> Self {
        let config = HostedConfig::for_build(identity);
        let dir = data_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(std::env::temp_dir);
        let secrets = Arc::new(SecretStore::for_identity(identity));
        let inner = Arc::new(
            AccountService::new(config, dir, identity.url_scheme, secrets).unwrap_or_else(|err| {
                log::warn!("the account service did not start, this run is local only: {err}");
                AccountService::new(
                    HostedConfig::local_only(),
                    std::env::temp_dir(),
                    identity.url_scheme,
                    Arc::new(SecretStore::in_memory()),
                )
                .expect("fallback local-only AccountService")
            }),
        );
        Self::with_service(inner)
    }

    /// Construct from an existing [`AccountService`] (used by tests with `FakeAuthServer`).
    #[must_use]
    pub fn with_service(inner: Arc<AccountService>) -> Self {
        let state = inner.state();
        let avatar_cache = state
            .user
            .as_ref()
            .and_then(|u| u.image.as_deref())
            .and_then(|url| build_avatar_render_image(url).map(|img| (url.to_owned(), img)));
        Self {
            inner,
            held: None,
            state,
            avatar_cache,
            signing_out: false,
            sample_writer: None,
            preference_sync_task: None,
            preference_pull_task: None,
            preference_retry_task: None,
            preference_retry_failures: 0,
            preference_last_run: None,
            preference_paused: false,
            preference_sync_scheduled_count: 0,
            applying_remote_preferences: false,
            recording_preference_timestamps: false,
            last_observed_synced: BTreeMap::new(),
            oauth_error: None,
        }
    }

    /// Takes why the last browser sign-in failed, if it did.
    pub(crate) fn take_oauth_error(&mut self) -> Option<AccountError> {
        self.oauth_error.take()
    }

    /// Number of times [`schedule_preference_sync`] has queued a debounced sync
    /// round while connected.
    #[must_use]
    pub fn preference_sync_scheduled_count(&self) -> usize {
        self.preference_sync_scheduled_count
    }

    /// What the account bar shows now: what it held while waiting for a
    /// library swap, otherwise `state`.
    fn shown(&self) -> (AccountState, Option<Arc<RenderImage>>) {
        self.held.clone().unwrap_or_else(|| {
            (
                self.state.clone(),
                self.avatar_cache.as_ref().map(|(_, img)| img.clone()),
            )
        })
    }
}

/// The account the account bar and Settings › Account show, its avatar, and
/// whether a sign-out is under way. It is [`Service::state`], except while
/// the library is being switched, or after switching failed: then it stays
/// what it was when that began, the account whose library is open.
#[must_use]
pub fn shown_account_state(cx: &App) -> (AccountState, Option<Arc<RenderImage>>, bool) {
    match cx.try_global::<Service>() {
        Some(svc) => {
            let (state, avatar) = svc.shown();
            (state, avatar, svc.signing_out)
        }
        None => (
            AccountState {
                hosted_configured: false,
                origin: None,
                status: SessionStatus::SignedOut,
                user: None,
                providers: dr_account::AuthProviders::default(),
                active_library_dir: PathBuf::new(),
                is_account_library: false,
            },
            None,
            false,
        ),
    }
}

/// After a library release finished (a swap of ours, the sync supervisor's
/// retry of one, a restore): once the open library is the one `state` names,
/// the account bar stops waiting and shows `state`. Starts no preference
/// sync.
fn reconcile_shown_account(cx: &mut App) {
    if !cx.has_global::<Service>() {
        return;
    }
    let open_root = cx
        .try_global::<Services>()
        .and_then(|s| s.library.as_ref())
        .map(|ws| ws.library().paths().root.clone());
    let svc = cx.global::<Service>();
    if open_root.as_ref() != Some(&svc.state.active_library_dir) || svc.held.is_none() {
        return;
    }
    cx.update_global::<Service, _>(|svc, _| svc.held = None);
    cx.refresh_windows();
}

/// After a 0.1 import pointed the signed-in account at its new library and
/// that library is open (`dr-view-import`): the account state names it, so
/// the sync supervisor, which syncs only the account's own library, connects
/// to it. Starts no preference sync and no library swap.
pub fn follow_library_registry(cx: &mut App) {
    if !cx.has_global::<Service>() {
        return;
    }
    let state = cx.global::<Service>().inner.reload_active_library();
    cx.update_global::<Service, _>(|svc, _| {
        svc.state.active_library_dir = state.active_library_dir;
        svc.state.is_account_library = state.is_account_library;
    });
    reconcile_shown_account(cx);
    cx.refresh_windows();
}

fn build_avatar_render_image(data_url: &str) -> Option<Arc<RenderImage>> {
    let (w, h, rgba) = decode_avatar_rgba(data_url).ok()?;
    let mut bgra = RgbaImage::new(w, h);
    let (pixels, _) = rgba.as_chunks::<4>();
    for (dst, src) in bgra.pixels_mut().zip(pixels) {
        dst.0 = [src[2], src[1], src[0], src[3]];
    }
    Some(Arc::new(RenderImage::new(SmallVec::from_elem(
        Frame::new(bgra),
        1,
    ))))
}

/// Installs `dr-view-account`:
/// - Registers the first-run welcome/account step (`WelcomeStep`) when Hosted is configured;
/// - Hooks the sidebar & shelf account cell and menu (`dr_shell::account::set_hook`);
/// - Registers the `Settings → Account` panel (`"account.hosted"`);
/// - Registers the `auth/` deep-link OAuth callback handler;
/// - Starts background session bootstrap (`GET /api/auth/get-session`);
/// - Reads the operator's notices while signed in ([`notices`]).
pub fn init(mut service: Service, cx: &mut App) {
    let inner = service.inner.clone();
    if cx.has_global::<Settings>() {
        service.last_observed_synced = explicit_synced_snapshot(Settings::read(cx));
    }
    let initial_state = service.state.clone();
    cx.set_global(service);
    // Before the Markdown folder starts and a book opens.
    left_over::init(cx);
    if initial_state.hosted_configured {
        notices::install(cx);
    }

    dr_view_feedback::Service::set_session(inner.current_token(), cx);
    dr_view_feedback::Service::set_account_email(account_email(&initial_state), cx);

    // The foreground must keep pumping while the sample writer releases its
    // handle. Both the initial library and a return from an account use this.
    dr_shell::release::before_release(cx, |cx| {
        let writer = cx.global_mut::<Service>().sample_writer.take();
        Box::pin(async move {
            if let Some(writer) = writer {
                writer.await;
            }
            Ok(())
        })
    });

    // Seed built-in sample books only if the startup library is the local library.
    if !initial_state.is_account_library {
        seed_local_samples(cx);
    }

    // M35: a library swap that failed and was retried later (the sync
    // supervisor's, `crates/dr-app/src/sync.rs`) brings the account bar to
    // the account once its library is open.
    dr_shell::release::after_release(cx, reconcile_shown_account);

    // M37: changing a setting that goes with the account records its true
    // edit timestamp (even while offline) and schedules a debounced preference
    // sync when connected; device-only settings, BYOK, layout and what a sync
    // round itself writes back do not.
    dr_shell::settings::on_changed(cx, |cx| {
        if !cx.has_global::<Service>() || !cx.has_global::<Settings>() {
            return;
        }
        let next = explicit_synced_snapshot(Settings::read(cx));
        let changed_keys: Vec<String> = cx.update_global::<Service, _>(|svc, _| {
            if svc.recording_preference_timestamps {
                return Vec::new();
            }
            let diff: Vec<String> = next
                .iter()
                .filter(|(k, v)| svc.last_observed_synced.get(*k) != Some(*v))
                .map(|(k, _)| k.clone())
                .collect();
            svc.last_observed_synced = next;
            if svc.applying_remote_preferences {
                Vec::new()
            } else {
                diff
            }
        });
        if !changed_keys.is_empty() {
            let now_iso = current_iso_timestamp();
            cx.update_global::<Service, _>(|svc, _| {
                svc.recording_preference_timestamps = true;
            });
            Settings::update(cx, |file| {
                let mut stored = load_stored_preference_state(file);
                for key in &changed_keys {
                    stored.local_changed_at.insert(key.clone(), now_iso.clone());
                }
                save_stored_preference_state(file, &stored);
            });
            cx.update_global::<Service, _>(|svc, _| {
                svc.recording_preference_timestamps = false;
            });
            schedule_preference_sync(cx);
        }
    });

    // Coming back to the app brings what other devices changed, and so does
    // the end of a pause, as in 0.1.
    cx.observe_new::<dr_shell::Workspace>(|_, window, cx| {
        let Some(window) = window else {
            return;
        };
        cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                pull_preferences_in_front(cx);
            }
        })
        .detach();
    })
    .detach();
    cx.observe_global::<dr_shell::sync::StatusChanged>(|cx| {
        let paused = dr_shell::sync::status(cx).paused;
        if !cx.has_global::<Service>()
            || std::mem::replace(&mut cx.global_mut::<Service>().preference_paused, paused)
                == paused
        {
            return;
        }
        sync_preferences_now(cx);
    })
    .detach();

    // First-run Welcome / Account step (before M40's FolderStep when `init` runs before `dr_view_sea::shell::init`).
    first_run::add_step(cx, |_, cx| {
        let seen = Settings::device_memory(cx, FIRST_RUN_ACCOUNT_SEEN_KEY)
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let svc = cx.try_global::<Service>()?;
        if seen || !svc.state.hosted_configured || svc.state.status.has_account() {
            return None;
        }
        ask_ways_in(cx);
        Some(Rc::new(WelcomeStep) as Rc<dyn Step>)
    });

    // Account cell & menu hook in `dr-shell`.
    dr_shell::account::set_hook(cx, |cx| {
        use keys::settings::hosted::session as sess;
        use keys::user_menu as um;
        if !cx.has_global::<Service>() {
            return AccountViewInfo::default();
        }
        let (state, avatar, busy) = shown_account_state(cx);
        let signed_in = state.status.has_account();
        let display_name = state
            .user
            .as_ref()
            .map(|u| SharedString::from(u.display_name().to_owned()));
        let display_name_is_fallback = state
            .user
            .as_ref()
            .is_some_and(|u| u.profile_name().is_none());
        let status_line = Some(match state.status {
            SessionStatus::SignedOut => t(cx, um::LOCAL_STATUS),
            SessionStatus::Checking => t(cx, sess::CHECKING),
            SessionStatus::Connected => t(cx, sess::CONNECTED),
            SessionStatus::Offline => t(cx, sess::OFFLINE),
            SessionStatus::NeedsReauth => t(cx, sess::NEEDS_REAUTH),
        });
        let on_header_click: Option<dr_shell::account::AccountCallback> =
            state.hosted_configured.then(|| {
                Rc::new(|window: &mut Window, cx: &mut App| {
                    dr_shell::settings::open_section(Section::Account, window, cx);
                }) as dr_shell::account::AccountCallback
            });

        let action = if !state.hosted_configured {
            None
        } else if signed_in && state.status != SessionStatus::NeedsReauth {
            let label = if busy {
                t(cx, um::SIGNING_OUT)
            } else {
                t(cx, um::SIGN_OUT)
            };
            Some(AccountMenuAction {
                label,
                disabled: busy,
                on_click: Rc::new(request_sign_out),
            })
        } else {
            Some(AccountMenuAction {
                label: t(cx, keys::auth::SIGN_IN),
                disabled: false,
                on_click: Rc::new(open_auth_dialog),
            })
        };

        AccountViewInfo {
            signed_in,
            hosted_configured: state.hosted_configured,
            display_name,
            display_name_is_fallback,
            status_line,
            avatar,
            on_header_click,
            action,
        }
    });

    // Settings → Account module row.
    if initial_state.hosted_configured {
        // One per window, for as long as its settings are open: what is typed
        // in it, and what it asked the service, outlive a frame.
        let views: Rc<RefCell<HashMap<gpui::WindowId, Entity<AccountSettingsView>>>> =
            Rc::default();
        let closed = views.clone();
        dr_shell::settings::on_panel_closed(cx, move |window, cx| {
            let mut views = closed.borrow_mut();
            if views.get(&window).is_some_and(|v| !v.read(cx).busy()) {
                views.remove(&window);
            }
        });
        let gone = views.clone();
        cx.on_window_closed(move |_, window| {
            gone.borrow_mut().remove(&window);
        })
        .detach();
        dr_shell::settings::set_module_row(cx, "account.hosted", move |window, cx| {
            views
                .borrow_mut()
                .entry(window.window_handle().window_id())
                .or_insert_with(|| cx.new(|cx| AccountSettingsView::new(window, cx)))
                .clone()
                .into_any_element()
        });
    }

    // OAuth callback deep-link handler (`drifting://auth/callback?...`).
    dr_shell::account::set_auth_link_handler(cx, |url, _window, cx| {
        handle_oauth_deep_link(url.to_owned(), cx);
    });

    // Bootstrap session in background when Hosted is configured.
    if initial_state.hosted_configured {
        cx.spawn(async move |cx| {
            let mut wait = ASK_AGAIN_FIRST;
            loop {
                let asked = inner.clone();
                let state = cx
                    .background_executor()
                    .spawn(async move { asked.bootstrap() })
                    .await;
                cx.update(|cx| apply_account_state(state, cx));
                loop {
                    cx.background_executor().timer(wait).await;
                    if !cx.update(|cx| session_owner_unknown(cx)) {
                        return;
                    }
                    if !cx.update(|cx| a_book_is_open(cx)) {
                        break;
                    }
                }
                wait = (wait * 2).min(ASK_AGAIN_LAST);
            }
        })
        .detach();
    }
}

/// How soon, and at the longest how often, the service is asked again whose
/// session this device holds.
const ASK_AGAIN_FIRST: Duration = Duration::from_secs(5);
const ASK_AGAIN_LAST: Duration = Duration::from_secs(60);

/// This device holds a session and has never heard whose it is: the first
/// start after 0.1 with no network. The device's own library is open in place
/// of the account's, and nothing but this asks again.
fn session_owner_unknown(cx: &App) -> bool {
    cx.try_global::<Service>()
        .is_some_and(|s| s.state.status == SessionStatus::Offline && s.state.user.is_none())
}

/// The answer opens the account's library in place of this one: not over a
/// book someone is in.
fn a_book_is_open(cx: &App) -> bool {
    cx.try_global::<Services>()
        .and_then(|s| s.library.as_ref())
        .is_some_and(|ws| ws.active_book().is_some())
}

/// Opens the [`AuthDialog`] modal over the workspace in `window`.
pub fn open_auth_dialog(window: &mut Window, cx: &mut App) {
    open_auth(None, None, window, cx);
}

/// The browser sign-ins the service said it offers.
fn ways_in(cx: &App) -> Vec<OAuthProvider> {
    let offered = cx
        .try_global::<Service>()
        .map(|svc| svc.state.providers)
        .unwrap_or_default();
    OAuthProvider::ALL
        .into_iter()
        .filter(|provider| offered.offers(*provider))
        .collect()
}

/// Asks the service what it offers to sign in with, for the welcome.
fn ask_ways_in(cx: &mut App) {
    let Some(svc) = cx.try_global::<Service>().map(|s| s.inner.clone()) else {
        return;
    };
    let asked = cx.background_spawn(async move { svc.ask_providers() });
    cx.spawn(async move |cx| {
        if let Some(offered) = asked.await {
            cx.update(|cx| {
                cx.update_global::<Service, _>(|svc, _| svc.state.providers = offered);
                cx.refresh_windows();
            });
        }
    })
    .detach();
}

/// The button that signs in through `provider`; `waiting` while its page is
/// open in the browser.
fn way_in(id: &'static str, provider: OAuthProvider, waiting: bool, cx: &App) -> Button {
    use keys::auth::social;
    let (label, brand) = match provider {
        // Apple's own words for it, in every language.
        OAuthProvider::Apple => (t(cx, social::SIGN_IN_WITH_APPLE), Some(Brand::Apple)),
        OAuthProvider::Google => (
            tf(cx, social::CONTINUE_WITH, &[("provider", &"Google")]),
            None,
        ),
    };
    let label = if waiting {
        t(cx, social::WAITING)
    } else {
        label
    };
    Button::new(id, label).way_in(brand).busy(waiting)
}

/// With `chosen` that way in's page opens at once. `signed_in` runs when the
/// dialog closes on an account.
fn open_auth(
    chosen: Option<OAuthProvider>,
    signed_in: Option<Done>,
    window: &mut Window,
    cx: &mut App,
) {
    let handle = window.window_handle();
    let slot: Rc<std::cell::Cell<Option<gpui::EntityId>>> = Rc::new(std::cell::Cell::new(None));
    let slot_close = slot.clone();
    let close: dr_shell::dialogs::Close = Rc::new(move |window, cx| {
        if let Some(id) = slot_close.get() {
            dr_shell::dialogs::hide(cx, id);
        }
        let has_account = cx
            .try_global::<Service>()
            .is_some_and(|svc| svc.state.status.has_account());
        if let Some(signed_in) = signed_in.as_ref().filter(|_| has_account) {
            signed_in(window, cx);
        }
    });
    let view = cx.new(|cx| {
        let mut dialog = AuthDialog::new(close, window, cx);
        dialog.ask_providers(chosen, cx);
        dialog
    });
    slot.set(Some(view.entity_id()));
    dr_shell::dialogs::show_in(handle, cx, view.into());
}

/// Requests sign-out from UI entry points. If local unuploaded changes exist,
/// opens a confirmation dialog letting the author choose between uploading
/// first or signing out immediately; otherwise signs out directly.
pub fn request_sign_out(window: &mut Window, cx: &mut App) {
    match dr_shell::sync::pending_count(cx) {
        // What was typed a moment ago is not counted yet; paused, it stays
        // here without asking.
        0 if dr_shell::sync::status(cx).paused => sign_out_immediate(cx),
        0 => upload_then_sign_out(window, cx),
        pending => ask_before_sign_out(window.window_handle(), pending, cx),
    }
}

/// The longest a sign-out nobody was asked about waits for its upload.
const QUIET_UPLOAD: Duration = Duration::from_secs(5);

/// Uploads what is left while the session token is still valid, then signs
/// out. When that does not finish in a moment, or cannot, the author is
/// asked ([`SignOutDialog`]).
pub(crate) fn upload_then_sign_out(window: &mut Window, cx: &mut App) {
    let free = cx.try_global::<Service>().is_some_and(|s| !s.signing_out);
    if !free {
        return;
    }
    let Some(upload) = dr_shell::sync::run_before_sign_out(cx) else {
        sign_out_immediate(cx);
        return;
    };
    set_signing_out(true, cx);
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let timer = cx.background_executor().timer(QUIET_UPLOAD);
        let left = match futures::future::select(upload, timer).await {
            futures::future::Either::Left((left, _)) => Some(left),
            futures::future::Either::Right(_) => None,
        };
        cx.update(|cx| {
            set_signing_out(false, cx);
            match left.unwrap_or_else(|| dr_shell::sync::pending_count(cx).max(1)) {
                0 => sign_out_immediate(cx),
                left => ask_before_sign_out(handle, left, cx),
            }
        });
    })
    .detach();
}

fn set_signing_out(on: bool, cx: &mut App) {
    if cx.has_global::<Service>() {
        cx.update_global::<Service, _>(|svc, _| svc.signing_out = on);
    }
    cx.refresh_windows();
}

fn ask_before_sign_out(handle: gpui::AnyWindowHandle, pending: usize, cx: &mut App) {
    let slot: Rc<std::cell::Cell<Option<gpui::EntityId>>> = Rc::new(std::cell::Cell::new(None));
    let slot_close = slot.clone();
    let close: dr_shell::dialogs::Close = Rc::new(move |_, cx| {
        if let Some(id) = slot_close.get() {
            dr_shell::dialogs::hide(cx, id);
        }
    });
    let view = cx.new(|cx| SignOutDialog::new(pending, close, cx));
    slot.set(Some(view.entity_id()));
    dr_shell::dialogs::show_in(handle, cx, view.into());
}

/// Where the sign-out dialog is (2026-12-17 作者定, as 0.1's
/// `SignOutDialog`): asking, uploading first (it stays open and counts down
/// what is left, and can stop waiting and sign out now), signing out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignOutPhase {
    Asking,
    Uploading,
    SigningOut,
}

pub struct SignOutDialog {
    pending: usize,
    phase: SignOutPhase,
    close: dr_shell::dialogs::Close,
    /// Waiting for the upload, then signing out; dropped to stop waiting.
    task: Option<gpui::Task<()>>,
    _status: gpui::Subscription,
}

impl SignOutDialog {
    pub fn new(pending: usize, close: dr_shell::dialogs::Close, cx: &mut Context<Self>) -> Self {
        Self {
            pending,
            phase: SignOutPhase::Asking,
            close,
            task: None,
            // What is left to upload is read as it is drawn.
            _status: cx.observe_global::<dr_shell::sync::StatusChanged>(|_, cx| cx.notify()),
        }
    }

    pub fn phase(&self) -> SignOutPhase {
        self.phase
    }

    /// 「N 条改动还没上传……」 while asking; 「正在上传，还剩 N 条」 while
    /// uploading, counted as it goes down.
    fn status_text(&self, cx: &App) -> SharedString {
        use keys::auth::sign_out as so;
        match self.phase {
            SignOutPhase::Uploading => tf(
                cx,
                so::DEVICE_UPLOADING,
                &[("count", &dr_shell::sync::pending_count(cx))],
            ),
            _ => tf(cx, so::DEVICE_PENDING, &[("count", &self.pending)]),
        }
    }

    /// 传完再退出: the dialog stays, saying how much is left, until the
    /// upload is done; then it signs out. When something could not be
    /// uploaded, it asks again with what is left.
    pub fn upload_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase != SignOutPhase::Asking {
            return;
        }
        let Some(drain) = dr_shell::sync::run_before_sign_out(cx) else {
            self.sign_out_now(window, cx);
            return;
        };
        self.phase = SignOutPhase::Uploading;
        cx.notify();
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let left = drain.await;
            this.update_in(cx, |d, window, cx| {
                if left == 0 {
                    d.sign_out_now(window, cx);
                } else {
                    d.pending = left;
                    d.phase = SignOutPhase::Asking;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// 直接退出, or 不等了，直接退出 while uploading.
    pub fn sign_out_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase == SignOutPhase::SigningOut {
            return;
        }
        // Stops waiting for the upload, if it was.
        self.task = None;
        self.phase = SignOutPhase::SigningOut;
        cx.notify();
        let Some(signing_out) = sign_out_task(cx) else {
            (self.close.clone())(window, cx);
            return;
        };
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            signing_out.await;
            this.update_in(cx, |d, window, cx| (d.close.clone())(window, cx))
                .ok();
        }));
    }

    /// 取消: still signed in. An upload under way goes on, and sync picks
    /// up again (the upload for the sign-out paused it).
    pub fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase == SignOutPhase::SigningOut {
            return;
        }
        let was_uploading = self.phase == SignOutPhase::Uploading;
        self.task = None;
        (self.close.clone())(window, cx);
        // Paused, it stays so: the author goes on by hand.
        if was_uploading && !dr_shell::sync::status(cx).paused {
            dr_shell::sync::sync_now(cx);
        }
    }
}

impl SignOutDialog {
    /// The question on a phone: a card at the foot; a press off it is 取消.
    fn on_phone(
        &self,
        text: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use keys::auth::sign_out as so;
        type Act = fn(&mut SignOutDialog, &mut Window, &mut Context<SignOutDialog>);
        let entity = cx.entity();
        let answer = |id: &'static str, label: SharedString, act: Act| {
            let entity = entity.clone();
            Button::new(id, label)
                .wide()
                .on_click(move |_, window, cx| entity.update(cx, |d, cx| act(d, window, cx)))
        };
        let answers = match self.phase {
            SignOutPhase::Asking => vec![
                answer("sign-out-now", t(cx, so::NOW), SignOutDialog::sign_out_now),
                answer(
                    "sign-out-upload-first",
                    t(cx, so::UPLOAD_FIRST),
                    SignOutDialog::upload_first,
                )
                .primary(),
            ],
            SignOutPhase::Uploading => vec![
                answer(
                    "sign-out-cancel",
                    t(cx, keys::common::CANCEL),
                    SignOutDialog::cancel,
                ),
                answer(
                    "sign-out-stop-waiting",
                    t(cx, so::STOP_WAITING),
                    SignOutDialog::sign_out_now,
                ),
            ],
            SignOutPhase::SigningOut => vec![
                Button::new("sign-out-signing-out", t(cx, keys::user_menu::SIGNING_OUT))
                    .wide()
                    .disabled(true)
                    .busy(true),
            ],
        };
        let off = entity.clone();
        dr_ui::form::question(
            "sign-out-confirm-dialog",
            t(cx, so::TITLE),
            div()
                .id("sign-out-status")
                .debug_selector(|| "sign-out-status".into())
                .child(dr_ui::text::wrapped(text)),
            answers.into_iter().map(IntoElement::into_any_element),
            Rc::new(move |window, cx| off.update(cx, |d, cx| d.cancel(window, cx))),
            window,
            cx,
        )
    }
}

impl Render for SignOutDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use keys::auth::sign_out as so;
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let entity = cx.entity();

        let text = self.status_text(cx);
        if theme.touch() {
            return div().child(self.on_phone(text, window, cx));
        }
        let body = div()
            .id("sign-out-status")
            .debug_selector(|| "sign-out-status".into())
            .font_role(Role::Ui)
            .type_px(s.secondary, s.line_body)
            .text_color(p.ink(2).solid())
            .child(dr_ui::text::wrapped(text));

        let mut dialog = Dialog::new("sign-out-confirm-dialog", t(cx, so::TITLE))
            .width(420.0)
            .body(body);
        if self.phase != SignOutPhase::SigningOut {
            let e = entity.clone();
            dialog = dialog.on_close(move |window, cx| e.update(cx, |d, cx| d.cancel(window, cx)));
        }
        let cancel = {
            let e = entity.clone();
            Button::new("sign-out-cancel", t(cx, keys::common::CANCEL))
                .text()
                .on_click(move |_, window, cx| e.update(cx, |d, cx| d.cancel(window, cx)))
        };
        dialog = match self.phase {
            SignOutPhase::Asking => {
                let e_now = entity.clone();
                let e_upload = entity.clone();
                dialog
                    .action(cancel)
                    .action(Button::new("sign-out-now", t(cx, so::NOW)).on_click(
                        move |_, window, cx| e_now.update(cx, |d, cx| d.sign_out_now(window, cx)),
                    ))
                    .action(
                        Button::new("sign-out-upload-first", t(cx, so::UPLOAD_FIRST))
                            .primary()
                            .on_click(move |_, window, cx| {
                                e_upload.update(cx, |d, cx| d.upload_first(window, cx))
                            }),
                    )
            }
            SignOutPhase::Uploading => {
                let e_now = entity.clone();
                dialog.action(cancel).action(
                    Button::new("sign-out-stop-waiting", t(cx, so::STOP_WAITING)).on_click(
                        move |_, window, cx| e_now.update(cx, |d, cx| d.sign_out_now(window, cx)),
                    ),
                )
            }
            SignOutPhase::SigningOut => dialog.action(
                Button::new("sign-out-signing-out", t(cx, keys::user_menu::SIGNING_OUT))
                    .disabled(true)
                    .busy(true),
            ),
        };
        div().child(dialog)
    }
}

/// Signs out of the current Hosted account immediately without waiting for
/// pending uploads to drain (local changes remain in the account's library on
/// this device until the next sign-in).
pub fn sign_out_immediate(cx: &mut App) {
    if let Some(task) = sign_out_task(cx) {
        task.detach();
    }
}

/// Signs out; the task ends once the account's state is applied. `None` when
/// no account service is installed or a sign-out is already under way.
fn sign_out_task(cx: &mut App) -> Option<gpui::Task<()>> {
    let inner = cx
        .try_global::<Service>()
        .filter(|s| !s.signing_out)
        .map(|s| s.inner.clone())?;
    set_signing_out(true, cx);
    Some(cx.spawn(async move |cx| {
        let res = cx
            .background_executor()
            .spawn(async move { inner.sign_out() })
            .await;
        cx.update(|cx| {
            set_signing_out(false, cx);
            if let Ok(state) = res {
                apply_account_state(state, cx);
            }
            cx.refresh_windows();
        });
    }))
}

/// Shows a sign-in page (its address, and the scheme of the address it leads
/// back to) and says how it went.
type Browser = Rc<dyn Fn(String, &'static str, &mut App) -> oneshot::Receiver<web_sign_in::Answer>>;

struct OwnBrowser(Browser);

impl Global for OwnBrowser {}

/// The browser sign-in goes through `browser` from now on, where the system
/// has a window for it that hands the way back to this app alone (iOS).
/// Without one the page opens in the author's browser and the callback comes
/// as a link ([`handle_oauth_deep_link`]).
pub fn set_browser(
    browser: impl Fn(String, &'static str, &mut App) -> oneshot::Receiver<web_sign_in::Answer> + 'static,
    cx: &mut App,
) {
    cx.set_global(OwnBrowser(Rc::new(browser)));
}

/// Handles a `drifting://auth/callback?...` deep link off the main thread.
pub fn handle_oauth_deep_link(url: String, cx: &mut App) {
    let Some(inner) = cx.try_global::<Service>().map(|s| s.inner.clone()) else {
        return;
    };
    cx.spawn(async move |cx| {
        let res = cx
            .background_executor()
            .spawn(async move { inner.complete_oauth_callback_url(&url) })
            .await;
        cx.update(|cx| match res {
            Ok(state) => apply_account_state(state, cx),
            Err(err) => {
                log::info!("browser sign-in came back without a session: {err}");
                if cx.has_global::<Service>() {
                    cx.update_global::<Service, _>(|svc, _| svc.oauth_error = Some(err));
                    // The sign-in dialog says it where it is still open.
                    cx.defer(say_unclaimed_oauth_error);
                }
            }
        });
    })
    .detach();
}

/// A browser sign-in that came back too late, or wrong, with no dialog left
/// to say so in.
fn say_unclaimed_oauth_error(cx: &mut App) {
    let left = cx.update_global::<Service, _>(|svc, _| svc.take_oauth_error());
    if let Some(error) = left {
        let text = dialog::map_auth_error(&error, dialog::AuthStep::Browser, cx);
        dr_shell::workspace::with_workspace(cx, |ws, _, cx| ws.toast_error(text, cx));
    }
}

/// The signed-in account's email, which the feedback dialog opens with as its
/// reply-to address (0.1's `hostedUser.email`).
pub fn account_email(state: &AccountState) -> Option<String> {
    state.user.as_ref().map(|user| user.email.clone())
}

/// Applies a new [`AccountState`] to the global [`Service`], updates `dr_view_feedback`,
/// marks the first-run welcome step as answered when signed in, and switches the open
/// `dr_store::Library` via `dr_shell::library::replace` if `active_library_dir` changed.
pub fn apply_account_state(state: AccountState, cx: &mut App) {
    if !cx.has_global::<Service>() {
        return;
    }
    let token = cx.global::<Service>().inner.current_token();
    dr_view_feedback::Service::set_session(token, cx);
    dr_view_feedback::Service::set_account_email(account_email(&state), cx);

    if state.status.has_account() {
        Settings::set_device_memory(cx, FIRST_RUN_ACCOUNT_SEEN_KEY, Some(true.into()));
    }

    left_over::account_changed(&state, cx);

    let target_dir = state.active_library_dir.clone();
    let is_account_lib = state.is_account_library;

    let is_connected = state.status == SessionStatus::Connected;
    let shown_before = cx.update_global::<Service, _>(|svc, _| {
        let shown_before = svc.shown();
        let next_avatar_url = state
            .user
            .as_ref()
            .and_then(|u| u.image.as_deref())
            .map(ToOwned::to_owned);
        match next_avatar_url {
            Some(url) => {
                let already_cached = svc
                    .avatar_cache
                    .as_ref()
                    .is_some_and(|(cached_url, _)| cached_url == &url);
                if !already_cached {
                    svc.avatar_cache = build_avatar_render_image(&url).map(|img| (url, img));
                }
            }
            None => {
                svc.avatar_cache = None;
            }
        }
        svc.state = state;
        shown_before
    });

    // The account bar changes with the library: at once when no swap is
    // needed, otherwise it holds what it showed until the swap succeeded
    // ([`reconcile_shown_account`]). Already holding, it keeps what it holds:
    // that is still the open library's account.
    let waits = switch_library_if_needed(target_dir, is_account_lib, cx);
    cx.update_global::<Service, _>(|svc, _| {
        if !waits {
            svc.held = None;
        } else if svc.held.is_none() {
            svc.held = Some(shown_before);
        }
    });
    if is_connected {
        sync_preferences_now(cx);
        ensure_periodic_preference_pull(cx);
    } else {
        cx.update_global::<Service, _>(|svc, _| {
            svc.preference_pull_task = None;
            svc.preference_retry_task = None;
            svc.preference_retry_failures = 0;
        });
    }
    notices::account_changed(cx);
    deletion::tell(cx);
    cx.refresh_windows();
}

fn ensure_periodic_preference_pull(cx: &mut App) {
    let already_running = cx
        .try_global::<Service>()
        .is_some_and(|svc| svc.preference_pull_task.is_some());
    if already_running {
        return;
    }
    let task = cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(PREFERENCE_PULL_INTERVAL)
                .await;
            let keep_going = cx.update(|cx| {
                let connected = cx
                    .try_global::<Service>()
                    .is_some_and(|svc| svc.state.status == SessionStatus::Connected);
                if connected {
                    sync_preferences_now(cx);
                }
                connected
            });
            if !keep_going {
                break;
            }
        }
    });
    if cx.has_global::<Service>() {
        cx.global_mut::<Service>().preference_pull_task = Some(task);
    }
}

fn pull_preferences_in_front(cx: &mut App) {
    let now = cx.background_executor().now();
    let due = cx.try_global::<Service>().is_some_and(|svc| {
        svc.preference_last_run
            .is_none_or(|at| now.duration_since(at) >= PREFERENCE_FOCUS_INTERVAL)
    });
    if due {
        sync_preferences_now(cx);
    }
}

/// 「立即同步」: the library, and the settings that go with the account. It
/// ends a pause; the settings then follow once the pause is over.
pub(crate) fn sync_now(cx: &mut App) {
    dr_shell::sync::sync_now(cx);
    sync_preferences_now(cx);
}

fn schedule_preference_retry(cx: &mut App) {
    let Some(delay) = cx.try_global::<Service>().and_then(|svc| {
        if svc.state.status != SessionStatus::Connected {
            return None;
        }
        let idx = (svc.preference_retry_failures as usize)
            .min(PREFERENCE_RETRY_BACKOFFS.len().saturating_sub(1));
        Some(PREFERENCE_RETRY_BACKOFFS[idx])
    }) else {
        return;
    };
    let task = cx.spawn(async move |cx| {
        cx.background_executor().timer(delay).await;
        cx.update(|cx| {
            if cx.has_global::<Service>() {
                cx.global_mut::<Service>().preference_retry_task = None;
            }
            sync_preferences_now(cx);
        });
    });
    cx.update_global::<Service, _>(|svc, _| {
        svc.preference_retry_failures = svc.preference_retry_failures.saturating_add(1);
        svc.preference_retry_task = Some(task);
    });
}

/// Schedules a debounced (1s) M37 preference sync round when connected.
pub fn schedule_preference_sync(cx: &mut App) {
    let Some(svc) = cx.try_global::<Service>() else {
        return;
    };
    if svc.state.status != SessionStatus::Connected {
        return;
    }
    let task = cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(PREFERENCE_SYNC_DEBOUNCE)
            .await;
        cx.update(sync_preferences_now);
    });
    cx.update_global::<Service, _>(|svc, _| {
        svc.preference_sync_scheduled_count += 1;
        svc.preference_sync_task = Some(task);
    });
}

/// Device-memory key storing the M37 preference sync ledger and last-synced baseline.
pub const PREFERENCE_LEDGER_MEMORY_KEY: &str = "account.preference_ledger";

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
struct StoredPreferenceState {
    #[serde(default)]
    ledger: PreferenceLedger,
    #[serde(default)]
    baseline: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    local_changed_at: BTreeMap<String, String>,
}

/// Whether `key` is an account-synced preference (M37).
///
/// Account-scoped settings (`Scope::Account`, except BYOK model selection
/// `agent.provider` / `agent.model` / `agent.thinking`) and `keys.bindings`
/// follow the account; device-scoped (`Scope::Device`), book-scoped
/// (`Scope::Book`), BYOK keys and `modules` device memory stay local to this
/// device.
pub fn follows_account(key: &str) -> bool {
    if matches!(
        key,
        registry::AGENT_PROVIDER | registry::AGENT_MODEL | registry::AGENT_THINKING
    ) {
        return false;
    }
    key == dr_shell::settings::store::KEY_BINDINGS
        || registry::find(key).is_some_and(|d| d.scope == registry::Scope::Account)
}

/// All setting keys that participate in M37 account preference sync.
pub fn synced_preference_keys() -> Vec<&'static str> {
    let mut keys: Vec<&'static str> = registry::REGISTRY
        .iter()
        .filter(|d| follows_account(d.key))
        .map(|d| d.key)
        .collect();
    keys.push(dr_shell::settings::store::KEY_BINDINGS);
    keys
}

/// Read the effective value of an account-synced preference from `file`.
pub fn read_synced_preference(
    file: &dr_shell::SettingsFile,
    key: &str,
) -> Option<serde_json::Value> {
    if !follows_account(key) {
        return None;
    }
    if key == dr_shell::settings::store::KEY_BINDINGS {
        return Some(serde_json::Value::Object(account_key_bindings(file)));
    }
    let def = registry::find(key)?;
    Some(file.value(def, None))
}

/// The account's rebindings: this device's, and those it has no free keys
/// for, which go on meaning something on the author's other devices.
fn account_key_bindings(
    file: &dr_shell::SettingsFile,
) -> serde_json::Map<String, serde_json::Value> {
    let mut bindings = file.key_bindings_elsewhere();
    bindings.extend(file.key_bindings());
    bindings
}

fn read_explicit_synced_preference(
    file: &dr_shell::SettingsFile,
    key: &str,
) -> Option<serde_json::Value> {
    if !follows_account(key) {
        return None;
    }
    if key == dr_shell::settings::store::KEY_BINDINGS {
        let bindings = account_key_bindings(file);
        return (!bindings.is_empty()).then_some(serde_json::Value::Object(bindings));
    }
    let def = registry::find(key)?;
    file.stored(def, None)
}

/// Apply a remote account-synced preference value to `file`.
pub fn apply_synced_preference(
    file: &mut dr_shell::SettingsFile,
    key: &str,
    value: &serde_json::Value,
) -> bool {
    if !follows_account(key) {
        return false;
    }
    if key == dr_shell::settings::store::KEY_BINDINGS {
        let existing: Vec<String> = file.key_bindings().keys().cloned().collect();
        for id in existing {
            file.set_key_binding(&id, None);
        }
        let mut elsewhere = serde_json::Map::new();
        if let serde_json::Value::Object(map) = value {
            let os = dr_shell::settings::v1::this_os();
            for (id, v) in map {
                let Some(s) = v.as_str() else { continue };
                // A key another command has here (one the settings page would
                // not take either) would leave that command without its key.
                if dr_shell::keymap::conflict(id, s, os, map).is_none() {
                    file.set_key_binding(id, Some(s));
                } else {
                    elsewhere.insert(id.clone(), v.clone());
                }
            }
        }
        file.set_key_bindings_elsewhere(elsewhere);
        return true;
    }
    // `null` is the default of a key that has no stored value (the interface
    // language follows the system), unless the key takes it as a value (no
    // cap on the Agent's rounds).
    let takes_null = registry::find(key).is_some_and(|def| def.validate(value).is_some());
    if value.is_null() && !takes_null {
        file.reset(key, None)
    } else {
        file.set(key, value.clone(), None).unwrap_or(false)
    }
}

/// Whether this device's preference sync holds a change for `key` (a ledger
/// entry later than [`dr_account::UNCHANGED_AT`]): a value the account or
/// this device chose, which the 0.1 import never replaces.
pub fn has_synced_change(file: &dr_shell::SettingsFile, key: &str) -> bool {
    load_stored_preference_state(file)
        .ledger
        .entries
        .get(key)
        .is_some_and(|e| {
            dr_account::compare_iso_timestamps(&e.changed_at, dr_account::UNCHANGED_AT)
                == std::cmp::Ordering::Greater
        })
}

/// M37's [`dr_account::Adopt`]: for a key of this client that holds no
/// change in the account's bag, the value the 0.1 client synced under its
/// own name (`dr_shell::settings::v1`), with its change time. The 0.1
/// entries themselves are never written: a 0.1 client may still run on
/// another device.
pub fn adopt_from_v1(
    key: &str,
    bag: &BTreeMap<String, dr_account::RemotePreference>,
) -> Option<dr_account::RemotePreference> {
    use dr_shell::settings::v1;
    let old = v1::synced_source(key)?;
    let stored = bag.get(old)?;
    let value = v1::convert_synced(old, &stored.value, v1::this_os())?;
    Some(dr_account::RemotePreference {
        value,
        changed_at: stored.changed_at.clone(),
    })
}

/// Whether `file` has any account-synced preference awaiting upload.
pub fn has_pending_synced_preferences(file: &dr_shell::SettingsFile) -> bool {
    let (_, _, ledger) = snapshot_synced_preferences(file);
    ledger.entries.values().any(|e| e.pending)
}

fn load_stored_preference_state(file: &dr_shell::SettingsFile) -> StoredPreferenceState {
    file.device_memory(PREFERENCE_LEDGER_MEMORY_KEY)
        .and_then(|v| serde_json::from_value::<StoredPreferenceState>(v.clone()).ok())
        .unwrap_or_default()
}

fn save_stored_preference_state(file: &mut dr_shell::SettingsFile, state: &StoredPreferenceState) {
    if let Ok(val) = serde_json::to_value(state) {
        file.set_device_memory(PREFERENCE_LEDGER_MEMORY_KEY, Some(val));
    }
}

fn explicit_synced_snapshot(
    file: &dr_shell::SettingsFile,
) -> BTreeMap<String, Option<serde_json::Value>> {
    synced_preference_keys()
        .into_iter()
        .map(|k| (k.to_owned(), read_explicit_synced_preference(file, k)))
        .collect()
}

/// Runs an M37 preference sync round immediately on the background executor
/// when connected and not paused.
pub fn sync_preferences_now(cx: &mut App) {
    let Some(svc) = cx.try_global::<Service>() else {
        return;
    };
    if svc.state.status != SessionStatus::Connected
        || !cx.has_global::<Settings>()
        || dr_shell::sync::status(cx).paused
    {
        return;
    }
    let inner = svc.inner.clone();
    let now = cx.background_executor().now();
    cx.global_mut::<Service>().preference_last_run = Some(now);
    let (keys, local_values, ledger) = snapshot_synced_preferences(Settings::read(cx));

    let task = cx.spawn(async move |cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                inner.sync_preferences_adopting(&keys, &local_values, &ledger, &adopt_from_v1)
            })
            .await;
        cx.update(|cx| match res {
            Ok(outcome) => {
                if cx.has_global::<Service>() {
                    cx.update_global::<Service, _>(|svc, _| {
                        svc.preference_retry_failures = 0;
                        svc.preference_retry_task = None;
                    });
                }
                if outcome.supported && cx.has_global::<Settings>() {
                    if cx.has_global::<Service>() {
                        cx.update_global::<Service, _>(|svc, _| {
                            svc.applying_remote_preferences = true;
                        });
                    }
                    Settings::update(cx, |file| {
                        apply_preference_sync_outcome(file, &outcome);
                    });
                    if cx.has_global::<Service>() {
                        let observed = explicit_synced_snapshot(Settings::read(cx));
                        cx.update_global::<Service, _>(|svc, _| {
                            svc.applying_remote_preferences = false;
                            svc.last_observed_synced = observed;
                        });
                    }
                    let bindings = Settings::read(cx).key_bindings();
                    dr_shell::keymap::apply(&bindings, cx);
                }
            }
            Err(err) => {
                if matches!(
                    err.code,
                    dr_account::AccountErrorCode::Network
                        | dr_account::AccountErrorCode::RateLimited
                        | dr_account::AccountErrorCode::Unknown
                ) {
                    schedule_preference_retry(cx);
                }
            }
        });
    });
    cx.global_mut::<Service>().preference_sync_task = Some(task);
}

/// Synchronously runs one M37 preference sync round against `service` and applies the outcome
/// to `file`.
pub fn sync_preferences_blocking(
    service: &AccountService,
    file: &mut dr_shell::SettingsFile,
) -> Result<dr_account::PreferenceSyncOutcome, dr_account::AccountError> {
    let (keys, local_values, ledger) = snapshot_synced_preferences(file);
    let outcome =
        service.sync_preferences_adopting(&keys, &local_values, &ledger, &adopt_from_v1)?;
    if outcome.supported {
        apply_preference_sync_outcome(file, &outcome);
    }
    Ok(outcome)
}

fn snapshot_synced_preferences(
    file: &dr_shell::SettingsFile,
) -> (
    Vec<&'static str>,
    BTreeMap<String, serde_json::Value>,
    PreferenceLedger,
) {
    let keys = synced_preference_keys();
    let mut local_values = BTreeMap::new();
    for &key in &keys {
        if let Some(val) = read_synced_preference(file, key) {
            local_values.insert(key.to_owned(), val);
        }
    }
    let stored = load_stored_preference_state(file);
    let mut ledger = stored.ledger;
    let now_iso = current_iso_timestamp();
    for &key in &keys {
        let cur = read_explicit_synced_preference(file, key);
        let base = stored.baseline.get(key).cloned();
        // A setting changed and put back is a change too: the author settled
        // on it after whatever another device chose before.
        let changed_at = stored.local_changed_at.get(key);
        if cur != base || changed_at.is_some() {
            let entry = ledger.entries.entry(key.to_owned()).or_default();
            if !entry.pending || entry.changed_at.is_empty() {
                entry.changed_at = changed_at.cloned().unwrap_or_else(|| now_iso.clone());
                entry.pending = true;
            }
        }
        // Put back to its default: each device has its own (a phone's prose is
        // larger than a computer's), so no number is sent for it.
        if cur.is_none()
            && ledger.entries.get(key).is_some_and(|e| e.pending)
            && registry::find(key)
                .is_some_and(|def| def.validate(&serde_json::Value::Null).is_none())
        {
            local_values.insert(key.to_owned(), serde_json::Value::Null);
        }
    }
    (keys, local_values, ledger)
}

fn apply_preference_sync_outcome(
    file: &mut dr_shell::SettingsFile,
    outcome: &dr_account::PreferenceSyncOutcome,
) {
    for (key, value) in &outcome.applied {
        // What a device wrote for a setting nobody has changed is that
        // device's default, not a choice: this one keeps its own.
        let chosen = outcome.ledger.entries.get(key).is_some_and(|e| {
            dr_account::compare_iso_timestamps(&e.changed_at, dr_account::UNCHANGED_AT)
                == std::cmp::Ordering::Greater
        });
        if !chosen && registry::find(key).is_some() {
            file.reset(key, None);
        } else {
            apply_synced_preference(file, key, value);
        }
    }
    let mut baseline = BTreeMap::new();
    for key in synced_preference_keys() {
        if let Some(val) = read_explicit_synced_preference(file, key) {
            baseline.insert(key.to_owned(), val);
        }
    }
    let state = StoredPreferenceState {
        ledger: outcome.ledger.clone(),
        baseline,
        local_changed_at: BTreeMap::new(),
    };
    save_stored_preference_state(file, &state);
}

fn current_iso_timestamp() -> String {
    let dur = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = dur.as_secs();
    let millis = dur.subsec_millis();
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let z = days as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}.{millis:03}Z")
}

/// Writes the built-in samples into the open library, when it is the local
/// one. At start it may not be: the library opens before the session is looked
/// for, so an account's is open until the switch to the local one when neither
/// its session nor its profile is there; the samples are written then.
fn seed_local_samples(cx: &mut App) {
    let Some(lib) = cx.try_global::<Services>().and_then(|s| s.library.clone()) else {
        return;
    };
    let state = &cx.global::<Service>().state;
    if state.is_account_library || lib.library().paths().root != state.active_library_dir {
        return;
    }
    write_samples(lib, first_run::SamplesFor::Local, cx);
}

/// Writes them into the open library when it is an account's that has never
/// held anything, so that a new account begins like a new device does
/// (2027-01-01, the author). Call it after a sync cycle that came through:
/// before one, nobody knows what the account holds. True once there is
/// nothing more to find out about this library.
pub fn seed_account_samples(cx: &mut App) -> bool {
    if dr_shell::release::is_releasing(cx) {
        return false;
    }
    let Some(lib) = cx.try_global::<Services>().and_then(|s| s.library.clone()) else {
        return false;
    };
    let state = &cx.global::<Service>().state;
    if !state.is_account_library || lib.library().paths().root != state.active_library_dir {
        return false;
    }
    match dr_sync::account_ever_held_anything(lib.library()) {
        Ok(None) => return false,
        Ok(Some(false)) => write_samples(lib, first_run::SamplesFor::Account, cx),
        Ok(Some(true)) => {}
        Err(error) => log::warn!("no samples for the account's library: {error}"),
    }
    true
}

fn write_samples(lib: dr_workspace::Workspace, whose: first_run::SamplesFor, cx: &mut App) {
    let writer = first_run::write_samples(lib, whose, cx);
    let task = cx.spawn(async move |_| {
        writer.await;
    });
    cx.global_mut::<Service>().sample_writer = Some(task);
}

/// Starts swapping the open library for `target_dir` when it is another
/// one. True when the account bar is to wait (this swap, or a release
/// already under way); false when no swap was needed. A failed swap leaves
/// the account bar on the open library's account and says so in a toast.
fn switch_library_if_needed(target_dir: PathBuf, is_account_lib: bool, cx: &mut App) -> bool {
    if target_dir.as_os_str().is_empty() {
        return false;
    }
    // Another release is under way (an earlier sign-in's swap, a restore):
    // which library ends up open is not known yet, and `replace` would refuse
    // at once. Leave the bar where it is; when that release ends,
    // [`reconcile_shown_account`] shows `state` if its library is the one
    // open, and the sync supervisor retries the swap if it is not.
    if dr_shell::release::is_releasing(cx) {
        log::info!("a library release is under way; the account bar waits for it");
        return true;
    }
    let current_root = cx
        .try_global::<Services>()
        .and_then(|s| s.library.as_ref())
        .map(|ws| ws.library().paths().root.clone());
    let Some(current_root) = current_root else {
        return false;
    };
    if current_root == target_dir {
        return false;
    }

    dr_shell::library::replace(
        cx,
        move |_old_root, options| {
            dr_store::Library::open(&target_dir, options).map_err(|e| e.to_string())
        },
        move |res, cx| {
            if let Err(err) = res {
                log::warn!("switching library failed: {err}");
                dr_shell::workspace::with_workspace(cx, |ws, _, cx| {
                    let text = t(cx, keys::settings::hosted::LIBRARY_SWITCH_FAILED);
                    ws.toast_error(text, cx);
                });
                return;
            }
            reconcile_shown_account(cx);
            if !is_account_lib {
                seed_local_samples(cx);
            }
            cx.refresh_windows();
        },
    );
    true
}

/// First-run welcome step (`PreAlphaFirstRunGate`): offers Email sign-in or
/// continuing locally, and ends with the consent line (2026-11-13): every
/// way on passes this page, the local one too, and a Hosted build sends
/// fault reports without a session as well. What is agreed to waits in the
/// line's hover card, which opens downward, clear of the ways on above it.
/// The sign-in dialog has no copy of the line, wherever it is opened from.
pub struct WelcomeStep;

impl Step for WelcomeStep {
    fn id(&self) -> &'static str {
        "welcome"
    }

    fn label(&self, cx: &App) -> SharedString {
        t(cx, keys::pre_alpha_guide::TITLE)
    }

    fn width(&self) -> f32 {
        380.0
    }

    fn render(&self, done: Done, window: &mut Window, cx: &mut App) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        // Only an account, or going on without one, answers it: whoever
        // closes the sign-in is back here.
        let answered: Done = Rc::new(move |window, cx| {
            Settings::set_device_memory(cx, FIRST_RUN_ACCOUNT_SEEN_KEY, Some(true.into()));
            done(window, cx);
        });
        if theme.touch() {
            return phone_welcome(answered, &theme, window, cx);
        }
        let (by_email, locally) = (answered.clone(), answered.clone());

        div()
            .p(px(space::S8))
            .flex()
            .flex_col()
            .gap(px(space::S5))
            .child(
                div()
                    .font_role(Role::Ui)
                    .type_px(s.dialog_title, s.dialog_title + 6.0)
                    .weight(weight::SEMIBOLD)
                    .text_color(p.ink(1).solid())
                    .child(t(cx, keys::pre_alpha_guide::TITLE)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(space::S2))
                    .children(welcome_ways_in(&answered, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(px(space::S3))
                    .child(
                        Button::new("first-run-local", t(cx, keys::first_run::LOCAL))
                            .on_click(move |_, window, cx| locally(window, cx)),
                    )
                    .child(
                        Button::new("first-run-email", t(cx, keys::first_run::EMAIL))
                            .primary()
                            .on_click(move |_, window, cx| {
                                open_auth(None, Some(by_email.clone()), window, cx);
                            }),
                    ),
            )
            .child(consent_line("first-run-consent", window, cx))
            .into_any_element()
    }
}

/// The browser's ways in on the welcome. Google is always there: the dialog
/// it opens asks whether the service offers it. Apple comes once the service
/// has named it, so a service without it never shows it.
fn welcome_ways_in(answered: &Done, cx: &App) -> Vec<Button> {
    let offered = ways_in(cx);
    OAuthProvider::ALL
        .into_iter()
        .filter(|p| *p == OAuthProvider::Google || offered.contains(p))
        .map(|provider| {
            let id = match provider {
                OAuthProvider::Google => "first-run-google",
                OAuthProvider::Apple => "first-run-apple",
            };
            let answered = answered.clone();
            way_in(id, provider, false, cx).on_click(move |_, window, cx| {
                open_auth(Some(provider), Some(answered.clone()), window, cx);
            })
        })
        .collect()
}

/// The welcome under a finger (the phone prototype's `fr`): the ways on one
/// under the other, each across the card, the consent line under them. The
/// sign-in's pages lie over it, and the way back from them is here.
fn phone_welcome(answered: Done, theme: &Theme, window: &mut Window, cx: &mut App) -> AnyElement {
    let p = theme.palette;
    let (by_email, locally) = (answered.clone(), answered.clone());
    div()
        .px(px(20.0))
        .pt(px(22.0))
        .pb(px(14.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .pb(px(6.0))
                .font_role(Role::Structure)
                .type_px(theme.scale.title + 2.0, theme.scale.line_title + 2.0)
                .weight(weight::MEDIUM)
                .text_color(p.ink(1).solid())
                .child(t(cx, keys::pre_alpha_guide::TITLE)),
        )
        .children(welcome_ways_in(&answered, cx).into_iter().map(Button::wide))
        .child(
            Button::new("first-run-email", t(cx, keys::first_run::EMAIL))
                .wide()
                .on_click(move |_, window, cx| {
                    open_auth(None, Some(by_email.clone()), window, cx);
                }),
        )
        .child(
            Button::new("first-run-local", t(cx, keys::first_run::LOCAL))
                .wide()
                .on_click(move |_, window, cx| locally(window, cx)),
        )
        .child(
            div()
                .min_h(px(44.0))
                .flex()
                .items_center()
                .justify_center()
                .child(consent_line("first-run-consent", window, cx)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dr_account::fake_server::FakeAuthServer;
    use dr_shell::{SettingsFile, ShellInfo};
    use gpui::TestAppContext;
    use tempfile::TempDir;

    pub(crate) fn shell_info() -> ShellInfo {
        ShellInfo {
            app_name: "Drifting Next",
            bundle_id: "cc.drifting.next.dev",
            version: "0.2.0-dev",
            url_scheme: "drifting-next-dev",
            forced_appearance: None,
        }
    }

    #[gpui::test]
    fn local_only_keeps_local_account_label_and_skips_welcome_step(cx: &mut TestAppContext) {
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                HostedConfig::local_only(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("local_only service"),
        );
        cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc), cx);

            assert_eq!(
                dr_shell::account::display_name(cx),
                t(cx, keys::common::LOCAL)
            );
            assert_eq!(
                dr_shell::account::menu_aria_label(cx),
                t(cx, keys::user_menu::LOCAL_MENU)
            );
        });
    }

    #[gpui::test]
    fn hosted_sign_in_updates_display_name_and_renders_dialogs_and_settings(
        cx: &mut TestAppContext,
    ) {
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        );
        svc.sign_up_email("林昭", "writer@example.test", "correct-horse-battery")
            .expect("sign up");
        svc.send_verification_otp(
            "writer@example.test",
            dr_account::OtpPurpose::EmailVerification,
        )
        .expect("a code");
        let otp = server.last_otp_for("writer@example.test").expect("otp");
        let signed_in_state = svc
            .verify_email_otp("writer@example.test", &otp, Some("correct-horse-battery"))
            .expect("verify email");
        let expected_uid = signed_in_state.user.as_ref().expect("user").id.clone();

        cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc.clone()), cx);
            apply_account_state(signed_in_state, cx);

            assert_eq!(dr_shell::account::display_name(cx).as_ref(), "林昭");
            assert_eq!(
                dr_shell::account::menu_aria_label(cx),
                t(cx, keys::user_menu::ACCOUNT_MENU)
            );
        });

        let window = cx.add_window(AccountSettingsView::new);
        window
            .update(cx, |view, _window, cx| {
                assert_eq!(view.last_synced_user_id(), Some(expected_uid.as_str()));
                let _ = cx;
            })
            .expect("update window");
    }

    /// The welcome step draws with its consent line (2026-11-13) and the
    /// line's hover card in place of the old paragraph.
    #[gpui::test]
    fn the_welcome_draws_with_its_consent_line(cx: &mut TestAppContext) {
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        );
        cx.update(|cx| {
            let _ = dr_ui::init(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc), cx);
        });

        struct Welcome;
        impl gpui::Render for Welcome {
            fn render(
                &mut self,
                window: &mut Window,
                cx: &mut gpui::Context<Self>,
            ) -> impl IntoElement {
                div()
                    .w(px(380.0))
                    .child(WelcomeStep.render(Rc::new(|_, _| {}), window, cx))
            }
        }
        let draw = |cx: &mut TestAppContext, window: gpui::AnyWindowHandle| {
            cx.run_until_parked();
            cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
                .expect("draw");
        };
        let welcome = cx.add_window(|_, _| Welcome);
        draw(cx, welcome.into());

        // A press on 「相关条款」 opens its card at once, below the line.
        let cx = &mut gpui::VisualTestContext::from_window(welcome.into(), cx);
        let terms = cx.debug_bounds("consent-terms").expect("the consent words");
        assert!(
            cx.debug_bounds("consent-card").is_none(),
            "card shown unasked"
        );
        cx.simulate_click(terms.center(), gpui::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx)
        });
        let card = cx
            .debug_bounds("consent-card")
            .expect("a press opens the card");
        assert!(card.top() >= terms.bottom(), "the card opens downward");

        // A build with an address for crash reports says so on it as well.
        let without = card.size.height;
        let reports = dr_platform::crash::init(dr_platform::crash::CrashConfig {
            dsn: Some("https://public@example.invalid/1".into()),
            channel: dr_platform::Channel::Release,
            consent: false,
            dev_opt_in: false,
            crashes_dir: None,
            release: "drifting@0.2.0".into(),
            app_version: "0.2.0".into(),
            environment: "production",
            build_commit: None,
        });
        cx.update(|window, cx| {
            cx.global_mut::<Services>().crash_reports = Some(reports);
            window.refresh();
            window.draw(cx).clear(cx)
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx)
        });
        let card = cx.debug_bounds("consent-card").expect("still open");
        assert!(card.size.height > without + px(20.0), "{card:?}");
    }

    /// On a phone the sign-in lies over the welcome, which waits for an
    /// answer: pressing 「用邮箱继续」 is not one, going on locally is.
    #[gpui::test]
    fn on_a_phone_the_welcome_waits_for_an_answer(cx: &mut TestAppContext) {
        the_welcome_waits_for_an_answer(true, cx);
    }

    /// ACC-003: on a computer the card was gone for good once either way in
    /// was pressed, signed in or not.
    #[gpui::test]
    fn on_a_computer_the_welcome_waits_for_an_answer(cx: &mut TestAppContext) {
        the_welcome_waits_for_an_answer(false, cx);
    }

    fn the_welcome_waits_for_an_answer(phone: bool, cx: &mut TestAppContext) {
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        );
        cx.update(|cx| {
            let _ = dr_ui::init(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc), cx);
            dr_ui::touch::set_phone(phone, cx);
        });

        struct Welcome(Rc<std::cell::Cell<u32>>);
        impl gpui::Render for Welcome {
            fn render(
                &mut self,
                window: &mut Window,
                cx: &mut gpui::Context<Self>,
            ) -> impl IntoElement {
                let answered = self.0.clone();
                let done: Done = Rc::new(move |_, _| answered.set(answered.get() + 1));
                div()
                    .w(px(361.0))
                    .child(WelcomeStep.render(done, window, cx))
            }
        }
        let answered = Rc::new(std::cell::Cell::new(0));
        let count = answered.clone();
        let window = cx.add_window(|_, _| Welcome(count));
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        let seen = |cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| Settings::device_memory(cx, FIRST_RUN_ACCOUNT_SEEN_KEY).is_some())
        };
        let press = |cx: &mut gpui::VisualTestContext, id: &'static str| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx)
            });
            let way = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
            if phone {
                assert!(way.size.height >= px(44.0), "{id} under a finger: {way:?}");
            }
            assert!(
                way.right() <= px(361.0),
                "{id} wider than the card: {way:?}"
            );
            cx.simulate_click(way.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        };
        press(cx, "first-run-email");
        assert_eq!(answered.get(), 0, "the sign-in only lies over it");
        assert!(!seen(cx));
        press(cx, "first-run-local");
        assert_eq!(answered.get(), 1);
        assert!(seen(cx));

        // SET-030: on a computer the two stood in one row, and in some
        // languages the first went off the card.
        for locale in ["zh-CN", "en", "de", "fr", "es", "pt-BR"] {
            cx.update(|window, cx| {
                dr_ui::touch::set_phone(false, cx);
                Settings::update(cx, |file| {
                    file.set(dr_shell::settings::registry::UI_LOCALE, locale.into(), None)
                        .unwrap()
                });
                window.refresh();
                window.draw(cx).clear(cx);
            });
            for id in ["first-run-local", "first-run-email"] {
                let way = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
                assert!(
                    way.left() >= px(20.0) && way.right() <= px(341.0),
                    "{locale}: {id} off the card: {way:?}"
                );
            }
        }
    }

    /// ACC-002: a start without a session sends the service nothing. What it
    /// offers to sign in with is asked when the dialog opens, which has the
    /// form before the answer.
    #[gpui::test]
    fn signed_out_nothing_is_sent_until_the_sign_in_opens(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        );
        cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc), cx);
        });
        let window = cx.add_window(dr_shell::Workspace::new);
        let cx = &mut gpui::VisualTestContext::from_window(*window, cx);
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
        };
        cx.run_until_parked();
        draw(cx);
        assert_eq!(server.request_count(), 0);

        cx.update(open_auth_dialog);
        draw(cx);
        assert!(cx.debug_bounds("auth-to-signup").is_some());
        assert!(cx.debug_bounds("auth-google").is_none());
        cx.run_until_parked();
        draw(cx);
        assert_eq!(server.requests_to("GET", "/api/auth/providers"), 1);
        assert_eq!(server.request_count(), 1);
        assert!(cx.debug_bounds("auth-google").is_some());

        assert!(cx.debug_bounds("auth-apple").is_none());

        // One of the welcome's ways in, of a service that does not offer it:
        // the form.
        for provider in OAuthProvider::ALL {
            let choose = |cx: &mut gpui::VisualTestContext| {
                cx.update(|window, cx| open_auth(Some(provider), None, window, cx));
                cx.run_until_parked();
                draw(cx);
            };
            server.set_providers(&[]);
            choose(cx);
            assert!(cx.debug_bounds("auth-to-signup").is_some());
            assert!(cx.debug_bounds("auth-google").is_none());
            assert!(cx.debug_bounds("auth-apple").is_none());
            server.set_providers(&[provider.id()]);
            choose(cx);
            let page = cx.opened_url().expect("the browser opens");
            let asked = format!("/api/auth/oauth-redirect/{}?", provider.id());
            assert!(page.contains(&asked), "{page}");
        }
    }

    /// The first launch asks once what the service offers, and only it does:
    /// Apple is on the welcome when the service names it, Google always.
    #[gpui::test]
    fn the_welcome_shows_apple_once_the_service_names_it(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        for (named, apple) in [
            (&["google", "apple"][..], true),
            (&["apple"], true),
            (&["google"], false),
            (&["google", "later"], false),
            (&[], false),
        ] {
            let server = FakeAuthServer::start();
            server.set_providers(named);
            let tmp = TempDir::new().expect("tempdir");
            let svc = Arc::new(
                AccountService::new(
                    server.config(),
                    tmp.path(),
                    "cc.drifting.next.dev",
                    Arc::new(SecretStore::in_memory()),
                )
                .expect("hosted service"),
            );
            cx.update(|cx| {
                let _ = dr_ui::fonts::register(cx);
                dr_shell::init(
                    shell_info(),
                    Services::default(),
                    SettingsFile::in_memory(),
                    cx,
                );
                cx.set_global(Service::with_service(svc));
                ask_ways_in(cx);
            });
            for phone in [false, true] {
                cx.update(|cx| dr_ui::touch::set_phone(phone, cx));
                let window = cx.add_window(|_, _| Welcome);
                let vcx = &mut gpui::VisualTestContext::from_window(*window, cx);
                vcx.run_until_parked();
                vcx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
                let google = vcx.debug_bounds("first-run-google").expect("Google");
                let shown = vcx.debug_bounds("first-run-apple");
                assert_eq!(shown.is_some(), apple, "{named:?}, phone: {phone}");
                if let Some(apple) = shown {
                    // Neither stands before the other.
                    assert_eq!(apple.size, google.size);
                    assert_eq!(apple.left(), google.left());
                }
            }
            cx.update(|cx| dr_ui::touch::set_phone(false, cx));
            assert_eq!(server.requests_to("GET", "/api/auth/providers"), 1);
            assert_eq!(server.request_count(), 1);
        }
    }

    struct Welcome;

    impl Render for Welcome {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(380.0))
                .child(WelcomeStep.render(Rc::new(|_, _| {}), window, cx))
        }
    }

    #[gpui::test]
    fn settings_account_sign_out_drains_before_revoking_token(cx: &mut TestAppContext) {
        use std::cell::RefCell;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::task::{Context as TaskContext, Poll, Waker};

        struct DrainGate(Rc<RefCell<(bool, Option<Waker>)>>);
        impl std::future::Future for DrainGate {
            type Output = ();
            fn poll(self: std::pin::Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<()> {
                let mut st = self.0.borrow_mut();
                if st.0 {
                    Poll::Ready(())
                } else {
                    st.1 = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        }

        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let origin = server.origin();
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        );
        svc.sign_up_email(
            "林昭",
            "drain-signout@example.test",
            "correct-horse-battery",
        )
        .expect("sign up");
        let signed_in_state = svc.state();
        assert_eq!(signed_in_state.status, SessionStatus::Connected);
        let active_token = svc.current_token().expect("active bearer token");

        let hook_calls = Arc::new(AtomicUsize::new(0));
        let token_valid_during_drain = Arc::new(AtomicBool::new(false));
        let gate_state: Rc<RefCell<(bool, Option<Waker>)>> = Rc::new(RefCell::new((false, None)));

        cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc.clone()), cx);
            apply_account_state(signed_in_state, cx);

            let hook_calls = Arc::clone(&hook_calls);
            let token_valid_during_drain = Arc::clone(&token_valid_during_drain);
            let gate_for_hook = Rc::clone(&gate_state);
            let svc_for_hook = Arc::clone(&svc);
            let origin_for_hook = origin.clone();
            let token_for_hook = active_token.clone();

            dr_shell::sync::set_before_account_action(cx, move |cx| {
                hook_calls.fetch_add(1, Ordering::SeqCst);
                let gate = DrainGate(Rc::clone(&gate_for_hook));
                let svc_bg = Arc::clone(&svc_for_hook);
                let origin_bg = origin_for_hook.clone();
                let token_bg = token_for_hook.clone();
                let valid_flag = Arc::clone(&token_valid_during_drain);
                let exec = cx.background_executor().clone();
                Some(Box::pin(async move {
                    gate.await;
                    exec.spawn(async move {
                        let still_stored =
                            svc_bg.current_token().as_deref() == Some(token_bg.as_str());
                        let still_valid_on_server = svc_bg
                            .client()
                            .get_session(&origin_bg, &token_bg)
                            .ok()
                            .flatten()
                            .is_some();
                        valid_flag.store(still_stored && still_valid_on_server, Ordering::SeqCst);
                    })
                    .await;
                    0
                }))
            });
        });

        let window = cx.add_window(AccountSettingsView::new);
        let mut vcx = gpui::VisualTestContext::from_window(*window, cx);
        vcx.run_until_parked();

        let signout_bounds = vcx
            .debug_bounds("settings-account-signout")
            .expect("Settings › Account sign-out button must render when signed in");
        vcx.simulate_click(signout_bounds.center(), gpui::Modifiers::none());

        // While draining, `signing_out` is already true, duplicate requests are
        // ignored, and the session token is still valid on `FakeAuthServer`.
        vcx.update(|window, cx| {
            assert!(cx.global::<Service>().signing_out);
            request_sign_out(window, cx);
        });
        assert_eq!(hook_calls.load(Ordering::SeqCst), 1);
        assert_eq!(svc.current_token().as_deref(), Some(active_token.as_str()));
        assert!(
            svc.client()
                .get_session(&origin, &active_token)
                .expect("query session before drain finishes")
                .is_some(),
            "token must remain valid while pre-sign-out drain is running"
        );

        // Release the drain gate and wait for background sign-out + token revocation.
        {
            let mut st = gate_state.borrow_mut();
            st.0 = true;
            if let Some(waker) = st.1.take() {
                waker.wake();
            }
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            vcx.run_until_parked();
            let finished = vcx.update(|_window, cx| {
                let st = cx.global::<Service>();
                !st.signing_out && st.state.status == SessionStatus::SignedOut
            });
            if finished {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for sign_out to finish after drain"
            );
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(
            token_valid_during_drain.load(Ordering::SeqCst),
            "token must still be stored and valid on server at the end of run_before_sign_out"
        );
        assert_eq!(hook_calls.load(Ordering::SeqCst), 1);
        assert!(svc.current_token().is_none());
        assert!(
            svc.client()
                .get_session(&origin, &active_token)
                .expect("query session after sign-out")
                .is_none(),
            "token must be revoked on FakeAuthServer after drain completes"
        );
    }

    #[test]
    fn settings_file_preference_sync_never_uploads_device_or_byok_keys() {
        use dr_shell::settings::registry::{
            AGENT_MAX_MODEL_ROUNDS, AGENT_MODEL, AGENT_PROVIDER, CRASH_REPORTS, FONT_SIZE,
            TEXT_SIZE, THEME, UI_LOCALE,
        };
        use serde_json::Value;

        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp_a = TempDir::new().expect("tempdir a");
        let tmp_b = TempDir::new().expect("tempdir b");

        let svc_a = AccountService::new(
            server.config(),
            tmp_a.path(),
            "cc.drifting.next.dev",
            Arc::new(SecretStore::in_memory()),
        )
        .expect("svc a");
        let svc_b = AccountService::new(
            server.config(),
            tmp_b.path(),
            "cc.drifting.next.dev",
            Arc::new(SecretStore::in_memory()),
        )
        .expect("svc b");

        svc_a
            .sign_up_email("Author", "prefs@example.test", "prefs-password-123")
            .expect("sign up a");
        svc_b
            .sign_in_email("prefs@example.test", "prefs-password-123")
            .expect("sign in b");

        // Device A edits synced preferences AND device-only preferences.
        let mut file_a = SettingsFile::in_memory();
        file_a.set(THEME, Value::from("dark"), None).unwrap();
        file_a.set(FONT_SIZE, Value::from(21.0), None).unwrap();
        file_a.set(UI_LOCALE, Value::from("ja"), None).unwrap();
        file_a
            .set(AGENT_MAX_MODEL_ROUNDS, Value::from(80), None)
            .unwrap();
        file_a.set_key_binding("goBack", Some("cmd-alt-k"));

        // Device-only settings:
        file_a.set(TEXT_SIZE, Value::from("largest"), None).unwrap();
        file_a.set(CRASH_REPORTS, Value::from(false), None).unwrap();
        file_a
            .set(AGENT_PROVIDER, Value::from("anthropic"), None)
            .unwrap();
        file_a
            .set(AGENT_MODEL, Value::from("claude-sonnet"), None)
            .unwrap();
        file_a.set_device_memory("shelf.cover_style", Some(Value::from("topo")));

        let out_a = sync_preferences_blocking(&svc_a, &mut file_a).expect("sync a");
        assert!(out_a.supported);
        assert!(!has_pending_synced_preferences(&file_a));

        // Inspect server storage: device-only keys must NEVER appear on the server.
        let stored_on_server = server.preferences_for("prefs@example.test");
        assert!(stored_on_server.contains_key(THEME));
        assert!(stored_on_server.contains_key(FONT_SIZE));
        assert!(stored_on_server.contains_key(UI_LOCALE));
        assert!(stored_on_server.contains_key(AGENT_MAX_MODEL_ROUNDS));
        assert!(stored_on_server.contains_key(dr_shell::settings::store::KEY_BINDINGS));
        assert!(!stored_on_server.contains_key(TEXT_SIZE));
        assert!(!stored_on_server.contains_key(CRASH_REPORTS));
        assert!(!stored_on_server.contains_key(AGENT_PROVIDER));
        assert!(!stored_on_server.contains_key(AGENT_MODEL));
        assert!(!stored_on_server.contains_key("shelf.cover_style"));

        // Device B syncs and receives all account-synced settings, while keeping its own device settings.
        let mut file_b = SettingsFile::in_memory();
        let out_b = sync_preferences_blocking(&svc_b, &mut file_b).expect("sync b");
        assert!(out_b.supported);
        assert_eq!(file_b.get(THEME), Value::from("dark"));
        assert_eq!(file_b.number(FONT_SIZE), 21.0);
        assert_eq!(file_b.get(UI_LOCALE), Value::from("ja"));
        assert_eq!(file_b.get(AGENT_MAX_MODEL_ROUNDS), Value::from(80));
        assert_eq!(file_b.key_bindings()["goBack"], Value::from("cmd-alt-k"));
        // Device B's device-only settings remain at their local defaults:
        assert_eq!(file_b.get(TEXT_SIZE), Value::from("standard"));
        assert_eq!(file_b.get(AGENT_PROVIDER), Value::from("deepseek"));
    }

    /// SET-049: signing in on a phone turned its prose into a computer's,
    /// and putting the style back sent the computer's numbers as a choice.
    /// SET-046: a synced key that another command has is not taken.
    #[test]
    fn what_nobody_chose_stays_each_devices_own() {
        use dr_shell::settings::{
            registry::{FONT_SIZE, LINE_HEIGHT, UI_LOCALE},
            store::KEY_BINDINGS,
        };
        use serde_json::json;

        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let email = "phone@example.test";
        let device = |dir: &TempDir| {
            AccountService::new(
                server.config(),
                dir.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("a device")
        };
        let (dir_a, dir_b) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let (phone, computer) = (device(&dir_a), device(&dir_b));
        phone
            .sign_up_email("Author", email, "prefs-password-123")
            .expect("sign up");
        computer
            .sign_in_email(email, "prefs-password-123")
            .expect("sign in");
        let own = |file: &SettingsFile, key| file.stored(registry::find(key).unwrap(), None);

        let (mut on_phone, mut on_computer) =
            (SettingsFile::in_memory(), SettingsFile::in_memory());
        for _ in 0..2 {
            sync_preferences_blocking(&phone, &mut on_phone).unwrap();
            sync_preferences_blocking(&computer, &mut on_computer).unwrap();
        }
        assert_eq!(own(&on_phone, FONT_SIZE), None, "the phone's own size");
        assert_eq!(own(&on_phone, LINE_HEIGHT), None);

        // Chosen on the computer: the phone takes it.
        on_computer.set(FONT_SIZE, json!(21), None).unwrap();
        sync_preferences_blocking(&computer, &mut on_computer).unwrap();
        sync_preferences_blocking(&phone, &mut on_phone).unwrap();
        assert_eq!(on_phone.number(FONT_SIZE), 21.0);

        // Put back on the phone: each has its own again.
        on_phone.reset(FONT_SIZE, None);
        for _ in 0..2 {
            sync_preferences_blocking(&phone, &mut on_phone).unwrap();
            sync_preferences_blocking(&computer, &mut on_computer).unwrap();
        }
        assert_eq!(own(&on_phone, FONT_SIZE), None);
        assert_eq!(own(&on_computer, FONT_SIZE), None);

        // X-jny-14: 「跟随系统」 chosen on one: neither has a language of its
        // own, so each goes by its system.
        on_computer.set(UI_LOCALE, json!("ja"), None).unwrap();
        sync_preferences_blocking(&computer, &mut on_computer).unwrap();
        sync_preferences_blocking(&phone, &mut on_phone).unwrap();
        assert_eq!(own(&on_phone, UI_LOCALE), Some(json!("ja")));
        on_phone.reset(UI_LOCALE, None);
        for _ in 0..2 {
            sync_preferences_blocking(&phone, &mut on_phone).unwrap();
            sync_preferences_blocking(&computer, &mut on_computer).unwrap();
        }
        assert_eq!(own(&on_phone, UI_LOCALE), None);
        assert_eq!(own(&on_computer, UI_LOCALE), None);

        // ⌘W closes a tab: no synced binding takes it from there.
        apply_synced_preference(
            &mut on_computer,
            KEY_BINDINGS,
            &json!({"goBack": "secondary-w", "goForward": "alt-secondary-k"}),
        );
        let keys = on_computer.key_bindings();
        assert_eq!(keys.get("goBack"), None);
        assert_eq!(keys["goForward"], "alt-secondary-k");

        // X-w1-6: it is the account's all the same. Another shortcut set here
        // is sent with it, and only one of its own takes its place.
        let sent = |file: &SettingsFile| read_synced_preference(file, KEY_BINDINGS).unwrap();
        on_computer.set_key_binding("goForward", Some("alt-secondary-j"));
        assert_eq!(
            sent(&on_computer),
            json!({"goBack": "secondary-w", "goForward": "alt-secondary-j"})
        );
        on_computer.set_key_binding("goBack", Some("alt-secondary-h"));
        on_computer.set_key_binding("goBack", None);
        assert_eq!(
            sent(&on_computer),
            json!({"goForward": "alt-secondary-j"}),
            "put back here, it is put back"
        );
        apply_synced_preference(
            &mut on_computer,
            KEY_BINDINGS,
            &json!({"goBack": "secondary-w"}),
        );
        assert_eq!(sent(&on_computer), json!({"goBack": "secondary-w"}));
        on_computer.reset_key_bindings();
        assert_eq!(sent(&on_computer), json!({}));
    }

    /// M37 over a bag a 0.1 client filled (its key names, `preference-fields.ts`):
    /// this client takes the mapped values for keys that hold no change of
    /// its own, newest change winning, and leaves every 0.1 entry as it was.
    #[test]
    fn the_01_clients_synced_preferences_are_adopted_and_left_in_the_bag() {
        use dr_account::{PreferenceWrite, RemotePreference, UNCHANGED_AT};
        use dr_shell::settings::registry::{
            AGENT_MAX_MODEL_ROUNDS, AUTO_IMMERSIVE, FONT_SIZE, LINE_HEIGHT, PAGE_WIDTH,
            PARAGRAPH_INDENT, PARAGRAPH_SPACING, THEME, TYPEWRITER, TYPEWRITER_POSITION, UI_LOCALE,
        };
        use dr_shell::settings::store::KEY_BINDINGS;
        use serde_json::{Value, json};

        let email = "old-prefs@example.test";
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp_old = TempDir::new().expect("tempdir 0.1");
        let tmp_a = TempDir::new().expect("tempdir a");
        let tmp_b = TempDir::new().expect("tempdir b");
        let service = |dir: &TempDir| {
            AccountService::new(
                server.config(),
                dir.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("service")
        };
        let (svc_old, svc_a, svc_b) = (service(&tmp_old), service(&tmp_a), service(&tmp_b));
        svc_old
            .sign_up_email("Author", email, "old-prefs-password-123")
            .expect("sign up");
        svc_a
            .sign_in_email(email, "old-prefs-password-123")
            .expect("sign in a");
        svc_b
            .sign_in_email(email, "old-prefs-password-123")
            .expect("sign in b");

        // The bag as a 0.1 client leaves it: every synced field, the
        // untouched ones seeded at `UNCHANGED_AT`, its full shortcut map.
        let at = "2026-10-20T09:00:00.000Z";
        let write = |key: &str, value: Value, changed_at: &str| PreferenceWrite {
            key: key.into(),
            value,
            changed_at: changed_at.into(),
        };
        let bindings = json!({
            "closeActiveTab": "Mod+W", "findInEditor": "Mod+F", "globalSearch": "Mod+Shift+F",
            "saveCurrentEditor": "Mod+S", "goBack": "Mod+Alt+B", "goForward": "Mod+]",
            "prevTab": "Mod+Alt+ArrowLeft", "nextTab": "Mod+Alt+ArrowRight",
            "toggleBottomTimeline": "Mod+J", "toggleImmersiveWriting": "Mod+Shift+Enter",
            "newEntity": "Mod+,", "closeProject": "Mod+Shift+W"
        });
        let old_bag = [
            write("themeMode", json!("dark"), at),
            write("accentColor", json!("#aa5500"), at),
            write("agentEditRevealAnimation", json!(true), UNCHANGED_AT),
            write("bodyFontSize", json!(19), at),
            write("lineHeight", json!(1.7), at),
            write("paragraphIndent", json!("two"), at),
            write("editorIndentStep", json!(2), UNCHANGED_AT),
            write("paragraphSpacing", json!(2.8), at),
            write("maxLineWidth", json!(840), at),
            write("autoImmersiveWriting", json!(false), UNCHANGED_AT),
            write("typewriterMode", json!(true), at),
            write("typewriterPosition", json!(60), UNCHANGED_AT),
            write("caretColor", json!("#6b7fa6"), UNCHANGED_AT),
            write("entityLinkColorMode", json!("contextual"), UNCHANGED_AT),
            write("autoElementLinkEnabled", json!(true), UNCHANGED_AT),
            write("uiLocale", json!("ja"), at),
            write("agentTurnIterationLimit", Value::Null, at),
            write("shortcutBindings", bindings, at),
        ];
        let origin = server.origin();
        let token = svc_old.current_token().expect("0.1 token");
        svc_old
            .client()
            .put_preferences(&origin, &token, &old_bag)
            .expect("the 0.1 client's bag");
        // Another device of this client already chose a line height.
        svc_old
            .client()
            .put_preferences(
                &origin,
                &token,
                &[write(LINE_HEIGHT, json!(1.3), "2026-11-01T09:00:00.000Z")],
            )
            .expect("a change of this client");
        let old_entries = |bag: &BTreeMap<String, RemotePreference>| -> String {
            let old: BTreeMap<&String, &RemotePreference> = bag
                .iter()
                .filter(|(k, _)| old_bag.iter().any(|w| &w.key == *k))
                .collect();
            assert_eq!(old.len(), old_bag.len(), "no 0.1 entry is removed");
            serde_json::to_string(&old).unwrap()
        };
        let before = old_entries(&server.preferences_for(email));

        // Device A: changed its font size here before signing in.
        let mut file_a = SettingsFile::in_memory();
        file_a.set(FONT_SIZE, json!(22), None).unwrap();
        let out = sync_preferences_blocking(&svc_a, &mut file_a).expect("sync a");
        assert!(out.supported);
        assert_eq!(file_a.get(THEME), json!("dark"));
        assert_eq!(file_a.number(FONT_SIZE), 22.0, "a newer change here wins");
        assert_eq!(
            file_a.number(LINE_HEIGHT),
            1.3,
            "a change of this client wins"
        );
        assert_eq!(file_a.get(PARAGRAPH_INDENT), json!("two"));
        assert_eq!(
            file_a.number(PARAGRAPH_SPACING),
            2.5,
            "clamped to this range"
        );
        assert_eq!(file_a.number(PAGE_WIDTH), 840.0);
        assert!(file_a.bool(TYPEWRITER));
        assert_eq!(
            file_a.number(TYPEWRITER_POSITION),
            50.0,
            "an untouched 0.1 seed is no change"
        );
        assert!(!file_a.bool(AUTO_IMMERSIVE));
        assert_eq!(file_a.get(UI_LOCALE), json!("ja"));
        assert_eq!(
            file_a.get(AGENT_MAX_MODEL_ROUNDS),
            Value::Null,
            "no cap stays no cap"
        );
        let keys = file_a.key_bindings();
        assert_eq!(keys["goBack"], "alt-secondary-b");
        assert!(
            !keys.contains_key("newEntity"),
            "⌘, opens the settings here: the default stays"
        );
        assert_eq!(keys.len(), 1);
        assert!(!has_pending_synced_preferences(&file_a));

        let bag = server.preferences_for(email);
        assert_eq!(old_entries(&bag), before, "every 0.1 entry byte for byte");
        assert_eq!(bag[THEME].value, json!("dark"));
        assert_eq!(bag[THEME].changed_at, at);
        assert_eq!(bag[FONT_SIZE].value, json!(22.0));
        assert_eq!(bag[PARAGRAPH_SPACING].value, json!(2.5));
        assert_eq!(bag[AGENT_MAX_MODEL_ROUNDS].value, Value::Null);
        assert_eq!(
            bag[KEY_BINDINGS].value,
            json!({"goBack": "alt-secondary-b"})
        );

        // Device B finds them under this client's names.
        let mut file_b = SettingsFile::in_memory();
        sync_preferences_blocking(&svc_b, &mut file_b).expect("sync b");
        assert_eq!(file_b.get(THEME), json!("dark"));
        assert_eq!(file_b.number(FONT_SIZE), 22.0);
        assert_eq!(file_b.get(AGENT_MAX_MODEL_ROUNDS), Value::Null);
        assert_eq!(file_b.key_bindings()["goBack"], "alt-secondary-b");

        // Taken once: the 0.1 client changing its theme later is not taken,
        // and its entry is still not touched.
        svc_old
            .client()
            .put_preferences(
                &origin,
                &token,
                &[write(
                    "themeMode",
                    json!("light"),
                    "2026-11-20T09:00:00.000Z",
                )],
            )
            .expect("a later 0.1 change");
        let later = old_entries(&server.preferences_for(email));
        sync_preferences_blocking(&svc_a, &mut file_a).expect("sync a again");
        assert_eq!(file_a.get(THEME), json!("dark"));
        assert_eq!(old_entries(&server.preferences_for(email)), later);
    }

    #[test]
    fn sync_status_hover_copy_and_action_labels_cover_all_states() {
        use dr_i18n::Locale;
        use dr_sync::{SyncCornerState, SyncProblem, SyncStatusAction};

        for locale in [Locale::ZhCn, Locale::En] {
            for state in [
                SyncCornerState::Syncing,
                SyncCornerState::Retrying,
                SyncCornerState::Offline,
                SyncCornerState::Problem(SyncProblem::NotStarted),
                SyncCornerState::Problem(SyncProblem::Reauth),
                SyncCornerState::Problem(SyncProblem::Quota),
                SyncCornerState::Problem(SyncProblem::Failing),
            ] {
                let copy = sync_status_copy(state, locale);
                assert!(!copy.title.is_empty());
                assert!(!copy.detail.is_empty());
            }
            assert!(
                !sync_status_copy(SyncCornerState::Paused, locale)
                    .title
                    .is_empty()
            );
            for action in [
                SyncStatusAction::Retry,
                SyncStatusAction::SignIn,
                SyncStatusAction::OpenSettings,
            ] {
                assert!(!sync_action_label(action, locale).is_empty());
            }
        }
    }

    /// 2026-12-17 作者定 (0.1's card and bell): the corner's hover card reads
    /// 「N 项待同步」 offline with something waiting, 「错误代码 · 连续 N 次」
    /// while failing; a problem's pinned bell row gives way to an ordinary
    /// 「同步已恢复」 once it is resolved, unless Hosted is off by then.
    #[gpui::test]
    fn the_hover_card_reads_and_a_recovery_is_told(cx: &mut TestAppContext) {
        use dr_shell::notifications::{Notifications, Source};
        use dr_sync::{SyncBookHealthSnapshot, SyncCornerState, SyncHealthSnapshot, SyncProblem};

        cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            let ps = keys::paper_sync::OFFLINE_PENDING;
            let health = SyncHealthSnapshot {
                hosted_enabled: true,
                ..Default::default()
            };
            assert_eq!(
                sync_status_reading(SyncCornerState::Offline, &health, None, 3, cx),
                Some(tf(cx, ps, &[("count", &3usize)]))
            );
            assert_eq!(
                sync_status_reading(SyncCornerState::Offline, &health, None, 0, cx),
                None
            );

            let mut failing = SyncHealthSnapshot {
                hosted_enabled: true,
                library_failed_cycles: 4,
                library_failing_since_ms: Some(1_000),
                last_error_code: Some("SERVER_ERROR".into()),
                ..Default::default()
            };
            failing.books.insert(
                "b1".into(),
                SyncBookHealthSnapshot {
                    consecutive_failed_cycles: 6,
                    ..Default::default()
                },
            );
            let fc = keys::paper_sync::FAILING_CODE;
            let state = SyncCornerState::Problem(SyncProblem::Failing);
            assert_eq!(
                sync_status_reading(state, &failing, Some("b1"), 0, cx),
                Some(tf(cx, fc, &[("code", &"SERVER_ERROR"), ("count", &6u32)]))
            );
            let mut no_code = failing.clone();
            no_code.last_error_code = None;
            assert_eq!(
                sync_status_reading(state, &no_code, None, 0, cx),
                Some(tf(
                    cx,
                    fc,
                    &[("code", &"SYNC_CYCLE_FAILED"), ("count", &4u32)]
                ))
            );
            assert_eq!(
                sync_status_reading(SyncCornerState::Syncing, &failing, None, 3, cx),
                None
            );

            let rows = |cx: &App| -> Vec<(String, bool)> {
                Notifications::items(cx)
                    .iter()
                    .filter(|n| n.source == Source::Sync)
                    .map(|n| (n.text.to_string(), n.pinned))
                    .collect()
            };
            let restored = t(cx, keys::paper_sync::RESTORED).to_string();
            let recovered = SyncHealthSnapshot {
                hosted_enabled: true,
                ..Default::default()
            };

            reconcile_sync_problem_notifications(&failing, 5_000, None, cx);
            let pinned = rows(cx);
            assert_eq!(pinned.len(), 1);
            assert!(pinned[0].1, "a problem's row is pinned");
            reconcile_sync_problem_notifications(&recovered, 6_000, None, cx);
            assert_eq!(rows(cx), vec![(restored.clone(), false)]);
            // Nothing new resolved: told once.
            reconcile_sync_problem_notifications(&recovered, 7_000, None, cx);
            assert_eq!(rows(cx).len(), 1);
            // Gone and back again: still one line (X-r4a-4).
            reconcile_sync_problem_notifications(&failing, 7_200, None, cx);
            reconcile_sync_problem_notifications(&recovered, 7_400, None, cx);
            assert_eq!(rows(cx), vec![(restored.clone(), false)]);

            // Hosted off by the time it resolved: nothing to tell.
            reconcile_sync_problem_notifications(&failing, 8_000, None, cx);
            reconcile_sync_problem_notifications(&SyncHealthSnapshot::default(), 9_000, None, cx);
            assert_eq!(rows(cx), vec![(restored.clone(), false)]);

            // Paused is not back either.
            reconcile_sync_problem_notifications(&failing, 10_000, None, cx);
            let paused = SyncHealthSnapshot {
                paused: true,
                ..recovered.clone()
            };
            reconcile_sync_problem_notifications(&paused, 11_000, None, cx);
            assert_eq!(rows(cx), vec![(restored, false)]);
        });
    }

    /// 2026-12-17 作者定 (0.1's restore row): Settings › Account says the
    /// account's books are coming down and how far, while they do.
    #[gpui::test]
    fn settings_account_shows_the_books_coming_down(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        );
        svc.sign_up_email("林昭", "restore@example.test", "correct-horse-battery")
            .expect("sign up");
        let status = cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc.clone()), cx);
            apply_account_state(svc.state(), cx);
            fake_sync_control(cx).0
        });
        {
            let mut st = status.borrow_mut();
            st.syncing = true;
            st.restore = Some(dr_shell::sync::RestoreProgress {
                done_bytes: 512 << 10,
                total_bytes: 2 << 20,
            });
        }
        let window = cx.add_window(AccountSettingsView::new);
        let mut vcx = gpui::VisualTestContext::from_window(*window, cx);
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("account-sync-restore").is_some());

        status.borrow_mut().restore = None;
        vcx.update(|window, _| window.refresh());
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("account-sync-restore").is_none());
    }

    #[gpui::test]
    fn changing_account_scoped_setting_in_settings_schedules_preference_sync_without_device_noise(
        cx: &mut TestAppContext,
    ) {
        use dr_shell::settings::registry::{
            AGENT_MODEL, AGENT_PROVIDER, CRASH_REPORTS, FONT_SIZE, REDUCE_MOTION, TEXT_SIZE, THEME,
        };
        use serde_json::Value;

        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        );
        svc.sign_up_email("Author", "live-prefs@example.test", "prefs-password-123")
            .expect("sign up");
        let signed_in_state = svc.state();

        cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc.clone()), cx);
            apply_account_state(signed_in_state, cx);
        });

        // Wait for the initial sign-in preference sync round to settle.
        cx.run_until_parked();
        let baseline_scheduled =
            cx.update(|cx| cx.global::<Service>().preference_sync_scheduled_count());

        // Device-scoped, BYOK, layout, and device-memory mutations must NOT
        // schedule account preference sync.
        cx.update(|cx| {
            Settings::update(cx, |f| f.set(TEXT_SIZE, Value::from("large"), None).ok());
            Settings::update(cx, |f| f.set(REDUCE_MOTION, Value::from(true), None).ok());
            Settings::update(cx, |f| f.set(CRASH_REPORTS, Value::from(false), None).ok());
            Settings::update(cx, |f| {
                f.set(AGENT_PROVIDER, Value::from("anthropic"), None).ok()
            });
            Settings::update(cx, |f| {
                f.set(AGENT_MODEL, Value::from("claude-sonnet"), None).ok()
            });
            Settings::set_device_memory(cx, "shelf.cover_style", Some(Value::from("topo")));
        });
        assert_eq!(
            cx.update(|cx| cx.global::<Service>().preference_sync_scheduled_count()),
            baseline_scheduled,
            "device-only and BYOK settings must not trigger schedule_preference_sync"
        );

        // Editing account-scoped settings schedules debounced preference sync
        // immediately and uploads them after the 1s debounce window.
        cx.update(|cx| {
            Settings::update(cx, |f| f.set(THEME, Value::from("dark"), None).ok());
            Settings::update(cx, |f| f.set(FONT_SIZE, Value::from(20.0), None).ok());
            Settings::update(cx, |f| f.set_key_binding("goBack", Some("cmd-alt-b")));
        });
        assert_eq!(
            cx.update(|cx| cx.global::<Service>().preference_sync_scheduled_count()),
            baseline_scheduled + 3,
            "each account-scoped setting change schedules debounced preference sync"
        );

        cx.executor()
            .advance_clock(PREFERENCE_SYNC_DEBOUNCE + Duration::from_millis(200));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let prefs = server.preferences_for("live-prefs@example.test");
            if prefs.contains_key(THEME)
                && prefs.contains_key(FONT_SIZE)
                && prefs.contains_key(dr_shell::settings::store::KEY_BINDINGS)
            {
                assert_eq!(prefs[THEME].value, Value::from("dark"));
                assert_eq!(prefs[FONT_SIZE].value, Value::from(20.0));
                assert_eq!(
                    prefs[dr_shell::settings::store::KEY_BINDINGS].value["goBack"],
                    Value::from("cmd-alt-b")
                );
                assert!(!prefs.contains_key(TEXT_SIZE));
                assert!(!prefs.contains_key(AGENT_PROVIDER));
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for debounced preference sync upload"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// M35: a sign-in whose library swap fails leaves the account bar and
    /// Settings › Account on the library that is open, with a toast; the
    /// session inside stays the new account. A later swap to that account's
    /// library (the sync supervisor's retry) brings the bar along without
    /// starting another preference sync.
    #[gpui::test]
    fn a_failed_library_swap_keeps_the_account_bar_on_the_open_library(cx: &mut TestAppContext) {
        use std::cell::Cell;

        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        );
        svc.sign_up_email("Alice", "alice-swap@example.test", "correct-horse-alice")
            .expect("sign up");
        let local_dir = svc.sign_out().expect("back to local").active_library_dir;
        let local = dr_workspace::Workspace::open_dir(&local_dir, "0.2.0-dev").unwrap();

        // Every library release is refused until the test lets it through.
        let refuse = Rc::new(Cell::new(true));
        cx.update(|cx| {
            let _ = dr_ui::init(cx);
            dr_shell::init(
                shell_info(),
                Services {
                    library: Some(local),
                    ..Services::default()
                },
                SettingsFile::in_memory(),
                cx,
            );
            let refuse = refuse.clone();
            dr_shell::release::before_release(cx, move |_| {
                let refused = refuse.get();
                Box::pin(async move {
                    if refused {
                        Err("simulated release failure".to_owned())
                    } else {
                        Ok(())
                    }
                })
            });
            init(Service::with_service(svc.clone()), cx);
        });
        cx.run_until_parked();
        let workspace = cx.add_window(dr_shell::Workspace::new);
        let settings = cx.add_window(AccountSettingsView::new);
        cx.run_until_parked();

        let open_root = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                cx.global::<Services>()
                    .library
                    .as_ref()
                    .map(|ws| ws.library().paths().root.clone())
            })
        };
        let wait_until = |cx: &mut TestAppContext, what: &str, done: &dyn Fn(&mut App) -> bool| {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                cx.run_until_parked();
                if cx.update(done) {
                    return;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "timed out waiting for {what}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        };

        // Sign in: the session is Alice's and her library is wanted, but the
        // swap is refused.
        let alice = svc
            .sign_in_email("alice-swap@example.test", "correct-horse-alice")
            .expect("sign in");
        let alice_dir = alice.active_library_dir.clone();
        let alice_id = alice.user.as_ref().expect("user").id.clone();
        let alice_token = svc.current_token().expect("token");
        assert_ne!(alice_dir, local_dir);
        cx.update(|cx| {
            apply_account_state(alice, cx);
            assert_eq!(
                dr_shell::account::display_name(cx),
                t(cx, keys::common::LOCAL),
                "the bar waits for the swap"
            );
        });
        let failed = cx.update(|cx| t(cx, keys::settings::hosted::LIBRARY_SWITCH_FAILED));
        wait_until(cx, "the failed swap's toast", &|cx| {
            workspace
                .read_with(cx, |ws, _| ws.toast.as_ref().map(|t| t.text.clone()))
                .ok()
                .flatten()
                .is_some()
        });
        assert_eq!(
            workspace
                .read_with(cx, |ws, _| ws.toast.as_ref().map(|t| t.text.clone()))
                .unwrap(),
            Some(failed)
        );
        assert_eq!(open_root(cx), Some(local_dir.clone()));
        cx.update(|cx| {
            assert_eq!(
                dr_shell::account::display_name(cx),
                t(cx, keys::common::LOCAL)
            );
            assert_eq!(
                dr_shell::account::menu_aria_label(cx),
                t(cx, keys::user_menu::LOCAL_MENU)
            );
            let (shown, avatar, _) = shown_account_state(cx);
            assert_eq!(shown.status, SessionStatus::SignedOut);
            assert!(shown.user.is_none() && avatar.is_none());
            // The session inside is untouched: still Alice's.
            let state = &cx.global::<Service>().state;
            assert_eq!(state.status, SessionStatus::Connected);
            assert_eq!(state.active_library_dir, alice_dir);
        });
        settings
            .update(cx, |view, _, _| {
                assert_eq!(view.last_synced_user_id(), None)
            })
            .unwrap();
        assert_eq!(svc.current_token().as_deref(), Some(alice_token.as_str()));
        assert_eq!(
            dr_account::LibraryRegistry::load_or_init(tmp.path())
                .unwrap()
                .active_library_dir(tmp.path()),
            alice_dir
        );

        // The supervisor's retry: a plain library replace to Alice's library,
        // not through `apply_account_state`. Forget the sign-in's sync round
        // first, so a new one would show.
        cx.update(|cx| cx.global_mut::<Service>().preference_sync_task = None);
        refuse.set(false);
        let retry_dir = alice_dir.clone();
        cx.update(|cx| {
            dr_shell::library::replace(
                cx,
                move |_, options| {
                    dr_store::Library::open(&retry_dir, options).map_err(|e| e.to_string())
                },
                |res, _| res.expect("the retried swap"),
            );
        });
        wait_until(cx, "the retried swap", &|cx| {
            dr_shell::account::display_name(cx).as_ref() == "Alice"
        });
        assert_eq!(open_root(cx), Some(alice_dir.clone()));
        cx.update(|cx| {
            assert_eq!(
                dr_shell::account::menu_aria_label(cx),
                t(cx, keys::user_menu::ACCOUNT_MENU)
            );
            let svc = cx.global::<Service>();
            assert!(svc.held.is_none(), "the bar no longer waits");
            assert_eq!(shown_account_state(cx).0, svc.state);
            assert!(
                svc.preference_sync_task.is_none(),
                "the bar catching up starts no preference sync"
            );
        });
        settings
            .update(cx, |view, _, _| {
                assert_eq!(view.last_synced_user_id(), Some(alice_id.as_str()))
            })
            .unwrap();

        cx.update(|cx| {
            if let Some(lib) = cx.global::<Services>().library.as_ref() {
                lib.close();
            }
        });
    }

    /// The app opens the library the registry names before it looks for the
    /// session. When that is gone, and whose it was with it, an account's
    /// library is open for a moment: the built-in samples go into the local one
    /// that takes its place, never into the account's, whose next sync would
    /// upload them.
    #[gpui::test]
    fn an_account_library_open_without_its_session_gets_no_samples(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        // Each with a keychain of its own: the second has lost the session.
        let start = || {
            Arc::new(
                AccountService::new(
                    server.config(),
                    tmp.path(),
                    "cc.drifting.next.dev",
                    Arc::new(SecretStore::in_memory()),
                )
                .expect("hosted service"),
            )
        };
        let account_dir = {
            let before = start();
            before
                .sign_up_email("Author", "gone@example.test", "gone-password-123")
                .expect("sign up");
            before.state().active_library_dir
        };
        let books = |dir: &Path| {
            let ws = dr_workspace::Workspace::open_dir(dir, "0.2.0-dev").expect("library");
            let books = ws.library().docs(None, Some("book")).expect("books").len();
            ws.shutdown().unwrap();
            books
        };
        let open = dr_workspace::Workspace::open_dir(&account_dir, "0.2.0-dev").unwrap();
        std::fs::remove_file(tmp.path().join("hosted-profile.json")).expect("the profile");
        let svc = start();
        let local_dir = svc.state().active_library_dir;
        assert_ne!(local_dir, account_dir);

        cx.update(|cx| {
            let _ = dr_ui::init(cx);
            dr_shell::init(
                shell_info(),
                Services {
                    library: Some(open),
                    ..Services::default()
                },
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc), cx);
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            cx.run_until_parked();
            let written = cx.update(|cx| {
                cx.global::<Services>().library.as_ref().is_some_and(|ws| {
                    ws.library().paths().root == local_dir
                        && ws
                            .library()
                            .docs(None, Some("book"))
                            .is_ok_and(|b| b.len() == 2)
                })
            });
            if written {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the local library with its samples"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        cx.update(|cx| {
            if let Some(lib) = cx.global::<Services>().library.as_ref() {
                lib.close();
            }
        });
        assert_eq!(books(&account_dir), 0, "nothing in the account's");
    }

    /// M35: with no library swap pending, the account bar shows `state` as
    /// it is, even one written straight into the `Service` (as a test of
    /// `dr-view-transfer` does) rather than through `apply_account_state`.
    #[gpui::test]
    fn with_no_swap_pending_the_bar_shows_state_as_written(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        );
        svc.sign_up_email("Cleo", "cleo-direct@example.test", "correct-horse-cleo")
            .expect("sign up");
        cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc.clone()), cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(cx.global::<Service>().held.is_none());
            assert_eq!(dr_shell::account::display_name(cx).as_ref(), "Cleo");
        });

        let renamed = svc.update_profile(Some("Cleo Writes"), None).unwrap();
        cx.update(|cx| {
            cx.update_global::<Service, _>(|svc, _| svc.state = renamed.clone());
            assert_eq!(shown_account_state(cx).0, renamed);
            assert_eq!(dr_shell::account::display_name(cx).as_ref(), "Cleo Writes");
            assert_eq!(
                dr_shell::account::author_name(cx).as_deref(),
                Some("Cleo Writes")
            );
        });
    }

    /// M35: a second account state arriving while a sign-in's swap is still
    /// releasing the library leaves the bar waiting, raises no toast of its
    /// own, and the bar follows whatever the held release ends in.
    #[gpui::test]
    fn a_second_state_during_a_held_swap_waits_for_it_to_succeed(cx: &mut TestAppContext) {
        second_state_during_a_held_swap(cx, Ok(()));
    }

    #[gpui::test]
    fn a_second_state_during_a_held_swap_waits_for_it_to_fail(cx: &mut TestAppContext) {
        second_state_during_a_held_swap(cx, Err("simulated release failure".into()));
    }

    fn second_state_during_a_held_swap(cx: &mut TestAppContext, release: Result<(), String>) {
        use std::cell::RefCell;
        use std::task::{Poll, Waker};

        type Gate = Rc<RefCell<(Option<Result<(), String>>, Option<Waker>)>>;

        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        );
        svc.sign_up_email("Bea", "bea-held@example.test", "correct-horse-bea")
            .expect("sign up");
        let local_dir = svc.sign_out().expect("back to local").active_library_dir;
        let local = dr_workspace::Workspace::open_dir(&local_dir, "0.2.0-dev").unwrap();

        // Every library release waits until the test opens the gate with
        // its result.
        let gate: Gate = Rc::default();
        cx.update(|cx| {
            let _ = dr_ui::init(cx);
            dr_shell::init(
                shell_info(),
                Services {
                    library: Some(local),
                    ..Services::default()
                },
                SettingsFile::in_memory(),
                cx,
            );
            let gate = gate.clone();
            dr_shell::release::before_release(cx, move |_| {
                let gate = gate.clone();
                Box::pin(std::future::poll_fn(move |task| {
                    let mut gate = gate.borrow_mut();
                    match gate.0.clone() {
                        Some(result) => Poll::Ready(result),
                        None => {
                            gate.1 = Some(task.waker().clone());
                            Poll::Pending
                        }
                    }
                }))
            });
            init(Service::with_service(svc.clone()), cx);
        });
        cx.run_until_parked();
        let workspace = cx.add_window(dr_shell::Workspace::new);
        cx.run_until_parked();

        // Every toast the workspace raises, in order.
        let toasts: Rc<RefCell<Vec<SharedString>>> = Rc::default();
        let entity = cx.update(|cx| workspace.entity(cx).unwrap());
        cx.update(|cx| {
            let toasts = toasts.clone();
            let mut last = None;
            cx.observe(&entity, move |ws, cx| {
                let now = ws.read(cx).toast.clone();
                if let Some(toast) = now.filter(|t| t.shown)
                    && last.as_ref() != Some(&toast)
                {
                    toasts.borrow_mut().push(toast.text.clone());
                    last = Some(toast);
                }
            })
            .detach();
        });
        let wait_until = |cx: &mut TestAppContext, what: &str, done: &dyn Fn(&mut App) -> bool| {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                cx.run_until_parked();
                if cx.update(done) {
                    return;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "timed out waiting for {what}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let open_root = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                cx.global::<Services>()
                    .library
                    .as_ref()
                    .map(|ws| ws.library().paths().root.clone())
            })
        };

        // The sign-in's swap starts and its release is held; then a second
        // state of the same account arrives (a session refresh).
        let bea = svc
            .sign_in_email("bea-held@example.test", "correct-horse-bea")
            .expect("sign in");
        let bea_dir = bea.active_library_dir.clone();
        cx.update(|cx| apply_account_state(bea, cx));
        cx.run_until_parked();
        assert!(cx.update(|cx| dr_shell::release::is_releasing(cx)));
        let again = svc.state();
        cx.update(|cx| apply_account_state(again, cx));
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(
                dr_shell::account::display_name(cx),
                t(cx, keys::common::LOCAL),
                "the bar waits for the held release"
            );
        });
        assert!(
            toasts.borrow().is_empty(),
            "no toast while the release is held: {:?}",
            toasts.borrow()
        );

        let failed = cx.update(|cx| t(cx, keys::settings::hosted::LIBRARY_SWITCH_FAILED));
        let succeeds = release.is_ok();
        {
            let mut gate = gate.borrow_mut();
            gate.0 = Some(release);
            if let Some(waker) = gate.1.take() {
                waker.wake();
            }
        }
        if succeeds {
            wait_until(cx, "the held swap", &|cx| {
                dr_shell::account::display_name(cx).as_ref() == "Bea"
            });
            assert_eq!(open_root(cx), Some(bea_dir));
            assert!(
                toasts.borrow().is_empty(),
                "no failure toast at any point: {:?}",
                toasts.borrow()
            );
        } else {
            wait_until(cx, "the held swap to fail", &|cx| {
                !dr_shell::release::is_releasing(cx)
            });
            cx.run_until_parked();
            assert_eq!(open_root(cx), Some(local_dir));
            cx.update(|cx| {
                assert_eq!(
                    dr_shell::account::display_name(cx),
                    t(cx, keys::common::LOCAL)
                );
            });
            assert_eq!(
                *toasts.borrow(),
                vec![failed],
                "one failure toast, the first swap's"
            );
        }

        cx.update(|cx| {
            if let Some(lib) = cx.global::<Services>().library.as_ref() {
                lib.close();
            }
        });
    }

    /// What another device changed arrives when the author comes back to the
    /// window (not more than every 30 s), with 「立即同步」, and when a pause
    /// ends; while Hosted sync is paused the account's settings wait too, as
    /// in 0.1.
    #[gpui::test]
    fn coming_back_syncing_now_and_the_end_of_a_pause_bring_the_accounts_settings(
        cx: &mut TestAppContext,
    ) {
        use dr_shell::settings::registry::THEME;
        use serde_json::Value;

        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let (here, there) = (
            TempDir::new().expect("tempdir"),
            TempDir::new().expect("tempdir"),
        );
        let device = |dir: &TempDir| {
            Arc::new(
                AccountService::new(
                    server.config(),
                    dir.path(),
                    "cc.drifting.next.dev",
                    Arc::new(SecretStore::in_memory()),
                )
                .expect("hosted service"),
            )
        };
        let (svc, other) = (device(&here), device(&there));
        let (email, password) = ("back@example.test", "prefs-password-123");
        svc.sign_up_email("Author", email, password)
            .expect("sign up");
        other.sign_in_email(email, password).expect("sign in");
        let signed_in = svc.state();
        let account = signed_in.user.as_ref().expect("account").id.clone();
        // The other device's author picks a theme.
        let there_picks = |theme: &str| {
            let ledger = dr_account::PreferenceLedger {
                account_id: Some(account.clone()),
                entries: BTreeMap::from([(
                    THEME.to_owned(),
                    dr_account::PreferenceLedgerEntry {
                        changed_at: current_iso_timestamp(),
                        pending: true,
                    },
                )]),
                ..Default::default()
            };
            let values = BTreeMap::from([(THEME.to_owned(), Value::from(theme))]);
            other
                .sync_preferences(&[THEME], &values, &ledger)
                .expect("the other device's change");
            assert_eq!(server.preferences_for(email)[THEME].value, theme);
        };
        let theme = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            cx.update(|cx| Settings::read(cx).get(THEME))
        };

        let (status, _) = cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc.clone()), cx);
            let control = fake_sync_control(cx);
            apply_account_state(signed_in, cx);
            control
        });
        cx.run_until_parked();

        there_picks("dark");
        cx.update(pull_preferences_in_front);
        assert_ne!(theme(cx), "dark", "just asked");
        cx.executor().advance_clock(PREFERENCE_FOCUS_INTERVAL);
        cx.update(pull_preferences_in_front);
        assert_eq!(theme(cx), "dark", "back after a while");

        there_picks("light");
        cx.update(sync_now);
        assert_eq!(theme(cx), "light", "立即同步");

        let pause = |on: bool, cx: &mut TestAppContext| {
            status.borrow_mut().paused = on;
            cx.update(dr_shell::sync::notify_status_changed);
        };
        pause(true, cx);
        there_picks("dark");
        cx.executor().advance_clock(PREFERENCE_PULL_INTERVAL);
        cx.update(pull_preferences_in_front);
        assert_eq!(theme(cx), "light", "paused");
        pause(false, cx);
        assert_eq!(theme(cx), "dark", "the pause is over");

        // Changed here and put back after the other device's change: what the
        // author settled on last stays, and goes to the account.
        there_picks("light");
        std::thread::sleep(Duration::from_millis(5));
        cx.update(|cx| {
            for theme in ["light", "dark"] {
                Settings::update(cx, |f| f.set(THEME, Value::from(theme), None).ok());
            }
            sync_preferences_now(cx);
        });
        assert_eq!(theme(cx), "dark", "put back here last");
        assert_eq!(server.preferences_for(email)[THEME].value, "dark");
    }

    /// A sync control whose status the test sets, counting 「立即同步」.
    pub(crate) fn fake_sync_control(
        cx: &mut App,
    ) -> (
        Rc<std::cell::RefCell<dr_shell::sync::SyncUiStatus>>,
        Rc<std::cell::Cell<usize>>,
    ) {
        let status = Rc::new(std::cell::RefCell::new(dr_shell::sync::SyncUiStatus {
            hosted_enabled: true,
            connected: true,
            ..Default::default()
        }));
        let sync_now = Rc::new(std::cell::Cell::new(0));
        dr_shell::sync::set_control_hook(
            cx,
            dr_shell::sync::SyncControl {
                status: Rc::new({
                    let status = Rc::clone(&status);
                    move |_| status.borrow().clone()
                }),
                sync_now: Rc::new({
                    let sync_now = Rc::clone(&sync_now);
                    move |_| sync_now.set(sync_now.get() + 1)
                }),
                set_paused: Rc::new(|_, _| {}),
                fetch_usage: Rc::new(|_| None),
            },
        );
        (status, sync_now)
    }

    /// ACC-015: 「传完再退出」 with an upload that ends before everything is
    /// up asks again, with what is left; the sign-out waits for the answer.
    /// A sign-out nobody was asked about does not take the account away from
    /// an upload that is not done.
    #[gpui::test]
    fn an_upload_that_does_not_finish_asks_again(cx: &mut TestAppContext) {
        use std::cell::Cell;

        struct Dropped(Rc<Cell<usize>>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }

        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        );
        svc.sign_up_email("林昭", "upload-again@example.test", "correct-horse-battery")
            .expect("sign up");
        let left = Rc::new(Cell::new(None));
        let dropped = Rc::new(Cell::new(0));
        let status = cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc.clone()), cx);
            apply_account_state(svc.state(), cx);
            let (left, dropped) = (left.clone(), dropped.clone());
            dr_shell::sync::set_before_account_action(cx, move |_| {
                let (left, dropped) = (left.get(), Dropped(dropped.clone()));
                Some(Box::pin(async move {
                    let _dropped = dropped;
                    match left {
                        Some(left) => left,
                        None => std::future::pending().await,
                    }
                }))
            });
            fake_sync_control(cx).0
        });

        // Nothing seemed to be left, so nobody was asked: the upload has a
        // moment, then the author is.
        let window = cx.add_window(AccountSettingsView::new);
        window
            .update(cx, |_, window, cx| request_sign_out(window, cx))
            .expect("window");
        status.borrow_mut().pending_count = 7;
        cx.run_until_parked();
        cx.update(|cx| assert!(cx.global::<Service>().signing_out));
        cx.executor().advance_clock(QUIET_UPLOAD);
        cx.run_until_parked();
        assert_eq!(dropped.get(), 1, "the upload was let go");
        cx.update(|cx| assert!(!cx.global::<Service>().signing_out));
        assert!(svc.current_token().is_some(), "still signed in");

        let closed = Rc::new(Cell::new(false));
        let close: dr_shell::dialogs::Close = Rc::new({
            let closed = Rc::clone(&closed);
            move |_, _| closed.set(true)
        });
        let window = cx.add_window(|_, cx| SignOutDialog::new(61, close, cx));
        let mut vcx = gpui::VisualTestContext::from_window(*window, cx);
        let upload_first = |vcx: &mut gpui::VisualTestContext| {
            vcx.run_until_parked();
            let at = vcx.debug_bounds("sign-out-upload-first").expect("drawn");
            vcx.simulate_click(at.center(), gpui::Modifiers::none());
            vcx.run_until_parked();
        };
        left.set(Some(60));
        upload_first(&mut vcx);
        window
            .update(&mut vcx, |d, _, cx| {
                assert_eq!(d.phase(), SignOutPhase::Asking);
                assert_eq!(
                    d.status_text(cx),
                    tf(cx, keys::auth::sign_out::DEVICE_PENDING, &[("count", &60)])
                );
            })
            .expect("dialog");
        assert!(!closed.get());
        assert!(svc.current_token().is_some(), "still signed in");

        // Everything is up: the answer given goes through.
        left.set(Some(0));
        upload_first(&mut vcx);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !closed.get() {
            assert!(std::time::Instant::now() < deadline, "the sign-out");
            std::thread::sleep(Duration::from_millis(10));
            vcx.run_until_parked();
        }
        assert!(svc.current_token().is_none());
    }

    /// SYN-026: paused, a sign-out nobody was asked about uploads nothing.
    #[gpui::test]
    fn a_paused_sign_out_does_not_upload(cx: &mut TestAppContext) {
        use std::cell::Cell;

        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        );
        svc.sign_up_email("林昭", "paused-out@example.test", "correct-horse-battery")
            .expect("sign up");
        let uploads = Rc::new(Cell::new(0));
        cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc.clone()), cx);
            apply_account_state(svc.state(), cx);
            let uploads = Rc::clone(&uploads);
            dr_shell::sync::set_before_account_action(cx, move |_| {
                uploads.set(uploads.get() + 1);
                Some(Box::pin(async { 0 }))
            });
            fake_sync_control(cx).0.borrow_mut().paused = true;
        });
        let window = cx.add_window(AccountSettingsView::new);
        window
            .update(cx, |_, window, cx| request_sign_out(window, cx))
            .expect("window");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while svc.current_token().is_some() {
            assert!(std::time::Instant::now() < deadline, "the sign-out");
            std::thread::sleep(Duration::from_millis(10));
            cx.run_until_parked();
        }
        assert_eq!(uploads.get(), 0);
    }

    /// X-syn-2: Settings → Account inside the settings panel, which makes
    /// its rows anew each frame: what is typed stays typed, and what the
    /// account uses is asked once and shown.
    #[gpui::test]
    fn the_account_row_of_the_settings_panel_keeps_its_fields(cx: &mut TestAppContext) {
        use std::cell::Cell;

        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        );
        svc.sign_up_email("林昭", "settings-row@example.test", "correct-horse-battery")
            .expect("sign up");
        let asked = Rc::new(Cell::new(0));
        cx.update(|cx| {
            let _ = dr_ui::init(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc.clone()), cx);
            apply_account_state(svc.state(), cx);
            let asked = asked.clone();
            dr_shell::sync::set_control_hook(
                cx,
                dr_shell::sync::SyncControl {
                    status: Rc::new(|_| dr_shell::sync::SyncUiStatus {
                        hosted_enabled: true,
                        connected: true,
                        ..Default::default()
                    }),
                    sync_now: Rc::new(|_| {}),
                    set_paused: Rc::new(|_, _| {}),
                    fetch_usage: Rc::new(move |_| {
                        asked.set(asked.get() + 1);
                        Some(Box::pin(async {
                            Ok(dr_shell::sync::SyncUsage {
                                used_bytes: 1024,
                                quota_bytes: 500 * 1024 * 1024,
                                hard_limit_bytes: 500 * 1024 * 1024,
                            })
                        }))
                    }),
                },
            );
        });
        let (_panel, vcx) = cx.add_window_view(dr_shell::settings::panel::SettingsPanel::new);
        vcx.simulate_resize(gpui::size(px(1200.0), px(1600.0)));
        let draw = |vcx: &mut gpui::VisualTestContext| {
            vcx.run_until_parked();
            vcx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
        };
        let click = |vcx: &mut gpui::VisualTestContext, id: &'static str| {
            draw(vcx);
            let at = vcx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("{id} is drawn"));
            vcx.simulate_click(at.center(), gpui::Modifiers::none());
            draw(vcx);
        };
        click(vcx, "account-display-name");
        vcx.simulate_input("改");
        for _ in 0..5 {
            draw(vcx);
        }
        assert_eq!(asked.get(), 1, "asked once, not each frame");
        assert!(vcx.debug_bounds("account-usage").is_some());
        click(vcx, "account-save-profile");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while svc.state().user.is_none_or(|u| u.name != "林昭改") {
            assert!(std::time::Instant::now() < deadline, "the new name");
            std::thread::sleep(Duration::from_millis(10));
            draw(vcx);
        }
    }

    /// The first start after 0.1 with no network: this device holds the
    /// session and does not know whose it is, so its own library is open. It
    /// asks again by itself until the service answers, and not while the
    /// author is in a book.
    #[gpui::test]
    fn a_session_nobody_answered_for_is_asked_about_again(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let service = |name: &str, secrets: &Arc<SecretStore>| {
            let dir = tmp.path().join(name);
            std::fs::create_dir_all(&dir).expect("data folder");
            Arc::new(
                AccountService::new(
                    server.config(),
                    &dir,
                    "cc.drifting.next.dev",
                    secrets.clone(),
                )
                .expect("hosted service"),
            )
        };
        // Signed in in 0.1: only the session in the keychain is left of it.
        let secrets = Arc::new(SecretStore::in_memory());
        service("old", &secrets)
            .sign_up_email("林昭", "after-0-1@example.test", "correct-horse-battery")
            .expect("sign up");
        let svc = service("new", &secrets);
        server.set_offline(true);
        let ws = dr_workspace::Workspace::open_dir(tmp.path().join("new/library"), "test")
            .expect("library");
        cx.update(|cx| {
            let _ = dr_ui::init(cx);
            dr_shell::init(
                shell_info(),
                Services {
                    library: Some(ws.clone()),
                    ..Services::default()
                },
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc), cx);
        });
        let pass = |cx: &mut TestAppContext, times: usize| {
            for _ in 0..times {
                cx.executor().advance_clock(ASK_AGAIN_LAST);
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let state = |cx: &mut TestAppContext| cx.update(|cx| cx.global::<Service>().state.clone());
        pass(cx, 3);
        assert_eq!(state(cx).status, SessionStatus::Offline);
        assert_eq!(state(cx).user, None);

        // The network is back while the author is in a book.
        let book = "01900000-0000-7000-8000-000000000001".parse();
        ws.set_active_book(Some(book.expect("a book id")));
        pass(cx, 2);
        server.set_offline(false);
        let asked = server.request_count();
        pass(cx, 5);
        assert_eq!(server.request_count(), asked);
        assert_eq!(state(cx).user, None);

        ws.set_active_book(None);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while state(cx).user.is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "the account is known once the service answers"
            );
            pass(cx, 1);
        }
        assert_eq!(state(cx).status, SessionStatus::Connected);
        assert!(state(cx).is_account_library);
    }

    /// 2026-12-17 作者定 (0.1's `SignOutDialog`): 传完再退出 keeps the
    /// dialog open, saying how much is left as it goes down, and 不等了，
    /// 直接退出 signs out without waiting for the upload; 取消 while
    /// uploading stays signed in and lets sync pick up again.
    #[gpui::test]
    fn sign_out_waits_in_the_dialog_counting_down_and_can_stop_waiting(cx: &mut TestAppContext) {
        use std::cell::{Cell, RefCell};
        use std::future::Future;
        use std::task::{Context as TaskContext, Poll};

        /// An upload that never ends unless the test says so.
        struct Never;
        impl Future for Never {
            type Output = usize;
            fn poll(self: std::pin::Pin<&mut Self>, _: &mut TaskContext<'_>) -> Poll<usize> {
                Poll::Pending
            }
        }

        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let origin = server.origin();
        let tmp = TempDir::new().expect("tempdir");
        let svc = Arc::new(
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        );
        svc.sign_up_email("林昭", "upload-first@example.test", "correct-horse-battery")
            .expect("sign up");
        let token = svc.current_token().expect("token");
        let drains = Rc::new(Cell::new(0));
        let (status, sync_now) = cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            init(Service::with_service(svc.clone()), cx);
            apply_account_state(svc.state(), cx);
            let drains = Rc::clone(&drains);
            dr_shell::sync::set_before_account_action(cx, move |_| {
                drains.set(drains.get() + 1);
                Some(Box::pin(Never))
            });
            fake_sync_control(cx)
        });
        status.borrow_mut().pending_count = 3;

        let open = |cx: &mut TestAppContext| {
            let closed = Rc::new(Cell::new(false));
            let close: dr_shell::dialogs::Close = Rc::new({
                let closed = Rc::clone(&closed);
                move |_, _| closed.set(true)
            });
            let window = cx.add_window(|_, cx| SignOutDialog::new(3, close, cx));
            let vcx = gpui::VisualTestContext::from_window(*window, cx);
            (window, vcx, closed)
        };
        let click = |vcx: &mut gpui::VisualTestContext, id: &'static str| {
            vcx.run_until_parked();
            let at = vcx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("{id} is drawn"));
            vcx.simulate_click(at.center(), gpui::Modifiers::none());
            vcx.run_until_parked();
        };

        // 取消 while uploading: still signed in, sync picks up again.
        let (window, mut vcx, closed) = open(cx);
        click(&mut vcx, "sign-out-upload-first");
        window
            .update(&mut vcx, |d, _, _| {
                assert_eq!(d.phase(), SignOutPhase::Uploading)
            })
            .expect("dialog");
        assert!(!closed.get(), "the dialog stays while it uploads");
        click(&mut vcx, "sign-out-cancel");
        assert!(closed.get());
        assert_eq!(sync_now.get(), 1, "sync picks up again");
        assert_eq!(svc.current_token().as_deref(), Some(token.as_str()));

        // 传完再退出, then 不等了，直接退出.
        let (window, mut vcx, closed) = open(cx);
        click(&mut vcx, "sign-out-upload-first");
        assert_eq!(drains.get(), 2);
        let texts = RefCell::new(Vec::new());
        let read = |vcx: &mut gpui::VisualTestContext| {
            window
                .update(vcx, |d, _, cx| texts.borrow_mut().push(d.status_text(cx)))
                .expect("dialog");
        };
        read(&mut vcx);
        status.borrow_mut().pending_count = 1;
        vcx.update(|_, cx| dr_shell::sync::notify_status_changed(cx));
        read(&mut vcx);
        let expected: Vec<SharedString> = vcx.update(|_, cx| {
            [3usize, 1]
                .iter()
                .map(|n| tf(cx, keys::auth::sign_out::DEVICE_UPLOADING, &[("count", n)]))
                .collect()
        });
        assert_eq!(*texts.borrow(), expected);
        assert!(vcx.debug_bounds("sign-out-upload-first").is_none());
        assert!(!closed.get());

        click(&mut vcx, "sign-out-stop-waiting");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !closed.get() {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for the sign-out"
            );
            std::thread::sleep(Duration::from_millis(10));
            vcx.run_until_parked();
        }
        assert_eq!(
            drains.get(),
            2,
            "signing out now does not wait for another upload"
        );
        assert!(svc.current_token().is_none());
        assert!(
            svc.client()
                .get_session(&origin, &token)
                .expect("query session")
                .is_none(),
            "the session was revoked"
        );
    }
}
