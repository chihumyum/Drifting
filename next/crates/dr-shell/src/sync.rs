//! Lower-left paper sync status mark, hover card, bell danger seal, and
//! scheduling hooks between the shell and the app's Hosted Sync runtime
//! (`docs/hosted-sync/sync-status.md`, `docs/design-system/components.md`),
//! plus the sync part of the diagnostic summary feedback attaches
//! ([`diagnostics`]).

use std::f32::consts::TAU;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dr_platform::diagnostics::SyncSnapshot;
use dr_ui::{
    Theme,
    anim::{self, Tween},
    components::{
        menu::{float_shadow, slab_edge},
        overlay::{self, Align, Layer, Place},
    },
    fonts::{Role, weight},
    glass::{self, Ground, Kind as GlassKind, Mode, Spec, Tone},
    sand::{self, Icon},
    style::DrStyled,
    tokens::{Easing, Palette, glass as g, menu as m, motion, radius, space},
    touch,
};
use futures::future::LocalBoxFuture;
use gpui::{
    AnyElement, App, ElementId, Global, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, Task, Window, div, px,
};

use crate::workspace::{Workspace, corner::CORNER_INSET};

/// Dwell delay before opening the sync status hover card (`components.md`).
pub const HOVER_CARD_DWELL: Duration = Duration::from_millis(220);

/// Grace period keeping the hover card open while moving across the gap into it.
const HOVER_CARD_CLOSE_GRACE: Duration = Duration::from_millis(140);

/// Breathing period for active transfers (`1.8s` cosine cycle).
pub const BREATH_PERIOD_SECS: f32 = 1.8;

/// Slow-blink period for automatic background retries (`2.4s` cosine cycle).
pub const BLINK_PERIOD_SECS: f32 = 2.4;

/// Quiet window after the last keystroke before a faded `Syncing` mark returns (`2s`).
pub const TYPING_SETTLE: Duration = Duration::from_millis(2_020);

/// Visual state of the lower-left paper sync mark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarkVisual {
    #[default]
    Hidden,
    BreathingCloud,
    BlinkingCloud,
    LooseSandCloud,
    StillCloud,
    DangerExclamation,
}

/// Click handler for a sync hover-card action row.
pub type MarkActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// One action button at the foot of the sync hover card (`Retry`, `Sign in`, `Open Settings`).
#[derive(Clone)]
pub struct MarkAction {
    pub id: &'static str,
    pub icon: Icon,
    pub label: SharedString,
    pub run: MarkActionCallback,
}

/// Presentation of the paper corner mark and its hover card for the current frame.
#[derive(Clone)]
pub struct MarkSpec {
    pub visual: MarkVisual,
    pub faded_for_typing: bool,
    pub title: SharedString,
    /// Empty where the title says it all.
    pub detail: SharedString,
    pub meta: Option<SharedString>,
    pub progress: Option<f32>,
    pub actions: Vec<MarkAction>,
}

/// UI-facing summary of Hosted Sync runtime state for Settings › Account and dialogs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncUiStatus {
    /// This build has a service to sign in to.
    pub hosted_build: bool,
    pub hosted_enabled: bool,
    pub connected: bool,
    pub paused: bool,
    pub syncing: bool,
    pub retrying: bool,
    pub offline: bool,
    pub reauth_required: bool,
    pub quota_blocked: bool,
    pub init_failed: bool,
    pub pending_count: usize,
    pub completed_cycles: u64,
    pub cursor: u64,
    pub last_sync_ok_ms: Option<u64>,
    pub last_error: Option<String>,
    /// The account's books coming down to this device under way (its first
    /// sync here, a restore): the shelf, Settings › Account and the sign-in
    /// dialog's last step show it (2026-12-17 作者定, as 0.1).
    pub restore: Option<RestoreProgress>,
    /// The account was never read to its end on this device: its books may
    /// not all be here ([`SyncUiStatus::first_read_line`]).
    pub first_read_open: bool,
    /// Records of the cloud this device cannot read yet; it has only their names.
    pub set_aside: usize,
}

