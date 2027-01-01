//! The feedback dialog (components.md, 「提交反馈」).
//!
//! The dialog shell (dr-ui's `Dialog`): the message field, a small index-type
//! label over the reply-to field (it opens with the signed-in account's
//! email; feedback the Hosted service stores cannot go without an address,
//! and the field's placeholder says 「必填」 instead of 「选填」), a row with
//! the switch 「附上脱敏诊断摘要」
//! and the text button 「预览」 that opens a read-only hairline card with the
//! summary in the index face. Actions: cancel (「忽略」 for a crash
//! follow-up) and send. Once sent: the done mark and 「已发送」, only
//! 「关闭」 left. When sending fails: 「没能发出」 in the danger colour, the
//! primary button becomes 「重试」 and 「用邮件发送」 with the outward arrow
//! stands beside it. Without the Hosted service 「用邮件发送」 is the primary
//! button from the start.
//!
//! Closing, as in 0.1: the ✕ always closes (a message already on its way
//! still goes, and still retires its notice); a click on the mist closes
//! only while nothing is written and nothing is being sent; Esc and Cancel
//! close unless it is sending. The message is a multi-line field, at least
//! five lines high and at most twelve, then it scrolls: Enter starts a new
//! line, ⌘↩ (Ctrl+Enter elsewhere) sends. One that is too long to send is
//! said beside the actions.

use std::time::SystemTime;

use dr_i18n::keys::feedback as fb;
use dr_platform::feedback::{self, Delivery, Draft, FollowUp, Problem, SendError};
use dr_shell::dialogs::{Close, FollowUpNotice};
use dr_shell::notifications::Notifications;
use dr_shell::{Strings, t};
use dr_ui::{
    Theme,
    components::{Button, Dialog, Switch, scroll_y},
    fonts::Role,
    form,
    input::{
        Takes,
        area::TextArea,
        field::{FieldEvent, TextField},
        tab_through,
    },
    sand::{self, Icon},
    style::DrStyled,
    tokens::{radius, space},
    touch,
};
use gpui::{
    AnyElement, AppContext as _, Context, Entity, Focusable as _, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Task, Window, div,
    prelude::FluentBuilder as _, px,
};

use crate::Service;

/// The key context around the dialog.
pub const KEY_CONTEXT: &str = "FeedbackDialog";
/// 0.1's card width.
pub const WIDTH: f32 = 520.0;
/// The message field is at least this many lines high (0.1).
pub const MESSAGE_ROWS: f32 = 5.0;
/// And at most this many: the address and the buttons stay on screen.
pub const MESSAGE_MOST_ROWS: f32 = 12.0;

/// Where the dialog is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Editing,
    Sending,
    Sent,
    /// The send failed; the author can try again, or send by mail.
    Failed,
}

