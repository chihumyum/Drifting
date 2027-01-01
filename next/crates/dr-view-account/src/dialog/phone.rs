//! The sign-in on a phone (the phone prototype's `in`, `up`, `otp`, `otp2`,
//! `forgot`, `wait`, `syncing`): each step is a page over the one it was
//! opened from, its fields at the head, its button right after them and the
//! ways on under that. The way back goes one page back and keeps what was
//! typed; a code goes with its page, it belonged to that mail.
//!
//! What the steps do is the dialog's ([`AuthDialog::submit`] and the rest).

use dr_ui::{
    form,
    tokens::{radius, surface},
    touch,
};
use dr_view_sea::{Hold, HoldKind, Sea, char_sea};
use gpui::{AnyElement, StatefulInteractiveElement as _};

use super::*;

/// How many figures a code has.
const CODE: usize = 6;
/// A code's box.
const BOX_HEIGHT: f32 = 56.0;
const BOX_GAP: f32 = 8.0;

/// One page of the sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PhonePage {
    SignIn,
    SignUp,
    Verify,
    OtpMail,
    OtpCode,
    ForgotMail,
    ForgotCode,
    /// Waiting for the browser.
    Browser,
}

impl PhonePage {
    pub(crate) fn id(self) -> &'static str {
        match self {
            PhonePage::SignIn => "auth-page-signin",
            PhonePage::SignUp => "auth-page-signup",
            PhonePage::Verify => "auth-page-verify",
            PhonePage::OtpMail => "auth-page-otp",
            PhonePage::OtpCode => "auth-page-otp-code",
            PhonePage::ForgotMail => "auth-page-forgot",
            PhonePage::ForgotCode => "auth-page-forgot-code",
            PhonePage::Browser => "auth-page-browser",
        }
    }

    fn has_code(self) -> bool {
        matches!(
            self,
            PhonePage::Verify | PhonePage::OtpCode | PhonePage::ForgotCode
        )
    }
}

/// The figures of a code out of what was typed or pasted.
pub(super) fn figures(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_digit)
        .take(CODE)
        .collect()
}

impl AuthDialog {
    /// The pages open, the sign-in first and the one in front last.
    pub(crate) fn phone_pages(&self) -> Vec<PhonePage> {
        let mut pages = vec![PhonePage::SignIn];
        if self.waiting_oauth.is_some() {
            pages.push(PhonePage::Browser);
            return pages;
        }
        match self.mode {
            AuthMode::SignIn => {}
            AuthMode::SignUp => pages.push(PhonePage::SignUp),
            AuthMode::VerifyEmail => {
                if self.verify_from == AuthMode::SignUp {
                    pages.push(PhonePage::SignUp);
                }
                pages.push(PhonePage::Verify);
            }
            AuthMode::EmailOtp => {
                pages.push(PhonePage::OtpMail);
                if self.otp_sent {
                    pages.push(PhonePage::OtpCode);
                }
            }
            AuthMode::ForgotPassword => {
                pages.push(PhonePage::ForgotMail);
                if self.otp_sent {
                    pages.push(PhonePage::ForgotCode);
                }
            }
        }
        pages
    }

    fn front(&self) -> PhonePage {
        *self.phone_pages().last().unwrap_or(&PhonePage::SignIn)
    }

