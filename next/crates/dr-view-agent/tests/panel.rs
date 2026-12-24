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
    });
    // The ring in the panel's head.
    views.panel.update(cx, |panel, cx| panel.toggle_context(cx));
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
    entries(fixture).swap_remove(0)
}

/// The seed's titled entries, id and title.
fn entries(fixture: &Fixture) -> Vec<(String, String)> {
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
    let (mut levels, mut found) = (list(None), Vec::new());
    while let Some(entry) = levels.pop() {
        let (id, title) = (entry["id"].as_str().unwrap(), entry["title"].as_str());
        if entry["level"] == true {
            levels.extend(list(Some(id)));
        } else if let Some(title) = title.filter(|t| t.chars().count() > 1) {
            found.push((id.to_owned(), title.to_owned()));
        }
    }
    assert!(!found.is_empty(), "the seed has no titled entry");
    found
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

    // A tab of its own beside 「引用」, in a column wide enough for a page.
    let tabs = |cx: &VisualTestContext| {
        views
            .panel
            .read_with(cx, |panel, cx| (panel.aside_tab(), panel.opened_tabs(cx)))
    };
    click_on(cx, row);
    assert_eq!(docked(cx), Some(format!("entry:{id}")));
    let (tab, opened) = tabs(cx);
    assert_eq!(opened.len(), 1);
    assert_eq!(tab, AsideTab::Opened(opened[0].0));
    assert_eq!(opened[0].1.as_ref(), title);
    let wide = cx.debug_bounds("agent-aside").unwrap();
    assert!(wide.size.width > aside.size.width);
    // The other tabs are a press away, and the page keeps its own.
    click_on(cx, "agent-aside-tabs-references");
    assert_eq!((docked(cx), tabs(cx).0), (None, AsideTab::References));
    click_on(cx, row);
    assert_eq!(tabs(cx), (tab, opened.clone()), "the tab it is in already");
    // Another conversation's column has it still.
    views
        .panel
        .update(cx, |panel, cx| panel.new_conversation(cx));
    draw(cx);
    assert_eq!(tabs(cx), (tab, opened.clone()));
    let field = views.panel.read_with(cx, |panel, _| panel.composer());
    cx.update(|window, cx| field.focus_handle(cx).focus(window, cx));
    draw(cx);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(docked(cx), None);
    assert_eq!(tabs(cx), (AsideTab::References, vec![]));
    assert!(shown(cx), "the column stays");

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

    // 「＋」, then 「新旁聊」, which takes the new tab.
    click_on(cx, "agent-aside-plus");
    assert!(cx.debug_bounds("agent-new-tab").is_some());
    click_on(cx, "agent-new-tab-side");
    assert!(cx.debug_bounds("agent-new-tab").is_none());
    assert_eq!(
        views
            .panel
            .read_with(cx, |panel, cx| panel.opened_tabs(cx).len()),
        1
    );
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

/// 2026-12-24 (the author): 「/btw 问题」 asks beside the conversation. In
/// the filled panel it is a tab of the right column; in the narrow one it
/// takes the panel, with a way back.
#[gpui::test]
fn btw_asks_in_a_side_chat_and_leaves_the_conversation_alone(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![
        reply("主答"),
        reply("旁答"),
        reply("又一个"),
    ]));
    let (views, cx) = open(cx, &fixture, driver.clone());
    let composer = views.panel.read_with(cx, |panel, _| panel.composer_links());
    let offered = |cx: &VisualTestContext| {
        composer.read_with(cx, |field, _| {
            field
                .at_items()
                .into_iter()
                .map(|item| item.label.to_string())
                .collect::<Vec<_>>()
        })
    };
    cx.update(|window, cx| composer.update(cx, |field, cx| field.focus(window, cx)));
    cx.simulate_input("/");
    draw(cx);
    assert!(offered(cx).is_empty(), "nothing to be beside yet");
    cx.simulate_keystrokes("backspace");
    fill(&views.panel, 1280., cx);
    say(&views.panel, "问一", 1, cx);
    let main = snapshot(&views.panel, cx).unwrap();

    cx.update(|window, cx| composer.update(cx, |field, cx| field.focus(window, cx)));
    for typed in ["/", "side", " chat", " 他几岁？"] {
        cx.simulate_input(typed);
        draw(cx);
        assert_eq!(offered(cx), ["btw"], "after {typed}");
    }
    cx.simulate_keystrokes("enter");
    let side = wait_side(&views.panel, cx);
    wait(cx, |cx| {
        snapshot(&side, cx).is_some_and(|s| {
            s.messages.len() == 2 && s.runs.iter().all(|r| r.state == State::Completed)
        })
    });
    let asked = serde_json::to_string(&driver.requests()[1].conversation).unwrap();
    assert!(asked.contains("主答") && asked.contains("他几岁？"));
    assert!(!asked.contains("/side chat"), "the command is not asked");
    let now = snapshot(&views.panel, cx).unwrap();
    assert_eq!(now.conversation, main.conversation);
    assert_eq!(now.messages.len(), main.messages.len());
    assert_eq!(composer.read_with(cx, |field, _| field.text()), "");

    // The narrow panel. A command typed on two lines is one still.
    views
        .panel
        .update(cx, |panel, cx| panel.set_fill_width(None, cx));
    composer.update(cx, |field, cx| field.set_text("/btw\n还有呢", cx));
    draw(cx);
    click_on(cx, "agent-send");
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(&views.panel, cx).is_some_and(|s| {
                s.conversation != main.conversation
                    && s.messages.len() == 2
                    && s.runs.iter().all(|r| r.state == State::Completed)
            })
    });
    let other = snapshot(&views.panel, cx).unwrap();
    assert!(other.origin.is_some_and(|o| o.side));
    click_on(cx, "agent-back-to-main");
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.conversation == main.conversation)
    });
    drop(side);
    close(&views, &fixture, cx);
}

