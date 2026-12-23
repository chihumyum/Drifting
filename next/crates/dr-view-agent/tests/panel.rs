//! Real GPUI companion views over the shared-seed library and scripted model.
//! The connection state uses an in-memory synthetic credential and loopback
//! endpoints; no network call or operating-system credential is required.

use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use dr_agent::{
    DriverEvent, FinishReason, State, ToolCall,
    driver::scripted::{ScriptedDriver, Step},
};
use dr_agent_providers::{
    Endpoints, HttpClient, ProviderDriver, RetryPolicy, credentials::Credentials,
    oauth::OAuthEndpoints,
};
use dr_model::{
    DocId,
    id::{BookId, ConversationId},
};
use dr_shell::{Services, SettingsFile, ShellInfo, Workspace as ShellWorkspace};
use dr_testkit::seed::{self, Preset};
use dr_view_agent::{
    connection::{Connections, PROVIDERS},
    hub::AgentHub,
    panel::{AgentPanel, AsideTab},
    state::ChatSnapshot,
    tools::CompanionTools,
};
use dr_workspace::Workspace;
use futures::{channel::oneshot, executor::block_on};
use gpui::{Entity, Focusable as _, TestAppContext, VisualTestContext, WindowHandle};
use serde_json::json;

struct Fixture {
    _dir: tempfile::TempDir,
    ws: Workspace,
    books: [BookId; 2],
    text: [String; 2],
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::open_dir(dir.path(), "m31-panel-test").unwrap();
        ws.set_auto_links(false);
        let mut books = Vec::new();
        let mut text = Vec::new();
        for offset in [0, 1] {
            let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED + offset).unwrap();
            books.push(seeded.books[0].book_id().clone());
            text.push(
                seeded.books[0]
                    .groups()
                    .values()
                    .flatten()
                    .find(|text| text.chars().count() >= 16)
                    .unwrap()
                    .chars()
                    .take(16)
                    .collect(),
            );
            seeded.write_to(ws.library()).unwrap();
        }
        Self {
            _dir: dir,
            ws,
            books: books.try_into().unwrap(),
            text: text.try_into().unwrap(),
        }
    }
}

struct Views {
    shell: Entity<ShellWorkspace>,
    shell_window: WindowHandle<ShellWorkspace>,
    panel: Entity<AgentPanel>,
    hub: Entity<AgentHub>,
    connections: Entity<Connections>,
}

