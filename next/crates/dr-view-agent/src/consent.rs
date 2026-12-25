//! 「把内容发给 X？」: before the author's writing first goes to a model
//! provider, the author is asked, once for each (App Review Guideline
//! 5.1.2(i): say where personal data goes, third-party AI included, and get
//! explicit permission).
//!
//! - What keeps the promise is below, in [`dr_agent_providers::consent`]: a
//!   request to a provider not agreed to is never sent, whoever makes it.
//!   This module only asks, and remembers.
//! - Asked right after a connection is made, and otherwise before the first
//!   thing sent over it ([`agreed_or_ask`]), which goes on by itself once
//!   the author agrees. What was connected in 0.1, or before the question
//!   existed, is asked about the same way.
//! - Remembered on this device alone ([`KEEP`]), never with the account,
//!   with the time and the version of the words that were agreed to
//!   ([`VERSION`]). Taken back in Settings → 模型与 API; a connection that is
//!   removed takes it along.

use std::collections::BTreeMap;

use dr_agent::Provider;
use dr_agent_providers::consent::Recipient;
use dr_i18n::keys::ai_consent as k;
use dr_i18n::{Locale, keys};
use dr_shell::{
    Settings,
    actions::Dismiss,
    strings::{Strings, t, tf},
};
use dr_ui::{
    Theme,
    components::{Button, Dialog},
    fonts::Role,
    style::DrStyled,
};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement, Render, SharedString, Styled, Window, div,
    px,
};
use serde::{Deserialize, Serialize};
use std::{cell::Cell, rc::Rc};

use crate::connection::{Connections, provider_name};

/// The device's own memory of what was agreed to, by recipient.
pub const KEEP: &str = "agent.consents";
/// The version of the question's words. Raised when they come to say
/// something else (another kind of content, another recipient): what was
/// agreed to in the old words is asked about again.
pub const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agreed {
    /// Unix milliseconds.
    pub at: i64,
    pub version: u32,
}

/// What is remembered in the words in use now.
pub(crate) fn read(cx: &App) -> BTreeMap<String, Agreed> {
    if !cx.has_global::<Settings>() {
        return BTreeMap::new();
    }
    let Some(kept) = Settings::read(cx)
        .device_memory(KEEP)
        .and_then(|value| value.as_object())
    else {
        return BTreeMap::new();
    };
    kept.iter()
        .filter_map(|(id, value)| {
            let agreed: Agreed = serde_json::from_value(value.clone()).ok()?;
            (agreed.version == VERSION).then(|| (id.clone(), agreed))
        })
        .collect()
}

pub(crate) fn write(kept: &BTreeMap<String, Agreed>, cx: &mut App) {
    if !cx.has_global::<Settings>() {
        return;
    }
    let value = (!kept.is_empty()).then(|| serde_json::json!(kept));
    Settings::update(cx, |file| {
        file.set_device_memory(KEEP, value);
    });
}

/// The connection as Settings names it.
pub fn name(recipient: &Recipient) -> SharedString {
    match recipient {
        Recipient::Provider(provider) => provider_name(*provider).into(),
        Recipient::Service(host) => host.clone().into(),
    }
}

/// Who gets what is sent.
fn company(recipient: &Recipient) -> SharedString {
    match recipient {
        Recipient::Provider(Provider::Chatgpt | Provider::Openai) => "OpenAI".into(),
        other => name(other),
    }
}

/// The provider's own page on what it does with content sent this way
/// (each looked up on 2026-12-25). A custom service has none that is known.
pub fn privacy_page(recipient: &Recipient, locale: Locale) -> Option<&'static str> {
    let Recipient::Provider(provider) = recipient else {
        return None;
    };
    match provider {
        Provider::Chatgpt => Some("https://openai.com/policies/privacy-policy/"),
        // The policy above leaves what goes through the API to this page.
        Provider::Openai => Some("https://openai.com/enterprise-privacy/"),
        Provider::Anthropic => Some("https://www.anthropic.com/legal/privacy"),
        Provider::Deepseek => Some(match locale {
            Locale::ZhCn | Locale::ZhTw => {
                "https://cdn.deepseek.com/policies/zh-CN/deepseek-privacy-policy.html"
            }
            _ => "https://cdn.deepseek.com/policies/en-US/deepseek-privacy-policy.html",
        }),
        Provider::Local => None,
    }
}

/// Under a connection in Settings: whether content may be sent over it, and
/// taking that back, or agreeing now.
pub(crate) fn settings_row(
    connections: &Entity<Connections>,
    recipient: Recipient,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let agreed = connections.read(cx).consented(&recipient);
    let id = recipient.id();
    let connections = connections.clone();
    let button = if agreed {
        Button::new(format!("consent-withdraw-{id}"), t(cx, k::WITHDRAW))
            .on_click(move |_, _, cx| connections.update(cx, |c, cx| c.withdraw(&recipient, cx)))
    } else {
        Button::new(format!("consent-ask-{id}"), t(cx, k::ASK))
            .on_click(move |_, window, cx| ask(&connections, recipient.clone(), window, cx))
    };
    div()
        .debug_selector(move || format!("consent-row-{id}"))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .text_color(theme.palette.muted().solid())
                .child(t(cx, if agreed { k::AGREED } else { k::NOT_AGREED })),
        )
        .child(button.small().text())
        .into_any_element()
}

type Then = Box<dyn FnOnce(&mut App)>;

/// Whether what the author just asked for may be sent with the model
/// selected now. When it may not yet, asks, and runs `then` once the author
/// agrees; the caller leaves everything as it was, so 「暂不」 loses nothing.
pub fn agreed_or_ask(
    connections: &Entity<Connections>,
    cx: &mut App,
    then: impl FnOnce(&mut App) + 'static,
) -> bool {
    let Some(recipient) = connections.read(cx).consent_wanted() else {
        return true;
    };
    open(connections, recipient, None, Some(Box::new(then)), cx);
    false
}