fn wait_side(panel: &Entity<AgentPanel>, cx: &mut VisualTestContext) -> Entity<AgentPanel> {
    wait(cx, |cx| {
        panel.read_with(cx, |panel, _| panel.side_chat().is_some())
    });
    panel
        .read_with(cx, |panel, _| panel.side_chat().cloned())
        .unwrap()
}

/// The author's width of the right column is kept, for lists and for pages
/// apart; it leaves the conversation its least.
#[gpui::test]
fn the_right_column_is_dragged_by_its_edge(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let (views, cx) = open(cx, &fixture, Arc::new(ScriptedDriver::new(vec![])));
    fill(&views.panel, 1280., cx);
    let width =
        |cx: &mut VisualTestContext| f32::from(cx.debug_bounds("agent-aside").unwrap().size.width);
    assert_eq!(width(cx), 340.);
    let edge = cx.debug_bounds("agent-aside-edge").unwrap().center();
    let to = |x: f32| gpui::point(gpui::px(x), edge.y);
    let none = gpui::Modifiers::none();
    cx.simulate_mouse_down(edge, gpui::MouseButton::Left, none);
    cx.simulate_mouse_move(to(900.), gpui::MouseButton::Left, none);
    cx.simulate_mouse_move(to(800.), gpui::MouseButton::Left, none);
    draw(cx);
    assert_eq!(width(cx), 480.);
    cx.simulate_mouse_move(to(10.), gpui::MouseButton::Left, none);
    draw(cx);
    assert_eq!(width(cx), 960., "the conversation keeps its least");
    cx.simulate_mouse_move(to(800.), gpui::MouseButton::Left, none);
    cx.simulate_mouse_up(to(800.), gpui::MouseButton::Left, none);
    draw(cx);
    let kept = |cx: &VisualTestContext| {
        views.shell.read_with(cx, |ws, _| {
            ws.book_memory("agent.aside_width").and_then(|v| v.as_f64())
        })
    };
    wait(cx, |cx| {
        cx.executor().advance_clock(Duration::from_millis(100));
        kept(cx).is_some()
    });
    assert_eq!(kept(cx), Some(480.));
    draw(cx);
    assert_eq!(width(cx), 480.);
    close(&views, &fixture, cx);
}