fn provider() -> ProviderDriver {
    let local = "http://127.0.0.1:9";
    ProviderDriver::with_endpoints(
        HttpClient::new().unwrap(),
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
    fixture: &Fixture,
    driver: Arc<ScriptedDriver>,
) -> (Views, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    let (hub, connections) = cx.update(|cx| {
        let mut settings = SettingsFile::in_memory();
        settings.set_last_book(fixture.books[0].as_str());
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "m31-panel-test",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(fixture.ws.clone()),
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
    let views = Views {
        shell,
        shell_window,
        panel,
        hub,
        connections,
    };
    wait(cx, |cx| {
        views.shell.read_with(cx, |ws, _| {
            ws.book_id == fixture.books[0].as_str() && !ws.book.is_empty()
        }) && views
            .connections
            .read_with(cx, |connections, _| connections.usable() == Some(true))
            && views.hub.read_with(cx, |hub, _| hub.controller.is_some())
            && views.panel.read_with(cx, |panel, _| panel.is_settled())
    });
    (views, cx)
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

fn composer(panel: &Entity<AgentPanel>, text: &str, cx: &mut VisualTestContext) {
    let field = panel.read_with(cx, |panel, _| panel.composer());
    field.update(cx, |field, cx| field.set_text(text, cx));
}

fn text(panel: &Entity<AgentPanel>, cx: &VisualTestContext) -> String {
    let field = panel.read_with(cx, |panel, _| panel.composer());
    field.read_with(cx, |field, _| field.text())
}

fn snapshot(panel: &Entity<AgentPanel>, cx: &VisualTestContext) -> Option<ChatSnapshot> {
    panel.read_with(cx, |panel, _| panel.snapshot().cloned())
}

fn send(panel: &Entity<AgentPanel>, text: &str, cx: &mut VisualTestContext) {
    composer(panel, text, cx);
    panel.update(cx, |panel, cx| panel.send(cx));
}

fn close(views: &Views, fixture: &Fixture, cx: &mut VisualTestContext) {
    let close = views.hub.update(cx, |hub, cx| hub.prepare_close(cx));
    block_on(close).unwrap();
    cx.run_until_parked();
    fixture.ws.close();
}

#[gpui::test]
fn panel_sends_answers_the_real_question_tool_and_stops_the_next_round(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let (_keep, waiting) = oneshot::channel();
    let driver = Arc::new(ScriptedDriver::new(vec![
        vec![
            Step::Event(DriverEvent::ToolCall(ToolCall {
                id: "ask-1".into(),
                name: "ask_user".into(),
                arguments: json!({"prompt":fixture.text[0],"options":[fixture.text[1]]}),
            })),
            Step::Event(DriverEvent::Finish(FinishReason::Tools)),
        ],
        vec![
            Step::Event(DriverEvent::TextDelta {
                index: 0,
                text: fixture.text[1].clone(),
            }),
            Step::Wait(waiting),
        ],
    ]));
    let (views, cx) = open(cx, &fixture, driver.clone());
    composer(&views.panel, &fixture.text[0], cx);
    let field = views.panel.read_with(cx, |panel, _| panel.composer());
    cx.update(|window, cx| field.focus_handle(cx).focus(window, cx));
    draw(cx);
    cx.simulate_keystrokes("shift-enter");
    assert_eq!(text(&views.panel, cx), format!("{}\n", fixture.text[0]));
    assert!(driver.requests().is_empty());
    cx.simulate_keystrokes("enter");
    wait(cx, |cx| {
        snapshot(&views.panel, cx)
            .is_some_and(|snapshot| snapshot.runs.iter().any(|run| run.question.is_some()))
    });
    assert!(text(&views.panel, cx).is_empty());
    let question = snapshot(&views.panel, cx).unwrap().runs[0]
        .question
        .clone()
        .unwrap();
    assert_eq!(question.question.prompt, fixture.text[0]);
    send(&views.panel, &fixture.text[1], cx);
    wait(cx, |cx| {
        driver.requests().len() == 2
            && snapshot(&views.panel, cx)
                .is_some_and(|snapshot| snapshot.runs[0].live_message.is_some())
    });
    views.panel.update(cx, |panel, cx| panel.stop(cx));
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(&views.panel, cx)
                .is_some_and(|snapshot| snapshot.runs[0].state == State::Stopped)
    });
    let snapshot = snapshot(&views.panel, cx).unwrap();
    assert_eq!(
        snapshot.runs[0].questions[0].answer,
        Some(json!(fixture.text[1]))
    );
    assert_eq!(snapshot.messages.len(), 4);
    assert_eq!(driver.requests().len(), 2);
    close(&views, &fixture, cx);
}

#[gpui::test]
fn switching_books_keeps_the_old_run_and_restores_the_selected_conversation(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new();
    let (_keep, waiting) = oneshot::channel();
    let driver = Arc::new(ScriptedDriver::new(vec![
        vec![
            Step::Event(DriverEvent::TextDelta {
                index: 0,
                text: fixture.text[0].clone(),
            }),
            Step::Wait(waiting),
        ],
        vec![
            Step::Event(DriverEvent::TextDelta {
                index: 0,
                text: fixture.text[1].clone(),
            }),
            Step::Event(DriverEvent::Finish(FinishReason::Complete)),
        ],
    ]));
    let (views, cx) = open(cx, &fixture, driver.clone());
    send(&views.panel, &fixture.text[0], cx);
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|snapshot| snapshot.runs[0].live_message.is_some())
    });
    let first = snapshot(&views.panel, cx).unwrap();
    composer(&views.panel, &fixture.text[0], cx);
    views
        .shell_window
        .update(cx, |ws, window, cx| {
            ws.open_book(fixture.books[1].as_str(), window, cx)
        })
        .unwrap();
    wait(cx, |cx| {
        views.shell.read_with(cx, |ws, _| {
            ws.book_id == fixture.books[1].as_str() && !ws.book.is_empty()
        }) && views.panel.read_with(cx, |panel, _| {
            panel.is_settled() && panel.snapshot().is_none()
        })
    });
    assert!(text(&views.panel, cx).is_empty());
    let controller = views
        .hub
        .read_with(cx, |hub, _| hub.controller.clone().unwrap());
    assert_eq!(
        controller
            .snapshot(&fixture.books[0], &first.conversation)
            .unwrap()
            .runs[0]
            .state,
        State::Streaming
    );
    send(&views.panel, &fixture.text[1], cx);
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(&views.panel, cx)
                .is_some_and(|snapshot| snapshot.runs[0].state == State::Completed)
    });
    let second = snapshot(&views.panel, cx).unwrap();
    assert_ne!(first.conversation, second.conversation);
    assert_eq!(
        fixture
            .ws
            .library()
            .agent_session(&second.runs[0].session)
            .unwrap()
            .unwrap()
            .book_id,
        fixture.books[1].as_str()
    );
    views
        .shell_window
        .update(cx, |ws, window, cx| {
            ws.open_book(fixture.books[0].as_str(), window, cx)
        })
        .unwrap();
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|snapshot| {
            snapshot.conversation == first.conversation
                && snapshot.runs[0].state == State::Streaming
        })
    });
    views.panel.update(cx, |panel, cx| panel.stop(cx));
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
    });
    assert_eq!(
        controller
            .snapshot(&fixture.books[0], &first.conversation)
            .unwrap()
            .runs[0]
            .state,
        State::Stopped
    );
    assert_eq!(driver.requests().len(), 2);
    close(&views, &fixture, cx);
}

