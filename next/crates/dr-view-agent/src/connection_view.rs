//! The four in-place connection cells. Settings reuses each cell with explicit
//! edit/delete actions; those actions are never present in the companion.

use dr_agent::{ModelErrorCategory, Provider, ThinkingLevel};
use dr_agent_providers::consent::Recipient;
use dr_i18n::{Key, keys};
use dr_shell::strings::{hint, t};
use dr_ui::{
    Theme,
    components::{Button, SandCell, SectionHeader},
    fonts::Role,
    input::{FieldEvent, TextField},
    sand::Kind,
    style::DrStyled,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement as _, Styled,
    Subscription, Window, div, prelude::FluentBuilder as _, px,
};

use crate::connection::{
    Connections, Failure, Operation, PROVIDERS, Readiness, key_page, provider_name,
};
use crate::local_view::{self, LocalConnectionView};

pub fn failure_key(failure: Failure, provider: Provider) -> Key {
    if provider == Provider::Chatgpt {
        use keys::settings::codex_subscription::failure as k;
        return match failure {
            Failure::Expired => k::EXPIRED,
            Failure::Storage => k::STORAGE_FAILED,
            Failure::Provider(ModelErrorCategory::Network) => k::NETWORK_FAILED,
            Failure::Provider(ModelErrorCategory::Service) => keys::agent_errors::SERVICE,
            Failure::Provider(ModelErrorCategory::Region) => keys::agent_errors::REGION,
            Failure::Provider(ModelErrorCategory::InvalidResponse) => k::INVALID_RESPONSE,
            _ => k::PROVIDER_REJECTED,
        };
    }
    match failure {
        Failure::Storage => keys::agent_panel::onboarding::SAVE_FAILED,
        Failure::Empty => keys::settings::byok_provider::KEY_PLACEHOLDER,
        Failure::Provider(ModelErrorCategory::Authentication) => {
            keys::settings::byok_provider::INVALID_KEY
        }
        Failure::Provider(category) => {
            answered_key(category).unwrap_or(keys::settings::byok_provider::REQUEST_FAILED)
        }
        Failure::Unavailable | Failure::Expired => keys::settings::byok_provider::REQUEST_FAILED,
    }
}

/// What a provider that answered said is wrong, where there is more to say
/// than that the request failed.
pub fn answered_key(category: ModelErrorCategory) -> Option<Key> {
    use keys::agent_errors as said;
    match category {
        ModelErrorCategory::Balance => Some(said::BALANCE),
        ModelErrorCategory::Quota => Some(said::QUOTA),
        ModelErrorCategory::Service => Some(said::SERVICE),
        ModelErrorCategory::Region => Some(said::REGION),
        ModelErrorCategory::Unsupported => Some(said::UNSUPPORTED),
        _ => None,
    }
}

pub fn thinking_label(level: ThinkingLevel, cx: &App) -> SharedString {
    use keys::settings::agent::effort_options as k;
    t(
        cx,
        match level {
            ThinkingLevel::Off => keys::agent_panel::common::NONE,
            ThinkingLevel::Minimal => k::MINIMAL,
            ThinkingLevel::Low => k::LOW,
            ThinkingLevel::Medium => k::MEDIUM,
            ThinkingLevel::High => k::HIGH,
            ThinkingLevel::Xhigh => k::XHIGH,
            ThinkingLevel::Max => k::MAX,
            ThinkingLevel::Ultra => k::ULTRA,
        },
    )
}

