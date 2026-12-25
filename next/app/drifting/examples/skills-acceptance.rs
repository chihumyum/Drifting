//! Skills in a real window (`crates/dr-view-agent/scenarios/skills.json`):
//! the settings page (import, the notes it answers with, delete and undo,
//! the open Skill), the Agent composer's `/`, and the `read_skill` lines.
//! A throwaway tiny library with two synthetic Skills already imported and
//! on in its book; the synthetic Skill folders of
//! `crates/dr-view-agent/scenarios/skills-fixture` written beside it as
//! `<library>/../skills/`, for the scenario to import; synthetic keys in an
//! in-memory secret store; one loopback service that plays Anthropic. Its
//! Messages endpoint answers:
//!
//! - a request whose last author message carries a tool result: 「读过了：」
//!   and the first line of what was read;
//! - an author message asking to 「看看」 a Skill: a `read_skill` call for
//!   「去 AI 味」 (the model's own read);
//! - otherwise one line saying whether a named Skill's instructions arrived
//!   folded into the author's message.
//!
//! No real provider, key or library. Never built as the release app.
//!
//! `DRIFTING_ACCEPTANCE_APPEARANCE=dark` draws the window dark.

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use dr_agent::Provider;
use dr_agent_providers::{
    Endpoints, HttpClient, ProviderDriver, RetryPolicy, catalog, credentials::Credentials,
    oauth::OAuthEndpoints,
};
use dr_shell::{
    Services, SettingsFile, ShellInfo, panes::PaneId, settings::registry::Section,
    workspace::RightTab,
};
use dr_testkit::seed::{self, Preset};
use dr_workspace::{
    Actor, Workspace,
    commands::v3::skill::{ImportIn, SkillImport},
};
use gpui::{App, Global};
use serde_json::{Value, json};

gpui::actions!(
    skills_acceptance,
    [
        /// Settings, at the Skill section (the rail's rows are not in the
        /// accessibility tree).
        OpenSkillSettings
    ]
);

/// The synthetic Skill folders, as committed.
const FIXTURE: &[(&str, &str)] = &[
    (
        "dialogue-pace/SKILL.md",
        include_str!(
            "../../../crates/dr-view-agent/scenarios/skills-fixture/dialogue-pace/SKILL.md"
        ),
    ),
    (
        "dialogue-pace/references/例句.md",
        include_str!(
            "../../../crates/dr-view-agent/scenarios/skills-fixture/dialogue-pace/references/例句.md"
        ),
    ),
    (
        "dialogue-pace/scripts/count.py",
        include_str!(
            "../../../crates/dr-view-agent/scenarios/skills-fixture/dialogue-pace/scripts/count.py"
        ),
    ),
    (
        "dialogue-pace-v2/SKILL.md",
        include_str!(
            "../../../crates/dr-view-agent/scenarios/skills-fixture/dialogue-pace-v2/SKILL.md"
        ),
    ),
    (
        "remove-ai-tone/SKILL.md",
        include_str!(
            "../../../crates/dr-view-agent/scenarios/skills-fixture/remove-ai-tone/SKILL.md"
        ),
    ),
    (
        "fighting/SKILL.md",
        include_str!("../../../crates/dr-view-agent/scenarios/skills-fixture/fighting/SKILL.md"),
    ),
    (
        "my-notes/notes.md",
        include_str!("../../../crates/dr-view-agent/scenarios/skills-fixture/my-notes/notes.md"),
    ),
];

struct Fixture {
    _directory: tempfile::TempDir,
    _server: Service,
}
impl Global for Fixture {}

struct Service {
    base: String,
    stop: Arc<AtomicBool>,
}

impl Service {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("loopback listener");
        let base = format!("http://{}", listener.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(socket) = socket {
                    answer(socket);
                }
            }
        });
        Self { base, stop }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.base.trim_start_matches("http://"));
    }
}