#[gpui::test]
fn a_delayed_start_acknowledgement_preserves_new_composer_text(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let next_draft = fixture.text.concat();
    let driver = Arc::new(ScriptedDriver::new(vec![vec![Step::Event(
        DriverEvent::Finish(FinishReason::Complete),
    )]]));
    let (views, cx) = open(cx, &fixture, driver);
    let conversation = ConversationId::new_v7();
    let doc_id = DocId::Conversation(conversation.clone()).to_string();
    let genesis = dr_doc::conversation::genesis(&conversation);
    let handle = fixture
        .ws
        .library()
        .open_doc(
            &doc_id,
            dr_store::OpenDoc::CreateIfMissing {
                kind: "conversation",
                book_id: Some(fixture.books[0].as_str()),
                genesis: &|doc| {
                    doc.import(&genesis).unwrap();
                },
            },
        )
        .unwrap();
    views.panel.update(cx, |panel, cx| {
        panel.select_conversation(conversation.clone(), cx)
    });
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(&views.panel, cx)
                .is_some_and(|snapshot| snapshot.conversation == conversation)
    });
    let (entered, entered_rx) = mpsc::channel();
    let (release, blocked) = mpsc::channel();
    let holder = std::thread::spawn(move || {
        handle
            .read(move |_| {
                entered.send(()).unwrap();
                blocked.recv().unwrap();
            })
            .unwrap()
    });
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    send(&views.panel, &fixture.text[0], cx);
    // The holder prevents an acknowledgement while the author edits the
    // still-enabled composer; the next GPUI callback must retain that draft.
    composer(&views.panel, &next_draft, cx);
    release.send(()).unwrap();
    holder.join().unwrap();
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(&views.panel, cx).is_some_and(|snapshot| !snapshot.runs.is_empty())
    });
    assert_eq!(text(&views.panel, cx), next_draft);
    close(&views, &fixture, cx);
}

#[gpui::test]
fn fill_mode_renders_agent_rewind_timeline_alongside_chat(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![vec![
        Step::Event(DriverEvent::TextDelta {
            index: 0,
            text: "Rewind summary reply".into(),
        }),
        Step::Event(DriverEvent::Finish(FinishReason::Complete)),
    ]]));
    let (views, cx) = open(cx, &fixture, driver);
    send(&views.panel, &fixture.text[0], cx);
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(&views.panel, cx).is_some_and(|s| !s.runs.is_empty())
    });

    cx.simulate_resize(gpui::size(gpui::px(980.), gpui::px(700.)));
    views
        .panel
        .update(cx, |panel, cx| panel.set_fill_width(Some(980.0), cx));
    draw(cx);
    assert!(
        cx.debug_bounds("agent-rewind-column").is_some(),
        "Fill mode mounts the Agent Rewind timeline column"
    );
    assert!(
        cx.debug_bounds("agent-rewind-timeline").is_some(),
        "Fill mode mounts the Agent Rewind timeline list"
    );

    views
        .panel
        .update(cx, |panel, cx| panel.set_fill_width(None, cx));
    draw(cx);
    assert!(
        cx.debug_bounds("agent-rewind-column").is_none(),
        "Exiting Fill mode returns to narrow single-column chat"
    );
    close(&views, &fixture, cx);
}