pub struct ConnectionView {
    connections: Entity<Connections>,
    field: Entity<TextField>,
    open: Option<Provider>,
    pending_connect: bool,
    pending_login: Option<u64>,
    copied_code: Option<String>,
    settings_provider: Option<Provider>,
    /// The companion's 「本地模型」 cells, after the four providers.
    local: Option<Entity<LocalConnectionView>>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionEvent {
    Connected,
}
impl gpui::EventEmitter<ConnectionEvent> for ConnectionView {}

impl gpui::Focusable for ConnectionView {
    fn focus_handle(&self, cx: &App) -> gpui::FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl ConnectionView {
    pub fn new(
        connections: Entity<Connections>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| {
            TextField::new("agent-api-key", window, cx)
                .secure(true)
                .mono()
                .placeholder(hint(keys::settings::byok_provider::KEY_PLACEHOLDER))
        });
        let state = cx.observe_in(&connections, window, |view, connections, window, cx| {
            let current = connections.read(cx);
            let active_code = current.login.as_ref().map(|login| login.user_code.clone());
            let busy = current.operation.is_some();
            let succeeded = current.failure.is_none()
                && !busy
                && ((view.pending_connect
                    && view
                        .open
                        .is_some_and(|provider| current.readiness(provider) == Readiness::Ready))
                    || (view.pending_login.is_some()
                        && current.readiness(Provider::Chatgpt) == Readiness::Ready));
            view.field.update(cx, |field, cx| {
                field.set_disabled(busy, cx);
                if succeeded {
                    field.set_text("", cx);
                }
            });
            if succeeded {
                let made = if view.pending_connect {
                    view.open
                } else {
                    Some(Provider::Chatgpt)
                };
                crate::consent::connected(&connections, made.map(Recipient::Provider), window, cx);
                view.open = None;
                if view.settings_provider.is_some()
                    && view.field.focus_handle(cx).is_focused(window)
                {
                    window.blur(cx);
                }
                cx.emit(ConnectionEvent::Connected);
            }
            if view.copied_code != active_code {
                view.copied_code = None;
            }
            if !busy {
                view.pending_connect = false;
                view.pending_login = None;
            }
            cx.notify();
        });
        let input = cx.subscribe_in(&field, window, |view, _, event, window, cx| {
            if matches!(event, FieldEvent::Submitted(_)) {
                view.connect(cx);
            }
            // Not when the field loses the keyboard: the press on 「连接」 takes
            // it, before the click is one.
            if matches!(event, FieldEvent::Cancelled) && !view.pending_connect {
                view.open = None;
                view.field.update(cx, |field, cx| field.set_text("", cx));
                window.blur(cx);
                cx.notify();
            }
        });
        let release = cx.on_release(|view, cx| view.cancel_login(cx));
        let owner_window = window.window_handle().window_id();
        let weak = cx.weak_entity();
        let window_closed = cx.on_window_closed(move |cx, window| {
            if window == owner_window {
                weak.update(cx, |view, cx| view.cancel_login(cx)).ok();
            }
        });
        Self {
            connections,
            field,
            open: None,
            pending_connect: false,
            pending_login: None,
            copied_code: None,
            settings_provider: None,
            local: None,
            _subscriptions: vec![state, input, release, window_closed],
        }
    }

    /// The companion's view: the four providers, then the local servers.
    pub fn new_companion(
        connections: Entity<Connections>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::new(connections.clone(), window, cx);
        let local = cx.new(|cx| LocalConnectionView::new(connections, false, window, cx));
        view._subscriptions
            .push(cx.subscribe(&local, |_, _, event: &ConnectionEvent, cx| cx.emit(*event)));
        view.local = Some(local);
        view
    }

    /// A hidden or released connection UI cancels only the login it started.
    /// Another window's later login is identified by a different operation.
    pub fn cancel_login(&mut self, cx: &mut App) {
        if let Some(generation) = self.pending_login.take() {
            self.connections.update(cx, |connections, cx| {
                connections.cancel_owned_login(generation, cx)
            });
        }
    }

    pub fn start_login(&mut self, cx: &mut Context<Self>) {
        if let Some(generation) = self
            .connections
            .update(cx, |connections, cx| connections.start_login(cx))
        {
            self.pending_login = Some(generation);
        }
    }

    pub fn for_settings(
        connections: Entity<Connections>,
        provider: Provider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::new(connections, window, cx);
        view.settings_provider = Some(provider);
        view
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        let Some(provider) = self.open else {
            return;
        };
        let value = self.field.read(cx).text();
        self.pending_connect =
            !value.trim().is_empty() && self.connections.read(cx).operation.is_none();
        let settings = self.settings_provider.is_some();
        self.connections.update(cx, |connections, cx| {
            if settings {
                connections.replace_key(provider, value, cx);
            } else {
                connections.connect_key(provider, value, cx);
            }
        });
    }

