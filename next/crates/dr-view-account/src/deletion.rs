//! 注销账号 (M35, 2026-12-25): the row at the foot of the account's page opens a dialog
//! that says what goes and what stays, mails a code and deletes the account with it; on a
//! phone it is a page of its own over the settings, as a new password is. The books on
//! this device stay as the local library (`dr_account::LibraryRegistry::close_account`).
//!
//! An account deleted on another device is found out by a refused session
//! ([`session_refused`], and `AccountService::bootstrap` at the start); the notification
//! center then says so, again at every start until it has been read ([`tell`]).

use std::rc::Rc;
use std::sync::Arc;

use dr_account::deletion::BACKUP_DAYS;
use dr_account::{AccountError, AccountErrorCode, LibraryRegistry, SessionStatus};
use dr_i18n::keys;
use dr_i18n::keys::auth::deletion as d;
use dr_shell::dialogs::Close;
use dr_shell::notifications::{Notifications, Source};
use dr_shell::strings::{hint, tf};
use dr_shell::sync::SyncUiStatus;
use dr_shell::t;
use dr_ui::components::{Button, Dialog};
use dr_ui::input::Takes;
use dr_ui::input::field::{FieldEvent, TextField};
use dr_ui::{Theme, fonts::Role, form, style::DrStyled, touch};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, Global,
    InteractiveElement as _, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div, px,
};

use crate::{Service, apply_account_state, shown_account_state};

/// The mailed code's figures.
const FIGURES: usize = 6;

/// Where the dialog is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeletionStep {
    /// What goes and what stays; no code asked for yet.
    About,
    /// A code is on its way to the account's address.
    Code,
    /// The account is gone.
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waiting {
    No,
    /// For the code to be mailed.
    Code,
    /// For the account to be deleted: nothing takes that back.
    Deletion,
}

pub struct DeletionDialog {
    step: DeletionStep,
    waiting: Waiting,
    error: Option<SharedString>,
    email: String,
    code: Entity<TextField>,
    sight: form::Sight,
    /// Escape is the dialog's, also while no field has the keys.
    focus: FocusHandle,
    close: Close,
    _subscriptions: [Subscription; 3],
}

/// Opens 注销账号 over `window`; only a connected account can be deleted.
pub fn open_deletion(window: &mut Window, cx: &mut App) {
    let (state, _, _) = shown_account_state(cx);
    let Some(user) = state
        .user
        .filter(|_| state.status == SessionStatus::Connected)
    else {
        return;
    };
    let slot: Rc<std::cell::Cell<Option<gpui::EntityId>>> = Rc::default();
    let close: Close = {
        let slot = slot.clone();
        Rc::new(move |_, cx| {
            if let Some(id) = slot.get() {
                dr_shell::dialogs::hide(cx, id);
            }
        })
    };
    let handle = window.window_handle();
    let view = cx.new(|cx| DeletionDialog::new(user.email, close, window, cx));
    slot.set(Some(view.entity_id()));
    dr_shell::dialogs::show_in(handle, cx, view.into());
}

impl DeletionDialog {
    pub fn new(email: String, close: Close, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = hint(keys::auth::fields::CODE_PLACEHOLDER);
        let code = cx.new(|cx| {
            let field = TextField::new("account-deletion-code", window, cx)
                .placeholder(placeholder)
                .takes(Takes::Code);
            if touch::is_phone(cx) {
                field.tall()
            } else {
                field
            }
        });
        let _subscriptions = [
            cx.subscribe_in(&code, window, |this, _, event, window, cx| match event {
                FieldEvent::Changed(_) => {
                    this.error = None;
                    cx.notify();
                }
                FieldEvent::Submitted(_) => this.delete(window, cx),
                FieldEvent::Cancelled => this.leave(window, cx),
                FieldEvent::Blurred => {}
            }),
            // The account went another way meanwhile: signed out, or its session refused.
            cx.observe_global_in::<Service>(window, |this, window, cx| {
                let connected = cx.global::<Service>().state.status == SessionStatus::Connected;
                if !connected
                    && this.waiting != Waiting::Deletion
                    && this.step != DeletionStep::Done
                {
                    this.leave(window, cx);
                }
            }),
            cx.observe_global::<dr_shell::sync::StatusChanged>(|_, cx| cx.notify()),
        ];
        let focus = cx.focus_handle();
        let take = focus.clone();
        window.defer(cx, move |window, cx| window.focus(&take, cx));
        Self {
            step: DeletionStep::About,
            waiting: Waiting::No,
            error: None,
            email,
            code,
            sight: form::Sight::default(),
            focus,
            close,
            _subscriptions,
        }
    }