impl SyncUiStatus {
    /// What to say where the account's books are looked for while its first
    /// sync here is open, and no [`RestoreProgress`] says more (X-r5and-2:
    /// an empty shelf that says nothing looks like lost books).
    #[must_use]
    pub fn first_read_line(&self, cx: &App) -> Option<SharedString> {
        use dr_i18n::keys::settings::hosted::restore;
        if !self.first_read_open || self.restore.is_some() {
            return None;
        }
        let key = if self.offline {
            restore::UNFINISHED_OFFLINE
        } else if self.retrying {
            restore::UNFINISHED_RETRYING
        } else if self.syncing {
            dr_i18n::keys::auth::sync::TITLE
        } else {
            restore::UNFINISHED
        };
        Some(crate::strings::t(cx, key))
    }

    /// Why a sync is not done, for the sign-in's last step and the settings.
    /// Before the first one came through, what is missing is the account's
    /// books here, not words of this device up there.
    #[must_use]
    pub fn not_done_line(&self, cx: &App) -> SharedString {
        use dr_i18n::keys::settings::hosted;
        let key = match self.first_read_open {
            true if self.offline => hosted::restore::UNFINISHED_OFFLINE,
            true => hosted::restore::UNFINISHED_RETRYING,
            false => hosted::RETRYING,
        };
        crate::strings::t(cx, key)
    }
}

/// How much of what the account holds has come down to this device
/// (`dr_sync::PullProgress`, in bytes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RestoreProgress {
    pub done_bytes: u64,
    pub total_bytes: u64,
}

impl RestoreProgress {
    /// The share that is in, 0–1.
    #[must_use]
    pub fn ratio(&self) -> f32 {
        if self.total_bytes == 0 {
            return 0.0;
        }
        (self.done_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
    }

    /// 「已下载 x / y」.
    #[must_use]
    pub fn line(&self, cx: &App) -> SharedString {
        crate::strings::tf(
            cx,
            dr_i18n::keys::settings::hosted::restore::DOWNLOADING,
            &[
                ("done", &format_storage_bytes(self.done_bytes)),
                ("total", &format_storage_bytes(self.total_bytes)),
            ],
        )
    }
}

/// A size the way the sync copy says it (0.1's `formatStorageBytes`): whole
/// KB under a megabyte, then MB with one decimal under ten.
#[must_use]
pub fn format_storage_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes < 1024 * 1024 {
        return format!("{} KB", (bytes as f64 / 1024.0).round() as u64);
    }
    let megabytes = bytes as f64 / MIB;
    if megabytes < 10.0 {
        format!("{megabytes:.1} MB")
    } else {
        format!("{} MB", megabytes.round() as u64)
    }
}

/// 「Hosted 存储空间不足（已用 x / y），这个附件没有导入。……」: an asset the
/// author added that Hosted's quota turned away (0.1's
/// `hostedQuota.exceeded`).
#[must_use]
pub fn quota_refusal_text(used: u64, quota: u64, cx: &App) -> SharedString {
    crate::strings::tf(
        cx,
        dr_i18n::keys::hosted_quota::EXCEEDED,
        &[
            ("used", &format_storage_bytes(used)),
            ("quota", &format_storage_bytes(quota)),
        ],
    )
}

/// Shows [`quota_refusal_text`] in the window in front. The sync supervisor
/// calls it whenever the library's quota gate turns an asset away, whichever
/// way the asset came in (the material library, prose, an imported book).
pub fn show_quota_refusal(used: u64, quota: u64, cx: &mut App) {
    let text = quota_refusal_text(used, quota, cx);
    crate::workspace::with_workspace(cx, move |ws, _, cx| ws.toast_error(text, cx));
}

/// Set again whenever what [`status`] answers may have changed; views that
/// act on a change (not only draw it) observe it with `observe_global`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatusChanged(pub u64);
impl Global for StatusChanged {}

