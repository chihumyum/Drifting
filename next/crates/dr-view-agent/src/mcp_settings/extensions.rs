use super::*;
use dr_mcp::outbound::{
    ConfigValue, GrantScope, Manager, ServerDraft, ServerInfo, Status, ToolGrant, ToolLevel,
    ToolRules, TransportConfig, TransportDraft,
};
use dr_ui::{
    components::{Choice, Dialog, Layer, Place, Select, float},
    input::{TextArea, tab_through},
    sand::Icon,
    tokens::{radius, surface},
};
use gpui::{Focusable as _, prelude::FluentBuilder as _};
use keys::settings::agent::extensions as k;

/// What went wrong with a server, in the author's language and with what to
/// look at. The manager's own words are for the log and the model.
fn trouble(message: &str, cx: &App) -> SharedString {
    if let Some(name) = message.strip_prefix(dr_mcp::outbound::NOT_FOUND) {
        return tf(cx, k::trouble::MISSING, &[("name", &name)]);
    }
    let any = |words: &[&str]| words.iter().any(|word| message.contains(word));
    let key = if any(&["timed out"]) {
        k::trouble::SILENT
    } else if any(&["server name"]) {
        k::trouble::NAME
    } else if any(&["credential"]) {
        k::trouble::CREDENTIAL
    } else if any(&[
        "absolute",
        "could not start",
        "process pipes",
        "argument limit",
    ]) {
        k::trouble::START
    } else if any(&["NAME=value", "value name", " header", "environment"]) {
        k::trouble::ENTRIES
    } else if any(&["destination", "DNS", "endpoint", "URL"]) {
        k::trouble::ADDRESS
    } else if any(&["configuration changed", "catalog changed"]) {
        k::trouble::CHANGED
    } else if any(&["discovery", "pagination", "schema", "catalog"]) {
        k::trouble::TOOLS
    } else if any(&[
        "interrupted",
        "closed",
        "outcome is unknown",
        "disconnected",
    ]) {
        k::trouble::CLOSED
    } else if any(&["initialization", "HTTP request", "rejected"]) {
        k::trouble::UNREACHABLE
    } else {
        return tf(cx, k::trouble::OTHER, &[("detail", &message)]);
    };
    t(cx, key)
}