/// 「＋」 finds the book's entries by name and opens one in its tab.
#[gpui::test]
fn the_new_tab_opens_an_entry_by_name(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let (id, title) = an_entry(&fixture);
    let (views, cx) = open(cx, &fixture, Arc::new(ScriptedDriver::new(vec![])));
    fill(&views.panel, 1280., cx);
    click_on(cx, "agent-aside-plus");
    assert!(
        cx.debug_bounds("agent-new-tab-side").is_none(),
        "no conversation to be beside"
    );
    cx.simulate_input(&title);
    let row = leak(format!("agent-new-tab-entry-{id}"));
    wait(cx, |cx| cx.debug_bounds(row).is_some());
    click_on(cx, row);
    let (docked, tabs) = views
        .panel
        .read_with(cx, |panel, cx| (panel.docked(cx), panel.opened_tabs(cx)));
    assert_eq!(docked, Some(format!("entry:{id}")));
    assert_eq!(tabs.len(), 1, "it took the new tab's place");
    click_on(
        cx,
        leak(format!("agent-aside-tabs-opened-{}-close", tabs[0].0)),
    );
    assert!(
        views
            .panel
            .read_with(cx, |panel, cx| panel.opened_tabs(cx).is_empty())
    );
    close(&views, &fixture, cx);
}

/// The memories float over the window, filled or not, and leave the
/// conversation where it is.
#[gpui::test]
fn a_memory_floats_over_the_conversation(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一")]));
    let (views, cx) = open(cx, &fixture, driver);
    say(&views.panel, "问一", 1, cx);
    let first = leak(format!(
        "agent-message-{}",
        snapshot(&views.panel, cx).unwrap().messages[0].id
    ));
    for filled in [None, Some(1280.)] {
        if let Some(width) = filled {
            fill(&views.panel, width, cx);
        }
        for (working, view) in [
            (false, "agent-memory-project"),
            (true, "agent-memory-working"),
        ] {
            cx.update(|window, cx| {
                views
                    .panel
                    .update(cx, |panel, cx| panel.toggle_memory(working, window, cx))
            });
            wait(cx, |cx| cx.debug_bounds(view).is_some());
            assert!(cx.debug_bounds(first).is_some(), "the conversation stays");
            let field = views.panel.read_with(cx, |panel, _| panel.composer());
            cx.update(|window, cx| field.focus_handle(cx).focus(window, cx));
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(cx.debug_bounds(view).is_none());
        }
    }
    close(&views, &fixture, cx);
}

/// The book's conversations are pills over the filled panel's own: a press
/// shows one, a press on the one shown renames it; a name looked at and
/// left is not the author's.
#[gpui::test]
fn conversations_are_pills_over_the_filled_one(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一"), reply("答二")]));
    let (views, cx) = open(cx, &fixture, driver);
    fill(&views.panel, 1280., cx);
    say(&views.panel, "第一段对话", 1, cx);
    let first = snapshot(&views.panel, cx).unwrap().conversation;
    // The `+` right after the last pill, as the workspace's.
    let (last, plus) = (
        cx.debug_bounds(leak(format!("agent-session-{first}")))
            .unwrap(),
        cx.debug_bounds("agent-new-chat").unwrap(),
    );
    assert!((f32::from(plus.left() - last.right()) - dr_ui::components::PILL_GAP).abs() < 1.);
    click_on(cx, "agent-new-chat");
    assert!(cx.debug_bounds("agent-session-new").is_some());
    say(&views.panel, "第二段对话", 1, cx);
    let second = snapshot(&views.panel, cx).unwrap().conversation;
    let pill = |id: &dr_model::id::ConversationId| leak(format!("agent-session-{id}"));
    wait(cx, |cx| cx.debug_bounds(pill(&second)).is_some());
    let (row, chat, history) = (
        cx.debug_bounds("agent-title-row").unwrap(),
        cx.debug_bounds("agent-composer-area").unwrap(),
        cx.debug_bounds("agent-rewind-column").unwrap(),
    );
    assert!(row.left() >= history.right() && row.bottom() <= chat.top());
    click_on(cx, pill(&first));
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.conversation == first)
    });

    click_on(cx, pill(&first));
    cx.simulate_keystrokes("enter");
    wait(cx, |cx| cx.debug_bounds(pill(&first)).is_some());
    let named = |cx: &VisualTestContext| {
        fixture
            .ws
            .library()
            .local_get("agent.conversation_title", first.as_str())
            .unwrap()
            .filter(|_| views.panel.read_with(cx, |panel, _| panel.is_settled()))
    };
    assert_eq!(named(cx), None);
    click_on(cx, pill(&first));
    cx.simulate_input("换个名字");
    cx.simulate_keystrokes("enter");
    wait(cx, |cx| named(cx).is_some());
    assert_eq!(named(cx).as_deref(), Some("换个名字"));
    close(&views, &fixture, cx);
}