/// Tells [`StatusChanged`]'s observers that the status moved (the sync
/// supervisor calls it after each runtime snapshot).
pub fn notify_status_changed(cx: &mut App) {
    let next = cx.try_global::<StatusChanged>().map_or(0, |s| s.0) + 1;
    cx.set_global(StatusChanged(next));
}

/// Hosted Sync cloud storage usage & quota snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncUsage {
    pub used_bytes: u64,
    pub quota_bytes: u64,
    pub hard_limit_bytes: u64,
}

pub type SyncStatusFn = Rc<dyn Fn(&App) -> SyncUiStatus>;
pub type SyncNowFn = Rc<dyn Fn(&mut App)>;
pub type SyncSetPausedFn = Rc<dyn Fn(bool, &mut App)>;
pub type SyncFetchUsageFn =
    Rc<dyn Fn(&mut App) -> Option<LocalBoxFuture<'static, Result<SyncUsage, String>>>>;

/// Control hooks registered by the desktop sync supervisor for Settings › Account
/// and the pending-upload sign-out dialog.
pub struct SyncControl {
    pub status: SyncStatusFn,
    pub sync_now: SyncNowFn,
    pub set_paused: SyncSetPausedFn,
    pub fetch_usage: SyncFetchUsageFn,
}

type MarkHookFn = Rc<dyn Fn(Option<&str>, bool, Option<u64>, u64, &App) -> Option<MarkSpec>>;
type BeforeAccountActionFn = Rc<dyn Fn(&mut App) -> Option<LocalBoxFuture<'static, usize>>>;
type HolderReleasedFn = Rc<dyn Fn(&mut App)>;
type DiagnosticsHookFn = Rc<dyn Fn(&App) -> SyncSnapshot>;

struct MarkHook(MarkHookFn);
impl Global for MarkHook {}

struct ControlHook(SyncControl);
impl Global for ControlHook {}

struct DiagnosticsHook(DiagnosticsHookFn);
impl Global for DiagnosticsHook {}

struct BeforeAccountActionHook(BeforeAccountActionFn);
impl Global for BeforeAccountActionHook {}

struct HolderReleasedHook(HolderReleasedFn);
impl Global for HolderReleasedHook {}

/// Registers the evaluator that maps the open book and typing state to a [`MarkSpec`].
pub fn set_mark_hook(
    cx: &mut App,
    hook: impl Fn(Option<&str>, bool, Option<u64>, u64, &App) -> Option<MarkSpec> + 'static,
) {
    cx.set_global(MarkHook(Rc::new(hook)));
}

/// Registers UI control hooks (status, sync now, pause/resume, storage usage).
pub fn set_control_hook(cx: &mut App, control: SyncControl) {
    cx.set_global(ControlHook(control));
}

/// Whether a sync supervisor registered its controls (the app does; a view's
/// own tests may not).
#[must_use]
pub fn has_control(cx: &App) -> bool {
    cx.has_global::<ControlHook>()
}

/// Returns the latest UI-facing sync status, or default inactive status when no
/// supervisor is installed.
#[must_use]
pub fn status(cx: &App) -> SyncUiStatus {
    cx.try_global::<ControlHook>()
        .map(|h| (h.0.status)(cx))
        .unwrap_or_default()
}

/// Number of local changes (docs + assets + purges) waiting to upload.
#[must_use]
pub fn pending_count(cx: &App) -> usize {
    status(cx).pending_count
}

/// Triggers an immediate manual sync cycle (and clears any user pause).
pub fn sync_now(cx: &mut App) {
    if let Some(cb) = cx.try_global::<ControlHook>().map(|h| h.0.sync_now.clone()) {
        cb(cx);
    }
}

/// Pauses or resumes automatic background Hosted Sync cycles.
pub fn set_paused(paused: bool, cx: &mut App) {
    if let Some(cb) = cx
        .try_global::<ControlHook>()
        .map(|h| h.0.set_paused.clone())
    {
        cb(paused, cx);
    }
}

/// Fetches Hosted Sync storage quota usage from the server when connected.
pub fn fetch_usage(cx: &mut App) -> Option<LocalBoxFuture<'static, Result<SyncUsage, String>>> {
    let cb = cx.try_global::<ControlHook>()?.0.fetch_usage.clone();
    cb(cx)
}