    fn open(&mut self, provider: Provider, window: &mut Window, cx: &mut Context<Self>) {
        self.open = Some(provider);
        self.field.update(cx, |field, cx| field.set_text("", cx));
        window.focus(&self.field.focus_handle(cx), cx);
        cx.notify();
    }

    fn cell(
        &mut self,
        provider: Provider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let state = self.connections.read(cx);
        let ready = state.readiness(provider) == Readiness::Ready;
        let checking = state.readiness(provider) == Readiness::Checking;
        let busy = state.operation.is_some();
        let login = (provider == Provider::Chatgpt)
            .then(|| state.login.clone())
            .flatten();
        let operation = state.operation;
        let account = state.account.clone();
        let failure = (state.failure_provider == Some(provider))
            .then_some(state.failure)
            .flatten();
        let tested = state.tested == Some(provider);
        let selected = ready && state.preferences().route.provider == provider;
        let settings = self.settings_provider.is_some();
        let id = provider.as_str();
        let name: SharedString = if provider == Provider::Chatgpt {
            t(cx, keys::settings::codex_subscription::NAME)
        } else {
            provider_name(provider).into()
        };
        let source = if checking {
            t(cx, keys::agent_panel::CHECKING)
        } else if ready && provider == Provider::Chatgpt {
            account
                .and_then(|account| account.email.or(account.plan))
                .map(SharedString::from)
                .unwrap_or_else(|| t(cx, keys::settings::codex_subscription::SIGNED_IN_AS))
        } else if ready {
            "Keychain".into()
        } else {
            t(cx, keys::settings::byok_provider::NOT_CONNECTED)
        };
        let entity = cx.entity();
        let mut cell = SandCell::new(format!("connect-{id}"), name)
            .mark(Kind::Chapter(
                PROVIDERS.iter().position(|p| *p == provider).unwrap_or(0) as u8,
            ))
            .hollow(!ready)
            .selected(selected)
            .disabled(busy || checking)
            .on_click(move |_, window, cx| {
                if ready && !settings {
                    entity.update(cx, |view, cx| {
                        let selected = view.connections.update(cx, |connections, cx| {
                            let selected = connections.select_provider(provider, cx);
                            connections.load_catalog(provider, cx);
                            selected
                        });
                        if selected {
                            cx.emit(ConnectionEvent::Connected);
                        }
                    });
                } else if provider == Provider::Chatgpt {
                    if !ready {
                        entity.update(cx, |view, cx| view.start_login(cx));
                    }
                } else {
                    entity.update(cx, |view, cx| view.open(provider, window, cx));
                }
            });
        cell = cell.child(
            div()
                .font_role(Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(3).solid())
                .child(source),
        );
        let row_selector = format!("connection-row-{id}");
        let mut col = div()
            .id(format!("connection-{id}"))
            .debug_selector(move || row_selector.clone())
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .when(settings, |el| el.py(px(6.0)))
            .child(cell);
        if settings && ready {
            let connections = self.connections.clone();
            let mut actions = div().flex().flex_wrap().gap(px(6.0));
            if provider != Provider::Chatgpt {
                let edit = cx.entity();
                let retest = self.connections.clone();
                actions = actions
                    .child(
                        Button::new(
                            format!("key-edit-{id}"),
                            t(cx, keys::settings::byok_provider::EDIT_KEY),
                        )
                        .small()
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            edit.update(cx, |view, cx| view.open(provider, window, cx))
                        }),
                    )
                    .child(
                        Button::new(
                            format!("key-test-{id}"),
                            t(cx, keys::settings::common::TEST_CONNECTION),
                        )
                        .small()
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            retest.update(cx, |connections, cx| connections.retest(provider, cx))
                        }),
                    );
            }
            actions = actions.child(
                Button::new(
                    format!("key-delete-{id}"),
                    t(
                        cx,
                        if provider == Provider::Chatgpt {
                            keys::settings::codex_subscription::SIGN_OUT
                        } else {
                            keys::settings::common::DISCONNECT
                        },
                    ),
                )
                .small()
                .text()
                .disabled(busy)
                .on_click(move |_, _, cx| {
                    connections.update(cx, |connections, cx| {
                        if provider == Provider::Chatgpt {
                            connections.logout(cx);
                        } else {
                            connections.remove_key(provider, cx);
                        }
                    })
                }),
            );
            col = col.child(actions).child(crate::consent::settings_row(
                &self.connections,
                Recipient::Provider(provider),
                window,
                cx,
            ));
        }
        let opened = self.open == Some(provider) && provider != Provider::Chatgpt;
        if opened && settings && theme.touch() {
            col = col.child(self.key_card(provider, provider_name(provider).into(), window, cx));
        } else if opened {
            let connect = cx.entity();
            let close = cx.entity();
            col = col.child(self.field.clone()).child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child(
                        Button::new(
                            format!("key-connect-{id}"),
                            t(cx, keys::settings::common::CONNECT),
                        )
                        .primary()
                        .small()
                        .disabled(busy)
                        .busy(operation == Some(Operation::Connecting(provider)))
                        .on_click(move |_, _, cx| connect.update(cx, |view, cx| view.connect(cx))),
                    )
                    .child(
                        Button::new(
                            format!("key-cancel-{id}"),
                            t(cx, keys::settings::common::CANCEL),
                        )
                        .text()
                        .small()
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            close.update(cx, |view, cx| {
                                view.open = None;
                                view.field.update(cx, |field, cx| field.set_text("", cx));
                                window.blur(cx);
                                cx.notify();
                            })
                        }),
                    )
                    .when_some(key_page(provider), |row, url| {
                        row.child(
                            Button::new(
                                format!("key-page-{id}"),
                                t(cx, keys::agent_panel::onboarding::GET_KEY),
                            )
                            .text()
                            .small()
                            .on_click(move |_, _, cx| cx.open_url(url)),
                        )
                    }),
            );
        }
        if let Some(login) = login {
            let url = login.verification_url;
            let user_code = login.user_code;
            let copied = self.copied_code.as_deref() == Some(user_code.as_str());
            let code_for_row = user_code.clone();
            let code_for_btn = user_code.clone();
            let cancel = self.connections.clone();
            col = col
                .child(
                    div()
                        .id("chatgpt-copy-code-row")
                        .cursor_pointer()
                        .font_role(Role::Code)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                code_for_row.clone(),
                            ));
                            view.copied_code = Some(code_for_row.clone());
                            cx.notify();
                        }))
                        .child(format!(
                            "{}: {}",
                            t(cx, keys::settings::codex_subscription::CODE_LABEL),
                            user_code
                        )),
                )
                .child(
                    div()
                        .text_color(p.muted().solid())
                        .child(t(cx, keys::settings::codex_subscription::CODE_HINT)),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(
                            div().debug_selector(|| "chatgpt-copy-code".into()).child(
                                Button::new(
                                    "chatgpt-copy-code",
                                    t(
                                        cx,
                                        if copied {
                                            keys::v3_settings::CODE_COPIED
                                        } else {
                                            keys::v3_settings::COPY_CODE
                                        },
                                    ),
                                )
                                .small()
                                .on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            code_for_btn.clone(),
                                        ));
                                        view.copied_code = Some(code_for_btn.clone());
                                        cx.notify();
                                    },
                                )),
                            ),
                        )
                        .child(
                            Button::new(
                                "chatgpt-open-verification",
                                t(cx, keys::settings::codex_subscription::OPEN_VERIFICATION),
                            )
                            .primary()
                            .small()
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                        )
                        .child(
                            Button::new("chatgpt-cancel", t(cx, keys::settings::common::CANCEL))
                                .text()
                                .small()
                                .on_click(move |_, _, cx| {
                                    cancel
                                        .update(cx, |connections, cx| connections.cancel_login(cx))
                                }),
                        ),
                );
        } else if provider == Provider::Chatgpt && operation == Some(Operation::Login) {
            let cancel = self.connections.clone();
            col = col.child(
                Button::new(
                    "chatgpt-cancel-starting",
                    t(cx, keys::settings::common::CANCEL),
                )
                .small()
                .on_click(move |_, _, cx| {
                    cancel.update(cx, |connections, cx| connections.cancel_login(cx))
                }),
            );
        }
        if let Some(failure) = failure {
            let key = if failure == Failure::Provider(ModelErrorCategory::Cancelled) {
                keys::settings::codex_subscription::CANCELLED
            } else {
                failure_key(failure, provider)
            };
            col = col.child(div().text_color(p.muted().solid()).child(t(cx, key)));
        } else if tested {
            col = col.child(
                div()
                    .text_color(p.muted().solid())
                    .child(t(cx, keys::settings::byok_provider::AVAILABLE)),
            );
        }
        col.into_any_element()
    }
}

