//! Authentication dialog (`AuthDialog`): email/password sign-in, sign-up with
//! email verification OTP, passwordless email OTP sign-in, forgot/reset password,
//! and the browser sign-ins with Google and Apple (PKCE OAuth).

use dr_account::{
    AccountError, AccountErrorCode, MAX_PASSWORD_LENGTH, MIN_NEW_PASSWORD_LENGTH, OAuthProvider,
    OtpPurpose, SignUpOutcome,
};
use dr_i18n::{Key, keys};
use dr_platform::web_sign_in::Answer;
use dr_shell::dialogs::Close;
use dr_shell::settings::registry;
use dr_shell::strings::{hint, tf};
use dr_shell::t;
use dr_ui::{
    Theme,
    components::{Button, Dialog},
    fonts::Role,
    input::{
        Takes,
        field::{FieldEvent, TextField},
        tab_through,
    },
    sand::{self, Icon},
    style::DrStyled,
    tokens::space,
    touch,
};
use gpui::{
    App, AppContext as _, BorrowAppContext as _, Context, Entity, Focusable,
    InteractiveElement as _, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Task, Window, div, prelude::FluentBuilder as _, px,
};

use crate::{Service, apply_account_state};

mod phone;

pub const WIDTH: f32 = 420.0;

/// The ids of the browser's ways in, in [`OAuthProvider`]'s order.
const WAYS_IN: [&str; OAuthProvider::ALL.len()] = ["auth-google", "auth-apple"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthMode {
    SignIn,
    SignUp,
    VerifyEmail,
    EmailOtp,
    ForgotPassword,
}

/// The sign-in dialog's last step (2026-12-17 作者定, as 0.1): it stays
/// until a sync of the account's library has finished after the sign-in,
/// and says so when one fails, with 重试 and 稍后再说.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SyncingStep {
    /// When the author signed in ([`dr_shell::sync::current_time_ms`]).
    since_ms: u64,
    failed: bool,
}

pub struct AuthDialog {
    mode: AuthMode,
    pen_name: Entity<TextField>,
    email: Entity<TextField>,
    password: Entity<TextField>,
    confirm_password: Entity<TextField>,
    otp: Entity<TextField>,
    otp_sent: bool,
    reset_done: bool,
    /// Whose page is open in the browser.
    waiting_oauth: Option<OAuthProvider>,
    busy: bool,
    error: Option<SharedString>,
    /// Signed in, the dialog's last step: waiting for the account's library
    /// to finish its first sync (0.1's「正在同步书库」).
    syncing: Option<SyncingStep>,
    /// The step an email's verification was asked from: where the way back
    /// leads on a phone.
    verify_from: AuthMode,
    /// On a phone: the page in front as last drawn, its scrolled fields, and
    /// the sea under the last step.
    page_in_front: Option<phone::PhonePage>,
    /// On a desktop: the form the caret was last put into.
    caret_in: Option<(AuthMode, bool)>,
    sight: dr_ui::form::Sight,
    sea: phone::SeaUnder,
    close: Close,
    task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

/// What the empty password field says: how long a new one must be where one is
/// chosen (registering, resetting); signing in, only that it is the password.
fn password_placeholder(mode: AuthMode) -> dr_ui::input::Hint {
    use keys::auth::fields as f;
    match mode {
        AuthMode::SignUp | AuthMode::ForgotPassword => hint(f::PASSWORD_SIGNUP_PLACEHOLDER),
        _ => hint(f::PASSWORD),
    }
}

/// What is wrong with the length of a password being chosen: under what the
/// empty field said, or over what the service takes.
fn new_password_length(password: &str, cx: &App) -> Option<SharedString> {
    let length = password.chars().count();
    if length < MIN_NEW_PASSWORD_LENGTH {
        return Some(t(cx, keys::auth::fields::PASSWORD_SIGNUP_PLACEHOLDER));
    }
    (length > MAX_PASSWORD_LENGTH).then(|| t(cx, keys::auth::new_password::WRONG_LENGTH))
}

impl AuthDialog {
    pub fn new(close: Close, window: &mut Window, cx: &mut Context<Self>) -> Self {
        use keys::auth::fields as f;
        let pen_name_ph = hint(f::PEN_NAME_PLACEHOLDER);
        let email_ph = hint(f::EMAIL_PLACEHOLDER);
        let password_ph = password_placeholder(AuthMode::SignIn);
        let new_password_ph = hint(f::PASSWORD_SIGNUP_PLACEHOLDER);
        let code_ph = hint(f::CODE_PLACEHOLDER);

        let pen_name = cx.new(|cx| {
            TextField::new("auth-pen-name", window, cx)
                .placeholder(pen_name_ph)
                .tall()
        });
        let email = cx.new(|cx| {
            TextField::new("auth-email", window, cx)
                .placeholder(email_ph)
                .takes(Takes::Email)
                .tall()
        });
        let password = cx.new(|cx| {
            TextField::new("auth-password", window, cx)
                .placeholder(password_ph)
                .secure(true)
                .tall()
        });
        let confirm_password = cx.new(|cx| {
            TextField::new("auth-confirm-password", window, cx)
                .placeholder(new_password_ph)
                .secure(true)
                .tall()
        });
        let otp = cx.new(|cx| {
            TextField::new("auth-otp", window, cx)
                .placeholder(code_ph)
                .takes(Takes::Code)
        });

        let mut subs = Vec::new();
        for field in [&pen_name, &email, &password, &confirm_password, &otp] {
            subs.push(cx.subscribe_in(field, window, Self::on_field));
        }
        subs.push(cx.observe_global_in::<Service>(window, Self::on_account));
        subs.push(
            cx.observe_global_in::<dr_shell::sync::StatusChanged>(window, |d, window, cx| {
                d.check_sync(window, cx)
            }),
        );

        Self {
            mode: AuthMode::SignIn,
            pen_name,
            email,
            password,
            confirm_password,
            otp,
            otp_sent: false,
            reset_done: false,
            waiting_oauth: None,
            busy: false,
            error: None,
            syncing: None,
            verify_from: AuthMode::SignIn,
            page_in_front: None,
            caret_in: None,
            sight: dr_ui::form::Sight::default(),
            sea: None,
            close,
            task: None,
            _subscriptions: subs,
        }
    }

    pub fn mode(&self) -> AuthMode {
        self.mode
    }

    /// Whether the dialog is at its last step, waiting for the first sync.
    pub fn is_syncing(&self) -> bool {
        self.syncing.is_some()
    }

    /// The browser sign-in came back (the callback deep link): signed in,
    /// on to the last step; turned down, say why.
    fn on_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.waiting_oauth.is_none() {
            return;
        }
        let Some((connected, err)) = cx.try_global::<Service>().map(|svc| {
            (
                svc.state.status == dr_account::SessionStatus::Connected,
                svc.oauth_error.clone(),
            )
        }) else {
            return;
        };
        if connected {
            self.waiting_oauth = None;
            self.after_sign_in(window, cx);
        } else if let Some(err) = err {
            cx.update_global::<Service, _>(|svc, _| {
                svc.take_oauth_error();
            });
            self.waiting_oauth = None;
            self.error = Some(map_auth_error(&err, AuthStep::Browser, cx));
            cx.notify();
        }
    }

    pub fn set_mode(&mut self, mode: AuthMode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.error = None;
        self.reset_done = false;
        self.waiting_oauth = None;
        if mode != AuthMode::EmailOtp && mode != AuthMode::ForgotPassword {
            self.otp_sent = false;
        }
        let words = password_placeholder(mode);
        self.password
            .update(cx, |field, cx| field.set_placeholder(words, cx));
        cx.notify();
    }

    /// The fields of the form in front, in order.
    fn form_fields(&self) -> Vec<&Entity<TextField>> {
        match self.mode {
            AuthMode::SignIn => vec![&self.email, &self.password],
            AuthMode::SignUp => vec![&self.pen_name, &self.email, &self.password],
            AuthMode::VerifyEmail => vec![&self.otp],
            AuthMode::EmailOtp if self.otp_sent => vec![&self.email, &self.otp],
            AuthMode::ForgotPassword if self.otp_sent => vec![
                &self.email,
                &self.otp,
                &self.password,
                &self.confirm_password,
            ],
            AuthMode::EmailOtp | AuthMode::ForgotPassword => vec![&self.email],
        }
    }