/// Registers an optional async drain that runs before signing out (from the
/// sidebar account menu or Settings › Account) while the session token is still valid.
/// It resolves once nothing more can be uploaded, to how many changes are
/// left; dropped, it stops.
pub fn set_before_account_action(
    cx: &mut App,
    hook: impl Fn(&mut App) -> Option<LocalBoxFuture<'static, usize>> + 'static,
) {
    cx.set_global(BeforeAccountActionHook(Rc::new(hook)));
}

/// Registers a callback invoked when open editors or the active book release their holders.
pub fn set_holder_released_hook(cx: &mut App, hook: impl Fn(&mut App) + 'static) {
    cx.set_global(HolderReleasedHook(Rc::new(hook)));
}

/// Registers what the diagnostic summary says about sync: whoever owns the
/// sync runtime does, as it registers the mark. Only counts, flags and
/// stable codes (`dr_platform::diagnostics::SyncSnapshot`).
pub fn set_diagnostics_hook(cx: &mut App, hook: impl Fn(&App) -> SyncSnapshot + 'static) {
    cx.set_global(DiagnosticsHook(Rc::new(hook)));
}

/// The sync part of the diagnostic summary (M39's feedback dialog takes it
/// as it opens): the registered hook's, or a library that does not sync
/// ([`SyncSnapshot::local`]) when nothing registered one.
#[must_use]
pub fn diagnostics(cx: &App) -> SyncSnapshot {
    cx.try_global::<DiagnosticsHook>()
        .map(|h| h.0.clone())
        .map_or_else(SyncSnapshot::local, |h| h(cx))
}

/// Current wall-clock timestamp in Unix milliseconds.
#[must_use]
pub fn current_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn notify_holder_released(cx: &mut App) {
    if let Some(hook) = cx.try_global::<HolderReleasedHook>().map(|h| h.0.clone()) {
        hook(cx);
    }
}

/// Invokes the registered pre-sign-out drain hook (if any) while the current
/// bearer token is still valid, returning a future that resolves once nothing
/// more can be uploaded, to how many changes are left ([`set_before_account_action`]).
pub fn run_before_sign_out(cx: &mut App) -> Option<LocalBoxFuture<'static, usize>> {
    cx.try_global::<BeforeAccountActionHook>()
        .map(|h| h.0.clone())
        .and_then(|h| h(cx))
}

/// Evaluates the registered [`MarkHook`] directly (for tests and inspection).
#[must_use]
pub fn evaluate_mark(
    book_id: Option<&str>,
    is_trailing_pane: bool,
    last_typing_ms: Option<u64>,
    now_ms: u64,
    cx: &App,
) -> Option<MarkSpec> {
    cx.try_global::<MarkHook>()
        .and_then(|h| (h.0)(book_id, is_trailing_pane, last_typing_ms, now_ms, cx))
}

/// Small danger seal worn by the notification bell while any severe sync notice is pinned.
pub fn bell_danger_seal(p: Palette) -> AnyElement {
    div()
        .id("notifications-danger-seal")
        .absolute()
        .top(px(1.0))
        .right(px(1.0))
        .size(px(11.0))
        .rounded_full()
        .bg(p.desk.solid())
        .flex()
        .items_center()
        .justify_center()
        .child(sand::icon(Icon::StatusWarning, 10.0, p.danger.solid()))
        .into_any_element()
}

struct MarkPresence {
    level: Tween,
    visual: MarkVisual,
    epoch: Instant,
}

impl MarkPresence {
    fn new() -> Self {
        Self {
            level: Tween::still(0.0),
            visual: MarkVisual::Hidden,
            epoch: anim::now(),
        }
    }