/// A conversation read at its end is still there in a narrower column, once
/// its lines have broken anew; one read further up stays where it is.
#[gpui::test]
fn the_end_stays_in_view_in_another_width(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let long = "钟停在四点十七分，谁也没有再上过那层楼。".repeat(30);
    let driver = Arc::new(ScriptedDriver::new((0..3).map(|_| reply(&long)).collect()));
    let (views, cx) = open(cx, &fixture, driver);
    fill(&views.panel, 1280., cx);
    for turn in 1..=3 {
        say(&views.panel, "再说一遍", turn, cx);
    }
    draw(cx);
    let jump = "agent-jump-latest";
    assert!(cx.debug_bounds(jump).is_none());
    // The column narrows after the panel has stopped filling the window.
    views
        .panel
        .update(cx, |panel, cx| panel.set_fill_width(None, cx));
    draw(cx);
    for width in [900., 600., 340.] {
        cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(800.)));
        draw(cx);
        draw(cx);
        assert!(cx.debug_bounds(jump).is_none(), "at {width}");
    }
    cx.simulate_event(gpui::ScrollEvent {
        position: gpui::point(gpui::px(170.), gpui::px(300.)),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(400.))),
        ..Default::default()
    });
    draw(cx);
    assert!(cx.debug_bounds(jump).is_some());
    cx.simulate_resize(gpui::size(gpui::px(500.), gpui::px(800.)));
    draw(cx);
    draw(cx);
    assert!(cx.debug_bounds(jump).is_some());
    close(&views, &fixture, cx);
}

/// With more pills than the row has room for, the one shown is brought into
/// view: picked in the history, or when a page beside narrows the row.
#[gpui::test]
fn the_shown_conversations_pill_is_in_view(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new((0..7).map(|_| reply("答")).collect()));
    let (views, cx) = open(cx, &fixture, driver);
    fill(&views.panel, 1000., cx);
    let mut ids = Vec::new();
    for n in 1..=7 {
        views
            .panel
            .update(cx, |panel, cx| panel.new_conversation(cx));
        draw(cx);
        say(&views.panel, &format!("第{n}段对话说一件事"), 1, cx);
        ids.push(snapshot(&views.panel, cx).unwrap().conversation);
    }
    let in_view = |id: &dr_model::id::ConversationId, cx: &mut VisualTestContext| {
        let pill = cx.debug_bounds(leak(format!("agent-session-{id}")));
        let row = cx.debug_bounds("agent-session-pills-scroll").unwrap();
        let plus = cx.debug_bounds("agent-new-chat").unwrap();
        pill.is_some_and(|pill| pill.left() >= row.left() && pill.right() <= plus.left())
    };
    assert!(!in_view(&ids[0], cx));
    for id in [&ids[0], &ids[6], &ids[1]] {
        views
            .panel
            .update(cx, |panel, cx| panel.select_conversation(id.clone(), cx));
        wait(cx, |cx| {
            snapshot(&views.panel, cx).is_some_and(|s| s.conversation == *id)
        });
        wait(cx, |cx| in_view(id, cx));
    }
    fill(&views.panel, 700., cx);
    wait(cx, |cx| in_view(&ids[1], cx));
    // The `+` keeps its place at the end of the row, the pills under it.
    let (pills, plus, row) = (
        cx.debug_bounds("agent-session-pills-scroll").unwrap(),
        cx.debug_bounds("agent-new-chat").unwrap(),
        cx.debug_bounds("agent-title-row").unwrap(),
    );
    assert_eq!(pills.right(), plus.center().x);
    assert!(plus.right() <= row.right());
    close(&views, &fixture, cx);
}