/// 2026-12-23 (the author): a node of the filled panel's history column
/// brings the conversation to its turn, also one further back than the
/// transcript shows.
#[gpui::test]
fn a_history_node_brings_the_conversation_to_its_turn(cx: &mut TestAppContext) {
    const TURNS: usize = 16;
    let fixture = Fixture::new();
    let reply = [fixture.text[1].as_str(); 12].join("\n\n");
    let driver = Arc::new(ScriptedDriver::new(
        (0..TURNS)
            .map(|_| {
                vec![
                    Step::Event(DriverEvent::TextDelta {
                        index: 0,
                        text: reply.clone(),
                    }),
                    Step::Event(DriverEvent::Finish(FinishReason::Complete)),
                ]
            })
            .collect(),
    ));
    let (views, cx) = open(cx, &fixture, driver);
    cx.simulate_resize(gpui::size(gpui::px(980.), gpui::px(700.)));
    views
        .panel
        .update(cx, |panel, cx| panel.set_fill_width(Some(980.0), cx));
    for sent in 1..=TURNS {
        send(&views.panel, &fixture.text[0], cx);
        wait(cx, |cx| {
            views.panel.read_with(cx, |panel, _| panel.is_settled())
                && snapshot(&views.panel, cx).is_some_and(|s| {
                    s.runs.len() == sent && s.runs.iter().all(|r| r.state == State::Completed)
                })
        });
    }
    let turns: Vec<(String, String)> = snapshot(&views.panel, cx)
        .unwrap()
        .runs
        .iter()
        .map(|run| run.session.clone())
        .map(|session| {
            let shown = snapshot(&views.panel, cx).unwrap();
            let first = shown.messages.iter().find(|m| m.session == session);
            (
                format!("agent-rewind-turn-{session}-1"),
                format!("agent-message-{}", first.unwrap().id),
            )
        })
        .collect();
    let selector = |name: &String| -> &'static str { Box::leak(name.clone().into_boxed_str()) };
    let column = cx.debug_bounds("agent-rewind-timeline").unwrap();
    let head = cx.debug_bounds("agent-composer-area").unwrap();
    // The newest turn is on screen, the first is not even among the rows.
    assert!(cx.debug_bounds(selector(&turns[0].1)).is_none());
    for at in [0, 2, 1] {
        let card = cx.debug_bounds(selector(&turns[at].0)).unwrap();
        assert!(card.top() >= column.top() && card.bottom() <= column.bottom());
        cx.simulate_click(card.center(), gpui::Modifiers::none());
        draw(cx);
        let message = cx
            .debug_bounds(selector(&turns[at].1))
            .unwrap_or_else(|| panic!("turn {} is not shown", at + 1));
        assert!(
            message.top() >= column.top() - gpui::px(80.)
                && message.top() < column.top() + gpui::px(80.)
                && message.bottom() < head.top(),
            "turn {} stands at the top: {message:?}",
            at + 1
        );
        // It stays there when the panel reads the conversation again.
        views.hub.update(cx, |_, cx| cx.notify());
        draw(cx);
        assert_eq!(cx.debug_bounds(selector(&turns[at].1)), Some(message));
    }
    close(&views, &fixture, cx);
}

fn click_on(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} was not drawn"));
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
    draw(cx);
}

fn chosen_model(views: &Views, cx: &VisualTestContext) -> String {
    views.connections.read_with(cx, |connections, _| {
        connections.preferences().route.model.clone()
    })
}

/// 2026-12-03 (the author): the model and thinking pickers no longer stand
/// above the composer; 0.1's menu entry does, under it, at the start of the
/// row whose end is the send button (a round primary glass, 「上提」).
#[gpui::test]
fn the_model_menu_entry_and_send_share_the_row_under_the_composer(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let (_keep, waiting) = oneshot::channel();
    let driver = Arc::new(ScriptedDriver::new(vec![vec![
        Step::Event(DriverEvent::TextDelta {
            index: 0,
            text: fixture.text[1].clone(),
        }),
        Step::Wait(waiting),
    ]]));
    let (views, cx) = open(cx, &fixture, driver);
    draw(cx);
    for gone in ["agent-composer-model", "agent-composer-thinking"] {
        assert!(
            cx.debug_bounds(gone).is_none(),
            "{gone} stood above the composer"
        );
    }
    let field = cx.debug_bounds("agent-composer-field").unwrap();
    let bar = cx.debug_bounds("agent-composer-bar").unwrap();
    let entry = cx.debug_bounds("agent-composer-config").unwrap();
    let send_button = cx.debug_bounds("agent-send").unwrap();
    assert!(bar.top() >= field.bottom(), "the row is under the composer");
    assert!(entry.top() >= field.bottom() && send_button.top() >= field.bottom());
    // Space between: the entry (in its pill) at the composer's start, the
    // send button at its end, both on one line.
    assert_eq!(bar.left(), field.left());
    assert_eq!(bar.right(), field.right());
    assert!(entry.left() - field.left() <= gpui::px(4.5));
    assert_eq!(send_button.right(), field.right());
    assert!((entry.center().y - send_button.center().y).abs() < gpui::px(1.0));
    // Both are the shared round glass button.
    for round in [entry, send_button] {
        assert_eq!(round.size.width, gpui::px(28.0));
        assert_eq!(round.size.height, gpui::px(28.0));
    }

    // While a turn runs, stop stands just before steer, at the row's end.
    send(&views.panel, &fixture.text[0], cx);
    wait(cx, |cx| {
        snapshot(&views.panel, cx)
            .is_some_and(|snapshot| snapshot.runs.iter().any(|run| run.live_message.is_some()))
    });
    let stop = cx.debug_bounds("agent-stop").unwrap();
    let steer = cx.debug_bounds("agent-send").unwrap();
    assert_eq!(steer.right(), field.right());
    assert!(stop.right() < steer.left());
    assert!((stop.center().y - steer.center().y).abs() < gpui::px(1.0));
    assert_eq!(stop.size.width, gpui::px(28.0));
    views.panel.update(cx, |panel, cx| panel.stop(cx));
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
            && cx.debug_bounds("agent-stop").is_none()
    });
    close(&views, &fixture, cx);
}