    pub fn step(&self) -> DeletionStep {
        self.step
    }

    fn figures(&self, cx: &App) -> String {
        let typed = self.code.read(cx).text();
        typed.chars().filter(char::is_ascii_digit).collect()
    }

    /// 取消, a press beside it, Escape; not once the account is being deleted.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.waiting == Waiting::Deletion {
            return;
        }
        window.blur(cx);
        let close = self.close.clone();
        window.defer(cx, move |window, cx| close(window, cx));
    }

    /// 发送验证码, 重新发送.
    pub fn send_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.waiting != Waiting::No {
            return;
        }
        self.waiting = Waiting::Code;
        self.error = None;
        cx.notify();
        let inner = Arc::clone(&cx.global::<Service>().inner);
        let asking = cx
            .background_executor()
            .spawn(async move { inner.request_deletion_code() });
        cx.spawn_in(window, async move |this, cx| {
            let result = asking.await;
            this.update_in(cx, |this, window, cx| {
                this.waiting = Waiting::No;
                match result {
                    Ok(()) => {
                        this.step = DeletionStep::Code;
                        this.code.update(cx, |f, cx| f.set_text("", cx));
                        let field = this.code.read(cx).focus_handle(cx);
                        window.focus(&field, cx);
                    }
                    Err(error) => this.failed(&error, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 注销账号, with the code typed.
    pub fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.figures(cx);
        if self.waiting != Waiting::No || self.step != DeletionStep::Code || code.len() != FIGURES {
            return;
        }
        self.waiting = Waiting::Deletion;
        self.error = None;
        cx.notify();
        let (dialog, handle) = (cx.weak_entity(), window.window_handle());
        let done = move |result, cx: &mut App| {
            let gone = dialog.update(cx, |this: &mut Self, cx| {
                this.waiting = Waiting::No;
                cx.notify();
                match result {
                    Ok(()) => this.step = DeletionStep::Done,
                    Err(error) => this.failed(&error, cx),
                }
                (this.step == DeletionStep::Done).then(|| this.focus.clone())
            });
            // The code's field, which had the keys, goes away with its step.
            if let Ok(Some(focus)) = gone {
                handle
                    .update(cx, |_, window, cx| window.focus(&focus, cx))
                    .ok();
            }
        };
        delete_account(code, done, cx);
    }

    fn failed(&mut self, error: &AccountError, cx: &mut Context<Self>) {
        log::warn!("the account was not deleted: {error}");
        self.error = Some(said(error, cx));
        if error.code == AccountErrorCode::Unauthorized {
            // Signed out for good, or the account is gone already: the page says which.
            cx.defer(session_refused);
        }
    }

    /// What goes, what stays, and what the author may want to know first.
    fn about(&self, cx: &App) -> Vec<(&'static str, SharedString)> {
        let sync = dr_shell::sync::status(cx);
        let mut lines = vec![
            (
                "account-deletion-what",
                tf(cx, d::WHAT, &[("days", &BACKUP_DAYS)]),
            ),
            ("account-deletion-here", t(cx, d::HERE)),
        ];
        if sync.pending_count > 0 {
            lines.push((
                "account-deletion-pending",
                tf(cx, d::PENDING, &[("count", &sync.pending_count)]),
            ));
        }
        if cloud_may_have_more(&sync) {
            lines.push(("account-deletion-incomplete", t(cx, d::INCOMPLETE)));
        }
        lines
    }

    /// The dialog's lines at this step.
    fn lines(&self, cx: &App) -> Vec<(&'static str, SharedString)> {
        match self.step {
            DeletionStep::About => self.about(cx),
            DeletionStep::Code => vec![(
                "account-deletion-sent",
                tf(cx, keys::auth::verify::SENT, &[("email", &self.email)]),
            )],
            DeletionStep::Done => vec![("account-deletion-done", t(cx, d::DONE))],
        }
    }

    /// The step's own button.
    fn go_on(&self, cx: &mut Context<Self>) -> Button {
        let busy = self.waiting != Waiting::No;
        match self.step {
            DeletionStep::About => {
                Button::new("account-deletion-send", t(cx, keys::auth::SEND_CODE))
                    .primary()
                    .disabled(busy)
                    .busy(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.send_code(window, cx)))
            }
            DeletionStep::Code => Button::new("account-deletion-confirm", t(cx, d::TITLE))
                .primary()
                .disabled(busy || self.figures(cx).len() != FIGURES)
                .busy(self.waiting == Waiting::Deletion)
                .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))),
            DeletionStep::Done => Button::new("account-deletion-close", t(cx, keys::common::CLOSE))
                .primary()
                .on_click(cx.listener(|this, _, window, cx| this.leave(window, cx))),
        }
    }

    /// 重新发送.
    fn again(&self, cx: &mut Context<Self>) -> Button {
        Button::new("account-deletion-resend", t(cx, keys::auth::RESEND))
            .text()
            .disabled(self.waiting != Waiting::No)
            .on_click(cx.listener(|this, _, window, cx| this.send_code(window, cx)))
    }

    fn on_phone(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut fields: Vec<AnyElement> = self
            .lines(cx)
            .into_iter()
            .map(|(id, text)| {
                form::line(text, theme)
                    .debug_selector(move || id.into())
                    .into_any_element()
            })
            .collect();
        if self.step == DeletionStep::Code {
            let focused = self.code.read(cx).focus_handle(cx).is_focused(window);
            self.sight.keep(focused.then_some(fields.len()), cx);
            let name = t(cx, keys::auth::fields::CODE);
            fields.push(form::field(name, self.code.clone(), theme).into_any_element());
            fields.push(form::links([self.again(cx).into_any_element()]).into_any_element());
        }
        let foot = div()
            .children(self.error.clone().map(|error| {
                form::said(error, theme.palette.danger.solid(), theme)
                    .debug_selector(|| "account-deletion-error".into())
            }))
            .child(self.go_on(cx).wide());
        let body = form::body(
            "account-deletion-fields",
            &self.sight.scroll,
            fields,
            foot,
            cx,
        );
        let page = cx.entity();
        touch::Page::new(
            "account-page-deletion",
            t(cx, d::TITLE),
            t(cx, keys::shell_ui::BACK_PLAIN),
            move |window, cx| page.update(cx, |d, cx| d.leave(window, cx)),
        )
        .render(body, window, cx)
    }
}