/// The right column's tabs scroll in a row too narrow for them, and the one
/// shown is in view.
#[gpui::test]
fn the_shown_tab_of_the_right_column_is_in_view(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut entries = entries(&fixture);
    entries.truncate(12);
    assert_eq!(entries.len(), 12);
    let links: Vec<String> = entries
        .iter()
        .map(|(id, title)| format!("[{title}](drifting:entry/{id})"))
        .collect();
    let driver = Arc::new(ScriptedDriver::new(vec![reply(&links.join("\n\n"))]));
    let (views, cx) = open(cx, &fixture, driver);
    fill(&views.panel, 1000., cx);
    say(&views.panel, "说说这些", 1, cx);
    for (id, _) in &entries {
        views
            .panel
            .update(cx, |panel, cx| panel.show_aside(AsideTab::References, cx));
        let row = leak(format!("agent-reference-entry:{id}"));
        wait(cx, |cx| cx.debug_bounds(row).is_some());
        click_on(cx, row);
    }
    let tabs = views.panel.read_with(cx, |panel, cx| panel.opened_tabs(cx));
    assert_eq!(tabs.len(), 12);
    let in_view = |serial: u64, cx: &mut VisualTestContext| {
        let tab = cx.debug_bounds(leak(format!("agent-aside-tabs-opened-{serial}")));
        let row = cx.debug_bounds("agent-aside-strip").unwrap();
        tab.is_some_and(|tab| tab.left() >= row.left() && tab.right() <= row.right())
    };
    wait(cx, |cx| in_view(tabs[11].0, cx));
    assert!(!in_view(tabs[0].0, cx));
    for at in [0, 11, 5] {
        let serial = tabs[at].0;
        views.panel.update(cx, |panel, cx| {
            panel.show_aside(AsideTab::Opened(serial), cx)
        });
        wait(cx, |cx| in_view(serial, cx));
    }
    close(&views, &fixture, cx);
}

/// 「转为正式对话」 on a side chat in the right column: it goes to the
/// middle with what was typed in it, and is a conversation like the others.
#[gpui::test]
fn a_side_chat_goes_to_the_middle_as_a_conversation(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![
        reply("主答"),
        reply("旁答"),
        reply("接着答"),
    ]));
    let (views, cx) = open(cx, &fixture, driver.clone());
    fill(&views.panel, 1280., cx);
    say(&views.panel, "问一", 1, cx);
    let main = snapshot(&views.panel, cx).unwrap().conversation;
    click_on(cx, "agent-aside-plus");
    click_on(cx, "agent-new-tab-side");
    let side = views
        .panel
        .read_with(cx, |panel, _| panel.side_chat().cloned())
        .unwrap();
    wait(cx, |cx| side.read_with(cx, |side, _| side.is_settled()));
    draw(cx);
    let button = "side-agent-promote";
    assert!(cx.debug_bounds(button).is_none(), "nothing was asked yet");
    assert!(cx.debug_bounds("agent-promote").is_none());
    say(&side, "旁问", 1, cx);
    let id = snapshot(&side, cx).unwrap().conversation;
    let row = leak(format!("agent-rewind-side-{id}"));
    wait(cx, |cx| cx.debug_bounds(row).is_some());
    composer(&views.panel, "主对话里没发的", cx);
    composer(&side, "旁聊里没发的", cx);
    drop(side);
    click_on(cx, button);
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.conversation == id && s.messages.len() == 4)
    });
    views.panel.read_with(cx, |panel, cx| {
        assert!(panel.side_chat().is_none() && panel.opened_tabs(cx).is_empty());
        assert_eq!(
            panel.composer().read(cx).text(),
            "主对话里没发的\n\n旁聊里没发的"
        );
    });
    let pill = leak(format!("agent-session-{id}"));
    wait(cx, |cx| {
        cx.debug_bounds(pill).is_some() && cx.debug_bounds("agent-back-to-main").is_none()
    });
    assert!(cx.debug_bounds("agent-promote").is_none(), "it is one now");
    composer(&views.panel, "", cx);
    say(&views.panel, "接着问", 2, cx);
    let asked = serde_json::to_string(&driver.requests()[2].conversation).unwrap();
    assert!(asked.contains("主答") && asked.contains("旁答") && !asked.contains("SIDE_CHAT"));
    // It hangs under the other's turn no more, and has side chats itself.
    views
        .panel
        .update(cx, |panel, cx| panel.select_conversation(main, cx));
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.messages.len() == 2)
    });
    draw(cx);
    assert!(cx.debug_bounds(row).is_none() && cx.debug_bounds(pill).is_some());
    close(&views, &fixture, cx);
}