/// The entry opens one menu above it: 模型 (「切换模型」 with the current
/// model, opening the models by provider) and 推理 (「推理强度」); picking a
/// model chooses it and goes back; a click outside closes the menu.
#[gpui::test]
fn the_model_menu_switches_the_model_and_closes_outside(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(Vec::new()));
    let (views, cx) = open(cx, &fixture, driver);
    draw(cx);
    let entry = cx.debug_bounds("agent-composer-config").unwrap();
    assert!(cx.debug_bounds("agent-config-switch-model").is_none());
    click_on(cx, "agent-composer-config");
    let switch = cx.debug_bounds("agent-config-switch-model").unwrap();
    let effort = cx.debug_bounds("agent-config-effort-row").unwrap();
    assert!(switch.bottom() <= entry.top(), "the menu opens above");
    assert!(effort.top() > switch.bottom(), "推理 comes after 模型");

    // DeepSeek (the one connected provider, so the first group) has two
    // bundled models; choose the one not chosen.
    let before = chosen_model(&views, cx);
    let (other, row) = if before == "deepseek-v4-pro" {
        ("deepseek-flash", "agent-config-model-0-deepseek-flash")
    } else {
        ("deepseek-v4-pro", "agent-config-model-0-deepseek-v4-pro")
    };
    click_on(cx, "agent-config-switch-model");
    assert!(cx.debug_bounds("agent-config-back").is_some());
    assert!(cx.debug_bounds("agent-config-effort-row").is_none());
    click_on(cx, row);
    assert_eq!(chosen_model(&views, cx), other);
    assert!(
        cx.debug_bounds("agent-config-switch-model").is_some(),
        "choosing a model goes back to the menu"
    );

    // A click on the composer, outside the menu, closes it.
    let field = cx.debug_bounds("agent-composer-field").unwrap();
    cx.simulate_click(field.center(), gpui::Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("agent-config-switch-model").is_none());
    // The entry toggles it.
    click_on(cx, "agent-composer-config");
    assert!(cx.debug_bounds("agent-config-switch-model").is_some());
    click_on(cx, "agent-composer-config");
    assert!(cx.debug_bounds("agent-config-switch-model").is_none());
    close(&views, &fixture, cx);
}

/// The context window (「Context 占用」) kept a 420px body inside its
/// 420px card, so its rows ran 40px past the card's right edge, and further
/// in a narrow window. Its words now stay inside the card, wrapped.
#[gpui::test]
fn the_context_window_keeps_its_words_inside_its_card(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![vec![
        Step::Event(DriverEvent::TextDelta {
            index: 0,
            text: fixture.text[1].clone(),
        }),
        Step::Event(DriverEvent::Finish(FinishReason::Complete)),
    ]]));
    let (views, cx) = open(cx, &fixture, driver);
    send(&views.panel, &fixture.text[0], cx);
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(&views.panel, cx).is_some_and(|s| !s.runs.is_empty())
            && cx.debug_bounds("agent-context-usage").is_some()
    });
    click_on(cx, "agent-context-usage");
    for width in [980.0, 300.0] {
        cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(800.0)));
        draw(cx);
        let card = cx.debug_bounds("agent-context-modal").unwrap();
        let body = cx.debug_bounds("agent-context-body").unwrap();
        let words = cx.debug_bounds("agent-context-description").unwrap();
        // The card's 20px padding on either side.
        let inside = |b: gpui::Bounds<gpui::Pixels>| {
            b.left() >= card.left() + gpui::px(19.5) && b.right() <= card.right() - gpui::px(19.5)
        };
        assert!(inside(body), "the body ran out of its card at {width}px");
        assert!(inside(words), "the words ran out of the card at {width}px");
        assert!(card.right() <= gpui::px(width), "the card left the window");
        if width > 500.0 {
            // About the 420 it was meant to have (less the card's hairline).
            assert!(body.size.width >= gpui::px(418.0) && body.size.width <= gpui::px(420.0));
        }
    }
    close(&views, &fixture, cx);
}