struct SecretRow {
    id: u64,
    name: Entity<TextField>,
    value: Entity<TextField>,
}
struct Editor {
    original: Option<ServerInfo>,
    stdio: bool,
    name: Entity<TextField>,
    command: Entity<TextField>,
    cwd: Entity<TextField>,
    url: Entity<TextField>,
    args: Entity<TextArea>,
    public: Entity<TextArea>,
    secrets: Vec<SecretRow>,
    next_secret: u64,
    _name_changed: Subscription,
}
impl Editor {
    fn new(
        server: Option<ServerInfo>,
        window: &mut Window,
        cx: &mut Context<ExtensionsView>,
    ) -> Self {
        let field = |id: &'static str,
                     text: String,
                     window: &mut Window,
                     cx: &mut Context<ExtensionsView>| {
            cx.new(|cx| TextField::new(id, window, cx).with_text(text))
        };
        let name = field(
            "mcp-server-name",
            server.as_ref().map(|s| s.name.clone()).unwrap_or_default(),
            window,
            cx,
        );
        let changed = cx.observe(&name, |_, _, cx| cx.notify());
        let (stdio, command, args, cwd, url, values) = match server.as_ref().map(|s| &s.transport) {
            Some(TransportConfig::Stdio {
                command,
                args,
                cwd,
                env,
            }) => (
                true,
                command.clone(),
                args.join("\n"),
                cwd.clone().unwrap_or_default(),
                String::new(),
                env.clone(),
            ),
            Some(TransportConfig::Http { url, headers }) => (
                false,
                String::new(),
                String::new(),
                String::new(),
                url.clone(),
                headers.clone(),
            ),
            None => (
                false,
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                Default::default(),
            ),
        };
        let public = values
            .iter()
            .filter_map(|(name, value)| match value {
                ConfigValue::Public(value) => Some(format!("{name}={value}")),
                ConfigValue::Secret { .. } => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        let mut editor = Self {
            original: server,
            stdio,
            name,
            command: field("mcp-server-command", command, window, cx),
            cwd: field("mcp-server-cwd", cwd, window, cx),
            url: field("mcp-server-url", url, window, cx),
            args: cx.new(|cx| {
                TextArea::new("mcp-server-args", window, cx)
                    .framed(3.0)
                    .with_text(args)
            }),
            public: cx.new(|cx| {
                TextArea::new("mcp-server-public", window, cx)
                    .framed(3.0)
                    .with_text(public)
            }),
            secrets: Vec::new(),
            next_secret: 0,
            _name_changed: changed,
        };
        for (name, value) in values {
            if matches!(value, ConfigValue::Secret { .. }) {
                editor.add_secret(name, window, cx);
            }
        }
        editor
    }
    fn add_secret(&mut self, name: String, window: &mut Window, cx: &mut Context<ExtensionsView>) {
        let id = self.next_secret;
        self.next_secret += 1;
        self.secrets.push(SecretRow {
            id,
            name: cx.new(|cx| {
                TextField::new(format!("mcp-secret-name-{id}"), window, cx)
                    .mono()
                    .with_text(name)
            }),
            value: cx.new(|cx| {
                TextField::new(format!("mcp-secret-value-{id}"), window, cx)
                    .mono()
                    .secure(true)
            }),
        });
    }
    fn disable(&self, disabled: bool, cx: &mut App) {
        for field in [&self.name, &self.command, &self.cwd, &self.url] {
            field.update(cx, |field, cx| field.set_disabled(disabled, cx));
        }
        for area in [&self.args, &self.public] {
            area.update(cx, |area, cx| area.set_disabled(disabled, cx));
        }
        for row in &self.secrets {
            for field in [&row.name, &row.value] {
                field.update(cx, |field, cx| field.set_disabled(disabled, cx));
            }
        }
    }
    fn draft(&self, cx: &App) -> Result<ServerDraft, String> {
        let secrets = self
            .secrets
            .iter()
            .map(|row| (row.name.read(cx).text(), row.value.read(cx).text()))
            .collect::<Vec<_>>();
        let values = form::values(&self.public.read(cx).text(), &secrets)?;
        let transport = if self.stdio {
            let cwd = self.cwd.read(cx).text();
            TransportDraft::Stdio {
                command: self.command.read(cx).text(),
                args: self
                    .args
                    .read(cx)
                    .text()
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned)
                    .collect(),
                cwd: (!cwd.trim().is_empty()).then_some(cwd),
                env: values,
            }
        } else {
            TransportDraft::Http {
                url: self.url.read(cx).text(),
                headers: values,
            }
        };
        Ok(ServerDraft {
            id: self.original.as_ref().map(|s| s.id.clone()),
            expected_revision: self.original.as_ref().map(|s| s.revision.clone()),
            name: self.name.read(cx).text(),
            enabled: self.original.as_ref().is_none_or(|s| s.enabled),
            transport,
        })
    }
}

pub(super) struct ExtensionsView {
    service: Entity<McpService>,
    generation: u64,
    book: Option<String>,
    busy: bool,
    error: Option<String>,
    editor: Option<Editor>,
    confirm_delete: Option<ServerInfo>,
    _subscription: Subscription,
}
impl ExtensionsView {
    pub(super) fn new(service: Entity<McpService>, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let generation = service.read(cx).generation();
        let book = service.read(cx).book();
        let subscription = cx.observe(&service, |view, service, cx| {
            let state = service.read(cx);
            if view.generation != state.generation() || view.book != state.book() {
                view.generation = state.generation();
                view.book = state.book();
                view.editor = None;
                view.confirm_delete = None;
                view.busy = false;
                view.error = None;
            }
            cx.notify();
        });
        Self {
            service,
            generation,
            book,
            busy: false,
            error: None,
            editor: None,
            confirm_delete: None,
            _subscription: subscription,
        }
    }
    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        self.editor = None;
        self.confirm_delete = None;
        cx.notify();
    }
    fn scope(&self) -> (u64, Option<String>) {
        (self.generation, self.book.clone())
    }
    fn current(&self, scope: &(u64, Option<String>), cx: &App) -> bool {
        let service = self.service.read(cx);
        scope.0 == service.generation() && scope.1 == service.book() && *scope == self.scope()
    }
    fn blocked(&self, cx: &App) -> bool {
        self.busy || self.service.read(cx).is_busy() || dr_shell::release::is_releasing(cx)
    }
    fn context(&self, cx: &App) -> Option<(Manager, String)> {
        if self.blocked(cx) {
            return None;
        }
        let service = self.service.read(cx);
        if service.generation() != self.generation || service.book() != self.book {
            return None;
        }
        Some((service.manager()?, service.book()?))
    }
    fn run<T: Send + 'static>(
        &mut self,
        future: BoxFuture<'static, Result<T, String>>,
        close: bool,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.error = None;
        if let Some(editor) = &self.editor {
            editor.disable(true, cx);
        }
        let generation = self.generation;
        let book = self.book.clone();
        let service = self.service.clone();
        let task = cx.background_executor().spawn(future);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            service.update(cx, |_, cx| cx.notify());
            let _ = this.update(cx, |view, cx| {
                if view.generation != generation || view.book != book {
                    return;
                }
                view.busy = false;
                if let Some(editor) = &view.editor {
                    editor.disable(false, cx);
                }
                match result {
                    Ok(_) => {
                        if close {
                            view.editor = None;
                        }
                    }
                    Err(error) => view.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn edit(&mut self, server: Option<ServerInfo>, window: &mut Window, cx: &mut Context<Self>) {
        if self.context(cx).is_none() {
            return;
        }
        let editor = Editor::new(server, window, cx);
        window.focus(&editor.name.focus_handle(cx), cx);
        self.editor = Some(editor);
        self.error = None;
        cx.notify();
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some((manager, book)) = self.context(cx) else {
            return;
        };
        let Some(editor) = &self.editor else {
            return;
        };
        match editor.draft(cx) {
            Ok(draft) => self.run(manager.save(book, draft), true, cx),
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }
    fn toggle(&mut self, server: ServerInfo, cx: &mut Context<Self>) {
        let Some((manager, book)) = self.context(cx) else {
            return;
        };
        self.run(
            manager.save(book, form::retained(&server, !server.enabled)),
            false,
            cx,
        );
    }
    fn remove(&mut self, server: ServerInfo, cx: &mut Context<Self>) {
        let Some((manager, book)) = self.context(cx) else {
            return;
        };
        let close = self
            .editor
            .as_ref()
            .and_then(|e| e.original.as_ref())
            .is_some_and(|s| s.id == server.id);
        self.run(manager.remove(book, server.id, server.revision), close, cx);
    }
    fn reconnect(&mut self, server: ServerInfo, cx: &mut Context<Self>) {
        let Some((manager, book)) = self.context(cx) else {
            return;
        };
        self.run(
            manager.reconnect(book, server.id, server.revision),
            false,
            cx,
        );
    }
    /// One tool's level (M32, 作者 2026-12-17).
    fn set_level(
        &mut self,
        server: String,
        tool: String,
        level: ToolLevel,
        cx: &mut Context<Self>,
    ) {
        let Some((manager, book)) = self.context(cx) else {
            return;
        };
        self.run(manager.set_level(book, server, tool, level), false, cx);
    }
    fn revoke(&mut self, server: String, tool: String, grant: String, cx: &mut Context<Self>) {
        let Some((manager, book)) = self.context(cx) else {
            return;
        };
        self.run(manager.revoke(book, server, tool, grant), false, cx);
    }
    /// The 0.1 labels of the four levels, in [`ToolLevel::ALL`]'s order.
    fn level_label(level: ToolLevel, cx: &App) -> SharedString {
        t(
            cx,
            match level {
                ToolLevel::AutoRead => k::policy::AUTO_READ,
                ToolLevel::AskRead => k::policy::ASK_READ,
                ToolLevel::AskWrite => k::policy::ASK_WRITE,
                ToolLevel::Disabled => k::policy::DISABLED,
            },
        )
    }
    /// 「持续授权」: the book's grants in force, each with 「撤销」.
    fn grants(
        &self,
        rules: &[ToolRules],
        blocked: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let mut col = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .debug_selector(|| "mcp-grants".into())
            .child(heading(k::GRANTS_TITLE, window, cx))
            .child(note(t(cx, k::GRANTS_DESC), window, cx));
        let active: Vec<(&ToolRules, &ToolGrant)> = rules
            .iter()
            .flat_map(|r| {
                r.grants
                    .iter()
                    .filter(|g| g.is_active())
                    .map(move |g| (r, g))
            })
            .collect();
        if active.is_empty() {
            return col
                .child(note(t(cx, k::NO_GRANTS), window, cx))
                .into_any_element();
        }
        for (rules, grant) in active {
            let scope = t(
                cx,
                match grant.scope {
                    GrantScope::Conversation { .. } => keys::agent_panel::control::allow::SESSION,
                    GrantScope::Book => keys::agent_panel::control::allow::PROJECT,
                },
            );
            let line = format!("{scope} · {}", Self::level_label(grant.level, cx));
            let entity = cx.entity();
            let (server, tool, id) = (rules.server.clone(), rules.tool.clone(), grant.id.clone());
            let view_scope = self.scope();
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .font_role(Role::Code)
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.ink(1).solid())
                                    .child(rules.tool.clone()),
                            )
                            .child(
                                div()
                                    .font_role(Role::Ui)
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.ink(3).solid())
                                    .child(line),
                            ),
                    )
                    .child(
                        Button::new(format!("mcp-revoke-{}", grant.id), t(cx, k::REVOKE))
                            .small()
                            .disabled(blocked)
                            .on_click(move |_, _, cx| {
                                entity.update(cx, |view, cx| {
                                    if view.current(&view_scope, cx) {
                                        view.revoke(server.clone(), tool.clone(), id.clone(), cx);
                                    }
                                })
                            })
                            .mark(format!("mcp-revoke-{}", grant.id)),
                    ),
            );
        }
        col.into_any_element()
    }
    fn server(
        &self,
        server: &ServerInfo,
        rules: &[ToolRules],
        blocked: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let status = match &server.status {
            Status::Disabled => t(cx, k::policy::DISABLED),
            Status::Disconnected => t(cx, k::NOT_CHECKED),
            Status::Connecting => t(cx, keys::agent_panel::CHECKING),
            Status::Ready => t(cx, keys::settings::byok_provider::AVAILABLE),
            Status::Failed { message } => trouble(message, cx),
        };
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let transport_label = match &server.transport {
            TransportConfig::Stdio { .. } => "stdio",
            TransportConfig::Http { .. } => "Streamable HTTP",
        };
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .p(px(10.0))
            .rounded(px(radius::MD))
            .border(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().child(server.name.clone()))
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(radius::SM))
                            .bg(p.wash_subtle())
                            .font_role(Role::Index)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(3).solid())
                            .child(transport_label),
                    ),
            )
            .child(note(status, window, cx));
        if !server.tools.is_empty() {
            let mut tools_list = div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .pt(px(4.0))
                .border_t(px(surface::HAIRLINE))
                .border_color(p.hairline());
            let level_of = |name: &str| {
                rules
                    .iter()
                    .find(|r| r.server == server.id && r.tool == name)
                    .map(|r| r.level)
                    .unwrap_or_default()
            };
            for tool in &server.tools {
                let desc: String = tool.description.chars().take(120).collect();
                tools_list = tools_list.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .font_role(Role::Code)
                                        .type_px(s.caption, s.line_caption)
                                        .text_color(p.ink(1).solid())
                                        .child(tool.name.clone()),
                                )
                                .when(!desc.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .font_role(Role::Ui)
                                            .type_px(s.caption, s.line_caption)
                                            .text_color(p.ink(3).solid())
                                            .child(desc),
                                    )
                                }),
                        )
                        .child({
                            let level = level_of(&tool.name);
                            let selected = ToolLevel::ALL
                                .iter()
                                .position(|l| *l == level)
                                .unwrap_or_default();
                            let choices = ToolLevel::ALL
                                .iter()
                                .map(|l| Choice::plain(Self::level_label(*l, cx)))
                                .collect();
                            let entity = cx.entity();
                            let (id, name) = (server.id.clone(), tool.name.clone());
                            let view_scope = self.scope();
                            // Its trigger is marked with this id too.
                            Select::new(
                                format!("mcp-level-{}-{}", server.id, tool.name),
                                choices,
                                selected,
                            )
                            .named(tool.name.clone())
                            .disabled(blocked)
                            .on_change(move |index, _, cx| {
                                let Some(level) = ToolLevel::ALL.get(index).copied() else {
                                    return;
                                };
                                entity.update(cx, |view, cx| {
                                    if view.current(&view_scope, cx) {
                                        view.set_level(id.clone(), name.clone(), level, cx);
                                    }
                                })
                            })
                        }),
                );
            }
            col = col.child(tools_list);
            if server
                .tools
                .iter()
                .any(|tool| level_of(&tool.name) == ToolLevel::AutoRead)
            {
                let level = Self::level_label(ToolLevel::AutoRead, cx);
                let words = tf(cx, keys::ai_consent::TOOL_ARGUMENTS, &[("level", &level)]);
                col = col.child(note(words, window, cx).debug_selector(|| "mcp-automatic".into()));
            }
        }
        let mut row = div().flex().flex_wrap().gap(px(6.0));
        let entity = cx.entity();
        let item = server.clone();
        let scope = self.scope();
        row = row.child(
            Button::new(
                format!("mcp-enable-{}", server.id),
                t(
                    cx,
                    if server.enabled {
                        k::DISABLE
                    } else {
                        k::ENABLE
                    },
                ),
            )
            .small()
            .disabled(blocked)
            .on_click(move |_, _, cx| {
                entity.update(cx, |view, cx| {
                    if view.current(&scope, cx) {
                        view.toggle(item.clone(), cx);
                    }
                })
            })
            .mark(format!("mcp-enable-{}", server.id)),
        );
        let entity = cx.entity();
        let item = server.clone();
        let scope = self.scope();
        row = row.child(
            Button::new(
                format!("mcp-edit-{}", server.id),
                t(cx, keys::settings::common::EDIT),
            )
            .small()
            .disabled(blocked)
            .on_click(move |_, window, cx| {
                entity.update(cx, |view, cx| {
                    if view.current(&scope, cx) {
                        view.edit(Some(item.clone()), window, cx);
                    }
                })
            })
            .mark(format!("mcp-edit-{}", server.id)),
        );
        let entity = cx.entity();
        let item = server.clone();
        let scope = self.scope();
        row = row.child(
            Button::new(format!("mcp-reconnect-{}", server.id), t(cx, k::RECONNECT))
                .small()
                .disabled(blocked || !server.enabled)
                .on_click(move |_, _, cx| {
                    entity.update(cx, |view, cx| {
                        if view.current(&scope, cx) {
                            view.reconnect(item.clone(), cx);
                        }
                    })
                })
                .mark(format!("mcp-reconnect-{}", server.id)),
        );
        let entity = cx.entity();
        let item = server.clone();
        let scope = self.scope();
        row = row.child(
            Button::new(
                format!("mcp-remove-{}", server.id),
                t(cx, keys::settings::common::DELETE),
            )
            .small()
            .danger()
            .disabled(blocked)
            .on_click(move |_, _, cx| {
                entity.update(cx, |view, cx| {
                    if view.current(&scope, cx) {
                        view.confirm_delete = Some(item.clone());
                        cx.notify();
                    }
                })
            })
            .mark(format!("mcp-remove-{}", server.id)),
        );
        col = col.child(row);
        col.into_any_element()
    }
    fn editor(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(editor) = &self.editor else {
            return div().into_any_element();
        };
        let blocked = self.blocked(cx);
        let field = |key: Key, element: AnyElement, cx: &App| {
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .debug_selector(move || format!("mcp-field-{}", key.name()))
                .child(note(t(cx, key), window, cx))
                .child(element)
        };
        let mut col = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(heading(
                if editor.original.is_some() {
                    k::EDIT_TITLE
                } else {
                    k::ADD_TITLE
                },
                window,
                cx,
            ))
            .child(field(k::NAME, editor.name.clone().into_any_element(), cx));
        let entity = cx.entity();
        col = col.child(field(
            k::TRANSPORT,
            Select::new(
                "mcp-transport",
                vec![
                    Choice::new(Icon::KnotLinks, "Streamable HTTP"),
                    Choice::new(Icon::KnotLinks, "stdio"),
                ],
                usize::from(editor.stdio),
            )
            .named(t(cx, k::TRANSPORT))
            .disabled(blocked)
            .on_change(move |index, _, cx| {
                entity.update(cx, |view, cx| {
                    if let Some(editor) = &mut view.editor {
                        let stdio = index == 1;
                        if editor.stdio != stdio {
                            editor.stdio = stdio;
                            editor.public.update(cx, |area, cx| area.set_text("", cx));
                            editor.secrets.clear();
                            cx.notify();
                        }
                    }
                })
            })
            .into_any_element(),
            cx,
        ));
        if editor.stdio {
            col = col
                .child(field(
                    k::COMMAND,
                    editor.command.clone().into_any_element(),
                    cx,
                ))
                .child(field(k::ARGS, editor.args.clone().into_any_element(), cx))
                .child(field(k::CWD, editor.cwd.clone().into_any_element(), cx));
        } else {
            col = col.child(field(k::URL, editor.url.clone().into_any_element(), cx));
        }
        col = col.child(field(
            if editor.stdio {
                k::PUBLIC_ENV
            } else {
                k::PUBLIC_HEADERS
            },
            editor.public.clone().into_any_element(),
            cx,
        ));
        let entity = cx.entity();
        col = col.child(
            Button::new(
                "mcp-add-secret",
                t(
                    cx,
                    if editor.stdio {
                        k::SECRET_ENV
                    } else {
                        k::SECRET_HEADERS
                    },
                ),
            )
            .small()
            .icon(Icon::Plus)
            .disabled(blocked)
            .on_click(move |_, window, cx| {
                entity.update(cx, |view, cx| {
                    if let Some(editor) = &mut view.editor {
                        editor.add_secret(String::new(), window, cx);
                        cx.notify();
                    }
                })
            })
            .mark("mcp-add-secret"),
        );
        for secret in &editor.secrets {
            let entity = cx.entity();
            let id = secret.id;
            col = col.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .debug_selector(move || format!("mcp-secret-name-{id}"))
                            .child(secret.name.clone()),
                    )
                    .child("=")
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .debug_selector(move || format!("mcp-secret-value-{id}"))
                            .child(secret.value.clone()),
                    )
                    .child(
                        Button::new(
                            format!("mcp-remove-secret-{id}"),
                            t(cx, keys::settings::common::DELETE),
                        )
                        .small()
                        .disabled(blocked)
                        .on_click(move |_, _, cx| {
                            entity.update(cx, |view, cx| {
                                if let Some(editor) = &mut view.editor {
                                    editor.secrets.retain(|row| row.id != id);
                                    cx.notify();
                                }
                            })
                        })
                        .mark(format!("mcp-remove-secret-{id}")),
                    ),
            );
        }
        col = col.child(note(t(cx, k::SECRET_HINT), window, cx));
        let entity = cx.entity();
        let cancel = cx.entity();
        let scope = self.scope();
        col = col.child(
            div()
                .flex()
                .gap(px(6.0))
                .child(
                    Button::new("mcp-save-server", t(cx, keys::settings::common::SAVE))
                        .small()
                        .primary()
                        .disabled(blocked || editor.name.read(cx).text().trim().is_empty())
                        .on_click(move |_, _, cx| {
                            entity.update(cx, |view, cx| {
                                if view.current(&scope, cx) {
                                    view.save(cx);
                                }
                            })
                        })
                        .mark("mcp-save-server"),
                )
                .child(
                    Button::new("mcp-cancel-server", t(cx, keys::settings::common::CANCEL))
                        .small()
                        .on_click(move |_, _, cx| cancel.update(cx, |view, cx| view.close(cx)))
                        .mark("mcp-cancel-server"),
                ),
        );
        let mut stops = vec![editor.name.focus_handle(cx)];
        if editor.stdio {
            stops.extend([
                editor.command.focus_handle(cx),
                editor.args.focus_handle(cx),
                editor.cwd.focus_handle(cx),
            ]);
        } else {
            stops.push(editor.url.focus_handle(cx));
        }
        stops.push(editor.public.focus_handle(cx));
        for secret in &editor.secrets {
            stops.extend([secret.name.focus_handle(cx), secret.value.focus_handle(cx)]);
        }
        tab_through(col, stops).into_any_element()
    }
}
impl Render for ExtensionsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let manager = self.service.read(cx).manager();
        let book = self.service.read(cx).book();
        let blocked = self.blocked(cx) || manager.is_none() || book.is_none();
        let (servers, rules) = manager
            .map(|manager| manager.snapshot())
            .filter(|snapshot| snapshot.book == book)
            .map(|snapshot| (snapshot.servers, snapshot.rules))
            .unwrap_or_default();
        let entity = cx.entity();
        let mut col = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .py(px(12.0))
            .child(heading(k::TITLE, window, cx))
            .child(
                Button::new("mcp-add-server", t(cx, k::ADD))
                    .small()
                    .disabled(blocked)
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |view, cx| view.edit(None, window, cx))
                    })
                    .mark("mcp-add-server"),
            );
        if book.is_none() {
            col = col.child(note(t(cx, k::NO_PROJECT), window, cx));
        } else if servers.is_empty() && self.service.read(cx).plugin_error().is_none() {
            col = col.child(note(t(cx, k::EMPTY), window, cx));
        }
        for server in &servers {
            col = col.child(self.server(server, &rules, blocked, window, cx));
        }
        if book.is_some() {
            col = col.child(self.grants(&rules, blocked, window, cx));
        }
        col = col.child(self.editor(window, cx));
        if self.service.read(cx).plugin_error().is_some() {
            col = col.child(
                note(t(cx, k::LOAD_FAILED), window, cx).debug_selector(|| "mcp-load-error".into()),
            );
        }
        // Said once: a server it is about says it in its own row.
        let said = |error: &str| {
            servers.iter().any(
                |server| matches!(&server.status, Status::Failed { message } if message == error),
            )
        };
        if let Some(error) = self.error.as_deref().filter(|error| !said(error)) {
            col = col.child(note(trouble(error, cx), window, cx));
        }
        if let Some(target) = self.confirm_delete.clone() {
            let cancel_ent = cx.entity();
            let confirm_ent = cx.entity();
            let dismiss_ent = cx.entity();
            let scope = self.scope();
            let prompt = tf(cx, k::DELETE_CONFIRM, &[("name", &target.name)]);
            let dialog = Dialog::new("mcp-delete-confirm", t(cx, keys::settings::common::DELETE))
                .body(div().child(prompt))
                .action(
                    Button::new("mcp-delete-cancel", t(cx, keys::settings::common::CANCEL))
                        .small()
                        .on_click(move |_, _, cx| {
                            cancel_ent.update(cx, |view, cx| {
                                view.confirm_delete = None;
                                cx.notify();
                            });
                        }),
                )
                .action(
                    Button::new("mcp-delete-ok", t(cx, keys::settings::common::DELETE))
                        .small()
                        .danger()
                        .on_click(move |_, _, cx| {
                            let target = target.clone();
                            confirm_ent.update(cx, |view, cx| {
                                view.confirm_delete = None;
                                if view.current(&scope, cx) {
                                    view.remove(target, cx);
                                }
                                cx.notify();
                            });
                        }),
                )
                .on_close(move |_, cx| {
                    dismiss_ent.update(cx, |view, cx| {
                        view.confirm_delete = None;
                        cx.notify();
                    });
                });
            col = col.child(float(Place::Center, Layer::Dialog, dialog));
        }
        col
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dr_mcp::outbound::SecretInput;
    use dr_platform::secrets::SecretStore;
    use dr_shell::{Services, SettingsFile, ShellInfo};
    use gpui::TestAppContext;
    use std::{collections::BTreeMap, sync::Arc};

    #[gpui::test]
    fn ready_service_add_button_gives_the_new_editor_real_keyboard_input(cx: &mut TestAppContext) {
        use dr_agent::driver::scripted::ScriptedDriver;
        use dr_agent_providers::{HttpClient, ProviderDriver, credentials::Credentials};
        use dr_mcp::{ClientPaths, GrantPaths};
        use dr_testkit::seed::{self, Preset};
        use std::time::{Duration, Instant};

        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let ws =
            dr_workspace::Workspace::open_dir(dir.path().join("library"), "mcp-editor").unwrap();
        let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
        let book = seeded.books[0].book_id().to_string();
        seeded.write_to(ws.library()).unwrap();
        let paths = GrantPaths::new(
            dir.path().join("app/mcp"),
            dir.path().join("Drifting"),
            ClientPaths::from_home(dir.path().join("home"), None, None),
        )
        .with_socket_root(dir.path().join("sockets"));
        let secrets = Arc::new(SecretStore::in_memory());
        let service = cx.update(|cx| {
            let mut settings = SettingsFile::in_memory();
            settings.set_last_book(&book);
            dr_shell::init(
                ShellInfo {
                    app_name: "Synthetic",
                    bundle_id: "cc.drifting.next.dev",
                    version: "test",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                Services {
                    library: Some(ws),
                    book: Some(book.clone()),
                    ..Services::default()
                },
                settings,
                cx,
            );
            crate::mcp::init_with(Ok(paths), None, secrets.clone(), cx);
            cx.global::<crate::mcp::McpGlobal>().service.clone()
        });
        // Native initializers may flush deferred effects between modules.
        // Readiness must still reach this already-created settings service.
        cx.run_until_parked();
        cx.update(|cx| {
            let provider = ProviderDriver::new(
                HttpClient::new().unwrap(),
                dr_agent_providers::consent::Consents::everyone(),
                Credentials::new(secrets),
            );
            let global = cx.global::<crate::mcp::McpGlobal>();
            let tools = Arc::new(crate::tools::CompanionTools::shared(
                global.tools.clone(),
                global.slot.clone(),
            ));
            crate::init_with(provider, Arc::new(ScriptedDriver::new(vec![])), tools, cx);
        });
        let shell = cx.add_window(dr_shell::Workspace::new).root(cx).unwrap();
        let (view, cx) =
            cx.add_window_view(|window, cx| ExtensionsView::new(service.clone(), window, cx));
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
                let current = window.window_handle().window_id();
                for other in cx.windows() {
                    if other.window_id() != current {
                        other
                            .update(cx, |_, window, cx| {
                                window.simulate_next_frame(cx);
                                window.draw(cx).clear(cx);
                            })
                            .unwrap();
                    }
                }
            });
            cx.run_until_parked();
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            draw(cx);
            if view.read_with(cx, |view, cx| view.context(cx).is_some()) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "MCP editor service did not become ready"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        cx.update(|window, _| window.activate_window());
        let button = cx.debug_bounds("mcp-add-server").unwrap();
        cx.simulate_click(button.center(), gpui::Modifiers::none());
        draw(cx);
        assert!(view.read_with(cx, |view, _| view.editor.is_some()));
        // Exercise the platform input handler after mounting, not set_text
        // or a direct call to edit(): the user's first typing must land.
        cx.simulate_input("Synthetic server");
        draw(cx);
        assert_eq!(
            view.read_with(cx, |view, cx| view
                .editor
                .as_ref()
                .unwrap()
                .name
                .read(cx)
                .text()),
            "Synthetic server"
        );
        // A stored config that cannot be decoded is not an empty catalog.
        // Returning to this book starts a fresh activation and paints the
        // localized failure, separate from inbound connection warnings.
        shell.update(cx, |shell, cx| {
            shell
                .library
                .as_ref()
                .unwrap()
                .library()
                .local_set(
                    "mcp.outbound",
                    &format!("{book}/synthetic-corrupt"),
                    "{invalid synthetic configuration",
                    Some(&book),
                )
                .unwrap();
            shell.shelf_open = true;
            cx.notify();
        });
        draw(cx);
        shell.update(cx, |shell, cx| {
            shell.shelf_open = false;
            cx.notify();
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            draw(cx);
            if service.read_with(cx, |service, _| service.plugin_error().is_some()) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "MCP load failure did not reach the settings"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        draw(cx);
        assert!(cx.debug_bounds("mcp-load-error").is_some());
        assert!(service.read_with(cx, |service, _| service.error().is_none()));
        let (plugins, agent) = cx.update(|_, cx| {
            let hub = cx.global::<crate::AgentViews>().hub.clone();
            (
                service.update(cx, |service, cx| service.prepare_close(cx)),
                hub.update(cx, |hub, cx| hub.prepare_close(cx)),
            )
        });
        futures::executor::block_on(async {
            plugins.await.unwrap();
            agent.await.unwrap();
        });
        shell.update(cx, |shell, _| shell.library.as_ref().unwrap().close());
    }

    /// M32 (作者 2026-12-17): each tool's level is chosen beside it, and
    /// 「持续授权」 lists the grants in force with 「撤销」. A synthetic
    /// stdio peer (dr-mcp's fixture).
    #[cfg(unix)]
    #[gpui::test]
    fn tool_levels_are_chosen_and_durable_grants_revoked_in_the_settings(cx: &mut TestAppContext) {
        use dr_agent::driver::scripted::ScriptedDriver;
        use dr_agent_providers::{HttpClient, ProviderDriver, credentials::Credentials};
        use dr_mcp::{
            ClientPaths, GrantPaths,
            outbound::{GrantScope, ToolLevel},
        };
        use dr_testkit::seed::{self, Preset};
        use std::time::{Duration, Instant};

        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let ws =
            dr_workspace::Workspace::open_dir(dir.path().join("library"), "mcp-levels").unwrap();
        let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
        let book = seeded.books[0].book_id().to_string();
        seeded.write_to(ws.library()).unwrap();
        let paths = GrantPaths::new(
            dir.path().join("app/mcp"),
            dir.path().join("Drifting"),
            ClientPaths::from_home(dir.path().join("home"), None, None),
        )
        .with_socket_root(dir.path().join("sockets"));
        let secrets = Arc::new(SecretStore::in_memory());
        let service = cx.update(|cx| {
            let mut settings = SettingsFile::in_memory();
            settings.set_last_book(&book);
            dr_shell::init(
                ShellInfo {
                    app_name: "Synthetic",
                    bundle_id: "cc.drifting.next.dev",
                    version: "test",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                Services {
                    library: Some(ws.clone()),
                    book: Some(book.clone()),
                    ..Services::default()
                },
                settings,
                cx,
            );
            crate::mcp::init_with(Ok(paths), None, secrets.clone(), cx);
            cx.global::<crate::mcp::McpGlobal>().service.clone()
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let provider = ProviderDriver::new(
                HttpClient::new().unwrap(),
                dr_agent_providers::consent::Consents::everyone(),
                Credentials::new(secrets),
            );
            let global = cx.global::<crate::mcp::McpGlobal>();
            let tools = Arc::new(crate::tools::CompanionTools::shared(
                global.tools.clone(),
                global.slot.clone(),
            ));
            crate::init_with(provider, Arc::new(ScriptedDriver::new(vec![])), tools, cx);
        });
        let _shell = cx.add_window(dr_shell::Workspace::new).root(cx).unwrap();
        let (view, cx) =
            cx.add_window_view(|window, cx| ExtensionsView::new(service.clone(), window, cx));
        cx.simulate_resize(gpui::size(gpui::px(720.0), gpui::px(1400.0)));
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        };
        let wait = |what: &str,
                    cx: &mut gpui::VisualTestContext,
                    done: &dyn Fn(&mut gpui::VisualTestContext) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                draw(cx);
                if done(cx) {
                    return;
                }
                assert!(Instant::now() < deadline, "MCP settings: {what}");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        wait("the service is ready", cx, &|cx| {
            view.read_with(cx, |view, cx| view.context(cx).is_some())
        });
        let (manager, _) = view.read_with(cx, |view, cx| view.context(cx).unwrap());

        // A synthetic stdio peer with one tool, `echo`, and one grant of
        // 本项目允许 for one exact call of it.
        let script = dir.path().join("peer.py");
        std::fs::write(
            &script,
            include_str!("../../../dr-mcp/tests/fixtures/outbound.py"),
        )
        .unwrap();
        let info = futures::executor::block_on(manager.save(
            book.clone(),
            ServerDraft {
                id: Some("stdio".into()),
                expected_revision: None,
                name: "Synthetic stdio".into(),
                enabled: true,
                transport: TransportDraft::Stdio {
                    command: "/usr/bin/python3".into(),
                    args: vec![
                        script.to_string_lossy().into_owned(),
                        dir.path().join("calls").to_string_lossy().into_owned(),
                    ],
                    cwd: None,
                    env: BTreeMap::new(),
                },
            },
        ))
        .unwrap();
        assert_eq!(info.status, Status::Ready);
        futures::executor::block_on(manager.grant(
            book.clone(),
            GrantScope::Book,
            serde_json::json!({
                "server": "stdio",
                "tool": "echo",
                "revision": info.tools[0].revision,
                "arguments": {"text": "北角灯塔"},
            }),
        ))
        .unwrap();
        let grant = manager.snapshot().rules[0].grants[0].id.clone();
        // Selectors are `&'static str`; one per test run.
        let revoke: &'static str = format!("mcp-revoke-{grant}").leak();
        wait("the grant is listed", cx, &|cx| {
            cx.debug_bounds(revoke).is_some()
        });
        assert!(cx.debug_bounds("mcp-level-stdio-echo").is_some());
        assert!(cx.debug_bounds("mcp-grants").is_some());

        // 撤销 takes it back; the list then says there is none.
        let bounds = cx.debug_bounds(revoke).unwrap();
        cx.simulate_click(bounds.center(), gpui::Modifiers::none());
        wait("the grant is revoked", cx, &|cx| {
            cx.debug_bounds(revoke).is_none()
        });
        assert!(
            manager.snapshot().rules[0]
                .grants
                .iter()
                .all(|g| !g.is_active())
        );

        // The level: the last of the four, 禁用 (once the revocation has
        // settled and the controls are live again).
        wait("the controls are live again", cx, &|cx| {
            view.read_with(cx, |view, cx| view.context(cx).is_some())
        });
        cx.update(|window, _| window.activate_window());
        // A tool that runs by itself says what may go to it; the first of the
        // four, 只读 · 自动. The list has no selectors of its own: open it with
        // a click, then the keyboard picks.
        assert!(cx.debug_bounds("mcp-automatic").is_none());
        let trigger = cx.debug_bounds("mcp-level-stdio-echo").unwrap();
        cx.simulate_click(trigger.center(), gpui::Modifiers::none());
        draw(cx);
        cx.simulate_keystrokes("home enter");
        wait("the tool runs by itself", cx, &|cx| {
            cx.debug_bounds("mcp-automatic").is_some()
        });
        assert_eq!(manager.snapshot().rules[0].level, ToolLevel::AutoRead);
        wait("the controls are live again", cx, &|cx| {
            view.read_with(cx, |view, cx| view.context(cx).is_some())
        });
        let trigger = cx.debug_bounds("mcp-level-stdio-echo").unwrap();
        cx.simulate_click(trigger.center(), gpui::Modifiers::none());
        draw(cx);
        cx.simulate_keystrokes("end enter");
        wait("the level is stored", cx, &|_| {
            manager.snapshot().rules[0].level == ToolLevel::Disabled
        });

        let (plugins, agent) = cx.update(|_, cx| {
            let hub = cx.global::<crate::AgentViews>().hub.clone();
            (
                service.update(cx, |service, cx| service.prepare_close(cx)),
                hub.update(cx, |hub, cx| hub.prepare_close(cx)),
            )
        });
        futures::executor::block_on(async {
            plugins.await.unwrap();
            agent.await.unwrap();
        });
        ws.close();
    }

    /// Y-r2c-6: the settings said it in the manager's English.
    #[gpui::test]
    fn what_is_wrong_with_a_server_is_said_in_the_authors_language(cx: &mut TestAppContext) {
        cx.update(|cx| {
            dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
            for (message, says) in [
                ("MCP initialization timed out", "没有回应。"),
                (
                    "MCP call interrupted; remote outcome is unknown",
                    "连接断了",
                ),
                (
                    "MCP connection closed; remote outcome is unknown",
                    "连接断了",
                ),
                ("MCP process could not start", "没能启动"),
                (
                    "MCP stdio command must be a name or an absolute executable path",
                    "没能启动",
                ),
                ("MCP command not found: npx", "找不到 npx。"),
                ("MCP initialization failed", "没能连上"),
                ("MCP tool discovery failed", "读不出它的工具列表"),
                ("invalid or oversized MCP tool schema", "读不出它的工具列表"),
                ("MCP credential is unavailable", "读不到存下的私密值"),
                ("public MCP endpoints require HTTPS", "这个地址不能用"),
                ("invalid MCP HTTP URL", "这个地址不能用"),
                ("Invalid MCP NAME=value entry", "每行写一个 NAME=value"),
                ("invalid MCP server name", "请写一个名称"),
                (
                    "MCP configuration changed; reload before editing",
                    "配置刚刚变过",
                ),
                ("MCP worker failed", "没有成功（MCP worker failed）"),
            ] {
                let said = super::trouble(message, cx);
                assert!(said.contains(says), "{message}: {said}");
            }
        });
    }

    #[gpui::test]
    fn native_editor_masks_secrets_and_discards_them_on_close_or_library_release(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        let service = cx.update(|cx| {
            dr_shell::init(
                ShellInfo {
                    app_name: "Synthetic",
                    bundle_id: "cc.drifting.next.dev",
                    version: "test",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            crate::mcp::init_with(
                Err("Synthetic unavailable listener".into()),
                None,
                Arc::new(SecretStore::in_memory()),
                cx,
            );
            cx.global::<crate::mcp::McpGlobal>().service.clone()
        });
        let (view, cx) =
            cx.add_window_view(|window, cx| ExtensionsView::new(service.clone(), window, cx));
        let server = ServerInfo {
            id: "synthetic-server".into(),
            name: "Synthetic".into(),
            enabled: false,
            revision: "revision".into(),
            status: Status::Disabled,
            tools: vec![],
            transport: TransportConfig::Http {
                url: "https://synthetic.invalid/mcp".into(),
                headers: BTreeMap::from([(
                    "Authorization".into(),
                    ConfigValue::Secret {
                        reference: "synthetic-reference".into(),
                    },
                )]),
            },
        };
        view.update_in(cx, |view, window, cx| {
            view.editor = Some(Editor::new(Some(server.clone()), window, cx))
        });
        view.update(cx,|view,cx|{
            let editor=view.editor.as_mut().unwrap();
            let row=&editor.secrets[0];
            assert!(row.value.read(cx).is_secure());assert!(row.value.read(cx).text().is_empty());
            let TransportDraft::Http{headers,..}=editor.draft(cx).unwrap().transport else{panic!()};
            assert!(matches!(headers.get("Authorization"),Some(SecretInput::Keep)));
            row.value.update(cx,|value,cx|value.set_text("synthetic-new-secret",cx));
            assert!(!row.value.read(cx).display_text().contains("synthetic-new-secret"));
            let TransportDraft::Http{headers,..}=editor.draft(cx).unwrap().transport else{panic!()};
            assert!(matches!(headers.get("Authorization"),Some(SecretInput::Set(value)) if value=="synthetic-new-secret"));
            editor.secrets.clear();
            let TransportDraft::Http{headers,..}=editor.draft(cx).unwrap().transport else{panic!()};assert!(headers.is_empty());
        });
        view.update(cx, |view, cx| view.close(cx));
        assert!(view.read_with(cx, |view, _| view.editor.is_none()));
        view.update_in(cx, |view, window, cx| {
            view.editor = Some(Editor::new(Some(server), window, cx))
        });
        let scope = view.read_with(cx, |view, _| view.scope());
        let closed = service.update(cx, |service, cx| service.prepare_close(cx));
        futures::executor::block_on(closed).unwrap();
        cx.run_until_parked();
        assert!(view.read_with(cx, |view, cx| view.editor.is_none()
            && !view.current(&scope, cx)));
    }
}