fn answer(mut socket: TcpStream) {
    let _ = socket.set_read_timeout(Some(Duration::from_secs(5)));
    let mut request = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    let mut body_at = None;
    while request.len() < 16 * 1024 * 1024 {
        let Ok(n) = socket.read(&mut buf) else { break };
        if n == 0 {
            break;
        }
        request.extend_from_slice(&buf[..n]);
        if body_at.is_none() {
            body_at = request
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .map(|end| end + 4);
        }
        if let Some(start) = body_at {
            let head = String::from_utf8_lossy(&request[..start]);
            let length = head
                .lines()
                .find_map(|line| {
                    line.split_once(':')
                        .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                        .and_then(|(_, n)| n.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            if request.len() >= start + length {
                break;
            }
        }
    }
    let start = body_at.unwrap_or(request.len());
    let line = String::from_utf8_lossy(&request[..start])
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned();
    let body: Value = serde_json::from_slice(&request[start..]).unwrap_or(Value::Null);
    let (status, kind, reply) = if line.starts_with("GET /anthropic/models") {
        let rows: Vec<_> = catalog::bundled_models(Provider::Anthropic)
            .into_iter()
            .map(|m| json!({"id": m.id}))
            .collect();
        (
            "200 OK",
            "application/json",
            json!({"data": rows, "has_more": false}).to_string(),
        )
    } else if line.starts_with("POST /anthropic/messages") {
        ("200 OK", "text/event-stream", messages(&body))
    } else {
        ("400 Bad Request", "application/json", "{}".to_owned())
    };
    let _ = socket.write_all(
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
            reply.len()
        )
        .as_bytes(),
    );
}

/// The last author message's blocks (a plain string is one text block).
fn last_author(body: &Value) -> Vec<Value> {
    let Some(last) = body["messages"]
        .as_array()
        .and_then(|m| m.iter().rev().find(|m| m["role"] == "user"))
    else {
        return Vec::new();
    };
    match &last["content"] {
        Value::String(text) => vec![json!({"type": "text", "text": text})],
        Value::Array(blocks) => blocks.clone(),
        _ => Vec::new(),
    }
}

/// A Messages stream for `body`; see the module notes.
fn messages(body: &Value) -> String {
    let blocks = last_author(body);
    let text: String = blocks
        .iter()
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let result = blocks.iter().find(|b| b["type"] == "tool_result");
    let mut events = vec![
        json!({"type":"message_start","message":{"usage":{"input_tokens":12,"output_tokens":0}}}),
    ];
    let say = |line: String, events: &mut Vec<Value>| {
        events.extend([
            json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":line}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":8}}),
        ]);
    };
    if let Some(result) = result {
        let read = match &result["content"] {
            Value::String(text) => text.clone(),
            Value::Array(parts) => parts
                .iter()
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join(""),
            _ => String::new(),
        };
        let first = serde_json::from_str::<Value>(&read)
            .ok()
            .and_then(|v| v["instructions"].as_str().map(str::to_owned))
            .unwrap_or(read);
        let first = first
            .lines()
            .find(|l| l.trim_start().starts_with('-'))
            .unwrap_or("（空）")
            .trim()
            .to_owned();
        say(format!("读过了：{first}"), &mut events);
    } else if text.contains("看看") {
        let input = json!({"name": "去 AI 味"}).to_string();
        events.extend([
            json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_skills_1","name":"read_skill","input":{}}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":input}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":8}}),
        ]);
    } else if text.contains("一人说话一段") {
        say(
            "收到「对话节奏」：一人说话一段，吵架时句子变短。".to_owned(),
            &mut events,
        );
    } else {
        say("没有收到 Skill。".to_owned(), &mut events);
    }
    events.push(json!({"type":"message_stop"}));
    events
        .into_iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect()
}