/// A tool's one-line summary (「ask_user · 问题的开头…」) ran past the panel's
/// right edge in the real window; it ends at the transcript's edge now.
#[gpui::test]
fn a_tool_summary_stays_inside_the_panel(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![
        vec![
            Step::Event(DriverEvent::ToolCall(ToolCall {
                id: "ask-long".into(),
                name: "ask_user".into(),
                arguments: json!({
                    // One long line (the seed's opening has a line break).
                    "prompt": fixture.text[0].replace('\n', "").repeat(4),
                    "options": [fixture.text[1]],
                }),
            })),
            Step::Event(DriverEvent::Finish(FinishReason::Tools)),
        ],
        vec![
            Step::Event(DriverEvent::TextDelta {
                index: 0,
                text: fixture.text[1].clone(),
            }),
            Step::Event(DriverEvent::Finish(FinishReason::Complete)),
        ],
    ]));
    let (views, cx) = open(cx, &fixture, driver);
    send(&views.panel, &fixture.text[0], cx);
    wait(cx, |cx| {
        snapshot(&views.panel, cx)
            .is_some_and(|snapshot| snapshot.runs.iter().any(|run| run.question.is_some()))
            && cx.debug_bounds("agent-tool-label-ask-long").is_some()
    });
    // While the question waits (where the real window showed it), then in
    // the finished turn.
    tool_summary_inside(cx, "while the question waits");
    cx.simulate_resize(gpui::size(gpui::px(980.0), gpui::px(800.0)));
    send(&views.panel, &fixture.text[1], cx);
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(&views.panel, cx)
                .is_some_and(|s| s.runs.iter().all(|run| run.state.is_terminal()))
            && cx.debug_bounds("agent-tool-label-ask-long").is_some()
    });
    tool_summary_inside(cx, "after the turn");
    close(&views, &fixture, cx);
}

fn tool_summary_inside(cx: &mut VisualTestContext, phase: &str) {
    for width in [980.0, 300.0] {
        cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(800.0)));
        draw(cx);
        let field = cx.debug_bounds("agent-composer-field").unwrap();
        let label = cx.debug_bounds("agent-tool-label-ask-long").unwrap();
        assert!(
            label.right() <= field.right() + gpui::px(0.5),
            "the tool summary ran past the panel {phase} at {width}px: {label:?} against {field:?}"
        );
        assert!(label.size.width > gpui::px(0.0));
    }
}

// ----- the filled panel's right column (2026-12-24) -----------------------

fn reply(text: &str) -> Vec<Step> {
    vec![
        Step::Event(DriverEvent::TextDelta {
            index: 0,
            text: text.into(),
        }),
        Step::Event(DriverEvent::Finish(FinishReason::Complete)),
    ]
}

fn leak(selector: String) -> &'static str {
    Box::leak(selector.into_boxed_str())
}

fn fill(panel: &Entity<AgentPanel>, width: f32, cx: &mut VisualTestContext) {
    cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(800.)));
    panel.update(cx, |panel, cx| panel.set_fill_width(Some(width), cx));
    draw(cx);
}

/// Sends `text` and waits until the conversation has `runs` finished runs.
fn say(panel: &Entity<AgentPanel>, text: &str, runs: usize, cx: &mut VisualTestContext) {
    send(panel, text, cx);
    wait(cx, |cx| {
        panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(panel, cx).is_some_and(|s| {
                s.runs.len() == runs && s.runs.iter().all(|r| r.state == State::Completed)
            })
    });
}

/// An entry of the first book that is no level, and its title.
fn an_entry(fixture: &Fixture) -> (String, String) {
    let list = |parent: Option<&str>| {
        let mut input = json!({"book": fixture.books[0].as_str()});
        if let Some(parent) = parent {
            input["parent"] = json!(parent);
        }
        let out = fixture
            .ws
            .call(&dr_workspace::Actor::User, "entry.list", input)
            .unwrap();
        out["output"].as_array().cloned().unwrap()
    };
    let mut levels = list(None);
    while let Some(entry) = levels.pop() {
        let (id, title) = (entry["id"].as_str().unwrap(), entry["title"].as_str());
        if entry["level"] == true {
            levels.extend(list(Some(id)));
        } else if let Some(title) = title.filter(|t| t.chars().count() > 1) {
            return (id.to_owned(), title.to_owned());
        }
    }
    panic!("the seed has no titled entry");
}