    fn update_target(&mut self, next: MarkVisual, visible: bool, reduce_motion: bool) {
        let at = anim::now();
        if next != MarkVisual::Hidden {
            self.visual = next;
        }
        let target = if visible && next != MarkVisual::Hidden {
            1.0
        } else {
            0.0
        };
        let dur = if reduce_motion {
            Duration::ZERO
        } else {
            motion::sand::FADE
        };
        self.level.retarget(target, at, dur, Easing::EASE_OUT);
        if self.level.settled(at) && target == 0.0 {
            self.visual = MarkVisual::Hidden;
        }
    }
}

#[derive(Default)]
struct HoverState {
    mark_hovered: bool,
    card_hovered: bool,
    open: bool,
    dwell_task: Option<Task<()>>,
    close_task: Option<Task<()>>,
}

/// Renders the lower-left paper sync mark (`left: 16px, bottom: 16px`) on the
/// leading paper pane (`is_trailing_pane == false`).
pub fn paper_corner(
    ws: &Workspace,
    pane_key: &'static str,
    is_trailing_pane: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if is_trailing_pane {
        return div()
            .id("paper-sync-mark-trailing-hidden")
            .into_any_element();
    }
    // A filled panel covers the paper: the mark goes with it, as the
    // paper's other corner does, instead of standing on the filled panel.
    if ws.fill_covers_paper() {
        return div().id("paper-sync-mark-covered").into_any_element();
    }

    let now_ms = current_time_ms();
    let book_id = (!ws.book_id.is_empty()).then_some(ws.book_id.as_str());
    let spec = evaluate_mark(book_id, false, ws.last_typing_ms, now_ms, cx);

    let theme = Theme::of(window, cx);
    let p = theme.palette;

    let (next_visual, want_visible) = match &spec {
        Some(sp) if sp.visual != MarkVisual::Hidden => (sp.visual, !sp.faded_for_typing),
        _ => (MarkVisual::Hidden, false),
    };

    let presence_entity = window.use_keyed_state(
        ElementId::Name(format!("paper-sync-presence-{pane_key}").into()),
        cx,
        |_, _| MarkPresence::new(),
    );
    let (fade_alpha, active_visual, settled, elapsed_secs) = presence_entity.update(cx, |st, _| {
        st.update_target(next_visual, want_visible, theme.reduce_motion);
        let at = anim::now();
        (
            st.level.value(at),
            st.visual,
            st.level.settled(at),
            at.saturating_duration_since(st.epoch).as_secs_f32(),
        )
    });
    anim::keep_going(!settled, window);

    let hover_entity = window.use_keyed_state(
        ElementId::Name(format!("paper-sync-hover-{pane_key}").into()),
        cx,
        |_, _| HoverState::default(),
    );
    if !want_visible || active_visual == MarkVisual::Hidden {
        hover_entity.update(cx, |h, _| {
            h.mark_hovered = false;
            h.card_hovered = false;
            h.open = false;
            h.dwell_task = None;
            h.close_task = None;
        });
    }

    if fade_alpha <= 0.004 || active_visual == MarkVisual::Hidden {
        return div().id("paper-sync-mark-hidden").into_any_element();
    }

    // The breathing and blinking go on under reduced motion: they say a sync
    // is under way. Only the fade in and out lands at once.
    let animate_periodic = want_visible && !ws.immersive;
    let (icon_el, wave_alpha) = match active_visual {
        MarkVisual::Hidden => return div().id("paper-sync-mark-hidden").into_any_element(),
        MarkVisual::BreathingCloud => {
            let w = if animate_periodic {
                anim::keep_going_within(anim::SLOW_FRAME, window, cx);
                let phase = (elapsed_secs / BREATH_PERIOD_SECS) * TAU;
                0.42 + 0.50 * (0.5 - 0.5 * phase.cos())
            } else {
                0.78
            };
            (
                sand::icon(Icon::Cloud, 16.0, p.muted().solid()).into_any_element(),
                w,
            )
        }
        MarkVisual::BlinkingCloud => {
            let w = if animate_periodic {
                anim::keep_going_within(anim::SLOW_FRAME, window, cx);
                let phase = (elapsed_secs / BLINK_PERIOD_SECS) * TAU;
                0.25 + 0.70 * (0.5 + 0.5 * phase.cos())
            } else {
                0.85
            };
            (
                sand::icon(Icon::Cloud, 16.0, p.ink(2).solid()).into_any_element(),
                w,
            )
        }
        MarkVisual::LooseSandCloud => (
            sand::icon(Icon::Cloud, 16.0, p.muted().alpha(0.52)).into_any_element(),
            1.0,
        ),
        MarkVisual::StillCloud => (
            sand::icon(Icon::Cloud, 16.0, p.muted().solid()).into_any_element(),
            1.0,
        ),
        MarkVisual::DangerExclamation => (
            sand::icon(Icon::StatusWarning, 16.0, p.danger.solid()).into_any_element(),
            1.0,
        ),
    };

    let mark_bounds = overlay::use_bounds(
        ElementId::Name(format!("paper-sync-bounds-{pane_key}").into()),
        window,
        cx,
    );
    let card_open = hover_entity.read(cx).open && want_visible;
    let hover_for_mark = hover_entity.clone();

    let phone = ws.is_phone();
    let popover = match (card_open, &spec, *mark_bounds.read(cx)) {
        (true, Some(spec), Some(bounds)) => {
            let content = card_content(pane_key, spec, &hover_entity, &theme, window, cx);
            Some(if phone {
                let close: touch::Close = Rc::new(move |window, cx| {
                    hover_entity.update(cx, |h, _| h.open = false);
                    window.refresh();
                });
                let content = content.pt(px(4.0));
                touch::sheet("paper-sync-card", content, close, window, cx)
            } else {
                render_hover_card(content, bounds, hover_entity, &theme)
            })
        }
        _ => None,
    };

    let mark = div()
        .id("paper-sync-mark")
        .debug_selector(|| "paper-sync-mark".into())
        .absolute()
        .left(px(CORNER_INSET))
        .bottom(px(CORNER_INSET))
        .size(px(g::ROUND))
        .flex()
        .items_center()
        .justify_center()
        .cursor_default()
        .opacity((fade_alpha * wave_alpha).clamp(0.0, 1.0))
        .child(overlay::probe(mark_bounds))
        .child(icon_el)
        .children(popover);
    // Nothing hovers over glass: a tap on the mark says what it means, and
    // does not go on to the text under it.
    if phone {
        return mark
            .occlude()
            .on_click(move |_, window, cx| {
                hover_for_mark.update(cx, |h, _| h.open = true);
                window.refresh();
            })
            .into_any_element();
    }
    mark.on_hover(move |hovered, window, cx| {
        let hover_inner = hover_for_mark.clone();
        hover_for_mark.update(cx, |h, cx| {
            h.mark_hovered = *hovered;
            if *hovered {
                h.close_task = None;
                if !h.open && h.dwell_task.is_none() {
                    let target = hover_inner.clone();
                    h.dwell_task = Some(window.spawn(cx, async move |cx| {
                        cx.background_executor().timer(HOVER_CARD_DWELL).await;
                        cx.update(|window, cx| {
                            target.update(cx, |st, cx| {
                                st.dwell_task = None;
                                if st.mark_hovered {
                                    st.open = true;
                                    cx.notify();
                                    window.refresh();
                                }
                            });
                        })
                        .ok();
                    }));
                }
            } else {
                h.dwell_task = None;
                schedule_card_close(h, hover_inner, window, cx);
            }
        });
    })
    .into_any_element()
}