impl Render for DeletionDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        if theme.touch() {
            return self.on_phone(&theme, window, cx);
        }
        let (p, s) = (theme.palette, theme.scale);
        let says = |id: &'static str, text: SharedString| {
            div()
                .debug_selector(move || id.into())
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(2).solid())
                .child(dr_ui::text::wrapped(text))
        };
        let body =
            div()
                .flex()
                .flex_col()
                .gap(px(theme.density.rail().card_pad_y))
                .children(self.lines(cx).into_iter().map(|(id, text)| says(id, text)))
                .when(self.step == DeletionStep::Code, |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(theme.density.rail().item_gap))
                            .child(div().flex_1().child(self.code.clone()))
                            .child(self.again(cx).small()),
                    )
                })
                .children(self.error.clone().map(|error| {
                    says("account-deletion-error", error).text_color(p.danger.solid())
                }));
        let dialog = cx.entity();
        let shown = Dialog::new("account-deletion-dialog", t(cx, d::TITLE))
            .width(460.0)
            .body(body)
            .on_close(move |window, cx| dialog.update(cx, |d, cx| d.leave(window, cx)))
            .when(self.step != DeletionStep::Done, |el| {
                el.action(
                    Button::new("account-deletion-cancel", t(cx, keys::common::CANCEL))
                        .text()
                        .disabled(self.waiting == Waiting::Deletion)
                        .on_click(cx.listener(|this, _, window, cx| this.leave(window, cx))),
                )
            })
            .action(self.go_on(cx));
        div()
            .track_focus(&self.focus)
            .key_context("DeletionDialog")
            .on_action(
                cx.listener(|d, _: &dr_shell::actions::Dismiss, window, cx| d.leave(window, cx)),
            )
            .child(shown)
            .into_any_element()
    }
}

