//! Skills in the Agent panel (`docs/rust-rewrite/skills.md` §4): the
//! composer's `/` lists the Skills on in this book; a pick is one 「/名字」
//! link, and sending names it (`Start.skills`); the author's message draws
//! it again; the `read_skill` the runtime made for it, and one the model
//! made itself, are each one line that opens on what was read, with no
//! result line of their own. Synthetic Skills, a scripted model; no
//! network.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use dr_agent::{
    DriverEvent, FinishReason, NamedSkill, State, ToolCall,
    driver::scripted::{ScriptedDriver, Step},
};
use dr_agent_providers::{
    Endpoints, HttpClient, ProviderDriver, RetryPolicy, credentials::Credentials,
    oauth::OAuthEndpoints,
};
use dr_model::id::{BookId, SkillId};
use dr_shell::{Services, SettingsFile, ShellInfo, Workspace as ShellWorkspace};
use dr_testkit::seed::{self, Preset};
use dr_view_agent::{
    connection::PROVIDERS,
    panel::AgentPanel,
    state::{ChatSnapshot, MessageContent},
    tools::CompanionTools,
};
use dr_workspace::{Actor, Workspace};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

const BODY: &str = "# 对话节奏\n\n一人说话一段，少用“他说”。\n";

struct Fixture {
    dir: tempfile::TempDir,
    ws: Workspace,
    book: BookId,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::open_dir(dir.path().join("library"), "skill-composer-test").unwrap();
        ws.set_auto_links(false);
        let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
        let book = seeded.books[0].book_id().clone();
        seeded.write_to(ws.library()).unwrap();
        Self { dir, ws, book }
    }

    fn call(&self, name: &str, input: Value) -> Value {
        self.ws.call(&Actor::User, name, input).unwrap()["output"].clone()
    }

    /// Imports a synthetic Skill, on in the book.
    fn skill(&self, folder: &str, name: &str, description: &str, body: &str) -> SkillId {
        let path: PathBuf = self.dir.path().join("sources").join(folder);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(
            path.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: {description}\n---\n{body}"),
        )
        .unwrap();
        let out = self.call(
            "skill.import",
            json!({"path": path, "book": self.book.to_string()}),
        );
        assert_eq!(out["outcome"], "imported", "{out}");
        SkillId::parse(out["skill"]["id"].as_str().unwrap()).unwrap()
    }
}