/// The question from its row in Settings.
pub(crate) fn ask(
    connections: &Entity<Connections>,
    recipient: Recipient,
    window: &Window,
    cx: &mut App,
) {
    open(
        connections,
        recipient,
        Some(window.window_handle()),
        None,
        cx,
    );
}

/// A connection was just made: asks about it, unless it was agreed to before
/// or another dialog is open (then the first thing sent asks).
pub(crate) fn connected(
    connections: &Entity<Connections>,
    recipient: Option<Recipient>,
    window: &Window,
    cx: &mut App,
) {
    let Some(recipient) = recipient else { return };
    if connections.read(cx).consented(&recipient) {
        return;
    }
    let free = window
        .root::<dr_shell::Workspace>()
        .flatten()
        .is_some_and(|ws| !ws.read(cx).modal());
    if free {
        ask(connections, recipient, window, cx);
    }
}

fn open(
    connections: &Entity<Connections>,
    recipient: Recipient,
    window: Option<AnyWindowHandle>,
    then: Option<Then>,
    cx: &mut App,
) {
    let slot: Rc<Cell<Option<gpui::EntityId>>> = Rc::default();
    let shown = slot.clone();
    let close: dr_shell::dialogs::Close = Rc::new(move |_, cx| {
        if let Some(id) = shown.get() {
            dr_shell::dialogs::hide(cx, id);
        }
    });
    let connections = connections.clone();
    let view = cx.new(|cx| ConsentDialog {
        connections,
        recipient,
        then,
        close,
        focus: cx.focus_handle(),
        before: None,
        drawn: false,
    });
    slot.set(Some(view.entity_id()));
    match window {
        Some(window) => dr_shell::dialogs::show_in(window, cx, view.into()),
        None => dr_shell::dialogs::show(cx, view.into()),
    }
}

pub struct ConsentDialog {
    connections: Entity<Connections>,
    recipient: Recipient,
    /// What waits for the answer.
    then: Option<Then>,
    close: dr_shell::dialogs::Close,
    /// Holds the keyboard while it is asked: the ↵ that sent a message does
    /// not reach the composer again.
    focus: FocusHandle,
    /// What had the keyboard, which gets it back.
    before: Option<FocusHandle>,
    drawn: bool,
}

impl ConsentDialog {
    pub fn recipient(&self) -> &Recipient {
        &self.recipient
    }

    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.close.clone())(window, cx);
        if let Some(before) = self.before.take() {
            window.defer(cx, move |window, cx| before.focus(window, cx));
        }
    }

    /// 「同意」.
    pub fn agree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.connections.update(cx, |connections, cx| {
            connections.agree(self.recipient.clone(), cx)
        });
        self.leave(window, cx);
        if let Some(then) = self.then.take() {
            window.defer(cx, move |_, cx| then(cx));
        }
    }

    /// 「暂不」: nothing is sent and nothing is changed.
    pub fn not_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.then = None;
        self.leave(window, cx);
    }

    fn about(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let company = company(&self.recipient);
        let line = |key| {
            div()
                .w_full()
                .child(dr_ui::text::wrapped(tf(cx, key, &[("company", &company)])))
        };
        let mut about = div()
            .id("ai-consent-about")
            .debug_selector(|| "ai-consent-about".into())
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .font_role(Role::Ui)
            .text_color(theme.palette.ink(2).solid())
            .child(line(k::BODY))
            .child(line(k::SUGGESTIONS))
            .child(line(k::TERMS));
        if let Some(url) = privacy_page(&self.recipient, Strings::get(cx).locale()) {
            about = about.child(
                // Its words line up with the ones above.
                div().flex().ml(px(-7.0)).child(
                    Button::new("ai-consent-privacy", t(cx, keys::auth::legal::PRIVACY))
                        .text()
                        .small()
                        .on_click(move |_, _, cx| cx.open_url(url)),
                ),
            );
        }
        about.into_any_element()
    }
}

impl Render for ConsentDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.drawn {
            self.drawn = true;
            self.before = window.focused(cx);
            self.focus.focus(window, cx);
        }
        let theme = Theme::of(window, cx);
        let s = theme.scale;
        let title = tf(cx, k::TITLE, &[("provider", &name(&self.recipient))]);
        let about = self.about(window, cx);
        let (agree, refuse, off) = (cx.entity(), cx.entity(), cx.entity());
        let agree = Button::new("ai-consent-agree", t(cx, k::AGREE))
            .primary()
            .on_click(move |_, window, cx| agree.update(cx, |d, cx| d.agree(window, cx)));
        let refuse = Button::new("ai-consent-not-now", t(cx, k::NOT_NOW))
            .on_click(move |_, window, cx| refuse.update(cx, |d, cx| d.not_now(window, cx)));
        let off =
            move |window: &mut Window, cx: &mut App| off.update(cx, |d, cx| d.not_now(window, cx));
        let shown = if theme.touch() {
            let answers = [refuse, agree].map(|button| button.wide().into_any_element());
            dr_ui::form::question(
                "ai-consent",
                title,
                about,
                answers,
                Rc::new(off),
                window,
                cx,
            )
        } else {
            Dialog::new("ai-consent", title)
                .width(440.0)
                .body(div().type_px(s.secondary, s.line_body).child(about))
                .on_close(off)
                .action(refuse.text())
                .action(agree)
                .into_any_element()
        };
        div()
            .track_focus(&self.focus)
            .on_action(cx.listener(|d, _: &Dismiss, window, cx| d.not_now(window, cx)))
            .child(shown)
    }
}