pub struct FeedbackDialog {
    message: Entity<TextArea>,
    contact: Entity<TextField>,
    follow_up: Option<FollowUpNotice>,
    /// Taken once as the dialog opens, so the preview is exactly what is sent.
    summary: String,
    attach: bool,
    preview: bool,
    phase: Phase,
    /// On a phone: the page's scrolled fields.
    sight: form::Sight,
    close: Close,
    sending: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl FeedbackDialog {
    pub fn new(
        follow_up: Option<FollowUpNotice>,
        close: Close,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FeedbackDialog {
        // The one summary Settings › Privacy copies too: the sync
        // runtime's state and M42's, as 0.1 reported its sync engine's and
        // its updater's.
        let summary = dr_shell::settings::panel::diagnostics_summary(cx);
        let placeholder = t(
            cx,
            if follow_up.is_some() {
                fb::crash::PLACEHOLDER
            } else {
                fb::PLACEHOLDER
            },
        );
        let contact_placeholder = t(
            cx,
            if Self::contact_required_for(follow_up.is_some(), cx) {
                fb::CONTACT_REQUIRED
            } else {
                fb::CONTACT_PLACEHOLDER
            },
        );
        // The signed-in account's address, as 0.1 opened with.
        let account_email = cx
            .try_global::<Service>()
            .and_then(|s| s.account_email.clone());
        let message = cx.new(|cx| {
            TextArea::new("feedback-message", window, cx)
                .framed(MESSAGE_ROWS)
                .at_most(MESSAGE_MOST_ROWS)
                .placeholder(placeholder)
        });
        let contact = cx.new(|cx| {
            let mut field = TextField::new("feedback-contact", window, cx)
                .small()
                .tall()
                .takes(Takes::Email)
                .placeholder(contact_placeholder);
            if let Some(email) = account_email {
                field.set_text(email, cx);
            }
            field
        });
        let subscriptions = vec![
            cx.subscribe_in(&message, window, Self::on_message),
            cx.subscribe_in(&contact, window, Self::on_contact),
        ];
        let focus = message.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        FeedbackDialog {
            message,
            contact,
            follow_up,
            summary,
            attach: true,
            preview: false,
            phase: Phase::Editing,
            sight: form::Sight::default(),
            close,
            sending: None,
            _subscriptions: subscriptions,
        }
    }

    /// The message already written as it opens (the page shown when the
    /// library cannot be opened: its first line and code), the caret after
    /// it.
    pub fn with_message(self, message: impl Into<String>, cx: &mut Context<Self>) -> Self {
        let message = message.into();
        self.message
            .update(cx, |field, cx| field.set_text(message, cx));
        self
    }

    pub fn message_field(&self) -> &Entity<TextArea> {
        &self.message
    }

    pub fn contact_field(&self) -> &Entity<TextField> {
        &self.contact
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn follow_up(&self) -> Option<&FollowUpNotice> {
        self.follow_up.as_ref()
    }

    /// The summary the dialog would attach (the preview's text).
    pub fn summary(&self) -> &str {
        &self.summary
    }

    pub fn attaches_summary(&self) -> bool {
        self.attach
    }

    pub fn set_attach(&mut self, attach: bool, cx: &mut Context<Self>) {
        if !self.locked() {
            self.attach = attach;
            cx.notify();
        }
    }

    pub fn toggle_preview(&mut self, cx: &mut Context<Self>) {
        self.preview = self.attach && !self.preview;
        cx.notify();
    }

    /// The message: ⌘↩ sends (Enter is a new line), Esc closes.
    fn on_message(
        &mut self,
        _: &Entity<TextArea>,
        event: &FieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            FieldEvent::Changed(_) => cx.notify(),
            FieldEvent::Cancelled => self.dismiss(window, cx),
            FieldEvent::Submitted(_) => self.submit(window, cx),
            FieldEvent::Blurred => {}
        }
    }

    /// The reply-to address: Esc closes; Enter does nothing (0.1).
    fn on_contact(
        &mut self,
        _: &Entity<TextField>,
        event: &FieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            FieldEvent::Changed(_) => cx.notify(),
            FieldEvent::Cancelled => self.dismiss(window, cx),
            FieldEvent::Submitted(_) | FieldEvent::Blurred => {}
        }
    }

    fn locked(&self) -> bool {
        matches!(self.phase, Phase::Sending | Phase::Sent)
    }

    /// Whether this dialog's feedback must carry a reply-to address: what
    /// the Hosted service stores, unless it is a crash follow-up
    /// (`feedback::contact_required`). As in 0.1 it follows where the
    /// feedback was to go as the dialog opened, so it stays required for the
    /// mail a failed send offers.
    pub fn contact_required(&self, cx: &gpui::App) -> bool {
        Self::contact_required_for(self.follow_up.is_some(), cx)
    }

    fn contact_required_for(follow_up: bool, cx: &gpui::App) -> bool {
        cx.try_global::<Service>()
            .is_some_and(|s| feedback::contact_required(&s.delivery, follow_up))
    }

    fn problems(&self, cx: &gpui::App) -> Vec<Problem> {
        feedback::problems(
            &self.message.read(cx).text(),
            &self.contact.read(cx).text(),
            self.contact_required(cx),
        )
    }

    /// Whether the primary button hands the message to the mail client.
    pub fn by_email(&self, cx: &gpui::App) -> bool {
        cx.try_global::<Service>()
            .is_none_or(|s| s.delivery == Delivery::Email)
    }

    fn draft(&self, cx: &gpui::App) -> Draft {
        Draft {
            message: self.message.read(cx).text(),
            contact_email: self.contact.read(cx).text(),
            diagnostics: self.attach.then(|| self.summary.clone()),
            follow_up: self.follow_up.as_ref().map(|f| FollowUp {
                crash_id: f.crash_id.clone(),
                occurred_at: f.at,
            }),
            locale: Strings::get(cx).locale().code().to_owned(),
        }
    }

    /// Sends (or, by mail, hands over) the message. Nothing happens while
    /// the message is empty or too long, the address is missing where it is
    /// required or is not one, or it is already on its way.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() || !self.problems(cx).is_empty() {
            return;
        }
        let Some(service) = cx.try_global::<Service>().cloned() else {
            return;
        };
        let Delivery::Hosted(endpoint) = service.delivery.clone() else {
            self.submit_by_email(window, cx);
            return;
        };
        let draft = self.draft(cx);
        let payload = feedback::payload(&draft, &service.sender(), SystemTime::now());
        let session = service.session.clone();
        let notice = self.follow_up.as_ref().map(|f| f.notice);
        self.set_phase(Phase::Sending, cx);
        self.sending = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { feedback::send(&endpoint, session.as_deref(), &payload) })
                .await;
            // Retired here, not by the dialog: the ✕ may have closed it
            // while the message was on its way (0.1 did the same).
            if result.is_ok()
                && let Some(notice) = notice
            {
                cx.update(|cx| Notifications::remove(notice, cx));
            }
            this.update(cx, |dialog, cx| dialog.finish(result, cx)).ok();
        }));
    }

    /// Hands the message to the mail client: the only way without the Hosted
    /// service, and the other one after a send failed. Under the same
    /// conditions as [`Self::submit`].
    pub fn submit_by_email(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() || !self.problems(cx).is_empty() {
            return;
        }
        let Some(service) = cx.try_global::<Service>().cloned() else {
            return;
        };
        let subject = t(
            cx,
            if self.follow_up.is_some() {
                fb::crash::EMAIL_SUBJECT
            } else {
                fb::EMAIL_SUBJECT
            },
        );
        let url = feedback::email_url(&self.draft(cx), &service.sender(), &subject);
        cx.open_url(&url);
        self.retire(cx);
        (self.close.clone())(window, cx);
    }

    /// What the dialog says beside its actions, and whether it is a problem.
    pub fn said(&self, cx: &gpui::App) -> Option<(SharedString, bool)> {
        let too_long = self.problems(cx).contains(&Problem::MessageTooLong);
        let (key, bad) = match self.phase {
            Phase::Sent => (fb::SENT, false),
            _ if too_long => (fb::TOO_LONG, true),
            Phase::Failed => (fb::FAILED, true),
            Phase::Editing | Phase::Sending => return None,
        };
        Some((t(cx, key), bad))
    }

    /// The primary button's words.
    fn send_label(&self, by_email: bool) -> dr_i18n::Key {
        match self.phase {
            _ if by_email => fb::SEND_BY_EMAIL,
            Phase::Sending => fb::SENDING,
            Phase::Failed => fb::RETRY,
            Phase::Editing | Phase::Sent => fb::SEND,
        }
    }

    fn finish(&mut self, result: Result<(), SendError>, cx: &mut Context<Self>) {
        self.sending = None;
        match result {
            Ok(()) => self.set_phase(Phase::Sent, cx),
            Err(error) => {
                log::warn!("feedback was not sent: {error}");
                self.set_phase(Phase::Failed, cx);
            }
        }
    }

    fn set_phase(&mut self, phase: Phase, cx: &mut Context<Self>) {
        self.phase = phase;
        let locked = self.locked();
        self.message.update(cx, |f, cx| f.set_disabled(locked, cx));
        self.contact.update(cx, |f, cx| f.set_disabled(locked, cx));
        cx.notify();
    }

    /// A follow-up's notice goes once a note was sent or the author ignored
    /// it.
    fn retire(&self, cx: &mut gpui::App) {
        if let Some(follow_up) = &self.follow_up {
            Notifications::remove(follow_up.notice, cx);
        }
    }

    /// Cancel, Esc, Close: the notice stays. Not while sending.
    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase != Phase::Sending {
            (self.close.clone())(window, cx);
        }
    }

    /// The ✕: always closes, the notice stays. A message already on its way
    /// still goes, and still retires its notice once it arrives.
    pub fn close_button(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sending) = self.sending.take() {
            sending.detach();
        }
        (self.close.clone())(window, cx);
    }

    /// A click on the mist: closes only while nothing is written (spaces
    /// are nothing) and nothing is being sent, so no words are lost (0.1's
    /// `closeOnBackdrop`).
    pub fn mist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase != Phase::Sending && self.message.read(cx).text().trim().is_empty() {
            (self.close.clone())(window, cx);
        }
    }

    /// 「忽略」 on a crash follow-up: retire the notice and close.
    pub fn ignore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase != Phase::Sending {
            self.retire(cx);
            (self.close.clone())(window, cx);
        }
    }
}