    /// The caret stands in a form's first field as soon as it is there, as in
    /// 0.1: the code's once one was sent.
    fn put_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = (self.mode, self.otp_sent);
        if self.caret_in.replace(form) == Some(form) {
            return;
        }
        let fields = self.form_fields();
        let code = fields.iter().find(|field| **field == &self.otp);
        let field = code.unwrap_or(&fields[0]).focus_handle(cx);
        window.defer(cx, move |window, cx| window.focus(&field, cx));
    }

    fn on_field(
        &mut self,
        field: &Entity<TextField>,
        event: &FieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            FieldEvent::Changed(text) => {
                self.error = None;
                // A phone's boxes take the code's figures alone.
                if touch::is_phone(cx) && *field == self.otp {
                    let figures = phone::figures(text);
                    if figures != *text {
                        self.otp.update(cx, |f, cx| f.set_text(figures, cx));
                    }
                }
                cx.notify();
            }
            FieldEvent::Cancelled => {
                if !self.busy {
                    (self.close.clone())(window, cx);
                }
            }
            FieldEvent::Submitted(_) if touch::is_phone(cx) => {
                self.phone_return(field, window, cx);
            }
            FieldEvent::Submitted(_) => self.submit(window, cx),
            FieldEvent::Blurred => {}
        }
    }

    /// Asks the service what it offers besides an email; until it said so
    /// the form is the way in. With `chosen` (on the welcome screen) the
    /// browser opens once it has answered, or could not.
    pub fn ask_providers(&mut self, chosen: Option<OAuthProvider>, cx: &mut Context<Self>) {
        let Some(svc) = cx.try_global::<Service>().map(|s| s.inner.clone()) else {
            return;
        };
        if chosen.is_some() {
            cx.update_global::<Service, _>(|svc, _| svc.take_oauth_error());
            self.waiting_oauth = chosen;
        }
        let asked = cx.background_spawn(async move { svc.ask_providers() });
        cx.spawn(async move |this, cx| {
            let offered = asked.await;
            if let Some(offered) = offered {
                cx.update_global::<Service, _>(|svc, _| svc.state.providers = offered);
            }
            this.update(cx, |d, cx| {
                if let Some(chosen) = chosen.filter(|_| d.waiting_oauth == chosen) {
                    d.waiting_oauth = None;
                    if offered.is_none_or(|offered| offered.offers(chosen)) {
                        d.start_oauth(chosen, cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn start_oauth(&mut self, provider: OAuthProvider, cx: &mut Context<Self>) {
        let Some(svc) = cx.try_global::<Service>().map(|s| s.inner.clone()) else {
            return;
        };
        // What an earlier try came back with, after nobody waited for it.
        cx.update_global::<Service, _>(|svc, _| svc.take_oauth_error());
        match svc.start_oauth(provider) {
            Ok(url) => {
                self.waiting_oauth = Some(provider);
                self.error = None;
                self.browse(url, cx);
                cx.notify();
            }
            Err(err) => {
                log::info!("browser sign-in did not start: {err}");
                self.error = Some(t(cx, keys::auth::errors::BROWSER_FAILED));
                cx.notify();
            }
        }
    }

    /// Opens the sign-in page: in the app's own window for it where there is
    /// one ([`crate::set_browser`]), which also says when the author closed
    /// it, else in the author's browser.
    fn browse(&mut self, page: String, cx: &mut Context<Self>) {
        let Some(browser) = cx.try_global::<crate::OwnBrowser>().map(|b| b.0.clone()) else {
            cx.open_url(&page);
            return;
        };
        let answer = browser(page, dr_account::oauth::REDIRECT_SCHEME, cx);
        cx.spawn(async move |this, cx| {
            let answer = answer.await.unwrap_or(Answer::Failed);
            if let Answer::Came(address) = answer {
                cx.update(|cx| crate::handle_oauth_deep_link(address, cx));
                return;
            }
            this.update(cx, |d, cx| {
                if d.waiting_oauth.is_some() {
                    d.cancel_oauth(cx);
                    if answer == Answer::Failed {
                        d.error = Some(t(cx, keys::auth::errors::BROWSER_FAILED));
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn cancel_oauth(&mut self, cx: &mut Context<Self>) {
        if let Some(svc) = cx.try_global::<Service>() {
            svc.inner.cancel_oauth();
        }
        self.waiting_oauth = None;
        self.error = None;
        cx.notify();
    }

    /// Where the code that verifies the email is: on its way, or mailed. With
    /// neither, the error under the field says why.
    fn mail_line(&self, cx: &App) -> Option<SharedString> {
        use keys::auth::verify as vf;
        let words = if self.otp_sent {
            vf::SENT
        } else if self.busy {
            vf::SENDING
        } else {
            return None;
        };
        let email = self.email.read(cx).text();
        Some(tf(cx, words, &[("email", &email)]))
    }

    pub fn send_code(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let email_val = self.email.read(cx).text().trim().to_string();
        if email_val.is_empty() {
            self.error = Some(t(cx, keys::auth::errors::SEND_CODE_FAILED));
            cx.notify();
            return;
        }
        // The service does not say that it mailed nothing.
        if !is_address(&email_val) {
            self.error = Some(t(cx, keys::auth::errors::INVALID_EMAIL));
            cx.notify();
            return;
        }
        let Some(svc) = cx.try_global::<Service>().map(|s| s.inner.clone()) else {
            return;
        };
        let mode = self.mode;
        self.busy = true;
        self.error = None;
        cx.notify();

        self.task = Some(cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    match mode {
                        AuthMode::ForgotPassword => svc.request_password_reset(&email_val),
                        AuthMode::VerifyEmail => {
                            svc.send_verification_otp(&email_val, OtpPurpose::EmailVerification)
                        }
                        _ => svc.send_verification_otp(&email_val, OtpPurpose::SignIn),
                    }
                })
                .await;
            this.update(cx, |d, cx| {
                d.busy = false;
                d.task = None;
                match res {
                    Ok(()) => {
                        d.otp_sent = true;
                        d.error = None;
                    }
                    Err(err) => {
                        let step = if mode == AuthMode::ForgotPassword {
                            AuthStep::SendResetCode
                        } else {
                            AuthStep::SendCode
                        };
                        d.error = Some(map_auth_error(&err, step, cx));
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(svc) = cx.try_global::<Service>().map(|s| s.inner.clone()) else {
            return;
        };
        let name = self.pen_name.read(cx).text().trim().to_string();
        let email = self.email.read(cx).text().trim().to_string();
        let password = self.password.read(cx).text();
        let confirm = self.confirm_password.read(cx).text();
        let otp = self.otp.read(cx).text().trim().to_string();

        match self.mode {
            AuthMode::SignIn => {
                if email.is_empty() || password.is_empty() {
                    self.error = Some(t(cx, keys::auth::errors::SIGN_IN_CHECK));
                    cx.notify();
                    return;
                }
                let call = move || {
                    let state = svc.sign_in_email(&email, &password)?;
                    Ok(SignUpOutcome::SignedIn(state))
                };
                self.sign_in(AuthStep::SignIn, call, window, cx);
            }
            AuthMode::SignUp => {
                if name.is_empty() || email.is_empty() || password.is_empty() {
                    self.error = Some(t(cx, keys::auth::errors::SIGN_UP_RETRY));
                    cx.notify();
                    return;
                }
                if let Some(wrong) = new_password_length(&password, cx) {
                    self.error = Some(wrong);
                    cx.notify();
                    return;
                }
                let call = move || svc.sign_up_email(&name, &email, &password);
                self.sign_in(AuthStep::SignUp, call, window, cx);
            }
            AuthMode::VerifyEmail => {
                if otp.is_empty() {
                    self.error = Some(t(cx, keys::auth::errors::VERIFY_FAILED));
                    cx.notify();
                    return;
                }
                let password = (!password.is_empty()).then_some(password);
                let call = move || {
                    let state = svc.verify_email_otp(&email, &otp, password.as_deref())?;
                    Ok(SignUpOutcome::SignedIn(state))
                };
                self.sign_in(AuthStep::Verify, call, window, cx);
            }
            AuthMode::EmailOtp => {
                if !self.otp_sent {
                    self.send_code(cx);
                    return;
                }
                if otp.is_empty() {
                    self.error = Some(t(cx, keys::auth::errors::VERIFY_FAILED));
                    cx.notify();
                    return;
                }
                let call = move || {
                    let state = svc.sign_in_email_otp(&email, &otp)?;
                    Ok(SignUpOutcome::SignedIn(state))
                };
                self.sign_in(AuthStep::Verify, call, window, cx);
            }
            AuthMode::ForgotPassword => {
                if !self.otp_sent {
                    self.send_code(cx);
                    return;
                }
                if password != confirm {
                    self.error = Some(t(cx, keys::auth::forgot::PASSWORD_MISMATCH));
                    cx.notify();
                    return;
                }
                if otp.is_empty() || password.is_empty() {
                    self.error = Some(t(cx, keys::auth::forgot::RESET_FAILED));
                    cx.notify();
                    return;
                }
                if let Some(wrong) = new_password_length(&password, cx) {
                    self.error = Some(wrong);
                    cx.notify();
                    return;
                }
                self.busy = true;
                self.error = None;
                cx.notify();
                self.task = Some(cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move { svc.reset_password(&email, &otp, &password) })
                        .await;
                    this.update(cx, |d, cx| {
                        d.busy = false;
                        d.task = None;
                        match res {
                            Ok(()) => {
                                d.reset_done = true;
                                d.error = None;
                            }
                            Err(err) => {
                                d.error = Some(map_auth_error(&err, AuthStep::Reset, cx));
                            }
                        }
                        cx.notify();
                    })
                    .ok();
                }));
            }
        }
    }

    /// Asks the service for a session. It may be there after this dialog is
    /// gone (dismissed, or its window closed meanwhile); the app is signed in
    /// then all the same, as its library registry already says.
    fn sign_in(
        &mut self,
        step: AuthStep,
        call: impl FnOnce() -> Result<SignUpOutcome, AccountError> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.error = None;
        cx.notify();
        let window = window.window_handle();
        cx.spawn(async move |this, cx| {
            let answer = cx.background_executor().spawn(async move { call() }).await;
            if let Ok(SignUpOutcome::SignedIn(state)) = &answer {
                cx.update(|cx| apply_account_state(state.clone(), cx));
            }
            window
                .update(cx, |_, window, cx| {
                    this.update(cx, |d, cx| d.answered(step, answer, window, cx))
                })
                .ok();
        })
        .detach();
    }

    fn answered(
        &mut self,
        step: AuthStep,
        answer: Result<SignUpOutcome, AccountError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        match answer {
            Ok(SignUpOutcome::SignedIn(_)) => self.after_sign_in(window, cx),
            Ok(SignUpOutcome::VerificationRequired { .. }) => {
                self.verify_from(AuthMode::SignUp, cx)
            }
            Err(err)
                if step == AuthStep::SignIn && err.code == AccountErrorCode::EmailNotVerified =>
            {
                self.verify_from(AuthMode::SignIn, cx);
            }
            // The code was right, the password just chosen is not the
            // account's: the address had one before. The service does not say
            // so when registering; the code showed whose address it is.
            Err(err)
                if step == AuthStep::Verify
                    && self.verify_from == AuthMode::SignUp
                    && err.code == AccountErrorCode::InvalidCredentials =>
            {
                self.set_mode(AuthMode::SignIn, cx);
                self.password.update(cx, |field, cx| field.set_text("", cx));
                self.error = Some(t(cx, keys::auth::errors::EMAIL_TAKEN));
                cx.notify();
            }
            Err(err) => {
                self.error = Some(map_auth_error(&err, step, cx));
                cx.notify();
            }
        }
    }

    fn verify_from(&mut self, from: AuthMode, cx: &mut Context<Self>) {
        self.mode = AuthMode::VerifyEmail;
        self.verify_from = from;
        self.otp_sent = false;
        self.send_code(cx);
    }

    /// Signed in: the last step while the account's library syncs, or done
    /// where nothing syncs (no supervisor).
    fn after_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !dr_shell::sync::has_control(cx) {
            (self.close.clone())(window, cx);
            return;
        }
        self.error = None;
        self.syncing = Some(SyncingStep {
            since_ms: dr_shell::sync::current_time_ms(),
            failed: false,
        });
        cx.notify();
        self.check_sync(window, cx);
    }

    /// At the last step: closes once a sync has finished since the sign-in,
    /// turns to 「同步没有完成」 when one failed, and back when the books come
    /// down again.
    fn check_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.syncing else {
            return;
        };
        let st = dr_shell::sync::status(cx);
        // Paused on this device, nothing syncs until the author goes on.
        if st.connected && (st.paused || st.last_sync_ok_ms.is_some_and(|ok| ok >= step.since_ms)) {
            self.syncing = None;
            (self.close.clone())(window, cx);
            return;
        }
        // A cycle under way has not failed yet, whatever the last one did.
        let failed = !st.syncing
            && (st.init_failed
                || (st.connected
                    && (st.retrying || st.offline || st.quota_blocked || st.reauth_required)));
        // Books coming down again after a failure: back to how far they are.
        let failed = failed || (step.failed && st.restore.is_none());
        self.syncing = Some(SyncingStep { failed, ..step });
        cx.notify();
    }

    /// 重试 at the failed last step: another sync now; the next word from
    /// the supervisor says how it went.
    fn retry_sync(&mut self, cx: &mut Context<Self>) {
        if let Some(step) = self.syncing.as_mut() {
            step.failed = false;
        }
        dr_shell::sync::sync_now(cx);
        cx.notify();
    }
}

/// Whether `text` could be an email address at all: something, an `@`, and a
/// domain with a dot in it. The service decides.
fn is_address(text: &str) -> bool {
    let Some((name, domain)) = text.split_once('@') else {
        return false;
    };
    !name.is_empty()
        && !domain.contains('@')
        && !text.contains(char::is_whitespace)
        && domain.split('.').count() > 1
        && domain.split('.').all(|part| !part.is_empty())
}

/// Which request of the dialog failed: it picks the sentence for a failure
/// the client has no sentence of its own for and the service said nothing
/// about (0.1's `authErrorMessage` fallback keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AuthStep {
    SignIn,
    SignUp,
    /// A sign-in or verification code.
    SendCode,
    /// The code that lets the author set a new password.
    SendResetCode,
    /// Checking a code: the email's verification, a code sign-in.
    Verify,
    /// Setting the new password with the code.
    Reset,
    /// The browser sign-in came back without a session.
    Browser,
}

/// What the dialog says about a failed request (2026-12-17, as 0.1): mail
/// that cannot go out, the network, too many attempts and the browser's
/// refusals each have their sentence; otherwise the service's own words,
/// and when it said nothing, the step's own failure.
pub(crate) fn map_auth_error(err: &AccountError, step: AuthStep, cx: &App) -> SharedString {
    use keys::auth::errors as e;
    log::warn!("sign-in: {step:?} failed: {:?}", err.code);
    let key: Key = match err.code {
        AccountErrorCode::MailQuotaExhausted => e::MAIL_QUOTA_EXHAUSTED,
        AccountErrorCode::MailDeliveryFailed => e::MAIL_DELIVERY_FAILED,
        AccountErrorCode::Network => keys::settings::hosted::account_errors::GENERIC,
        AccountErrorCode::RateLimited => e::RATE_LIMITED,
        AccountErrorCode::OAuthCancelled => e::OAUTH_CANCELLED,
        AccountErrorCode::OAuthAccountNotLinked => e::OAUTH_ACCOUNT_NOT_LINKED,
        AccountErrorCode::OAuthStateExpired => e::OAUTH_EXPIRED,
        AccountErrorCode::OAuthStateMismatch | AccountErrorCode::InvalidOAuthCallback => {
            e::OAUTH_FAILED
        }
        AccountErrorCode::InvalidCredentials => e::SIGN_IN_CHECK,
        AccountErrorCode::InvalidEmail => e::INVALID_EMAIL,
        AccountErrorCode::EmailAlreadyExists => e::EMAIL_TAKEN,
        AccountErrorCode::PasswordTooShort => keys::auth::new_password::WRONG_LENGTH,
        AccountErrorCode::InvalidOtp | AccountErrorCode::OtpExpired => match step {
            AuthStep::Reset => keys::auth::forgot::RESET_FAILED,
            _ => e::VERIFY_FAILED,
        },
        _ => {
            if let Some(said) = &err.server_message {
                return SharedString::from(said.clone());
            }
            match step {
                AuthStep::SignIn => e::SIGN_IN_FAILED,
                AuthStep::SignUp => e::SIGN_UP_FAILED,
                AuthStep::SendCode => e::SEND_FAILED,
                AuthStep::SendResetCode => e::SEND_CODE_FAILED,
                AuthStep::Verify => e::VERIFY_FAILED,
                AuthStep::Reset => keys::auth::forgot::RESET_FAILED,
                AuthStep::Browser => e::OAUTH_FAILED,
            }
        }
    };
    t(cx, key)
}

impl AuthDialog {
    /// The last step: 「正在同步书库」 with how far the account's books have
    /// come down, or 「同步没有完成」 with 稍后再说 and 重试.
    fn render_syncing(
        &self,
        step: SyncingStep,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        use keys::auth::sync as sy;
        let p = theme.palette;
        let s = theme.scale;
        let entity = cx.entity();
        let title = if step.failed {
            t(cx, sy::FAILED_TITLE)
        } else {
            t(cx, sy::TITLE)
        };
        let line = |text: SharedString| {
            div()
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(2).solid())
                .child(dr_ui::text::wrapped(text))
        };
        let mut body = div()
            .id("auth-syncing")
            .debug_selector(|| "auth-syncing".into())
            .flex()
            .flex_col()
            .gap(px(space::S3));
        if step.failed {
            body = body.child(line(dr_shell::sync::status(cx).not_done_line(cx)));
        } else {
            body = body.child(line(t(cx, sy::DETAIL)));
            if let Some(progress) = dr_shell::sync::status(cx).restore {
                body = body
                    .child(
                        sand::Readout::new("auth-syncing-progress", progress.ratio())
                            .color(p.accent),
                    )
                    .child(
                        div()
                            .font_role(Role::Ui)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.muted().solid())
                            .child(progress.line(cx)),
                    );
            }
        }
        let mut dialog = Dialog::new("auth-dialog", title)
            .eyebrow(t(cx, keys::auth::DIALOG_LABEL))
            .width(WIDTH)
            .on_close({
                let close = self.close.clone();
                move |window, cx| close(window, cx)
            })
            .body(body);
        if step.failed {
            let close = self.close.clone();
            dialog = dialog
                .action(
                    Button::new("auth-sync-later", t(cx, sy::LATER))
                        .text()
                        .on_click(move |_, window, cx| close(window, cx)),
                )
                .action(
                    Button::new("auth-sync-retry", t(cx, sy::RETRY))
                        .primary()
                        .on_click(move |_, _, cx| entity.update(cx, |d, cx| d.retry_sync(cx))),
                );
        }
        dialog
    }
}

impl Render for AuthDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use keys::auth;
        use keys::auth::fields as f;
        use keys::auth::forgot as fg;
        use keys::auth::otp as otp_k;
        use keys::auth::social as soc;
        use keys::auth::titles as ti;
        use keys::auth::verify as vf;

        if touch::is_phone(cx) {
            return div()
                .absolute()
                .inset_0()
                .child(self.render_phone(window, cx));
        }
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let entity = cx.entity();

        if let Some(step) = self.syncing {
            return div().child(self.render_syncing(step, &theme, cx));
        }
        self.put_caret(window, cx);

        let title_key = match self.mode {
            AuthMode::SignIn => ti::SIGNIN,
            AuthMode::SignUp => ti::SIGNUP,
            AuthMode::VerifyEmail => ti::VERIFY,
            AuthMode::EmailOtp => ti::OTP,
            AuthMode::ForgotPassword => ti::FORGOT,
        };
        let title = t(cx, title_key);
        let email_text = self.email.read(cx).text();
        let mut ways_in = crate::ways_in(cx);
        if let Some(waiting) = self.waiting_oauth.filter(|p| !ways_in.contains(p)) {
            ways_in.push(waiting);
        }

        let field_block = |label_text: SharedString, field: Entity<TextField>| {
            div()
                .flex()
                .flex_col()
                .gap(px(space::S2))
                .child(
                    div()
                        .font_role(Role::Index)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.muted().solid())
                        .child(label_text),
                )
                .child(field)
        };

        let mut body = div().flex().flex_col().gap(px(space::S4));

        if matches!(self.mode, AuthMode::SignIn | AuthMode::SignUp) && !ways_in.is_empty() {
            let mut rows = div().flex().flex_col().gap(px(space::S2));
            for provider in ways_in {
                let waiting = self.waiting_oauth == Some(provider);
                let start = entity.clone();
                let cancel = entity.clone();
                rows = rows.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(space::S2))
                        .child(
                            div().flex_1().child(
                                crate::way_in(WAYS_IN[provider as usize], provider, waiting, cx)
                                    .disabled(self.busy || self.waiting_oauth.is_some())
                                    .on_click(move |_, _, cx| {
                                        start.update(cx, |d, cx| d.start_oauth(provider, cx))
                                    }),
                            ),
                        )
                        .when(waiting, |el| {
                            el.child(
                                Button::new("auth-browser-cancel", t(cx, keys::common::CANCEL))
                                    .text()
                                    .small()
                                    .on_click(move |_, _, cx| {
                                        cancel.update(cx, |d, cx| d.cancel_oauth(cx))
                                    }),
                            )
                        }),
                );
            }
            body = body.child(rows).child(
                div()
                    .font_role(Role::Index)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.muted().solid())
                    .child(t(cx, soc::OR)),
            );
        }

        match self.mode {
            AuthMode::SignIn => {
                let e_otp = entity.clone();
                let e_forgot = entity.clone();
                let e_signup = entity.clone();
                body = body
                    .child(field_block(t(cx, f::EMAIL), self.email.clone()))
                    .child(field_block(t(cx, f::PASSWORD), self.password.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                Button::new("auth-use-otp", t(cx, auth::USE_OTP))
                                    .text()
                                    .small()
                                    .on_click(move |_, _, cx| {
                                        e_otp.update(cx, |d, cx| d.set_mode(AuthMode::EmailOtp, cx))
                                    }),
                            )
                            .child(
                                Button::new("auth-forgot", t(cx, auth::FORGOT_PASSWORD))
                                    .text()
                                    .small()
                                    .on_click(move |_, _, cx| {
                                        e_forgot.update(cx, |d, cx| {
                                            d.set_mode(AuthMode::ForgotPassword, cx)
                                        })
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(space::S2))
                            .font_role(Role::Ui)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.muted().solid())
                            .child(t(cx, auth::NO_ACCOUNT))
                            .child(
                                Button::new("auth-to-signup", t(cx, auth::CREATE_ACCOUNT))
                                    .text()
                                    .small()
                                    .on_click(move |_, _, cx| {
                                        e_signup
                                            .update(cx, |d, cx| d.set_mode(AuthMode::SignUp, cx))
                                    }),
                            ),
                    );
            }
            AuthMode::SignUp => {
                use keys::auth::legal;
                let e_signin = entity.clone();
                let mut legal_row = div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.0))
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.muted().solid())
                    .child(t(cx, legal::AGREE));
                if let Some(terms_url) = registry::terms_url() {
                    legal_row = legal_row
                        .child(
                            Button::new("auth-signup-terms", t(cx, legal::TERMS))
                                .text()
                                .small()
                                .on_click(move |_, _, cx| cx.open_url(terms_url)),
                        )
                        .child(t(cx, legal::AND));
                }
                let privacy_url = registry::privacy_url();
                legal_row = legal_row.child(
                    Button::new("auth-signup-privacy", t(cx, legal::PRIVACY))
                        .text()
                        .small()
                        .on_click(move |_, _, cx| cx.open_url(privacy_url)),
                );
                body = body
                    .child(field_block(t(cx, f::PEN_NAME), self.pen_name.clone()))
                    .child(field_block(t(cx, f::EMAIL), self.email.clone()))
                    .child(field_block(t(cx, f::PASSWORD), self.password.clone()))
                    .child(legal_row)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(space::S2))
                            .font_role(Role::Ui)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.muted().solid())
                            .child(t(cx, auth::HAS_ACCOUNT))
                            .child(
                                Button::new("auth-to-signin", t(cx, auth::SIGN_IN))
                                    .text()
                                    .small()
                                    .on_click(move |_, _, cx| {
                                        e_signin
                                            .update(cx, |d, cx| d.set_mode(AuthMode::SignIn, cx))
                                    }),
                            ),
                    );
            }
            AuthMode::VerifyEmail => {
                let e_resend = entity.clone();
                let e_back = entity.clone();
                body = body
                    .children(self.mail_line(cx).map(|words| {
                        div()
                            .font_role(Role::Ui)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.ink(2).solid())
                            .child(words)
                    }))
                    .child(field_block(t(cx, f::CODE), self.otp.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                Button::new("auth-resend", t(cx, auth::RESEND))
                                    .text()
                                    .small()
                                    .on_click(move |_, _, cx| {
                                        e_resend.update(cx, |d, cx| d.send_code(cx))
                                    }),
                            )
                            .child(
                                Button::new("auth-back-signin", t(cx, auth::BACK_TO_SIGN_IN))
                                    .text()
                                    .small()
                                    .on_click(move |_, _, cx| {
                                        e_back.update(cx, |d, cx| d.set_mode(AuthMode::SignIn, cx))
                                    }),
                            ),
                    );
            }
            AuthMode::EmailOtp => {
                let sub = if self.otp_sent {
                    tf(cx, otp_k::CODE_SUB, &[("email", &email_text)])
                } else {
                    t(cx, otp_k::EMAIL_SUB)
                };
                let e_resend = entity.clone();
                let e_back = entity.clone();
                body = body
                    .child(
                        div()
                            .font_role(Role::Ui)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.ink(2).solid())
                            .child(sub),
                    )
                    .child(field_block(t(cx, f::EMAIL), self.email.clone()))
                    .when(self.otp_sent, |el| {
                        el.child(field_block(t(cx, f::CODE), self.otp.clone()))
                            .child(
                                Button::new("auth-otp-resend", t(cx, auth::RESEND))
                                    .text()
                                    .small()
                                    .on_click(move |_, _, cx| {
                                        e_resend.update(cx, |d, cx| d.send_code(cx))
                                    }),
                            )
                    })
                    .child(
                        Button::new("auth-otp-back", t(cx, auth::BACK))
                            .text()
                            .small()
                            .on_click(move |_, _, cx| {
                                e_back.update(cx, |d, cx| d.set_mode(AuthMode::SignIn, cx))
                            }),
                    );
            }
            AuthMode::ForgotPassword => {
                let sub = if self.reset_done {
                    t(cx, fg::DONE)
                } else if self.otp_sent {
                    tf(cx, fg::CODE_SUB, &[("email", &email_text)])
                } else {
                    t(cx, fg::SUB)
                };
                let e_resend = entity.clone();
                let e_back = entity.clone();
                body = body
                    .child(
                        div()
                            .font_role(Role::Ui)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.ink(2).solid())
                            .child(sub),
                    )
                    .child(field_block(t(cx, f::EMAIL), self.email.clone()))
                    .when(self.otp_sent && !self.reset_done, |el| {
                        el.child(field_block(t(cx, f::CODE), self.otp.clone()))
                            .child(field_block(t(cx, fg::NEW_PASSWORD), self.password.clone()))
                            .child(field_block(
                                t(cx, fg::CONFIRM_PASSWORD),
                                self.confirm_password.clone(),
                            ))
                            .child(
                                Button::new("auth-forgot-resend", t(cx, auth::RESEND))
                                    .text()
                                    .small()
                                    .disabled(self.busy)
                                    .on_click(move |_, _, cx| {
                                        e_resend.update(cx, |d, cx| d.send_code(cx))
                                    }),
                            )
                    })
                    .child(
                        Button::new("auth-forgot-back", t(cx, auth::BACK_TO_SIGN_IN))
                            .text()
                            .small()
                            .on_click(move |_, _, cx| {
                                e_back.update(cx, |d, cx| d.set_mode(AuthMode::SignIn, cx))
                            }),
                    );
            }
        }

        let primary_label = match self.mode {
            AuthMode::SignIn => {
                if self.busy {
                    t(cx, auth::SIGNING_IN)
                } else {
                    t(cx, auth::SIGN_IN)
                }
            }
            AuthMode::SignUp => {
                if self.busy {
                    t(cx, auth::CREATING)
                } else {
                    t(cx, auth::SIGN_UP)
                }
            }
            AuthMode::VerifyEmail => {
                if self.busy && self.otp_sent {
                    t(cx, vf::VERIFYING)
                } else {
                    t(cx, vf::SUBMIT)
                }
            }
            AuthMode::EmailOtp => {
                if !self.otp_sent {
                    t(cx, auth::SEND_CODE)
                } else if self.busy {
                    t(cx, auth::SIGNING_IN)
                } else {
                    t(cx, auth::SIGN_IN)
                }
            }
            AuthMode::ForgotPassword => {
                if self.reset_done {
                    t(cx, auth::BACK_TO_SIGN_IN)
                } else if !self.otp_sent {
                    t(cx, auth::SEND_CODE)
                } else {
                    t(cx, fg::RESET_SUBMIT)
                }
            }
        };

        let mut dialog = Dialog::new("auth-dialog", title)
            .eyebrow(t(cx, auth::DIALOG_LABEL))
            .width(WIDTH)
            .on_close({
                let close = self.close.clone();
                move |window, cx| close(window, cx)
            })
            .body(tab_through(
                body,
                self.form_fields().into_iter().map(|f| f.focus_handle(cx)),
            ));

        if let Some(err) = &self.error {
            let color = p.danger.solid();
            dialog = dialog.status(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(space::S2))
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_body)
                    .text_color(color)
                    .child(sand::icon(Icon::StatusWarning, 14.0, color))
                    .child(
                        div()
                            .debug_selector(|| "auth-error".into())
                            .flex_1()
                            .min_w_0()
                            .child(dr_ui::text::wrapped(err.clone())),
                    ),
            );
        }

        let e_submit = entity.clone();
        let reset_done = self.reset_done;
        let submit_btn = Button::new("auth-submit", primary_label)
            .primary()
            .disabled(self.busy || self.waiting_oauth.is_some())
            .busy(self.busy)
            .on_click(move |_, window, cx| {
                e_submit.update(cx, |d, cx| {
                    if reset_done {
                        d.set_mode(AuthMode::SignIn, cx);
                    } else {
                        d.submit(window, cx);
                    }
                })
            });

        div().child(dialog.action(submit_btn))
    }
}