#[gpui::test]
fn the_right_column_lists_what_a_reply_names_and_opens_it_beside(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let (id, title) = an_entry(&fixture);
    let driver = Arc::new(ScriptedDriver::new(vec![reply(&format!(
        "[{title}](drifting:entry/{id})"
    ))]));
    let (views, cx) = open(cx, &fixture, driver);
    let shown = |cx: &mut VisualTestContext| cx.debug_bounds("agent-aside").is_some();
    let docked = |cx: &VisualTestContext| views.panel.read_with(cx, |panel, cx| panel.docked(cx));

    fill(&views.panel, 1280., cx);
    assert!(shown(cx), "open by default where there is room for it");
    say(&views.panel, &fixture.text[0], 1, cx);
    let row = leak(format!("agent-reference-entry:{id}"));
    wait(cx, |cx| cx.debug_bounds(row).is_some());
    // Beside the conversation, not over it.
    let (chat, aside) = (
        cx.debug_bounds("agent-composer-area").unwrap(),
        cx.debug_bounds("agent-aside").unwrap(),
    );
    assert!(chat.right() <= aside.left() + gpui::px(1.));

    click_on(cx, row);
    assert_eq!(docked(cx), Some(format!("entry:{id}")));
    assert!(!shown(cx), "the page takes the column's place");
    let field = views.panel.read_with(cx, |panel, _| panel.composer());
    cx.update(|window, cx| field.focus_handle(cx).focus(window, cx));
    draw(cx);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(docked(cx), None);
    assert!(shown(cx), "closing it brings the column back");

    // The author's choice is kept, whatever the width.
    views.panel.update(cx, |panel, cx| panel.toggle_aside(cx));
    draw(cx);
    assert!(!shown(cx));
    fill(&views.panel, 1400., cx);
    assert!(!shown(cx));
    views.panel.update(cx, |panel, cx| panel.toggle_aside(cx));
    fill(&views.panel, 800., cx);
    assert!(shown(cx) && cx.debug_bounds("agent-rewind-column").is_none());
    views
        .panel
        .update(cx, |panel, cx| panel.set_fill_width(None, cx));
    draw(cx);
    assert!(!shown(cx), "an ordinary right column has none");
    close(&views, &fixture, cx);
}

#[gpui::test]
fn a_side_chat_is_kept_under_its_turn_and_opens_again(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("主答"), reply("旁答")]));
    let (views, cx) = open(cx, &fixture, driver.clone());
    fill(&views.panel, 1280., cx);
    say(&views.panel, "问一", 1, cx);
    let main = snapshot(&views.panel, cx).unwrap();

    cx.update(|window, cx| {
        views
            .panel
            .update(cx, |panel, cx| panel.show_aside(AsideTab::Side, window, cx))
    });
    draw(cx);
    let side = views
        .panel
        .read_with(cx, |panel, _| panel.side_chat().cloned())
        .expect("a side chat to write in");
    wait(cx, |cx| side.read_with(cx, |side, _| side.is_settled()));
    say(&side, "旁问", 1, cx);
    // It was asked with the conversation before it, and only shows its own.
    let asked = serde_json::to_string(&driver.requests()[1].conversation).unwrap();
    assert!(asked.contains("问一") && asked.contains("主答"));
    let kept = snapshot(&side, cx).unwrap();
    assert_eq!(kept.messages.len(), 2);
    assert_ne!(kept.conversation, main.conversation);
    let now = snapshot(&views.panel, cx).unwrap();
    assert_eq!(now.messages.len(), main.messages.len());
    let row = leak(format!("agent-rewind-side-{}", kept.conversation));
    wait(cx, |cx| cx.debug_bounds(row).is_some());

    // Another panel over the same library, as after a restart.
    let (weak, hub, connections) = (
        views.shell.downgrade(),
        views.hub.clone(),
        views.connections.clone(),
    );
    let (again, cx) =
        cx.add_window_view(move |window, cx| AgentPanel::new(weak, hub, connections, window, cx));
    let conversation = main.conversation.clone();
    again.update(cx, |panel, cx| panel.select_conversation(conversation, cx));
    fill(&again, 1280., cx);
    wait(cx, |cx| cx.debug_bounds(row).is_some());
    click_on(cx, row);
    let side = again
        .read_with(cx, |panel, _| panel.side_chat().cloned())
        .expect("the side chat");
    wait(cx, |cx| {
        snapshot(&side, cx).is_some_and(|s| s.conversation == kept.conversation)
    });
    assert_eq!(snapshot(&side, cx).unwrap().messages.len(), 2);
    drop(side);
    close(&views, &fixture, cx);
}