impl ConnectionView {
    /// Filling in a key from a phone's settings: a card over the keyboard
    /// (the phone prototype's `ai`), a press off it lets the key go.
    fn key_card(
        &self,
        provider: Provider,
        name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let id = provider.as_str();
        let operation = self.connections.read(cx).operation;
        let failure = (self.connections.read(cx).failure_provider == Some(provider))
            .then(|| self.connections.read(cx).failure)
            .flatten()
            .map(|failure| t(cx, failure_key(failure, provider)));
        let entity = cx.entity();
        let close: dr_ui::touch::Close =
            std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
                entity.update(cx, |view, cx| {
                    if view.connections.read(cx).operation.is_some() {
                        return;
                    }
                    view.open = None;
                    view.field.update(cx, |field, cx| field.set_text("", cx));
                    window.blur(cx);
                    cx.notify();
                })
            });
        let (cancel, connect) = (close.clone(), cx.entity());
        let about = div()
            .pt(px(8.0))
            .flex()
            .flex_col()
            .child(self.field.clone())
            .children(failure.map(|text| {
                dr_ui::form::said(text, theme.palette.danger.solid(), &theme)
                    .pt(px(10.0))
                    .pb(px(0.0))
            }))
            .children(key_page(provider).map(|url| {
                dr_ui::form::link(
                    format!("key-page-{id}"),
                    t(cx, keys::agent_panel::onboarding::GET_KEY),
                    false,
                    move |_, cx| cx.open_url(url),
                    &theme,
                )
            }));
        let answers = [
            Button::new(
                format!("key-cancel-{id}"),
                t(cx, keys::settings::common::CANCEL),
            )
            .disabled(operation.is_some())
            .on_click(move |_, window, cx| cancel(window, cx)),
            Button::new(
                format!("key-connect-{id}"),
                t(cx, keys::settings::common::CONNECT),
            )
            .primary()
            .disabled(operation.is_some())
            .busy(operation == Some(Operation::Connecting(provider)))
            .on_click(move |_, _, cx| connect.update(cx, |view, cx| view.connect(cx))),
        ]
        .map(|button| button.wide().into_any_element());
        dr_ui::form::question(
            format!("key-card-{id}"),
            name,
            about,
            answers,
            close,
            window,
            cx,
        )
    }
}

impl Render for ConnectionView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let r = theme.density.rail();
        let settings = self.settings_provider.is_some();
        let providers = self
            .settings_provider
            .map(|provider| vec![provider])
            .unwrap_or_else(|| PROVIDERS.to_vec());
        let mut content =
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(if settings { 6.0 } else { r.row_gap }));
        if !settings {
            content = content.child(
                div()
                    .debug_selector(|| "agent-connect-heading".into())
                    .pb(px(2.0))
                    .child(SectionHeader::new(t(
                        cx,
                        keys::agent_panel::onboarding::CONNECT,
                    ))),
            );
        }
        for provider in providers {
            content = content.child(self.cell(provider, window, cx));
        }
        if let Some(local) = &self.local {
            content = content
                .child(local_view::divider(window, cx))
                .child(local.clone());
        }
        content
    }
}