impl FeedbackDialog {
    /// The same on a phone (the phone prototype's `fb`): a page, what is to
    /// be said at its head, 「发送」 over the keyboard.
    fn on_phone(
        &mut self,
        title: SharedString,
        by_email: bool,
        can_send: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let entity = cx.entity();
        let locked = self.locked();
        let shown = self.attach && self.preview;
        let see = entity.clone();
        let attach = div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(space::S3))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_role(Role::Ui)
                    .type_px(s.body, s.line_body)
                    .text_color(p.ink(1).solid())
                    .child(dr_ui::text::wrapped(t(cx, fb::ATTACH_DIAGNOSTICS)))
                    .child(form::link(
                        "feedback-preview",
                        t(cx, if shown { fb::HIDE_PREVIEW } else { fb::PREVIEW }),
                        !self.attach || locked,
                        move |_, cx| see.update(cx, |d, cx| d.toggle_preview(cx)),
                        &theme,
                    )),
            )
            .child(
                Switch::new("feedback-attach", self.attach)
                    .label(t(cx, fb::ATTACH_DIAGNOSTICS))
                    .disabled(locked)
                    .on_change({
                        let entity = entity.clone();
                        move |on, _, cx| entity.update(cx, |d, cx| d.set_attach(on, cx))
                    }),
            );
        let mut fields: Vec<AnyElement> = Vec::new();
        if let Some(follow_up) = &self.follow_up {
            let at = chrono::DateTime::<chrono::Local>::from(follow_up.at);
            fields
                .push(form::line(at.format("%m/%d %H:%M").to_string(), &theme).into_any_element());
        }
        let first = fields.len();
        fields.push(self.message.clone().into_any_element());
        fields
            .push(form::field(t(cx, fb::CONTACT), self.contact.clone(), &theme).into_any_element());
        fields.push(attach.into_any_element());
        if shown {
            fields.push(
                div()
                    .id("feedback-preview-card")
                    .debug_selector(|| "feedback-preview-card".into())
                    .flex_none()
                    .p(px(12.0))
                    .rounded(px(radius::SM))
                    .bg(p.paper.solid())
                    .font_role(Role::Index)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(3).solid())
                    .child(self.summary.clone())
                    .into_any_element(),
            );
        }
        let said = self.said(cx).map(|(words, bad)| {
            let color = if bad { p.danger } else { p.ink(2) };
            form::said(words, color.solid(), &theme)
        });
        let button = if self.phase == Phase::Sent {
            let entity = entity.clone();
            Button::new("feedback-close", t(cx, fb::CLOSE))
                .wide()
                .on_click(move |_, window, cx| entity.update(cx, |d, cx| d.dismiss(window, cx)))
        } else {
            let entity = entity.clone();
            Button::new("feedback-send", t(cx, self.send_label(by_email)))
                .primary()
                .wide()
                .disabled(!can_send)
                .busy(self.phase == Phase::Sending)
                .when(by_email, |b| b.icon(Icon::ArrowOut))
                .on_click(move |_, window, cx| entity.update(cx, |d, cx| d.submit(window, cx)))
        };
        let mail = (self.phase == Phase::Failed && !by_email).then(|| {
            let entity = entity.clone();
            form::links([form::link(
                "feedback-mail",
                t(cx, fb::SEND_BY_EMAIL),
                !can_send,
                move |window, cx| entity.update(cx, |d, cx| d.submit_by_email(window, cx)),
                &theme,
            )])
        });
        let ignore = (self.follow_up.is_some() && self.phase != Phase::Sent).then(|| {
            let entity = entity.clone();
            form::links([form::link(
                "feedback-cancel",
                t(cx, fb::crash::IGNORE),
                self.phase == Phase::Sending,
                move |window, cx| entity.update(cx, |d, cx| d.ignore(window, cx)),
                &theme,
            )])
        });
        let foot = div()
            .flex()
            .flex_col()
            .children(said)
            .child(button)
            .children(mail)
            .children(ignore);
        let focused = [
            self.message.read(cx).focus_handle(cx),
            self.contact.read(cx).focus_handle(cx),
        ]
        .iter()
        .position(|f| f.is_focused(window))
        .map(|i| i + first);
        self.sight.keep(focused, cx);
        let body = form::body("feedback-body", &self.sight.scroll, fields, foot, cx);
        touch::Page::new("feedback-dialog", title, t(cx, fb::CLOSE), {
            move |window, cx| entity.update(cx, |d, cx| d.close_button(window, cx))
        })
        .render(body, window, cx)
    }
}

