//! An external tool's question in the real panel (M32, 作者 2026-12-17):
//! next to 拒绝 and 仅这一次 it offers 本会话允许 and 本项目允许 (0.1's
//! scopes). 本项目允许 stores the grant and lets the call run; the same call
//! again does not ask. A synthetic stdio MCP peer (dr-mcp's fixture), a
//! scripted model, the shared-seed library.
#![cfg(unix)]

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use dr_agent::{Driver, DriverEvent, DriverRequest, FinishReason, State, ToolCall};
use dr_agent_providers::{
    Endpoints, HttpClient, ProviderDriver, RetryPolicy, credentials::Credentials,
    oauth::OAuthEndpoints,
};
use dr_mcp::{
    ClientPaths, GrantPaths,
    outbound::{GrantScope, ServerDraft, Status, TransportDraft},
};
use dr_platform::secrets::SecretStore;
use dr_shell::{Services, SettingsFile, ShellInfo, Workspace as ShellWorkspace};
use dr_testkit::seed::{self, Preset};
use dr_view_agent::{
    AgentViews,
    connection::PROVIDERS,
    mcp::{self, McpGlobal},
    panel::AgentPanel,
    state::ChatSnapshot,
    tools::CompanionTools,
};
use dr_workspace::Workspace;
use futures::{StreamExt as _, executor::block_on, stream::BoxStream};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::json;

/// A model whose rounds are written once the MCP tool's revision is known.
#[derive(Default)]
struct Rounds(Mutex<VecDeque<Vec<DriverEvent>>>);
impl Driver for Rounds {
    fn stream(
        &self,
        _: DriverRequest,
        _: dr_agent::Cancellation,
    ) -> BoxStream<'static, dr_agent::Result<DriverEvent>> {
        let round = self.0.lock().unwrap().pop_front().unwrap_or_default();
        futures::stream::iter(round.into_iter().map(Ok)).boxed()
    }
}