#[gpui::test]
fn a_branch_begins_at_the_turn_it_was_pressed_on(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一"), reply("答二")]));
    let (views, cx) = open(cx, &fixture, driver);
    fill(&views.panel, 1280., cx);
    say(&views.panel, "问一", 1, cx);
    say(&views.panel, "问二", 2, cx);
    let main = snapshot(&views.panel, cx).unwrap();
    let first = &main.runs[0].session;
    click_on(cx, leak(format!("agent-rewind-branch-{first}-1")));
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.conversation != main.conversation)
    });
    let branch = snapshot(&views.panel, cx).unwrap();
    assert_eq!(branch.messages.len(), 2, "only the first turn");
    let controller = views
        .hub
        .read_with(cx, |hub, _| hub.controller.clone().unwrap());
    let kept = controller
        .snapshot(&fixture.books[0], &main.conversation)
        .unwrap();
    assert_eq!(kept.messages.len(), 4);
    close(&views, &fixture, cx);
}

#[gpui::test]
fn a_draft_opens_from_its_card_and_becomes_an_entry(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let title = "另一种开头";
    let driver = Arc::new(ScriptedDriver::new(vec![
        vec![
            Step::Event(DriverEvent::ToolCall(ToolCall {
                id: "draft-1".into(),
                name: "write_draft".into(),
                arguments: json!({"title": title, "text": format!("# {title}\n\n{}\n\n- 先写河", fixture.text[1])}),
            })),
            Step::Event(DriverEvent::Finish(FinishReason::Tools)),
        ],
        reply("写好了"),
    ]));
    let (views, cx) = open(cx, &fixture, driver);
    fill(&views.panel, 1280., cx);
    say(&views.panel, "问一", 1, cx);
    let draft = views
        .panel
        .read_with(cx, |panel, _| panel.drafts()[0].id.clone());
    click_on(cx, leak(format!("agent-draft-card-{draft}")));
    let (page, aside) = (
        cx.debug_bounds("agent-draft-page").expect("the draft"),
        cx.debug_bounds("agent-aside").unwrap(),
    );
    assert!(page.left() >= aside.left(), "read in the right column");

    let levels = |cx: &VisualTestContext| {
        views.shell.read_with(cx, |ws, _| {
            let mut ids: Vec<String> = ws.book.v3().unwrap().levels.keys().cloned().collect();
            ids.sort();
            ids
        })
    };
    click_on(cx, "agent-draft-save");
    let home = levels(cx)
        .into_iter()
        .find(|id| {
            cx.debug_bounds(leak(format!("agent-draft-home-{id}")))
                .is_some()
        })
        .expect("a level that takes prose");
    click_on(cx, leak(format!("agent-draft-home-{home}")));
    wait(cx, |cx| {
        // It looks for the new entry in the window's book now and then.
        cx.executor().advance_clock(Duration::from_millis(30));
        views
            .panel
            .read_with(cx, |panel, cx| panel.docked(cx).is_some())
    });
    let made = views
        .panel
        .read_with(cx, |panel, cx| panel.docked(cx))
        .unwrap();
    let made = made.strip_prefix("entry:").unwrap().to_owned();
    views.shell.read_with(cx, |ws, _| {
        let target = dr_shell::nav::Target::from_key(&format!("entry:{made}")).unwrap();
        assert_eq!(ws.book.title(&target), Some(title));
        let entry = ws.book.v3().unwrap().entry(&made).unwrap();
        assert_eq!(entry.parent.as_ref().map(|p| p.to_string()), Some(home));
    });
    let doc = |module: &str| json!({"doc": format!("body:{made}/{module}")});
    let read = fixture
        .ws
        .call(&dr_workspace::Actor::User, "prose.read", doc("mod-prose"))
        .unwrap();
    let last = read["output"]["paragraphs"]
        .as_array()
        .unwrap()
        .last()
        .cloned();
    let last = last.unwrap();
    assert_eq!(
        (&last["text"], &last["list"]),
        (&json!("先写河"), &json!("bullet"))
    );
    close(&views, &fixture, cx);
}