fn schedule_card_close(
    h: &mut HoverState,
    entity: gpui::Entity<HoverState>,
    window: &mut Window,
    cx: &mut App,
) {
    if !h.open {
        return;
    }
    h.close_task = Some(window.spawn(cx, async move |cx| {
        cx.background_executor().timer(HOVER_CARD_CLOSE_GRACE).await;
        cx.update(|window, cx| {
            entity.update(cx, |st, cx| {
                st.close_task = None;
                if !st.mark_hovered && !st.card_hovered {
                    st.open = false;
                    cx.notify();
                    window.refresh();
                }
            });
        })
        .ok();
    }));
}

/// What the card says, with its rows: the same in the hover card and in a
/// phone's card at the foot.
fn card_content(
    pane_key: &'static str,
    spec: &MarkSpec,
    hover_entity: &gpui::Entity<HoverState>,
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Div {
    let p = theme.palette;
    let s = theme.scale;

    let mut body = div()
        .px(px(m::HOVER_CARD_PAD))
        .pt(px(10.0))
        .pb(px(if spec.actions.is_empty() { 10.0 } else { 6.0 }))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .font_role(Role::Structure)
                .type_px(s.secondary, s.line_body)
                .weight(weight::MEDIUM)
                .text_color(p.ink(1).solid())
                .child(spec.title.clone()),
        );

    if !spec.detail.is_empty() {
        body = body.child(
            div()
                .font_role(Role::Ui)
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(2).solid())
                .child(dr_ui::text::wrapped(spec.detail.clone())),
        );
    }

    if let Some(meta) = &spec.meta {
        body = body.child(
            div()
                .font_role(Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(p.muted().solid())
                .child(meta.clone()),
        );
    }

    if let Some(progress) = spec.progress {
        body = body.child(
            div().pt(px(2.0)).w_full().child(
                sand::Readout::new(
                    ElementId::Name(format!("paper-sync-readout-{pane_key}").into()),
                    progress.clamp(0.0, 1.0),
                )
                .color(p.ink(2)),
            ),
        );
    }

    let mut actions_col = div().flex().flex_col().pb(px(m::PAD_Y));
    for act in &spec.actions {
        let run = act.run.clone();
        let close_hover = hover_entity.clone();
        let row_id = SharedString::from(format!("paper-sync-action-{}-{}", pane_key, act.id));
        let selector = row_id.to_string();
        let row = glass::glass_box(
            row_id,
            GlassKind::Hidden,
            Mode::default(),
            false,
            Spec::new(Tone::Clear, radius::MENU_ROW),
            window,
            cx,
        )
        .debug_selector(move || selector)
        .mx(px(m::ROW_INSET))
        .px(px(m::ROW_PAD_X))
        .min_h(px(s.menu_row))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(m::ICON_GAP))
        .font_role(Role::Ui)
        .type_px(s.menu_text, s.menu_line)
        .text_color(p.ink(1).solid())
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            close_hover.update(cx, |st, _| {
                st.open = false;
                st.mark_hovered = false;
                st.card_hovered = false;
            });
            run(window, cx);
        })
        .child(sand::icon(act.icon, m::ICON, p.ink(2).solid()))
        .child(div().flex_1().child(act.label.clone()));
        actions_col = actions_col.child(row);
    }

    let content = div().child(body);
    if spec.actions.is_empty() {
        return content;
    }
    content
        .child(
            div()
                .mx(px(space::S3))
                .my(px(2.0))
                .h(px(0.5))
                .bg(p.subtle_hairline()),
        )
        .child(actions_col)
}

fn render_hover_card(
    content: gpui::Div,
    bounds: gpui::Bounds<gpui::Pixels>,
    hover_entity: gpui::Entity<HoverState>,
    theme: &Theme,
) -> AnyElement {
    let p = theme.palette;
    let hover_for_card = hover_entity.clone();
    let card = div()
        .id("paper-sync-hover-card")
        .occlude()
        .relative()
        .w(px(248.0))
        .rounded(px(radius::SHEET))
        .bg(p.desk.solid())
        .shadow(float_shadow(p))
        .on_hover(move |hovered, window, cx| {
            let target = hover_for_card.clone();
            hover_for_card.update(cx, |h, cx| {
                h.card_hovered = *hovered;
                if *hovered {
                    h.close_task = None;
                } else {
                    schedule_card_close(h, target, window, cx);
                }
            });
        })
        .child(slab_edge(p, radius::SHEET))
        .child(content);

    overlay::float(
        Place::Rect {
            rect: bounds,
            align: Align::Center,
            gap: m::HOVER_CARD_GAP,
        },
        Layer::Popover,
        glass::surface(Ground::flat(p.desk), card),
    )
    .into_any_element()
}