fn write_fixture(root: &Path) -> anyhow::Result<()> {
    for (path, text) in FIXTURE {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(path, text)?;
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    let ws = Workspace::open_dir(directory.path().join("library"), "skills-window-fixture")?;
    ws.set_auto_links(false);
    let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED)?;
    seeded.write_to(ws.library())?;
    ws.library().rebuild_stale_indexes()?;
    let book = seeded.books[0].book_id().clone();
    // The folders the scenario imports: `<library>/../skills/<folder>`.
    let skills = directory.path().join("skills");
    write_fixture(&skills)?;
    // Two Skills there already, on in the book (the newest first).
    for folder in ["fighting", "remove-ai-tone"] {
        ws.run::<SkillImport>(
            &Actor::User,
            ImportIn {
                path: skills.join(folder).to_string_lossy().into_owned(),
                book: Some(book.to_string()),
                on_same_name: None,
            },
        )?;
    }
    let dark = std::env::var("DRIFTING_ACCEPTANCE_APPEARANCE").as_deref() == Ok("dark");

    let server = Service::new();
    let base = server.base.clone();
    let secrets = Arc::new(dr_platform::secrets::SecretStore::in_memory());
    secrets.set(
        &format!("byok.{}", Provider::Anthropic.as_str()),
        "synthetic-skills-window-key",
    )?;
    let provider = ProviderDriver::with_endpoints(
        HttpClient::new()?,
        dr_agent_providers::consent::Consents::everyone(),
        Credentials::new(secrets),
        Endpoints {
            deepseek: format!("{base}/deepseek/chat/completions"),
            anthropic: format!("{base}/anthropic/messages"),
            openai: format!("{base}/openai/responses"),
            chatgpt: format!("{base}/chatgpt/responses"),
        },
        OAuthEndpoints::at(&base)?,
        RetryPolicy {
            max_attempts: 1,
            ..Default::default()
        },
    );
    let connection = dr_view_agent::connection::ConnectionService::new(provider.clone())
        .with_catalog_endpoint(Provider::Anthropic, format!("{base}/anthropic/models"))
        .with_catalog_endpoint(Provider::Deepseek, format!("{base}/deepseek/models"))
        .with_catalog_endpoint(Provider::Openai, format!("{base}/openai/models"))
        .with_catalog_endpoint(Provider::Chatgpt, format!("{base}/chatgpt/models"));
    gpui_platform::application()
        .with_assets(dr_ui::Assets::new())
        .run(move |cx: &mut App| {
            dr_ui::init(cx).expect("pinned fonts");
            let mut file = SettingsFile::in_memory();
            let registry = dr_shell::settings::registry::UI_LOCALE;
            file.set(registry, json!("zh-CN"), None).unwrap();
            for (key, value) in [
                (dr_shell::settings::registry::AGENT_PROVIDER, "anthropic"),
                (
                    dr_shell::settings::registry::AGENT_MODEL,
                    "claude-sonnet-5-5",
                ),
                (dr_shell::settings::registry::AGENT_THINKING, "high"),
            ] {
                file.set(key, json!(value), None).unwrap();
            }
            dr_shell::init(
                ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "skills-window-fixture",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: Some(if dark {
                        dr_ui::Appearance::Dark
                    } else {
                        dr_ui::Appearance::Light
                    }),
                },
                Services {
                    library: Some(ws),
                    book: Some(book.to_string()),
                    ..Default::default()
                },
                file,
                cx,
            );
            dr_view_page::init(cx);
            dr_view_elements::init(cx);
            dr_view_agent::init_with_service(
                connection,
                Arc::new(provider),
                Arc::new(dr_view_agent::tools::CompanionTools::default()),
                cx,
            );
            cx.on_action(|_: &OpenSkillSettings, cx| {
                // The workspace window (the bridge's, whether or not the
                // app is in front).
                let workspace = cx
                    .windows()
                    .into_iter()
                    .find_map(|w| w.downcast::<dr_shell::Workspace>());
                // After this dispatch, which holds the window.
                if let Some(window) = workspace {
                    cx.defer(move |cx| {
                        window
                            .update(cx, |_, window, cx| {
                                dr_shell::settings::open_section(Section::Skill, window, cx)
                            })
                            .ok();
                    });
                }
            });
            cx.set_global(Fixture {
                _directory: directory,
                _server: server,
            });
            let opened = dr_shell::open_workspace(cx, |window, _| window.activate_window());
            cx.spawn(async move |cx| {
                let handle = opened.await.unwrap();
                // The right column, when shown, shows the Agent.
                handle
                    .update(cx, |workspace, _, cx| {
                        workspace
                            .right
                            .panes
                            .click(PaneId::Primary, RightTab::Companion);
                        cx.notify();
                    })
                    .unwrap();
                cx.update(dr_debug_bridge::start);
            })
            .detach();
        });
    Ok(())
}