fn provider() -> ProviderDriver {
    let local = "http://127.0.0.1:9";
    ProviderDriver::with_endpoints(
        HttpClient::new().unwrap(),
        dr_agent_providers::consent::Consents::everyone(),
        Credentials::candidate(dr_agent::Provider::Deepseek, "synthetic-grant-key").unwrap(),
        Endpoints {
            deepseek: local.into(),
            anthropic: local.into(),
            openai: local.into(),
            chatgpt: local.into(),
        },
        OAuthEndpoints::at(local).unwrap(),
        RetryPolicy {
            max_attempts: 1,
            ..Default::default()
        },
    )
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn wait(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        draw(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "the grant condition timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn snapshot(
    panel: &Entity<AgentPanel>,
    cx: &VisualTestContext,
) -> Option<std::sync::Arc<ChatSnapshot>> {
    panel.read_with(cx, |panel, _| panel.snapshot().cloned())
}

fn send(panel: &Entity<AgentPanel>, text: &str, cx: &mut VisualTestContext) {
    let field = panel.read_with(cx, |panel, _| panel.composer());
    field.update(cx, |field, cx| field.set_text(text, cx));
    panel.update(cx, |panel, cx| panel.send(cx));
}

fn round(call: &ToolCall) -> [Vec<DriverEvent>; 2] {
    [
        vec![
            DriverEvent::ToolCall(call.clone()),
            DriverEvent::Finish(FinishReason::Tools),
        ],
        vec![DriverEvent::Finish(FinishReason::Complete)],
    ]
}

#[gpui::test]
fn allowing_an_external_tool_for_the_project_runs_it_and_does_not_ask_again(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open_dir(dir.path().join("library"), "m32-grants").unwrap();
    ws.set_auto_links(false);
    let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
    let book = seeded.books[0].book_id().to_string();
    seeded.write_to(ws.library()).unwrap();
    let paths = GrantPaths::new(
        dir.path().join("app/mcp"),
        dir.path().join("Drifting"),
        ClientPaths::from_home(dir.path().join("home"), None, None),
    )
    .with_socket_root(dir.path().join("sockets"));
    let rounds = Arc::new(Rounds::default());
    cx.update(|cx| {
        let mut settings = SettingsFile::in_memory();
        settings.set_last_book(&book);
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "m32-grants",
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
        mcp::init_with(Ok(paths), None, Arc::new(SecretStore::in_memory()), cx);
    });
    cx.run_until_parked();
    let (hub, connections) = cx.update(|cx| {
        let global = cx.global::<McpGlobal>();
        let tools = Arc::new(CompanionTools::shared(
            global.tools.clone(),
            global.slot.clone(),
        ));
        dr_view_agent::init_with(provider(), rounds.clone(), tools, cx);
        let views = cx.global::<AgentViews>();
        let (hub, connections) = (views.hub.clone(), views.connections.clone());
        for provider in PROVIDERS {
            connections.update(cx, |connections, _| {
                connections.set_catalog_endpoint(provider, "http://127.0.0.1:9/models".into())
            });
        }
        (hub, connections)
    });
    let shell = cx.add_window(ShellWorkspace::new).root(cx).unwrap();
    let (weak, view_hub, view_connections) = (shell.downgrade(), hub.clone(), connections.clone());
    let (panel, cx) = cx.add_window_view(move |window, cx| {
        AgentPanel::new(weak, view_hub, view_connections, window, cx)
    });
    let manager = |cx: &mut VisualTestContext| {
        cx.read(|cx| cx.global::<McpGlobal>().service.read(cx).manager())
    };
    wait(cx, |cx| {
        connections.read_with(cx, |c, _| c.usable() == Some(true))
            && hub.read_with(cx, |hub, _| hub.controller.is_some())
            && panel.read_with(cx, |panel, _| panel.is_settled())
            && manager(cx).is_some_and(|m| m.snapshot().book.as_deref() == Some(&book))
    });

    // A synthetic stdio peer with one tool, `echo`.
    let script = dir.path().join("peer.py");
    let marker = dir.path().join("calls");
    std::fs::write(
        &script,
        include_str!("../../dr-mcp/tests/fixtures/outbound.py"),
    )
    .unwrap();
    let manager = manager(cx).unwrap();
    let info = block_on(manager.save(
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
                    marker.to_string_lossy().into_owned(),
                ],
                cwd: Some(dir.path().to_string_lossy().into_owned()),
                env: BTreeMap::new(),
            },
        },
    ))
    .unwrap();
    assert_eq!(info.status, Status::Ready);
    let call = ToolCall {
        id: "plugin-call".into(),
        name: "mcp_call".into(),
        arguments: json!({
            "server": info.id,
            "tool": "echo",
            "revision": info.tools[0].revision,
            "arguments": {"text": "北角灯塔"},
        }),
    };
    let calls = || {
        std::fs::read_to_string(&marker)
            .ok()
            .and_then(|n| n.trim().parse::<u32>().ok())
            .unwrap_or(0)
    };

    // The question offers the durable scopes; 本项目允许 runs the call.
    rounds.0.lock().unwrap().extend(round(&call));
    send(&panel, "用外部工具", cx);
    wait(cx, |cx| {
        snapshot(&panel, cx).is_some_and(|s| s.runs.iter().any(|r| r.permission.is_some()))
    });
    // As narrow as the right column is at first, all four are on the card.
    cx.simulate_resize(gpui::size(gpui::px(300.), gpui::px(1400.)));
    draw(cx);
    for selector in [
        "agent-deny",
        "agent-allow-session",
        "agent-allow-project",
        "agent-allow",
    ] {
        let button = cx.debug_bounds(selector).expect(selector);
        assert!(
            button.left() >= gpui::px(0.) && button.right() <= gpui::px(300.),
            "{selector}: {button:?}"
        );
    }
    let called =
        |cx: &mut VisualTestContext| panel.read_with(cx, |panel, cx| panel.asked_permission(cx));
    assert_eq!(called(cx).as_deref(), Some("Synthetic stdio · echo"));
    assert_eq!(calls(), 0);
    let allow = cx.debug_bounds("agent-allow-project").unwrap();
    cx.simulate_click(allow.center(), gpui::Modifiers::none());
    wait(cx, |cx| {
        panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(&panel, cx)
                .is_some_and(|s| s.runs.iter().all(|r| r.state == State::Completed))
    });
    assert_eq!(calls(), 1);
    let rules = manager.snapshot().rules;
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].grants.len(), 1);
    assert_eq!(rules[0].grants[0].scope, GrantScope::Book);

    // The same call again runs without a question.
    rounds.0.lock().unwrap().extend(round(&call));
    send(&panel, "再用一次", cx);
    wait(cx, |cx| {
        calls() == 2
            && panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(&panel, cx).is_some_and(|s| {
                s.runs.len() == 2 && s.runs.iter().all(|r| r.state == State::Completed)
            })
    });
    let asked: usize = snapshot(&panel, cx)
        .unwrap()
        .runs
        .iter()
        .map(|run| {
            dr_agent::events(ws.library(), &run.session, 0)
                .unwrap()
                .iter()
                .filter(|e| matches!(e.event, dr_agent::Event::PermissionAsked { .. }))
                .count()
        })
        .sum();
    assert_eq!(asked, 1);

    let (plugins, agent) = cx.update(|_, cx| {
        let service = cx.global::<McpGlobal>().service.clone();
        (
            service.update(cx, |service, cx| service.prepare_close(cx)),
            hub.update(cx, |hub, cx| hub.prepare_close(cx)),
        )
    });
    block_on(async {
        plugins.await.unwrap();
        agent.await.unwrap();
    });
    ws.close();
}