impl Render for FeedbackDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let entity = cx.entity();
        let follow_up = self.follow_up.is_some();
        let title = t(
            cx,
            if follow_up {
                fb::crash::TITLE
            } else {
                fb::TITLE
            },
        );
        let problems = self.problems(cx);
        let invalid_email = problems.contains(&Problem::InvalidEmail);
        let locked = self.locked();
        let can_send = problems.is_empty() && !locked;
        let by_email = self.by_email(cx);

        let label = |text: SharedString, danger: bool| {
            div()
                .font_role(Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(if danger {
                    p.danger.solid()
                } else {
                    p.muted().solid()
                })
                .child(text)
        };
        let contact = div()
            .flex()
            .flex_col()
            .gap(px(space::S2))
            .child(label(t(cx, fb::CONTACT), invalid_email))
            .child(self.contact.clone());
        let attach = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(space::S3))
            .child(
                Switch::new("feedback-attach", self.attach)
                    .label(t(cx, fb::ATTACH_DIAGNOSTICS))
                    .disabled(locked)
                    .on_change({
                        let entity = entity.clone();
                        move |on, _, cx| entity.update(cx, |d, cx| d.set_attach(on, cx))
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(2).solid())
                    .child(t(cx, fb::ATTACH_DIAGNOSTICS)),
            )
            .child(
                Button::new(
                    "feedback-preview",
                    t(
                        cx,
                        if self.attach && self.preview {
                            fb::HIDE_PREVIEW
                        } else {
                            fb::PREVIEW
                        },
                    ),
                )
                .text()
                .small()
                .disabled(!self.attach || locked)
                .on_click({
                    let entity = entity.clone();
                    move |_, _, cx| entity.update(cx, |d, cx| d.toggle_preview(cx))
                }),
            );
        let preview = (self.attach && self.preview).then(|| {
            scroll_y("feedback-preview-card")
                .max_h(px(200.0))
                .p(px(space::S4))
                .border(px(0.5))
                .border_color(p.hairline())
                .font_role(Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(2).solid())
                .child(self.summary.clone())
        });

        let status = self.said(cx).map(|(words, bad)| {
            let (icon, color) = if bad {
                (Icon::StatusWarning, p.danger.solid())
            } else {
                (Icon::StatusDone, p.ink(2).solid())
            };
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(space::S2))
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_body)
                .text_color(color)
                .child(sand::icon(icon, 14.0, color))
                .child(words)
        });

        let message = self.message.clone();
        if theme.touch() {
            return div()
                .absolute()
                .inset_0()
                .key_context(KEY_CONTEXT)
                .child(self.on_phone(title, by_email, can_send, window, cx));
        }
        let mut dialog = Dialog::new("feedback-dialog", title)
            .width(WIDTH)
            .on_close({
                let entity = entity.clone();
                move |window, cx| entity.update(cx, |d, cx| d.close_button(window, cx))
            })
            .on_mist({
                let entity = entity.clone();
                move |window, cx| entity.update(cx, |d, cx| d.mist(window, cx))
            })
            .body(message)
            .body(contact)
            .body(attach)
            .when_some(preview, |d, preview| d.body(preview));
        if let Some(follow_up) = &self.follow_up {
            let at = chrono::DateTime::<chrono::Local>::from(follow_up.at);
            dialog = dialog.eyebrow(at.format("%m/%d %H:%M").to_string());
        }
        if let Some(status) = status {
            dialog = dialog.status(status);
        }
        dialog = if self.phase == Phase::Sent {
            dialog.action(Button::new("feedback-close", t(cx, fb::CLOSE)).on_click({
                let entity = entity.clone();
                move |_, window, cx| entity.update(cx, |d, cx| d.dismiss(window, cx))
            }))
        } else {
            let cancel = Button::new(
                "feedback-cancel",
                t(
                    cx,
                    if follow_up {
                        fb::crash::IGNORE
                    } else {
                        fb::CANCEL
                    },
                ),
            )
            .disabled(self.phase == Phase::Sending)
            .on_click({
                let entity = entity.clone();
                move |_, window, cx| {
                    entity.update(cx, |d, cx| {
                        if d.follow_up.is_some() {
                            d.ignore(window, cx)
                        } else {
                            d.dismiss(window, cx)
                        }
                    })
                }
            });
            let mail = (self.phase == Phase::Failed && !by_email).then(|| {
                Button::new("feedback-mail", t(cx, fb::SEND_BY_EMAIL))
                    .disabled(!can_send)
                    .icon(Icon::ArrowOut)
                    .on_click({
                        let entity = entity.clone();
                        move |_, window, cx| {
                            entity.update(cx, |d, cx| d.submit_by_email(window, cx))
                        }
                    })
            });
            let send = Button::new("feedback-send", t(cx, self.send_label(by_email)))
                .primary()
                .disabled(!can_send)
                .busy(self.phase == Phase::Sending)
                .when(by_email, |b| b.icon(Icon::ArrowOut))
                .on_click({
                    let entity = entity.clone();
                    move |_, window, cx| entity.update(cx, |d, cx| d.submit(window, cx))
                });
            dialog
                .action(cancel)
                .when_some(mail, |d, mail| d.action(mail))
                .action(send)
        };

        tab_through(
            div().key_context(KEY_CONTEXT),
            [self.message.focus_handle(cx), self.contact.focus_handle(cx)],
        )
        .child(dialog)
    }
}