    /// One page back; off the first one the sign-in is over. What a page was
    /// waiting for is let go of, as closing the dialog does.
    pub(crate) fn step_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let front = self.front();
        self.task = None;
        self.busy = false;
        self.error = None;
        if front.has_code() {
            self.otp.update(cx, |f, cx| f.set_text("", cx));
        }
        match front {
            PhonePage::SignIn => (self.close.clone())(window, cx),
            PhonePage::Browser => self.cancel_oauth(cx),
            PhonePage::OtpCode => self.otp_sent = false,
            PhonePage::ForgotCode if !self.reset_done => self.otp_sent = false,
            PhonePage::Verify => {
                let from = self.verify_from;
                self.set_mode(from, cx);
            }
            _ => self.set_mode(AuthMode::SignIn, cx),
        }
        cx.notify();
    }

    /// Another code: the last one's figures go with it.
    fn resend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.otp.update(cx, |f, cx| f.set_text("", cx));
        let field = self.otp.read(cx).focus_handle(cx);
        window.focus(&field, cx);
        self.send_code(cx);
    }

    /// The fields of `page`, in order.
    fn fields_of(&self, page: PhonePage) -> Vec<Entity<TextField>> {
        match page {
            PhonePage::SignIn => vec![self.email.clone(), self.password.clone()],
            PhonePage::SignUp => vec![
                self.pen_name.clone(),
                self.email.clone(),
                self.password.clone(),
            ],
            PhonePage::Verify | PhonePage::OtpCode => vec![self.otp.clone()],
            PhonePage::OtpMail | PhonePage::ForgotMail => vec![self.email.clone()],
            PhonePage::ForgotCode if self.reset_done => Vec::new(),
            PhonePage::ForgotCode => vec![
                self.otp.clone(),
                self.password.clone(),
                self.confirm_password.clone(),
            ],
            PhonePage::Browser => Vec::new(),
        }
    }

    /// The keyboard's return key in `field`: on to the next field while it
    /// is empty; otherwise the page's button.
    pub(super) fn phone_return(
        &mut self,
        field: &Entity<TextField>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fields = self.fields_of(self.front());
        let next = fields
            .iter()
            .skip_while(|f| *f != field)
            .nth(1)
            .filter(|f| f.read(cx).text().is_empty());
        match next {
            Some(next) => {
                let next = next.read(cx).focus_handle(cx);
                window.focus(&next, cx);
            }
            None => self.submit(window, cx),
        }
    }

    pub(super) fn render_phone(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        if let Some(step) = self.syncing {
            return self.phone_syncing(step, &theme, window, cx);
        }
        let pages = self.phone_pages();
        let front = self.front();
        let fields = self.fields_of(front);
        // A code's page takes the keys as it comes; any other goes on with
        // them when a field of the page before it had them.
        if self.page_in_front != Some(front) {
            self.page_in_front = Some(front);
            let has_keys = |f: &Entity<TextField>| f.read(cx).focus_handle(cx).is_focused(window);
            let left_behind = !fields.iter().any(has_keys)
                && [
                    &self.pen_name,
                    &self.email,
                    &self.password,
                    &self.confirm_password,
                    &self.otp,
                ]
                .into_iter()
                .any(has_keys);
            match fields.first() {
                Some(field) if front.has_code() || left_behind => {
                    let field = field.read(cx).focus_handle(cx);
                    window.focus(&field, cx);
                }
                None if left_behind => window.blur(cx),
                _ => {}
            }
        }
        let focused = fields
            .iter()
            .position(|f| f.read(cx).focus_handle(cx).is_focused(window));
        // A code's page has its line over the fields.
        let above = usize::from(matches!(
            front,
            PhonePage::Verify
                | PhonePage::OtpMail
                | PhonePage::OtpCode
                | PhonePage::ForgotMail
                | PhonePage::ForgotCode
        ));
        self.sight.keep(focused.map(|i| i + above), cx);
        let mut stack = div()
            .id("auth-pages")
            .absolute()
            .inset_0()
            .debug_selector(|| "auth-pages".into());
        for page in pages {
            stack = stack.child(self.phone_page(page, page == front, &theme, window, cx));
        }
        stack.into_any_element()
    }

    fn phone_page(
        &self,
        page: PhonePage,
        front: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use keys::auth;
        use keys::auth::{fields as f, forgot as fg, otp as otp_k, titles as ti, verify as vf};

        let entity = cx.entity();
        let email = self.email.read(cx).text();
        let busy = front && self.busy;
        let title = t(
            cx,
            match page {
                PhonePage::SignIn | PhonePage::Browser => ti::SIGNIN,
                PhonePage::SignUp => ti::SIGNUP,
                PhonePage::Verify => ti::VERIFY,
                PhonePage::OtpMail | PhonePage::OtpCode => ti::OTP,
                PhonePage::ForgotMail | PhonePage::ForgotCode => ti::FORGOT,
            },
        );
        let line = |text: SharedString| form::line(text, theme).into_any_element();
        let field = |label: Key, field: &Entity<TextField>, cx: &App| {
            form::field(t(cx, label), field.clone(), theme).into_any_element()
        };
        let to = |id: &'static str, label: Key, mode: AuthMode, cx: &App| {
            let entity = entity.clone();
            form::link(
                id,
                t(cx, label),
                false,
                move |_, cx| entity.update(cx, |d, cx| d.set_mode(mode, cx)),
                theme,
            )
        };
        let resend = |cx: &App| {
            let entity = entity.clone();
            form::link(
                "auth-resend",
                t(cx, auth::RESEND),
                busy,
                move |window, cx| entity.update(cx, |d, cx| d.resend(window, cx)),
                theme,
            )
        };
        let mut fields: Vec<AnyElement> = Vec::new();
        let mut links: Vec<AnyElement> = Vec::new();
        let mut under: Option<AnyElement> = None;
        let button = match page {
            PhonePage::Browser => {
                return self.phone_browser(title, theme, window, cx);
            }
            PhonePage::SignIn => {
                fields.push(field(f::EMAIL, &self.email, cx));
                fields.push(field(f::PASSWORD, &self.password, cx));
                links.push(to("auth-use-otp", auth::USE_OTP, AuthMode::EmailOtp, cx));
                links.push(to(
                    "auth-forgot",
                    auth::FORGOT_PASSWORD,
                    AuthMode::ForgotPassword,
                    cx,
                ));
                links.push(to("auth-to-signup", auth::SIGN_UP, AuthMode::SignUp, cx));
                under = self.phone_ways_in(theme, cx);
                if busy {
                    auth::SIGNING_IN
                } else {
                    auth::SIGN_IN
                }
            }
            PhonePage::SignUp => {
                fields.push(field(f::PEN_NAME, &self.pen_name, cx));
                fields.push(field(f::EMAIL, &self.email, cx));
                fields.push(field(f::PASSWORD, &self.password, cx));
                links.push(to(
                    "auth-to-signin",
                    auth::BACK_TO_SIGN_IN,
                    AuthMode::SignIn,
                    cx,
                ));
                under = Some(phone_legal(theme, cx));
                if busy { auth::CREATING } else { auth::SIGN_UP }
            }
            PhonePage::Verify => {
                fields.extend(self.mail_line(cx).map(line));
                fields.push(self.code_boxes(theme, window, cx));
                links.push(resend(cx));
                if busy && self.otp_sent {
                    vf::VERIFYING
                } else {
                    vf::SUBMIT
                }
            }
            PhonePage::OtpMail => {
                fields.push(line(t(cx, otp_k::EMAIL_SUB)));
                fields.push(field(f::EMAIL, &self.email, cx));
                auth::SEND_CODE
            }
            PhonePage::OtpCode => {
                fields.push(line(tf(cx, otp_k::CODE_SUB, &[("email", &email)])));
                fields.push(self.code_boxes(theme, window, cx));
                links.push(resend(cx));
                if busy {
                    auth::SIGNING_IN
                } else {
                    auth::SIGN_IN
                }
            }
            PhonePage::ForgotMail => {
                fields.push(line(t(cx, fg::SUB)));
                fields.push(field(f::EMAIL, &self.email, cx));
                auth::SEND_CODE
            }
            PhonePage::ForgotCode if self.reset_done => {
                fields.push(line(t(cx, fg::DONE)));
                auth::BACK_TO_SIGN_IN
            }
            PhonePage::ForgotCode => {
                fields.push(line(tf(cx, fg::CODE_SUB, &[("email", &email)])));
                fields.push(self.code_boxes(theme, window, cx));
                fields.push(field(fg::NEW_PASSWORD, &self.password, cx));
                fields.push(field(fg::CONFIRM_PASSWORD, &self.confirm_password, cx));
                links.push(resend(cx));
                fg::RESET_SUBMIT
            }
        };
        let submit = entity.clone();
        let done = self.reset_done;
        let foot = div()
            .flex()
            .flex_col()
            .when_some(self.error.clone().filter(|_| front), |el, err| {
                let color = theme.palette.danger.solid();
                el.child(
                    div()
                        .id("auth-error")
                        .debug_selector(|| "auth-error".into())
                        .pb(px(10.0))
                        .px(px(2.0))
                        .flex()
                        .flex_row()
                        .gap(px(space::S2))
                        .font_role(Role::Ui)
                        .type_px(theme.scale.secondary, 22.0)
                        .text_color(color)
                        .child(div().flex_none().pt(px(4.0)).child(sand::icon(
                            Icon::StatusWarning,
                            14.0,
                            color,
                        )))
                        .child(div().flex_1().min_w_0().child(dr_ui::text::wrapped(err))),
                )
            })
            .child(
                Button::new("auth-submit", t(cx, button))
                    .primary()
                    .wide()
                    .disabled(busy)
                    .busy(busy)
                    .on_click(move |_, window, cx| {
                        submit.update(cx, |d, cx| {
                            if done {
                                d.set_mode(AuthMode::SignIn, cx);
                            } else {
                                d.submit(window, cx);
                            }
                        })
                    }),
            )
            .when(!links.is_empty(), |el| {
                el.child(form::links(links).pt(px(4.0)))
            })
            .children(under);
        // The pages under the one in front are drawn to be uncovered by it:
        // they scroll by themselves.
        let own;
        let scroll = if front {
            &self.sight.scroll
        } else {
            own = gpui::ScrollHandle::new();
            &own
        };
        let body = form::body(
            dr_ui::style::child_id(&page.id().into(), "fields"),
            scroll,
            fields,
            foot,
            cx,
        );
        self.phone_head(page, title, cx).render(body, window, cx)
    }

    fn phone_head(
        &self,
        page: PhonePage,
        title: SharedString,
        cx: &mut Context<Self>,
    ) -> touch::Page {
        let entity = cx.entity();
        touch::Page::new(
            page.id(),
            title,
            t(cx, keys::auth::BACK),
            move |window, cx| entity.update(cx, |d, cx| d.step_back(window, cx)),
        )
    }

    /// 「或」, then the browser's ways in, under the form.
    fn phone_ways_in(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ways_in = crate::ways_in(cx);
        if ways_in.is_empty() {
            return None;
        }
        let entity = cx.entity();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_center()
                        .font_role(Role::Ui)
                        .type_px(theme.scale.caption + 1.0, theme.scale.line_caption + 2.0)
                        .text_color(theme.palette.muted().solid())
                        .child(t(cx, keys::auth::social::OR)),
                )
                .children(ways_in.into_iter().map(|provider| {
                    let start = entity.clone();
                    crate::way_in(WAYS_IN[provider as usize], provider, false, cx)
                        .wide()
                        .disabled(self.busy)
                        .on_click(move |_, _, cx| {
                            start.update(cx, |d, cx| d.start_oauth(provider, cx))
                        })
                }))
                .into_any_element(),
        )
    }

    /// Waiting for the browser: it says so, and 取消 is the way back.
    fn phone_browser(
        &self,
        title: SharedString,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let entity = cx.entity();
        let body = div()
            .size_full()
            .pb(px(touch::edge(cx)))
            .px(px(30.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(22.0))
            .child(
                div()
                    .id("auth-waiting")
                    .debug_selector(|| "auth-waiting".into())
                    .text_center()
                    .font_role(Role::Ui)
                    .type_px(s.body, s.line_body)
                    .text_color(p.ink(2).solid())
                    .child(t(cx, keys::auth::social::WAITING)),
            )
            .child(
                div().w_full().child(
                    Button::new("auth-browser-cancel", t(cx, keys::common::CANCEL))
                        .wide()
                        .on_click(move |_, window, cx| {
                            entity.update(cx, |d, cx| d.step_back(window, cx))
                        }),
                ),
            );
        self.phone_head(PhonePage::Browser, title, cx)
            .render(body, window, cx)
    }

    /// A code in boxes, one figure in each. The field under them takes the
    /// keys; the box the next figure goes to has a line round it.
    fn code_boxes(&self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme.palette;
        let typed: Vec<char> = figures(&self.otp.read(cx).text()).chars().collect();
        let handle = self.otp.read(cx).focus_handle(cx);
        let focused = handle.is_focused(window);
        let at = typed.len().min(CODE - 1);
        div()
            .id("auth-code")
            .debug_selector(|| "auth-code".into())
            .role(gpui::Role::Group)
            .aria_label(t(cx, keys::auth::fields::CODE))
            .relative()
            .flex_none()
            .h(px(BOX_HEIGHT))
            .flex()
            .flex_row()
            .gap(px(BOX_GAP))
            // Seen through the boxes: only its caret and its keys are used.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(0.0)
                    .child(self.otp.clone()),
            )
            .children((0..CODE).map(|i| {
                let here = focused && i == at;
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .rounded(px(radius::SM))
                    .bg(p.page.solid())
                    .border(px(if here { 1.0 } else { surface::HAIRLINE }))
                    .border_color(if here {
                        p.accent.solid()
                    } else {
                        p.local_hairline()
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_role(Role::Structure)
                    .type_px(theme.scale.title + 4.0, theme.scale.line_title + 2.0)
                    .text_color(p.ink(1).solid())
                    .children(typed.get(i).map(|c| c.to_string()))
            }))
            // A press anywhere writes on at the end.
            .child(
                div()
                    .id("auth-code-press")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_click(move |_, window, cx| window.focus(&handle, cx)),
            )
            .into_any_element()
    }

    /// 「正在同步书库」 over the sea: no way back, it can be left for later.
    fn phone_syncing(
        &mut self,
        step: SyncingStep,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use keys::auth::sync as sy;
        let (p, s) = (theme.palette, theme.scale);
        let sea = Sea::of(window, cx);
        self.sea
            .get_or_insert_with(|| sea.hold(HoldKind::Rain, window));
        let entity = cx.entity();
        let later = self.close.clone();
        let line = |text: SharedString| {
            div()
                .font_role(Role::Ui)
                .type_px(s.body, 25.0)
                .text_color(p.ink(2).solid())
                .child(dr_ui::text::wrapped(text))
        };
        let mut column = div()
            .id("auth-syncing")
            .debug_selector(|| "auth-syncing".into())
            .p(px(14.0))
            .rounded(px(radius::SM))
            .bg(p.desk.alpha(0.88))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .font_role(Role::Structure)
                    .type_px(theme.scale.title + 4.0, theme.scale.line_title + 6.0)
                    .text_color(p.ink(1).solid())
                    .child(t(
                        cx,
                        if step.failed {
                            sy::FAILED_TITLE
                        } else {
                            sy::TITLE
                        },
                    )),
            );
        if step.failed {
            column = column.child(line(dr_shell::sync::status(cx).not_done_line(cx)));
        } else {
            column = column.child(line(t(cx, sy::DETAIL)));
            if let Some(progress) = dr_shell::sync::status(cx).restore {
                column = column
                    .child(
                        div()
                            .pt(px(8.0))
                            .font_role(Role::Ui)
                            .type_px(theme.scale.caption + 1.0, theme.scale.line_caption + 2.0)
                            .text_color(p.ink(3).solid())
                            .child(progress.line(cx)),
                    )
                    .child(
                        sand::Readout::new("auth-syncing-progress", progress.ratio())
                            .color(p.accent),
                    );
            }
        }
        if step.failed {
            column = column.child(
                div().pt(px(10.0)).child(
                    Button::new("auth-sync-retry", t(cx, sy::RETRY))
                        .primary()
                        .wide()
                        .on_click(move |_, _, cx| entity.update(cx, |d, cx| d.retry_sync(cx))),
                ),
            );
        }
        column = column.child(
            div().pt(px(if step.failed { 0.0 } else { 10.0 })).child(
                Button::new("auth-sync-later", t(cx, sy::LATER))
                    .wide()
                    .on_click(move |_, window, cx| later(window, cx)),
            ),
        );
        dr_ui::components::paper::flat_surface(
            p.desk,
            div()
                .id("auth-syncing-page")
                .absolute()
                .inset_0()
                .occlude()
                .child(char_sea(&sea))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .pt(px(touch::head(cx)))
                        .pb(px(touch::edge(cx)))
                        .px(px(16.0))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .child(column),
                ),
        )
        .into_any_element()
    }
}

/// What signing up agrees to.
fn phone_legal(theme: &Theme, cx: &App) -> AnyElement {
    use keys::auth::legal;
    let opens = |id: &'static str, label: Key, url: &'static str| {
        form::link(
            id,
            t(cx, label),
            false,
            move |_, cx| cx.open_url(url),
            theme,
        )
    };
    let mut row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(px(4.0))
        .font_role(Role::Ui)
        .type_px(theme.scale.caption + 1.0, theme.scale.line_caption + 2.0)
        .text_color(theme.palette.muted().solid())
        .child(t(cx, legal::AGREE));
    if let Some(url) = registry::terms_url() {
        row = row
            .child(opens("auth-signup-terms", legal::TERMS, url))
            .child(t(cx, legal::AND));
    }
    row.child(opens(
        "auth-signup-privacy",
        legal::PRIVACY,
        registry::privacy_url(),
    ))
    .into_any_element()
}

/// The sea's hold while 「正在同步书库」 lies on it.
pub(super) type SeaUnder = Option<Hold>;