/// The narrow panel shows a side chat in its own place, and makes it an
/// ordinary conversation there.
#[gpui::test]
fn a_side_chat_in_the_narrow_panel_is_made_a_conversation(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("主答"), reply("旁答")]));
    let (views, cx) = open(cx, &fixture, driver);
    say(&views.panel, "问一", 1, cx);
    let main = snapshot(&views.panel, cx).unwrap().conversation;
    views.panel.update_in(cx, |panel, window, cx| {
        panel.start_side(Some("旁问".into()), window, cx)
    });
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.conversation != main && s.messages.len() == 2)
    });
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
    });
    let id = snapshot(&views.panel, cx).unwrap().conversation;
    assert!(cx.debug_bounds("agent-back-to-main").is_some());
    click_on(cx, "agent-promote");
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.conversation == id && s.messages.len() == 4)
    });
    wait(cx, |cx| cx.debug_bounds("agent-back-to-main").is_none());
    assert!(cx.debug_bounds("agent-promote").is_none());
    close(&views, &fixture, cx);
}

/// Closing a side chat's tab puts it away: one still answering goes on, and
/// it opens again from its turn or from 「＋」.
#[gpui::test]
fn a_side_chat_closed_while_it_answers_is_kept(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let (release, blocked) = futures::channel::oneshot::channel();
    let driver = Arc::new(ScriptedDriver::new(vec![
        reply("主答"),
        vec![
            Step::Wait(blocked),
            Step::Event(DriverEvent::TextDelta {
                index: 0,
                text: "旁答".into(),
            }),
            Step::Event(DriverEvent::Finish(FinishReason::Complete)),
        ],
    ]));
    let (views, cx) = open(cx, &fixture, driver.clone());
    fill(&views.panel, 1280., cx);
    say(&views.panel, "问一", 1, cx);
    views.panel.update_in(cx, |panel, window, cx| {
        panel.start_side(Some("旁问".into()), window, cx)
    });
    wait(cx, |_| driver.requests().len() == 2);
    let serial = views
        .panel
        .read_with(cx, |panel, cx| panel.opened_tabs(cx)[0].0);
    views
        .panel
        .update(cx, |panel, cx| panel.close_tab(serial, cx));
    draw(cx);
    assert!(
        views
            .panel
            .read_with(cx, |panel, _| panel.side_chat().is_none())
    );
    release.send(()).unwrap();
    let controller = views
        .hub
        .read_with(cx, |hub, _| hub.controller.clone().unwrap());
    wait(cx, |_| controller.active_count() == 0);
    let side = controller
        .list(&fixture.books[0])
        .unwrap()
        .into_iter()
        .find(|c| c.origin.as_ref().is_some_and(|o| o.side))
        .expect("the side chat");
    assert_eq!(side.message_count, 2, "its answer came");
    let row = leak(format!("agent-rewind-side-{}", side.id));
    wait(cx, |cx| cx.debug_bounds(row).is_some());
    click_on(cx, "agent-aside-plus");
    let listed = leak(format!("agent-new-tab-side-{}", side.id));
    wait(cx, |cx| cx.debug_bounds(listed).is_some());
    click_on(cx, listed);
    let again = views
        .panel
        .read_with(cx, |panel, _| panel.side_chat().cloned())
        .unwrap();
    wait(cx, |cx| {
        snapshot(&again, cx).is_some_and(|s| s.conversation == side.id && s.messages.len() == 2)
    });
    drop(again);
    close(&views, &fixture, cx);
}