/// Whether the cloud may hold something this device has never had: the account's books
/// are still coming down, some of it cannot be read here, or sync is not running to know.
fn cloud_may_have_more(sync: &SyncUiStatus) -> bool {
    sync.restore.is_some()
        || sync.set_aside > 0
        || sync.last_sync_ok_ms.is_none()
        || sync.paused
        || sync.retrying
        || sync.offline
        || sync.init_failed
}

fn said(error: &AccountError, cx: &App) -> SharedString {
    use keys::settings::hosted::account_errors as ae;
    t(
        cx,
        match error.code {
            AccountErrorCode::InvalidOtp | AccountErrorCode::OtpExpired => d::WRONG_CODE,
            AccountErrorCode::RateLimited => keys::auth::errors::RATE_LIMITED,
            AccountErrorCode::DeletionUnsupported
            | AccountErrorCode::ServiceBusy
            | AccountErrorCode::MailQuotaExhausted
            | AccountErrorCode::MailDeliveryFailed => d::UNAVAILABLE,
            AccountErrorCode::Unauthorized => ae::UNAUTHORIZED,
            // It answered: nothing to look for in the network.
            _ if error.status.is_some_and(|status| status >= 500) => d::UNAVAILABLE,
            _ => ae::GENERIC,
        },
    )
}

/// Deletes the account and applies the state it leaves, whether or not the dialog, which
/// `done` tells, is still there when the service answers.
fn delete_account(
    code: String,
    done: impl FnOnce(Result<(), AccountError>, &mut App) + 'static,
    cx: &mut App,
) {
    let inner = Arc::clone(&cx.global::<Service>().inner);
    let deleting = cx
        .background_executor()
        .spawn(async move { inner.delete_account(&code) });
    cx.spawn(async move |cx| {
        let result = deleting.await;
        cx.update(|cx| {
            let result = result.map(|state| apply_account_state(state, cx));
            done(result, cx);
        });
    })
    .detach();
}

/// The service refused the session while the App was running: the account asks for a new
/// sign-in, and once the service says it was deleted its library is the local one.
pub fn session_refused(cx: &mut App) {
    let Some(service) = cx.try_global::<Service>() else {
        return;
    };
    let inner = Arc::clone(&service.inner);
    let mut state = service.state.clone();
    if state.status == SessionStatus::Connected {
        state.status = SessionStatus::NeedsReauth;
        apply_account_state(state, cx);
    }
    cx.spawn(async move |cx| {
        let state = cx
            .background_executor()
            .spawn(async move { inner.session_refused() })
            .await;
        cx.update(|cx| apply_account_state(state, cx));
    })
    .detach();
}

/// The row in the notification center that says the account was deleted elsewhere.
struct Told {
    _watch: Subscription,
}

impl Global for Told {}

/// Says, once, that the account was deleted on another device, and where the books are.
/// The center's list is in memory: until the row has been read or removed, the next start
/// says it again.
pub(crate) fn tell(cx: &mut App) {
    if cx.has_global::<Told>() || !cx.has_global::<Notifications>() {
        return;
    }
    let data = cx.global::<Service>().inner.data_dir().to_path_buf();
    if !LibraryRegistry::load_or_init(&data).is_ok_and(|r| r.tell_closed) {
        return;
    }
    let row = Notifications::post(Source::PersonalNotice, t(cx, d::DONE), cx);
    let _watch = cx.observe_global::<Notifications>(move |cx| {
        let listed = Notifications::items(cx).iter().any(|n| n.id == row);
        if (listed && Notifications::unread(cx)) || !cx.has_global::<Told>() {
            return;
        }
        if let Err(error) = LibraryRegistry::update(&data, |r| r.tell_closed = false) {
            log::warn!("the deleted account is told of again at the next start: {error}");
        }
        cx.remove_global::<Told>();
    });
    cx.set_global(Told { _watch });
}

#[cfg(test)]
mod tests;