#[cfg(test)]
mod phone_tests;

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;

    use dr_account::AccountService;
    use dr_account::fake_server::FakeAuthServer;
    use dr_platform::SecretStore;
    use dr_shell::{Services, SettingsFile};
    use gpui::{TestAppContext, VisualTestContext, WindowHandle};
    use tempfile::TempDir;

    use super::*;
    use crate::tests::{fake_sync_control, shell_info};

    pub(super) fn service(server: &FakeAuthServer, dir: &TempDir) -> Arc<AccountService> {
        Arc::new(
            AccountService::new(
                server.config(),
                dir.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service"),
        )
    }

    pub(super) fn start(svc: Arc<AccountService>, cx: &mut TestAppContext) {
        cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            crate::init(crate::Service::with_service(svc), cx);
        });
    }

    /// The service says these in English only.
    #[gpui::test]
    fn what_is_wrong_with_an_email_is_said_in_the_authors_language(cx: &mut TestAppContext) {
        let (server, dir) = (FakeAuthServer::start(), TempDir::new().expect("tempdir"));
        start(service(&server, &dir), cx);
        cx.update(|cx| {
            use keys::auth::errors as e;
            for (code, key) in [
                (AccountErrorCode::InvalidEmail, e::INVALID_EMAIL),
                (AccountErrorCode::EmailAlreadyExists, e::EMAIL_TAKEN),
            ] {
                let mut error = AccountError::new(code, "refused");
                error.server_message = Some("In the service's words".into());
                assert_eq!(map_auth_error(&error, AuthStep::SignUp, cx), t(cx, key));
            }
        });
    }

    fn open(
        cx: &mut TestAppContext,
    ) -> (WindowHandle<AuthDialog>, VisualTestContext, Rc<Cell<bool>>) {
        let closed = Rc::new(Cell::new(false));
        let close: Close = Rc::new({
            let closed = Rc::clone(&closed);
            move |_, _| closed.set(true)
        });
        let window = cx.add_window(|window, cx| AuthDialog::new(close, window, cx));
        let vcx = VisualTestContext::from_window(*window, cx);
        (window, vcx, closed)
    }

    /// The empty password field says how long a password must be only where
    /// one is chosen: registering and setting a new one. On a phone too (one
    /// dialog, one field).
    #[gpui::test]
    fn only_a_new_password_says_how_long_it_must_be(cx: &mut TestAppContext) {
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        start(service(&server, &tmp), cx);
        for phone in [false, true] {
            cx.update(|cx| touch::set_phone(phone, cx));
            let (window, mut vcx, _) = open(cx);
            let says = |vcx: &mut VisualTestContext| {
                window
                    .update(vcx, |d, _, cx| {
                        [&d.password, &d.confirm_password]
                            .map(|field| field.read(cx).placeholder_text(cx))
                    })
                    .expect("dialog")
            };
            let (plain, length) = vcx.update(|_, cx| {
                use keys::auth::fields as f;
                (t(cx, f::PASSWORD), t(cx, f::PASSWORD_SIGNUP_PLACEHOLDER))
            });
            assert_ne!(plain, length);
            assert_eq!(says(&mut vcx)[0], plain, "opened to sign in");
            for (mode, expected) in [
                (AuthMode::SignUp, &length),
                (AuthMode::SignIn, &plain),
                (AuthMode::ForgotPassword, &length),
                (AuthMode::SignIn, &plain),
            ] {
                window
                    .update(&mut vcx, |d, _, cx| d.set_mode(mode, cx))
                    .expect("dialog");
                let [password, confirm] = says(&mut vcx);
                assert_eq!(&password, expected, "{mode:?}, phone: {phone}");
                assert_eq!(confirm, length, "a second time, the new one");
            }
        }
    }

    /// Every form opens with the caret in its first field, the mailed code's
    /// too; drawn again, it leaves the caret where the author put it.
    #[gpui::test]
    fn a_form_opens_with_the_caret_in_its_first_field(cx: &mut TestAppContext) {
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        start(service(&server, &tmp), cx);
        let (window, mut vcx, _) = open(cx);
        let holds = |vcx: &mut VisualTestContext| {
            vcx.run_until_parked();
            window
                .update(vcx, |d, window, cx| {
                    [&d.pen_name, &d.email, &d.password, &d.otp]
                        .map(|field| field.read(cx).focus_handle(cx).is_focused(window))
                })
                .expect("dialog")
        };
        let [name, email, password, code] =
            [0, 1, 2, 3].map(|field| [0, 1, 2, 3].map(|at| at == field));
        assert_eq!(holds(&mut vcx), email, "opened to sign in");
        for (mode, sent, expected) in [
            (AuthMode::SignUp, false, name),
            (AuthMode::VerifyEmail, false, code),
            (AuthMode::SignIn, false, email),
            (AuthMode::EmailOtp, false, email),
            (AuthMode::EmailOtp, true, code),
            (AuthMode::ForgotPassword, false, email),
            (AuthMode::ForgotPassword, true, code),
        ] {
            window
                .update(&mut vcx, |d, _, cx| {
                    d.set_mode(mode, cx);
                    d.otp_sent = sent;
                })
                .expect("dialog");
            assert_eq!(holds(&mut vcx), expected, "{mode:?}, code sent: {sent}");
        }
        window
            .update(&mut vcx, |d, window, cx| {
                let field = d.password.read(cx).focus_handle(cx);
                window.focus(&field, cx);
                cx.notify();
            })
            .expect("dialog");
        assert_eq!(holds(&mut vcx), password, "where the author put it");

        // Tab walks the form in front, and only the fields it shows.
        window
            .update(&mut vcx, |d, _, cx| d.set_mode(AuthMode::SignUp, cx))
            .expect("dialog");
        assert_eq!(holds(&mut vcx), name);
        for expected in [email, password, name] {
            vcx.simulate_keystrokes("tab");
            assert_eq!(holds(&mut vcx), expected);
        }
        vcx.simulate_keystrokes("shift-tab");
        assert_eq!(holds(&mut vcx), password);
    }

    /// ACC-027: the window closes while the sign-in is under way. The service
    /// is signed in and its registry names the account's library, so the app
    /// is signed in too.
    #[gpui::test]
    fn a_sign_in_whose_window_closed_is_still_a_sign_in(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let svc = service(&server, &tmp);
        svc.sign_up_email("林昭", "closed@example.test", "correct-horse-battery")
            .expect("sign up");
        svc.sign_out().expect("sign out");
        start(svc.clone(), cx);
        let (window, mut vcx, _) = open(cx);
        window
            .update(&mut vcx, |d, window, cx| {
                d.email
                    .update(cx, |f, cx| f.set_text("closed@example.test", cx));
                d.password
                    .update(cx, |f, cx| f.set_text("correct-horse-battery", cx));
                d.submit(window, cx);
                window.remove_window();
            })
            .expect("dialog");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !cx.update(|cx| cx.global::<Service>().state.status.has_account()) {
            assert!(std::time::Instant::now() < deadline, "the sign-in is told");
            std::thread::sleep(std::time::Duration::from_millis(10));
            cx.run_until_parked();
        }
    }

    /// A form that says how long a new password must be keeps to it, and says
    /// it again, before anything is sent.
    #[gpui::test]
    fn a_new_password_is_as_long_as_the_form_says(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        start(service(&server, &tmp), cx);
        let (window, mut vcx, _) = open(cx);
        let sign_up = "/api/auth/sign-up/email";
        let reset = "/api/auth/email-otp/reset-password";
        for (mode, route) in [
            (AuthMode::SignUp, sign_up),
            (AuthMode::ForgotPassword, reset),
        ] {
            for (password, sent) in [("九个字符的密码啊呀", 0), ("ten-chars!", 1)] {
                window
                    .update(&mut vcx, |d, window, cx| {
                        d.set_mode(mode, cx);
                        d.otp_sent = mode == AuthMode::ForgotPassword;
                        for (field, words) in [
                            (&d.pen_name, "林昭"),
                            (&d.email, "length@example.test"),
                            (&d.password, password),
                            (&d.confirm_password, password),
                            (&d.otp, "123456"),
                        ] {
                            field.update(cx, |f, cx| f.set_text(words, cx));
                        }
                        d.submit(window, cx);
                    })
                    .expect("dialog");
                settle(window, &mut vcx);
                assert_eq!(server.requests_to("POST", route), sent, "{mode:?}");
                if sent == 0 {
                    let says =
                        vcx.update(|_, cx| t(cx, keys::auth::fields::PASSWORD_SIGNUP_PLACEHOLDER));
                    assert_eq!(error(window, &mut vcx), Some(says), "{mode:?}");
                }
            }
        }
    }

    /// The service mails no code when an account is made: the dialog asks for
    /// one, says where it is, and says so when it could not go out (0.1's
    /// verify step).
    #[gpui::test]
    fn signing_up_asks_for_the_code_and_says_when_it_could_not_go_out(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        start(service(&server, &tmp), cx);
        let (window, mut vcx, _) = open(cx);
        let mail = "/api/auth/email-otp/send-verification-otp";
        let address = "code@example.test";
        server.fail_route(
            mail,
            Some((502, "MAIL_DELIVERY_FAILED", "Mail provider rejected")),
        );
        window
            .update(&mut vcx, |d, window, cx| {
                d.set_mode(AuthMode::SignUp, cx);
                for (field, words) in [
                    (&d.pen_name, "林昭"),
                    (&d.email, address),
                    (&d.password, "correct-horse-battery"),
                ] {
                    field.update(cx, |f, cx| f.set_text(words, cx));
                }
                d.submit(window, cx);
            })
            .expect("dialog");
        settle(window, &mut vcx);
        let line = |vcx: &mut VisualTestContext| {
            window
                .update(vcx, |d, _, cx| (d.mode, d.mail_line(cx)))
                .expect("dialog")
        };
        let why = vcx.update(|_, cx| t(cx, keys::auth::errors::MAIL_DELIVERY_FAILED));
        assert_eq!(
            line(&mut vcx),
            (AuthMode::VerifyEmail, None),
            "no code went out"
        );
        assert_eq!(error(window, &mut vcx), Some(why));

        // Sent again, it is on its way and then there.
        server.fail_route(mail, None);
        let says = |vcx: &mut VisualTestContext, key: Key| {
            vcx.update(|_, cx| tf(cx, key, &[("email", &address)]))
        };
        let on_its_way = says(&mut vcx, keys::auth::verify::SENDING);
        let sent = says(&mut vcx, keys::auth::verify::SENT);
        window
            .update(&mut vcx, |d, _, cx| d.send_code(cx))
            .expect("dialog");
        assert_eq!(line(&mut vcx).1, Some(on_its_way));
        settle(window, &mut vcx);
        assert_eq!(line(&mut vcx).1, Some(sent));
        assert_eq!(error(window, &mut vcx), None);
        assert!(server.last_otp_for(address).is_some());
    }

    /// X-r4p-14: what is wrong with the address is said in the author's
    /// language wherever one is typed, and an address that has an account
    /// already leads back to signing in, once its code showed whose it is:
    /// the service does not say so when registering.
    #[gpui::test]
    fn registering_an_address_again_leads_to_signing_in(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        start(service(&server, &tmp), cx);
        server.verify_without_session();
        let (window, mut vcx, _) = open(cx);
        let taken = "again@example.test";
        let fill = |vcx: &mut VisualTestContext, mode: AuthMode, email: &str, password: &str| {
            window
                .update(vcx, |d, window, cx| {
                    d.set_mode(mode, cx);
                    for (field, words) in [
                        (&d.pen_name, "林昭"),
                        (&d.email, email),
                        (&d.password, password),
                    ] {
                        field.update(cx, |f, cx| f.set_text(words, cx));
                    }
                    d.submit(window, cx);
                })
                .expect("dialog");
            settle(window, vcx);
        };
        let says = |vcx: &mut VisualTestContext, key: Key| vcx.update(|_, cx| Some(t(cx, key)));

        let wrong = says(&mut vcx, keys::auth::errors::INVALID_EMAIL);
        fill(&mut vcx, AuthMode::SignUp, "abc@@wrong", "correct-horse-1");
        assert_eq!(error(window, &mut vcx), wrong);
        for address in ["not-an-email", "a b@example.test", "me@example", "@x.test"] {
            let asked = server.request_count();
            fill(&mut vcx, AuthMode::ForgotPassword, address, "");
            assert_eq!(error(window, &mut vcx), wrong, "{address}");
            assert_eq!(server.request_count(), asked, "{address}");
        }

        // One account, and then the same address with another password.
        for password in ["correct-horse-1", "another-horse-2"] {
            fill(&mut vcx, AuthMode::SignUp, taken, password);
            assert_eq!(error(window, &mut vcx), None);
        }
        let code = server.last_otp_for(taken).expect("a code");
        window
            .update(&mut vcx, |d, window, cx| {
                assert_eq!(d.mode, AuthMode::VerifyEmail);
                d.otp.update(cx, |f, cx| f.set_text(code, cx));
                d.submit(window, cx);
            })
            .expect("dialog");
        settle(window, &mut vcx);
        assert_eq!(
            error(window, &mut vcx),
            says(&mut vcx, keys::auth::errors::EMAIL_TAKEN)
        );
        window
            .update(&mut vcx, |d, _, cx| {
                assert_eq!(d.mode, AuthMode::SignIn);
                assert_eq!(d.email.read(cx).text(), taken);
                assert_eq!(d.password.read(cx).text(), "");
            })
            .expect("dialog");
    }

    /// Runs until the dialog's request is answered.
    pub(super) fn settle(window: WindowHandle<AuthDialog>, vcx: &mut VisualTestContext) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            vcx.run_until_parked();
            let busy = window
                .update(vcx, |d, _, _| d.busy || d.task.is_some())
                .expect("dialog");
            if !busy {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for the request"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn error(
        window: WindowHandle<AuthDialog>,
        vcx: &mut VisualTestContext,
    ) -> Option<SharedString> {
        window
            .update(vcx, |d, _, _| d.error.clone())
            .expect("dialog")
    }

    /// ACC-005: a long failure ran out of the dialog on one line.
    #[gpui::test]
    fn a_long_failure_is_read_to_its_end(cx: &mut TestAppContext) {
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        start(service(&server, &tmp), cx);
        let (window, mut vcx, _) = open(cx);
        vcx.simulate_resize(gpui::size(px(700.0), px(800.0)));
        let height = |vcx: &mut VisualTestContext, text: String| {
            window
                .update(vcx, |d, _, cx| {
                    d.error = Some(text.into());
                    cx.notify();
                })
                .expect("dialog");
            vcx.run_until_parked();
            let at = vcx.debug_bounds("auth-error").expect("the failure");
            assert!(at.size.width <= px(WIDTH), "{at:?}");
            at.size.height
        };
        let one = height(&mut vcx, "不对".into());
        let long = height(&mut vcx, "这个邮箱还没有注册，先去注册一个账号。".repeat(4));
        assert!(long >= one * 2.0, "{long:?} of {one:?}");
    }

    /// 2026-12-17 作者定 (0.1's `authErrorMessage`): mail that cannot go out,
    /// too many attempts and the network each have their sentence; a reason
    /// the client has none for shows the service's own words, and the
    /// step's own failure when it said nothing.
    #[gpui::test]
    fn the_dialog_says_why_a_code_was_not_sent(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        start(service(&server, &tmp), cx);
        let (window, mut vcx, _) = open(cx);
        window
            .update(&mut vcx, |d, _, cx| {
                d.set_mode(AuthMode::EmailOtp, cx);
                d.email
                    .update(cx, |f, cx| f.set_text("codes@example.test", cx));
            })
            .expect("dialog");
        let send = "/api/auth/email-otp/send-verification-otp";
        let reset = "/api/auth/email-otp/request-password-reset";
        // The route, how it fails (status, code, message; `None`: the
        // service unreachable), the dialog's mode and what it says.
        type Failure<'a> = Option<(u16, &'a str, &'a str)>;
        let cases: [(&str, Failure, AuthMode, Key); 6] = [
            (
                send,
                Some((503, "MAIL_QUOTA_EXHAUSTED", "Daily mail quota reached")),
                AuthMode::EmailOtp,
                keys::auth::errors::MAIL_QUOTA_EXHAUSTED,
            ),
            (
                send,
                Some((502, "MAIL_DELIVERY_FAILED", "Mail provider rejected")),
                AuthMode::EmailOtp,
                keys::auth::errors::MAIL_DELIVERY_FAILED,
            ),
            (
                send,
                Some((429, "", "Too many requests")),
                AuthMode::EmailOtp,
                keys::auth::errors::RATE_LIMITED,
            ),
            (
                send,
                Some((400, "SOMETHING_NEW", "")),
                AuthMode::EmailOtp,
                keys::auth::errors::SEND_FAILED,
            ),
            (
                reset,
                Some((400, "SOMETHING_NEW", "")),
                AuthMode::ForgotPassword,
                keys::auth::errors::SEND_CODE_FAILED,
            ),
            (
                send,
                None,
                AuthMode::EmailOtp,
                keys::settings::hosted::account_errors::GENERIC,
            ),
        ];
        for (route, failure, mode, key) in cases {
            server.fail_route(route, failure);
            server.set_offline(failure.is_none());
            window
                .update(&mut vcx, |d, _, cx| {
                    d.set_mode(mode, cx);
                    d.send_code(cx);
                })
                .expect("dialog");
            settle(window, &mut vcx);
            let expected = vcx.update(|_, cx| t(cx, key));
            assert_eq!(
                error(window, &mut vcx),
                Some(expected),
                "{route} {failure:?}"
            );
            server.fail_route(route, None);
        }
        server.set_offline(false);

        // The service's own words for a reason the client has no sentence for.
        server.fail_route(send, Some((400, "SOMETHING_NEW", "这个邮箱暂时不能注册")));
        window
            .update(&mut vcx, |d, _, cx| {
                d.set_mode(AuthMode::EmailOtp, cx);
                d.send_code(cx);
            })
            .expect("dialog");
        settle(window, &mut vcx);
        assert_eq!(
            error(window, &mut vcx).as_deref(),
            Some("这个邮箱暂时不能注册")
        );
    }

    /// The browser hands back a refusal in place of a code: the dialog stops
    /// waiting and says so (0.1's `nativeOAuthErrorKey`).
    #[gpui::test]
    fn a_browser_sign_in_turned_down_says_so(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        start(service(&server, &tmp), cx);
        let (window, mut vcx, closed) = open(cx);
        use OAuthProvider::{Apple, Google};
        for (provider, error_param, key) in [
            (Google, "access_denied", keys::auth::errors::OAUTH_CANCELLED),
            (Apple, "access_denied", keys::auth::errors::OAUTH_CANCELLED),
            (
                Google,
                "account_not_linked",
                keys::auth::errors::OAUTH_ACCOUNT_NOT_LINKED,
            ),
            (Apple, "expired", keys::auth::errors::OAUTH_EXPIRED),
        ] {
            window
                .update(&mut vcx, |d, _, cx| d.start_oauth(provider, cx))
                .expect("dialog");
            assert!(
                window
                    .update(&mut vcx, |d, _, _| d.waiting_oauth.is_some())
                    .expect("dialog")
            );
            vcx.update(|_, cx| {
                crate::handle_oauth_deep_link(
                    format!("drifting://auth/callback?error={error_param}&state=synthetic"),
                    cx,
                );
            });
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while window
                .update(&mut vcx, |d, _, _| d.waiting_oauth.is_some())
                .expect("dialog")
            {
                assert!(std::time::Instant::now() < deadline, "timed out");
                std::thread::sleep(Duration::from_millis(10));
                vcx.run_until_parked();
            }
            let expected = vcx.update(|_, cx| t(cx, key));
            assert_eq!(error(window, &mut vcx), Some(expected), "{error_param}");
        }
        assert!(!closed.get());
    }

    /// Where the app has a window of its own for the sign-in page (iOS), the
    /// page opens there and not in the author's browser. What it leads back
    /// to is taken from it, not from a link; closed, the dialog is back at
    /// its form without a word; and a page that cannot be shown says so.
    #[gpui::test]
    fn a_browser_sign_in_goes_through_the_apps_own_window(cx: &mut TestAppContext) {
        use futures::channel::oneshot;
        type Up = Rc<std::cell::RefCell<Vec<(String, oneshot::Sender<Answer>)>>>;

        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        start(service(&server, &tmp), cx);
        let up = Up::default();
        cx.update(|cx| {
            let up = up.clone();
            crate::set_browser(
                move |page, scheme, _| {
                    assert_eq!(scheme, "drifting");
                    let (tx, rx) = oneshot::channel();
                    up.borrow_mut().push((page, tx));
                    rx
                },
                cx,
            );
        });
        let (window, mut vcx, closed) = open(cx);
        let mut ends = |provider: OAuthProvider, answer: Answer, error_key: Option<Key>| {
            window
                .update(&mut vcx, |d, _, cx| d.start_oauth(provider, cx))
                .expect("dialog");
            let waiting = |vcx: &mut _| {
                window
                    .update(vcx, |d, _, _| d.waiting_oauth.is_some())
                    .expect("dialog")
            };
            assert!(waiting(&mut vcx));
            let (page, answers) = up.borrow_mut().pop().expect("the page is up");
            let asked = format!("/api/auth/oauth-redirect/{}?", provider.id());
            assert!(page.contains(&asked), "{page}");
            answers.send(answer).expect("the dialog waits for it");
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            vcx.run_until_parked();
            while waiting(&mut vcx) {
                assert!(std::time::Instant::now() < deadline, "timed out");
                std::thread::sleep(Duration::from_millis(10));
                vcx.run_until_parked();
            }
            let expected = error_key.map(|key| vcx.update(|_, cx| t(cx, key)));
            assert_eq!(error(window, &mut vcx), expected);
        };
        for provider in OAuthProvider::ALL {
            ends(provider, Answer::Closed, None);
            ends(
                provider,
                Answer::Failed,
                Some(keys::auth::errors::BROWSER_FAILED),
            );
            ends(
                provider,
                Answer::Came("drifting://auth/callback?error=access_denied&state=synthetic".into()),
                Some(keys::auth::errors::OAUTH_CANCELLED),
            );
        }
        assert!(!closed.get());
        assert!(cx.opened_url().is_none());
    }

    /// 2026-12-17 作者定 (0.1's last sign-in step): signed in, the dialog
    /// stays 「正在同步书库」 with how far the books have come down; a failed
    /// sync turns it to 「同步没有完成」 with 稍后再说 and 重试; a finished
    /// sync closes it.
    #[gpui::test]
    fn signing_in_waits_for_the_first_sync_and_offers_a_retry(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let other = TempDir::new().expect("tempdir");
        service(&server, &other)
            .sign_up_email("林昭", "first-sync@example.test", "correct-horse-battery")
            .expect("sign up elsewhere");
        let tmp = TempDir::new().expect("tempdir");
        start(service(&server, &tmp), cx);
        let (status, sync_now) = cx.update(fake_sync_control);
        {
            let mut st = status.borrow_mut();
            st.syncing = true;
            st.restore = Some(dr_shell::sync::RestoreProgress {
                done_bytes: 1 << 20,
                total_bytes: 4 << 20,
            });
        }
        let (window, mut vcx, closed) = open(cx);
        window
            .update(&mut vcx, |d, _, cx| {
                d.email
                    .update(cx, |f, cx| f.set_text("first-sync@example.test", cx));
                d.password
                    .update(cx, |f, cx| f.set_text("correct-horse-battery", cx));
            })
            .expect("dialog");
        window
            .update(&mut vcx, |d, window, cx| d.submit(window, cx))
            .expect("dialog");
        settle(window, &mut vcx);
        assert!(!closed.get(), "the dialog waits for the first sync");
        assert!(
            window
                .update(&mut vcx, |d, _, _| d.is_syncing())
                .expect("dialog")
        );
        assert!(vcx.debug_bounds("auth-syncing").is_some());
        assert!(vcx.debug_bounds("auth-sync-retry").is_none());

        // The cycle failed.
        {
            let mut st = status.borrow_mut();
            st.syncing = false;
            st.retrying = true;
        }
        vcx.update(|_, cx| dr_shell::sync::notify_status_changed(cx));
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("auth-sync-later").is_some());
        let retry = vcx.debug_bounds("auth-sync-retry").expect("重试");
        vcx.simulate_click(retry.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        assert_eq!(sync_now.get(), 1);
        assert!(vcx.debug_bounds("auth-sync-retry").is_none());
        assert!(!closed.get());

        // That one fails too; another begins by itself, and nothing has come
        // of it yet.
        let mut tell = |change: fn(&mut dr_shell::sync::SyncUiStatus)| {
            change(&mut status.borrow_mut());
            vcx.update(|_, cx| dr_shell::sync::notify_status_changed(cx));
            vcx.run_until_parked();
            vcx.debug_bounds("auth-sync-retry").is_some()
        };
        assert!(tell(|st| {
            st.offline = true;
            st.restore = None;
        }));
        assert!(tell(|st| st.syncing = true));
        // The books come down again: back to how far they are.
        assert!(!tell(|st| {
            st.offline = false;
            st.restore = Some(dr_shell::sync::RestoreProgress {
                done_bytes: 2 << 20,
                total_bytes: 4 << 20,
            });
        }));
        assert!(!closed.get());

        // The retry finished.
        {
            let mut st = status.borrow_mut();
            st.retrying = false;
            st.restore = None;
            st.last_sync_ok_ms = Some(dr_shell::sync::current_time_ms() + 1);
        }
        vcx.update(|_, cx| dr_shell::sync::notify_status_changed(cx));
        vcx.run_until_parked();
        assert!(closed.get());
    }
}