fn provider() -> ProviderDriver {
    let local = "http://127.0.0.1:9";
    ProviderDriver::with_endpoints(
        HttpClient::new().unwrap(),
        dr_agent_providers::consent::Consents::everyone(),
        Credentials::candidate(dr_agent::Provider::Deepseek, "synthetic-panel-key").unwrap(),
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

fn open<'a>(
    cx: &'a mut TestAppContext,
    f: &Fixture,
    driver: Arc<ScriptedDriver>,
) -> (Entity<AgentPanel>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    let (hub, connections) = cx.update(|cx| {
        let mut settings = SettingsFile::in_memory();
        settings.set_last_book(f.book.as_str());
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "skill-composer-test",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(f.ws.clone()),
                ..Services::default()
            },
            settings,
            cx,
        );
        dr_view_agent::init_with(provider(), driver, Arc::new(CompanionTools::default()), cx);
        let views = cx.global::<dr_view_agent::AgentViews>();
        let (hub, connections) = (views.hub.clone(), views.connections.clone());
        for provider in PROVIDERS {
            connections.update(cx, |connections, _| {
                connections.set_catalog_endpoint(provider, "http://127.0.0.1:9/models".into())
            });
        }
        (hub, connections)
    });
    let shell_window = cx.add_window(ShellWorkspace::new);
    let shell = shell_window.root(cx).unwrap();
    let (weak, view_hub, view_connections) = (shell.downgrade(), hub.clone(), connections.clone());
    let (panel, cx) = cx.add_window_view(move |window, cx| {
        AgentPanel::new(weak, view_hub, view_connections, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    wait(cx, |cx| {
        shell.read_with(cx, |ws, _| {
            ws.book_id == f.book.as_str() && !ws.book.is_empty()
        }) && connections.read_with(cx, |c, _| c.usable() == Some(true))
            && hub.read_with(cx, |hub, _| hub.controller.is_some())
            && panel.read_with(cx, |panel, _| panel.is_settled())
    });
    (panel, cx)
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
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        draw(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "Agent panel condition timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn snapshot(
    panel: &Entity<AgentPanel>,
    cx: &VisualTestContext,
) -> Option<std::sync::Arc<ChatSnapshot>> {
    panel.read_with(cx, |panel, _| panel.snapshot().cloned())
}

/// Where `selector` was drawn (selectors with an id in them live on).
fn bounds(cx: &mut VisualTestContext, selector: &str) -> Option<gpui::Bounds<gpui::Pixels>> {
    cx.debug_bounds(Box::leak(selector.to_owned().into_boxed_str()))
}

fn reply(text: &str) -> Vec<Step> {
    vec![
        Step::Event(DriverEvent::TextDelta {
            index: 0,
            text: text.into(),
        }),
        Step::Event(DriverEvent::Finish(FinishReason::Complete)),
    ]
}

/// The `read_skill` calls of the conversation, as the panel keys them:
/// (its disclosure, the call's arguments, the result message's id).
fn read_skill_lines(snapshot: &ChatSnapshot) -> Vec<(String, Value, String)> {
    let mut ordinals = std::collections::HashMap::<(String, u64), usize>::new();
    let mut out = Vec::new();
    for message in &snapshot.messages {
        let MessageContent::Assistant { message: assistant } = &message.content else {
            continue;
        };
        let ordinal = ordinals
            .entry((message.session.clone(), message.turn as u64))
            .or_default();
        let id = format!("assistant:{}:{}:{ordinal}", message.session, message.turn);
        *ordinal += 1;
        for block in &assistant.blocks {
            if let dr_agent::ContentBlock::ToolCall { call } = block
                && call.name == "read_skill"
            {
                let result = snapshot
                    .messages
                    .iter()
                    .find(|m| {
                        matches!(&m.content, MessageContent::ToolResult { call: c, .. } if *c == call.id)
                    })
                    .map(|m| m.id.clone())
                    .unwrap_or_default();
                out.push((
                    format!("{id}:tool:{}", call.id),
                    call.arguments.clone(),
                    result,
                ));
            }
        }
    }
    out
}

fn toggle(cx: &mut VisualTestContext, key: &str) {
    let at = bounds(cx, key)
        .unwrap_or_else(|| panic!("{key} is drawn"))
        .center();
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
}

#[gpui::test]
fn a_slash_names_a_skill_the_message_shows_it_and_each_read_is_one_line(cx: &mut TestAppContext) {
    let f = Fixture::new();
    let pace = f.skill("pace", "对话节奏", "检查对话：\n谁在说话。", BODY);
    let ai = f.skill(
        "ai",
        "去 AI 味",
        "改稿时删掉套话。",
        "# 去 AI 味\n\n少用排比。\n",
    );
    let off = f.skill("fight", "打斗戏", "写打斗。", "# 打斗戏\n");
    f.call(
        "skill.set_on",
        json!({"book": f.book.to_string(), "skill": off, "on": false}),
    );
    let driver = Arc::new(ScriptedDriver::new(vec![
        reply("照这份改。"),
        vec![
            Step::Event(DriverEvent::ToolCall(ToolCall {
                id: "own-read".into(),
                name: "read_skill".into(),
                arguments: json!({"name": "去 AI 味"}),
            })),
            Step::Event(DriverEvent::Finish(FinishReason::Tools)),
        ],
        reply("读过了。"),
    ]));
    let (panel, cx) = open(cx, &f, driver.clone());
    let area = panel.read_with(cx, |p, _| p.composer_links());
    cx.update(|window, cx| area.update(cx, |a, cx| a.focus(window, cx)));
    draw(cx);
    let items = |cx: &mut VisualTestContext| {
        area.read_with(cx, |a, _| {
            a.at_items()
                .into_iter()
                .map(|i| i.label.to_string())
                .collect::<Vec<_>>()
        })
    };

    // Only the Skills on in this book, newest first; typing filters.
    cx.simulate_input("/");
    wait(cx, |cx| !items(cx).is_empty());
    assert_eq!(items(cx), ["去 AI 味", "对话节奏"]);
    cx.simulate_input("对话");
    draw(cx);
    assert_eq!(items(cx), ["对话节奏"]);
    // Nothing matches: the list closes; Escape closes it too.
    cx.simulate_input("x");
    draw(cx);
    assert!(items(cx).is_empty());
    cx.simulate_keystrokes("backspace");
    draw(cx);
    assert_eq!(items(cx), ["对话节奏"]);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(items(cx).is_empty());
    // ↓ and Enter pick (Enter does not send while the list is open).
    area.update(cx, |a, cx| a.set_text("", cx));
    cx.simulate_input("/");
    draw(cx);
    cx.simulate_keystrokes("down enter");
    draw(cx);
    assert!(
        driver.requests().is_empty(),
        "Enter picked, it did not send"
    );
    let draft = area.read_with(cx, |a, _| a.draft().clone());
    assert_eq!(draft.text, "/对话节奏 ");
    assert_eq!(draft.links.len(), 1);
    // Backspace at its end takes the whole link, and the space after it
    // first.
    cx.simulate_keystrokes("backspace backspace");
    draw(cx);
    assert_eq!(area.read_with(cx, |a, _| a.text()), "");
    cx.simulate_input("/对");
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    cx.simulate_input("按这个改第一章。");
    draw(cx);
    cx.simulate_keystrokes("enter");

    // Sent: the message names it, and the runtime read it first.
    let named = vec![NamedSkill {
        id: pace.clone(),
        name: "对话节奏".into(),
    }];
    wait(cx, |cx| {
        snapshot(&panel, cx)
            .is_some_and(|s| s.runs.first().is_some_and(|r| r.state == State::Completed))
    });
    let first = snapshot(&panel, cx).unwrap();
    let MessageContent::User { text, skills, .. } = &first.messages[0].content else {
        panic!("the author's message comes first");
    };
    assert_eq!(text, "/对话节奏 按这个改第一章。");
    assert_eq!(skills, &named);
    let asked = &driver.requests()[0];
    let author = asked
        .conversation
        .iter()
        .find(|e| e.kind == dr_model::conversation::ConversationEntryKind::User)
        .unwrap();
    assert!(
        author.payload["text"]
            .as_str()
            .unwrap()
            .contains("一人说话一段")
    );
    // The message draws the Skill as a link.
    assert!(
        bounds(
            cx,
            &format!("agent-message-skills-{}", first.messages[0].id)
        )
        .is_some()
    );
    // The runtime's read: one line, opening on the Skill's instructions;
    // its result has no line.
    let lines = read_skill_lines(&first);
    assert_eq!(lines.len(), 1);
    let (key, args, result) = &lines[0];
    assert_eq!(args["name"], "对话节奏");
    assert!(bounds(cx, &format!("result:{result}")).is_none());
    assert!(bounds(cx, &format!("{key}:content")).is_none());
    toggle(cx, key);
    assert!(bounds(cx, &format!("{key}:content")).is_some());
    assert_eq!(area.read_with(cx, |a, _| a.text()), "");

    // The model's own read: the same one line.
    let field = panel.read_with(cx, |p, _| p.composer());
    field.update(cx, |f, cx| f.set_text("看看去 AI 味", cx));
    panel.update(cx, |p, cx| p.send(cx));
    wait(cx, |cx| {
        snapshot(&panel, cx)
            .is_some_and(|s| s.runs.len() == 2 && s.runs[1].state == State::Completed)
    });
    let second = snapshot(&panel, cx).unwrap();
    let lines = read_skill_lines(&second);
    assert_eq!(lines.len(), 2);
    let (key, args, result) = &lines[1];
    assert_eq!(args["name"], "去 AI 味");
    assert!(!result.is_empty());
    assert!(bounds(cx, &format!("result:{result}")).is_none());
    toggle(cx, key);
    assert!(bounds(cx, &format!("{key}:content")).is_some());
    let MessageContent::User { skills, .. } = &second.messages[second.messages.len() - 4].content
    else {
        panic!("the second message is the author's");
    };
    assert!(skills.is_empty(), "nothing named, nothing kept");
    let _ = ai;
    f.ws.close();
}
