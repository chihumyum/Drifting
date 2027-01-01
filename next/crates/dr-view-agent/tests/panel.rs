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
    local::{LocalServer, LocalServerModel},
    panel::{AgentPanel, AsideTab, PanelHead},
    state::ChatSnapshot,
    tools::CompanionTools,
};
use dr_workspace::Workspace;
use futures::{channel::oneshot, executor::block_on};
use gpui::{
    AppContext as _, Context, Entity, Focusable as _, IntoElement, ParentElement as _, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, WindowHandle, div, px,
};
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

/// The panel under its head, as the shell shows the two.
struct Framed {
    head: Entity<PanelHead>,
    panel: Entity<AgentPanel>,
}

/// How much of a phone the keyboard covers. As the shell does, the frame
/// keeps the panel clear of it and says so each time it is drawn: the shell's own window, open beside it in
/// these tests, says that nothing is covered.
struct Keyboard(f32);

impl gpui::Global for Keyboard {}

impl Render for Framed {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut foot = 0.;
        if let Some(&Keyboard(up)) = cx.try_global::<Keyboard>() {
            dr_ui::touch::set_room(0., up, up, cx);
            foot = up;
        }
        div()
            .size_full()
            .pb(px(foot))
            .flex()
            .flex_col()
            .child(div().flex_none().h(px(41.)).child(self.head.clone()))
            .child(div().flex_1().min_h_0().child(self.panel.clone()))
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
    let (framed, cx) = cx.add_window_view(move |window, cx| {
        let panel = cx.new(|cx| AgentPanel::new(weak, view_hub, view_connections, window, cx));
        let of = panel.clone();
        Framed {
            head: cx.new(|cx| PanelHead::new_observed(of, cx)),
            panel,
        }
    });
    let panel = framed.read_with(cx, |framed, _| framed.panel.clone());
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

fn snapshot(
    panel: &Entity<AgentPanel>,
    cx: &VisualTestContext,
) -> Option<std::sync::Arc<ChatSnapshot>> {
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

/// AGT-021: the disk filled while the model wrote. The run is over, and once
/// there is room the same conversation goes on.
#[gpui::test]
fn a_run_ended_by_a_full_disk_does_not_go_on_thinking(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let (fill, filled) = futures::channel::oneshot::channel();
    let mut cut = vec![Step::Wait(filled)];
    cut.extend(reply(&fixture.text[0]));
    let driver = Arc::new(ScriptedDriver::new(vec![cut, reply(&fixture.text[0])]));
    let (views, cx) = open(cx, &fixture, driver.clone());
    let disk = |sql: &str| {
        fixture
            .ws
            .library()
            .local_transaction(|tx| Ok(tx.execute_batch(sql)?))
            .unwrap()
    };
    send(&views.panel, &fixture.text[0], cx);
    wait(cx, |_| driver.requests().len() == 1);
    disk(
        "CREATE TEMP TRIGGER full_disk BEFORE INSERT ON agent_event
         BEGIN SELECT RAISE(ABORT, 'database or disk is full'); END;",
    );
    fill.send(()).unwrap();
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.runs[0].state == State::Failed)
    });
    let error = snapshot(&views.panel, cx).unwrap().runs[0].error.clone();
    assert!(error.unwrap().contains("disk is full"));

    disk("DROP TRIGGER full_disk;");
    send(&views.panel, &fixture.text[1], cx);
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(&views.panel, cx)
                .is_some_and(|s| s.runs.len() == 2 && s.runs[1].state.is_terminal())
    });
    let runs = snapshot(&views.panel, cx).unwrap().runs.clone();
    assert_eq!(
        runs.iter().map(|run| run.state).collect::<Vec<_>>(),
        [State::Failed, State::Completed]
    );
    close(&views, &fixture, cx);
}

/// DST-003: the book was moved to Recently Deleted while the Agent wrote in
/// it; brought back, the conversation went on 「思考中」 for good.
#[gpui::test]
fn a_run_whose_book_was_trashed_is_over_when_the_book_comes_back(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let (answer, answered) = futures::channel::oneshot::channel();
    let mut first = vec![Step::Wait(answered)];
    first.extend(reply(&fixture.text[0]));
    let driver = Arc::new(ScriptedDriver::new(vec![first, reply(&fixture.text[1])]));
    let (views, cx) = open(cx, &fixture, driver.clone());
    send(&views.panel, &fixture.text[0], cx);
    wait(cx, |_| driver.requests().len() == 1);
    let book = fixture.books[0].as_str().to_owned();
    let visit = |book: &str, cx: &mut VisualTestContext| {
        views
            .shell_window
            .update(cx, |ws, window, cx| ws.open_book(book, window, cx))
            .unwrap();
        wait(cx, |cx| {
            views
                .shell
                .read_with(cx, |ws, _| ws.book_id == book && !ws.book.is_empty())
                && views.panel.read_with(cx, |panel, _| panel.is_settled())
        });
    };
    visit(fixture.books[1].as_str(), cx);
    let command = |name: &str| {
        fixture
            .ws
            .call(
                &dr_workspace::Actor::User,
                name,
                serde_json::json!({ "book": book }),
            )
            .unwrap();
    };
    command("book.trash");
    answer.send(()).unwrap();
    let controller = views
        .hub
        .read_with(cx, |hub, _| hub.controller.clone().unwrap());
    wait(cx, |_| controller.active_count() == 0);
    command("book.restore");
    visit(&book, cx);
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.runs[0].state.is_terminal())
    });
    let said = views
        .panel
        .read_with(cx, |panel, _| panel.error().map(str::to_owned));
    assert!(said.is_none(), "{said:?}");
    // It goes on from there.
    send(&views.panel, &fixture.text[1], cx);
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(&views.panel, cx)
                .is_some_and(|s| s.runs.len() == 2 && s.runs[1].state == State::Completed)
    });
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
    assert!(other.origin.as_ref().is_some_and(|o| o.side));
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

/// 「＋」 has what the author opened last, and opens one in its tab.
#[gpui::test]
fn the_new_tab_opens_an_entry_opened_before(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let (views, cx) = open(cx, &fixture, Arc::new(ScriptedDriver::new(vec![])));
    let (id, _) = an_entry(&fixture);
    touch(&fixture, &id);
    fill(&views.panel, 1280., cx);
    click_on(cx, "agent-aside-plus");
    assert!(
        cx.debug_bounds("agent-new-tab-side").is_none(),
        "no conversation to be beside"
    );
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

fn touch(fixture: &Fixture, id: &str) {
    let book = fixture.books[0].as_str();
    let target = json!({"kind": "entry", "id": id});
    let input = json!({"book": book, "target": target});
    (fixture.ws)
        .call(&dr_workspace::Actor::User, "recent.touch", input)
        .unwrap();
}

/// 「＋」 has something to ask: of a project nothing was opened in, then of
/// what was opened last. It is asked in the conversation where there is none
/// to be beside, and on the side otherwise.
#[gpui::test]
fn the_new_tab_asks_the_agent_something(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("主答"), reply("旁答")]));
    let (views, cx) = open(cx, &fixture, driver.clone());
    fill(&views.panel, 1280., cx);
    click_on(cx, "agent-aside-plus");
    wait(cx, |cx| {
        cx.debug_bounds("agent-new-tab-ask-0").is_some()
            && cx.debug_bounds("agent-new-tab-ask-1").is_none()
    });
    click_on(cx, "agent-new-tab-ask-0");
    let done = |panel: &Entity<AgentPanel>, cx: &mut VisualTestContext| {
        wait(cx, |cx| {
            snapshot(panel, cx).is_some_and(|s| {
                s.messages.len() == 2 && s.runs.iter().all(|r| r.state == State::Completed)
            })
        })
    };
    done(&views.panel, cx);
    assert!(
        views
            .panel
            .read_with(cx, |panel, _| panel.side_chat().is_none())
    );

    let (id, title) = an_entry(&fixture);
    touch(&fixture, &id);
    click_on(cx, "agent-aside-plus");
    let row = leak(format!("agent-new-tab-entry-{id}"));
    wait(cx, |cx| cx.debug_bounds(row).is_some());
    click_on(cx, "agent-new-tab-ask-0");
    let side = wait_side(&views.panel, cx);
    done(&side, cx);
    let asked = serde_json::to_string(&driver.requests()[1].conversation).unwrap();
    assert!(asked.contains(&title) && asked.contains("主答"));
    drop(side);
    close(&views, &fixture, cx);
}

/// AGT-061: a ready question asked where nothing was said yet took the
/// place of what was being written there, and its images went along.
#[gpui::test]
fn a_ready_question_leaves_what_is_being_written(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答")]));
    let (views, cx) = open(cx, &fixture, driver.clone());
    fill(&views.panel, 1280., cx);
    let png = dr_testkit::media::png(32, 20);
    let composer = views.panel.read_with(cx, |panel, _| panel.composer());
    composer.update(cx, |area, cx| area.set_text("写了一半的要求", cx));
    views
        .panel
        .update(cx, |panel, cx| panel.attach_bytes(vec![png], cx));
    wait(cx, |cx| {
        views
            .panel
            .read_with(cx, |panel, _| panel.attached().len() == 1)
    });
    click_on(cx, "agent-aside-plus");
    wait(cx, |cx| cx.debug_bounds("agent-new-tab-ask-0").is_some());
    click_on(cx, "agent-new-tab-ask-0");
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| {
            s.messages.len() == 2 && s.runs.iter().all(|r| r.state == State::Completed)
        })
    });
    assert_eq!(
        composer.read_with(cx, |area, _| area.text()),
        "写了一半的要求"
    );
    assert_eq!(
        views.panel.read_with(cx, |panel, _| panel.attached().len()),
        1
    );
    let asked = serde_json::to_string(&driver.requests()[0].conversation).unwrap();
    assert!(!asked.contains("写了一半的要求"));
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

/// X-agt2-1, 3: a long memory pushed 「保存」 out of the window, and the
/// notice that the Agent had changed it ran out of its card.
#[gpui::test]
fn a_long_memory_is_edited_with_its_buttons_in_sight(cx: &mut TestAppContext) {
    use dr_agent::memory::{self, UpdatedBy};
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一")]));
    let (lib, book) = (fixture.ws.library(), &fixture.books[0]);
    let written = memory::replace(
        lib,
        book,
        0,
        &[fixture.text[1].as_str(); 120].join("\n\n"),
        UpdatedBy::Agent,
    )
    .unwrap();
    let (views, cx) = open(cx, &fixture, driver);
    say(&views.panel, "问一", 1, cx);
    cx.simulate_resize(gpui::size(gpui::px(980.), gpui::px(700.)));
    cx.update(|window, cx| {
        views
            .panel
            .update(cx, |panel, cx| panel.toggle_memory(true, window, cx))
    });
    wait(cx, |cx| cx.debug_bounds("working-edit").is_some());
    click_on(cx, "working-edit");
    wait(cx, |cx| cx.debug_bounds("working-save").is_some());
    let card = cx.debug_bounds("agent-memory-working").unwrap();
    for button in ["working-save", "working-cancel"] {
        let at = cx.debug_bounds(button).unwrap();
        assert!(at.bottom() <= gpui::px(700.), "{button}: {at:?}");
    }

    memory::replace(lib, book, written.revision, "改过了", UpdatedBy::Agent).unwrap();
    click_on(cx, "working-save");
    wait(cx, |cx| cx.debug_bounds("working-notice").is_some());
    let notice = cx.debug_bounds("working-notice").unwrap();
    assert!(notice.left() >= card.left() && notice.right() <= card.right());
    assert!(cx.debug_bounds("working-error").is_none(), "said once");
    close(&views, &fixture, cx);
}

/// AGT-007: the older messages took the place of the ones being read.
#[gpui::test]
fn earlier_messages_come_in_above_the_ones_being_read(cx: &mut TestAppContext) {
    const TURNS: usize = 24;
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(
        (0..TURNS).map(|_| reply(&fixture.text[1])).collect(),
    ));
    let (views, cx) = open(cx, &fixture, driver);
    for sent in 1..=TURNS {
        say(&views.panel, &fixture.text[0], sent, cx);
    }
    for _ in 0..4 {
        cx.simulate_event(gpui::ScrollEvent {
            position: gpui::point(gpui::px(170.), gpui::px(300.)),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(40_000.))),
            ..Default::default()
        });
        draw(cx);
    }
    let messages: Vec<&'static str> = snapshot(&views.panel, cx)
        .unwrap()
        .messages
        .iter()
        .map(|message| leak(format!("agent-message-{}", message.id)))
        .collect();
    let first = messages
        .iter()
        .position(|id| cx.debug_bounds(id).is_some())
        .expect("a message in sight");
    assert!(first > 0);
    let was = cx.debug_bounds(messages[first]).unwrap();
    click_on(cx, "agent-load-earlier");
    draw(cx);
    let now = cx
        .debug_bounds(messages[first])
        .expect("the one being read is still in sight");
    assert!(
        (now.top() - was.top()).abs() < gpui::px(80.),
        "{was:?} {now:?}"
    );
    close(&views, &fixture, cx);
}

/// X-agt2-5: the model was no longer given the beginning of the
/// conversation, and nothing said so.
#[gpui::test]
fn what_the_model_was_not_given_is_said(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let long = "船".repeat(24_000);
    let driver = Arc::new(ScriptedDriver::new(vec![reply(&long), reply("答二")]));
    let (views, cx) = open(cx, &fixture, driver);
    views.connections.update(cx, |connections, cx| {
        let server = LocalServer {
            id: "synthetic-server".into(),
            base_url: "http://127.0.0.1:9".into(),
            label: "Synthetic".into(),
            has_key: false,
            manual: true,
            models: vec![LocalServerModel::new("example-chat", Some(32_768))],
        };
        connections.put_local(server, true, cx);
    });
    say(&views.panel, "问一", 1, cx);
    views.panel.update(cx, |panel, cx| panel.toggle_context(cx));
    draw(cx);
    assert!(cx.debug_bounds("agent-context-body").is_some());
    assert!(cx.debug_bounds("agent-context-left-out").is_none());
    say(&views.panel, "问二", 2, cx);
    draw(cx);
    assert!(cx.debug_bounds("agent-context-left-out").is_some());
    close(&views, &fixture, cx);
}

/// The book's conversations are pills in the filled panel's head, in the
/// order they were begun: a press shows one, a press on the one shown
/// renames it; a name looked at and left is not the author's.
#[gpui::test]
fn conversations_are_pills_over_the_filled_one(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一"), reply("答二")]));
    let (views, cx) = open(cx, &fixture, driver);
    fill(&views.panel, 1280., cx);
    say(&views.panel, "第一段对话", 1, cx);
    let first = snapshot(&views.panel, cx).unwrap().conversation.clone();
    // The `+` right after the last pill, as the workspace's.
    let (last, plus) = (
        cx.debug_bounds(leak(format!("agent-session-{first}")))
            .unwrap(),
        cx.debug_bounds("agent-new-chat").unwrap(),
    );
    assert!((f32::from(plus.left() - last.right()) - dr_ui::components::PILL_GAP).abs() < 1.);
    click_on(cx, "agent-new-chat");
    wait(cx, |cx| cx.debug_bounds("agent-session-new").is_some());
    say(&views.panel, "第二段对话", 1, cx);
    let second = snapshot(&views.panel, cx).unwrap().conversation.clone();
    let pill = |id: &dr_model::id::ConversationId| leak(format!("agent-session-{id}"));
    wait(cx, |cx| cx.debug_bounds(pill(&second)).is_some());
    // The row begins at the left edge of the head and ends before its
    // buttons, which stand at the right.
    let (row, head, history, pills) = (
        cx.debug_bounds("agent-conversations").unwrap(),
        cx.debug_bounds("agent-panel-head").unwrap(),
        cx.debug_bounds("agent-rewind-column").unwrap(),
        [pill(&first), pill(&second)].map(|pill| cx.debug_bounds(pill).unwrap()),
    );
    assert!(cx.debug_bounds("agent-title-row").is_none());
    assert!(pills[0].left() < history.right() && pills[0].right() < pills[1].left());
    assert!(row.bottom() <= history.top());
    let right = ["ring", "project", "working", "history"].map(|button| {
        cx.debug_bounds(match button {
            "ring" => "agent-context-ring",
            "project" => "agent-project-memory",
            "working" => "agent-working-memory",
            _ => "agent-chat-list",
        })
        .unwrap_or_else(|| panic!("{button} was not drawn"))
    });
    assert!(row.right() <= right[0].left());
    assert!((right.windows(2)).all(|two| two[0].right() <= two[1].left()));
    assert!(head.right() - right[3].right() < px(60.));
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
    let driver = Arc::new(ScriptedDriver::new((0..8).map(|_| reply("答")).collect()));
    let (views, cx) = open(cx, &fixture, driver);
    fill(&views.panel, 1000., cx);
    let mut ids = Vec::new();
    for n in 1..=7 {
        views
            .panel
            .update(cx, |panel, cx| panel.new_conversation(cx));
        draw(cx);
        say(&views.panel, &format!("第{n}段对话说一件事"), 1, cx);
        ids.push(snapshot(&views.panel, cx).unwrap().conversation.clone());
    }
    let in_view = |id: &dr_model::id::ConversationId, cx: &mut VisualTestContext| {
        let pill = cx.debug_bounds(leak(format!("agent-session-{id}")));
        let row = cx.debug_bounds("agent-session-pills-scroll").unwrap();
        let plus = cx.debug_bounds("agent-new-chat");
        (pill.zip(plus))
            .is_some_and(|(pill, plus)| pill.left() >= row.left() && pill.right() <= plus.left())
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
    // One begun from the `+`: its pill is as wide as its name in the end, and
    // the row narrower by the ring.
    click_on(cx, "agent-new-chat");
    wait(cx, |cx| cx.debug_bounds("agent-session-new").is_some());
    assert!(cx.debug_bounds("agent-context-ring").is_none());
    say(&views.panel, "第八段对话说另外一件事", 1, cx);
    let begun = snapshot(&views.panel, cx).unwrap().conversation.clone();
    wait(cx, |cx| cx.debug_bounds("agent-context-ring").is_some());
    wait(cx, |cx| in_view(&begun, cx));
    views.panel.update(cx, |panel, cx| {
        panel.select_conversation(ids[1].clone(), cx)
    });
    wait(cx, |cx| in_view(&ids[1], cx));
    fill(&views.panel, 700., cx);
    wait(cx, |cx| in_view(&ids[1], cx));
    // The `+` keeps its place at the end of the row, the pills under it.
    let (pills, plus, row) = (
        cx.debug_bounds("agent-session-pills-scroll").unwrap(),
        cx.debug_bounds("agent-new-chat").unwrap(),
        cx.debug_bounds("agent-conversations").unwrap(),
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
    let main = snapshot(&views.panel, cx).unwrap().conversation.clone();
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
    let id = snapshot(&side, cx).unwrap().conversation.clone();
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
        assert_eq!(panel.composer().read(cx).text(), "旁聊里没发的");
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
    // What was not sent in the main conversation waited there.
    views.panel.read_with(cx, |panel, cx| {
        assert_eq!(panel.composer().read(cx).text(), "主对话里没发的");
    });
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
    let main = snapshot(&views.panel, cx).unwrap().conversation.clone();
    views.panel.update_in(cx, |panel, window, cx| {
        panel.start_side(Some("旁问".into()), window, cx)
    });
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.conversation != main && s.messages.len() == 2)
    });
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
    });
    let id = snapshot(&views.panel, cx).unwrap().conversation.clone();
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

/// The `+` opens into the new conversation's pill; left with nothing typed it
/// folds back, left with something typed the pill keeps it, and the first
/// message makes it the conversation's own with a `+` after it.
#[gpui::test]
fn the_plus_opens_into_the_new_conversations_pill(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一"), reply("答二")]));
    let (views, cx) = open(cx, &fixture, driver);
    fill(&views.panel, 1280., cx);
    say(&views.panel, "第一段对话", 1, cx);
    let first = snapshot(&views.panel, cx).unwrap().conversation.clone();
    let old = leak(format!("agent-session-{first}"));
    let (new, plus) = ("agent-session-new", "agent-new-chat");
    wait(cx, |cx| cx.debug_bounds(plus).is_some());
    let at = cx.debug_bounds(plus).unwrap();
    let back = |cx: &mut VisualTestContext| {
        click_on(cx, old);
        wait(cx, |cx| {
            snapshot(&views.panel, cx).is_some_and(|s| s.conversation == first)
        });
    };

    click_on(cx, plus);
    wait(cx, |cx| {
        cx.debug_bounds(plus).is_none()
            && (cx.debug_bounds(new)).is_some_and(|pill| pill.size.width > at.size.width * 2.)
    });
    // Where the `+` was.
    assert_eq!(cx.debug_bounds(new).unwrap().left(), at.left());
    back(cx);
    wait(cx, |cx| {
        cx.debug_bounds(new).is_none() && cx.debug_bounds(plus) == Some(at)
    });

    click_on(cx, plus);
    wait(cx, |cx| cx.debug_bounds(new).is_some());
    cx.simulate_input("写到一半");
    assert_eq!(text(&views.panel, cx), "写到一半");
    back(cx);
    assert_eq!(text(&views.panel, cx), "");
    std::thread::sleep(Duration::from_millis(500));
    draw(cx);
    assert!(cx.debug_bounds(new).is_some() && cx.debug_bounds(plus).is_none());
    click_on(cx, new);
    wait(cx, |cx| text(&views.panel, cx) == "写到一半");
    say(&views.panel, "写到一半", 1, cx);
    let second = snapshot(&views.panel, cx).unwrap().conversation.clone();
    assert_ne!(second, first);
    let made = leak(format!("agent-session-{second}"));
    wait(cx, |cx| {
        let (made, plus) = (cx.debug_bounds(made), cx.debug_bounds(plus));
        cx.debug_bounds(new).is_none()
            && (made.zip(plus)).is_some_and(|(made, plus)| plus.left() > made.right())
    });
    close(&views, &fixture, cx);
}

/// What was written and not sent stays in the conversation it was written
/// in: another one opened, or a new one, is not where it would be sent.
#[gpui::test]
fn words_not_sent_stay_in_their_own_conversation(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一"), reply("答二")]));
    let (views, cx) = open(cx, &fixture, driver);
    let panel = views.panel.clone();
    let mut ids = Vec::new();
    for words in ["甲对话", "乙对话"] {
        panel.update(cx, |panel, cx| panel.new_conversation(cx));
        say(&panel, words, 1, cx);
        ids.push(snapshot(&panel, cx).unwrap().conversation.clone());
    }
    let write = |words: &str, cx: &mut VisualTestContext| {
        let field = panel.read_with(cx, |panel, _| panel.composer_links());
        field.update(cx, |field, cx| field.set_text(words, cx));
        cx.run_until_parked();
    };
    let turn = |to: &ConversationId, cx: &mut VisualTestContext| {
        panel.update(cx, |panel, cx| panel.select_conversation(to.clone(), cx));
        wait(cx, |cx| {
            snapshot(&panel, cx).is_some_and(|s| s.conversation == *to)
        });
    };

    turn(&ids[0], cx);
    write("这句只该发给甲", cx);
    turn(&ids[1], cx);
    assert_eq!(text(&panel, cx), "");
    write("这句给乙", cx);
    panel.update(cx, |panel, cx| panel.new_conversation(cx));
    assert_eq!(text(&panel, cx), "");
    write("这句开新的", cx);

    turn(&ids[0], cx);
    assert_eq!(text(&panel, cx), "这句只该发给甲");
    turn(&ids[1], cx);
    assert_eq!(text(&panel, cx), "这句给乙");
    panel.update(cx, |panel, cx| panel.new_conversation(cx));
    assert_eq!(text(&panel, cx), "这句开新的");
    // Sent where it was written, it is gone from there.
    turn(&ids[0], cx);
    write("", cx);
    turn(&ids[1], cx);
    turn(&ids[0], cx);
    assert_eq!(text(&panel, cx), "");
    close(&views, &fixture, cx);
}

/// Another conversation comes in over the one left: no frame in between is
/// without either, nor shows an empty conversation.
#[gpui::test]
fn another_conversation_is_turned_to_without_a_blank_frame(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一"), reply("答二")]));
    let (views, cx) = open(cx, &fixture, driver);
    fill(&views.panel, 1280., cx);
    let mut said = Vec::new();
    for words in ["第一段对话", "第二段对话"] {
        views
            .panel
            .update(cx, |panel, cx| panel.new_conversation(cx));
        say(&views.panel, words, 1, cx);
        let shown = snapshot(&views.panel, cx).unwrap();
        said.push((
            shown.conversation.clone(),
            leak(format!("agent-message-{}", shown.messages[0].id)),
            leak(format!("agent-rewind-turn-{}-1", shown.runs[0].session)),
        ));
    }
    wait(cx, |cx| cx.debug_bounds(said[1].1).is_some());
    for (to, from) in [(0, 1), (1, 0)] {
        let id = said[to].0.clone();
        views
            .panel
            .update(cx, |panel, cx| panel.select_conversation(id, cx));
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            });
            assert!(cx.debug_bounds("agent-empty").is_none());
            for of in [|s: &(_, _, _)| s.1, |s: &(_, _, _)| s.2] {
                let (to, from) = (of(&said[to]), of(&said[from]));
                assert!(
                    cx.debug_bounds(to).is_some() || cx.debug_bounds(from).is_some(),
                    "neither {to} nor {from} is drawn"
                );
            }
            if cx.debug_bounds(said[to].1).is_some() && cx.debug_bounds(said[from].1).is_none() {
                break;
            }
            assert!(Instant::now() < deadline, "the page is never turned");
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    close(&views, &fixture, cx);
}

/// 「撤回到这里」 takes the turns after a reply back, for the model too; the
/// first question among them is in the composer again. 「恢复」 undoes it until
/// something else is asked.
#[gpui::test]
fn a_conversation_goes_back_to_a_reply(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(
        ["答一", "答二", "答三", "另答"].map(reply).into(),
    ));
    let (views, cx) = open(cx, &fixture, driver.clone());
    fill(&views.panel, 1280., cx);
    for (turn, words) in ["问一", "问二", "问三"].into_iter().enumerate() {
        say(&views.panel, words, turn + 1, cx);
    }
    let sessions: Vec<String> = (snapshot(&views.panel, cx).unwrap().runs.iter())
        .map(|run| run.session.clone())
        .collect();
    let rewind = |at: usize| leak(format!("agent-reply-rewind-{}-1", sessions[at]));
    let node = |at: usize| leak(format!("agent-rewind-turn-{}-1", sessions[at]));
    wait(cx, |cx| cx.debug_bounds(rewind(0)).is_some());
    assert!(
        cx.debug_bounds(rewind(2)).is_none(),
        "nothing after the last"
    );
    // Its row stands at the reply's end, with what the reply took.
    let (row, usage) = (
        cx.debug_bounds(leak(format!("agent-reply-end-{}-1", sessions[2])))
            .unwrap(),
        cx.debug_bounds("agent-usage").unwrap(),
    );
    assert!(row.contains(&usage.center()));

    let back = |cx: &mut VisualTestContext| {
        click_on(cx, rewind(0));
        wait(cx, |cx| {
            snapshot(&views.panel, cx).is_some_and(|s| s.messages.len() == 2)
                && cx.debug_bounds("agent-withdrawn").is_some()
        });
        let shown = snapshot(&views.panel, cx).unwrap();
        assert_eq!(
            (shown.runs.len(), shown.withdrawn.as_ref().unwrap().turns),
            (1, 2)
        );
        assert_eq!(text(&views.panel, cx), "问二");
        wait(cx, |cx| cx.debug_bounds(node(1)).is_none());
        assert!(cx.debug_bounds(node(0)).is_some());
    };
    back(cx);
    click_on(cx, "agent-restore");
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.messages.len() == 6 && s.runs.len() == 3)
            && cx.debug_bounds("agent-withdrawn").is_none()
    });
    assert_eq!(text(&views.panel, cx), "");

    back(cx);
    say(&views.panel, "另问", 2, cx);
    let asked = serde_json::to_string(&driver.requests()[3].conversation).unwrap();
    assert!(asked.contains("答一") && asked.contains("另问"));
    assert!(!asked.contains("问二") && !asked.contains("答三"));
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.messages.len() == 4)
            && cx.debug_bounds("agent-withdrawn").is_none()
    });
    close(&views, &fixture, cx);
}

/// A turn begun by a message sent while the Agent was working is one to go
/// back from: what is left of its run is over.
#[gpui::test]
fn a_run_goes_back_to_the_middle(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let (release, blocked) = oneshot::channel();
    let mut first = vec![Step::Wait(blocked)];
    first.extend(reply("答一"));
    let driver = Arc::new(ScriptedDriver::new(vec![
        first,
        reply("答二"),
        reply("答三"),
    ]));
    let (views, cx) = open(cx, &fixture, driver.clone());
    fill(&views.panel, 1280., cx);
    send(&views.panel, "问一", cx);
    wait(cx, |cx| {
        driver.requests().len() == 1
            && text(&views.panel, cx).is_empty()
            && (views.panel).read_with(cx, |panel, _| panel.active().is_some())
    });
    send(&views.panel, "追问", cx);
    wait(cx, |cx| text(&views.panel, cx).is_empty());
    release.send(()).unwrap();
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| {
            s.messages.len() == 4 && s.runs.iter().all(|r| r.state == State::Completed)
        })
    });
    let shown = snapshot(&views.panel, cx).unwrap();
    assert_eq!((shown.runs.len(), shown.runs[0].turn), (1, 2));
    let rewind = leak(format!("agent-reply-rewind-{}-1", shown.runs[0].session));
    wait(cx, |cx| cx.debug_bounds(rewind).is_some());
    click_on(cx, rewind);
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.messages.len() == 2)
    });
    let shown = snapshot(&views.panel, cx).unwrap();
    assert_eq!((shown.runs.len(), shown.runs[0].turn), (1, 1));
    composer(&views.panel, "", cx);
    say(&views.panel, "另问", 2, cx);
    let asked = serde_json::to_string(&driver.requests()[2].conversation).unwrap();
    assert!(asked.contains("答一") && !asked.contains("追问") && !asked.contains("答二"));
    close(&views, &fixture, cx);
}

/// What the model must be sent does not fit its context: nothing is sent, the
/// conversation says so and leads to the settings. With the model's real
/// context written there, going on goes on.
#[gpui::test]
fn a_context_too_small_says_so_and_goes_on_once_it_is_set(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一")]));
    let (views, cx) = open(cx, &fixture, driver.clone());
    views.connections.update(cx, |connections, cx| {
        let server = LocalServer {
            id: "synthetic-server".into(),
            base_url: "http://127.0.0.1:9".into(),
            label: "Synthetic".into(),
            has_key: false,
            manual: true,
            models: vec![LocalServerModel::new("example-chat", Some(8_192))],
        };
        connections.put_local(server, true, cx);
    });
    send(&views.panel, "问一", cx);
    wait(cx, |cx| {
        snapshot(&views.panel, cx)
            .is_some_and(|s| s.runs.iter().any(|r| r.state == State::Checkpointed))
            && cx.debug_bounds("agent-context-settings").is_some()
    });
    assert!(driver.requests().is_empty());
    assert!(snapshot(&views.panel, cx).unwrap().runs[0].over_context);

    views.connections.update(cx, |connections, cx| {
        connections.set_local_context("synthetic-server", "example-chat", Some(131_072), cx)
    });
    click_on(cx, "agent-resume");
    wait(cx, |cx| {
        snapshot(&views.panel, cx)
            .is_some_and(|s| s.runs.last().is_some_and(|r| r.state == State::Completed))
    });
    draw(cx);
    assert_eq!(driver.requests().len(), 1);
    assert!(cx.debug_bounds("agent-context-settings").is_none());
    close(&views, &fixture, cx);
}

/// 「在旁聊里问」 at an earlier reply is asked with the conversation up to it,
/// and hangs under that turn.
#[gpui::test]
fn a_side_chat_begins_at_the_reply_it_was_asked_at(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(
        ["答一", "答二", "旁答"].map(reply).into(),
    ));
    let (views, cx) = open(cx, &fixture, driver.clone());
    fill(&views.panel, 1280., cx);
    say(&views.panel, "问一", 1, cx);
    say(&views.panel, "问二", 2, cx);
    let session = snapshot(&views.panel, cx).unwrap().runs[0].session.clone();
    let ask = leak(format!("agent-reply-side-{session}-1"));
    wait(cx, |cx| cx.debug_bounds(ask).is_some());
    click_on(cx, ask);
    let side = wait_side(&views.panel, cx);
    wait(cx, |cx| side.read_with(cx, |side, _| side.is_settled()));
    say(&side, "旁问", 1, cx);
    let asked = serde_json::to_string(&driver.requests()[2].conversation).unwrap();
    assert!(asked.contains("答一") && !asked.contains("问二") && !asked.contains("答二"));
    let kept = snapshot(&side, cx).unwrap().conversation.clone();
    let row = leak(format!("agent-rewind-side-{kept}"));
    wait(cx, |cx| cx.debug_bounds(row).is_some());
    let (row, first) = (
        cx.debug_bounds(row).unwrap(),
        cx.debug_bounds(leak(format!("agent-rewind-turn-{session}-1")))
            .unwrap(),
    );
    assert!(first.contains(&row.center()), "under the turn it is about");
    drop(side);
    close(&views, &fixture, cx);
}

/// What the author said stands at the right, as wide as its words: at most
/// half of the filled panel's transcript, most of the narrow one.
#[gpui::test]
fn a_message_is_as_wide_as_its_words(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一"), reply("答二")]));
    let (views, cx) = open(cx, &fixture, driver);
    say(&views.panel, "短的", 1, cx);
    say(&views.panel, &"很长的一句话".repeat(30), 2, cx);
    let said: Vec<_> = (snapshot(&views.panel, cx).unwrap().messages.iter())
        .step_by(2)
        .map(|m| {
            ["agent-message-bubble-", "agent-message-"].map(|of| leak(format!("{of}{}", m.id)))
        })
        .collect();
    let measure = |cx: &mut VisualTestContext| {
        draw(cx);
        [0, 1].map(|at| {
            let [bubble, row] = said[at].map(|name| cx.debug_bounds(name).unwrap());
            assert!((bubble.right() - row.right()).abs() < px(1.));
            bubble.size.width / row.size.width
        })
    };
    cx.simulate_resize(gpui::size(px(360.), px(800.)));
    let [short, long] = measure(cx);
    assert!(
        short < 0.4 && (0.8..=0.91).contains(&long),
        "{short} {long}"
    );
    fill(&views.panel, 1280., cx);
    let [short, long] = measure(cx);
    assert!(
        short < 0.2 && (0.45..=0.51).contains(&long),
        "{short} {long}"
    );
    close(&views, &fixture, cx);
}

/// A model that ends its turn with nothing leaves a line that says so.
#[gpui::test]
fn a_turn_without_an_answer_says_so(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![
        vec![Step::Event(DriverEvent::Finish(FinishReason::Complete))],
        reply("答二"),
    ]));
    let (views, cx) = open(cx, &fixture, driver);
    say(&views.panel, "问一", 1, cx);
    wait(cx, |cx| cx.debug_bounds("agent-no-reply").is_some());
    views
        .panel
        .update(cx, |panel, cx| panel.new_conversation(cx));
    say(&views.panel, "问二", 1, cx);
    wait(cx, |cx| cx.debug_bounds("agent-no-reply").is_none());
    close(&views, &fixture, cx);
}

// ----- a phone's panel (docs/rust-rewrite/phone.md) -----------------------

const PHONE: (f32, f32) = (393., 760.);

/// The panel beside the paper of a phone.
fn open_on_a_phone<'a>(
    cx: &'a mut TestAppContext,
    fixture: &Fixture,
    driver: Arc<ScriptedDriver>,
) -> (Views, &'a mut VisualTestContext) {
    cx.update(|cx| {
        dr_ui::touch::set_phone(true, cx);
        dr_ui::theme::set_reduce_motion(Some(true), cx);
    });
    let (views, cx) = open(cx, fixture, driver);
    assert!(cx.update(|_, cx| dr_ui::touch::is_phone(cx)));
    cx.simulate_resize(gpui::size(px(341.), px(PHONE.1)));
    draw(cx);
    (views, cx)
}

fn finger(cx: &mut VisualTestContext, phase: gpui::TouchPhase, at: gpui::Point<gpui::Pixels>) {
    let touch = gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase,
        position: at,
        ..Default::default()
    };
    cx.update(|window, cx| window.dispatch_event(gpui::PlatformInput::Touch(touch), cx));
    draw(cx);
}

fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
        .center();
    finger(cx, gpui::TouchPhase::Started, at);
    finger(cx, gpui::TouchPhase::Ended, at);
}

fn hold(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    finger(cx, gpui::TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(700));
    draw(cx);
    finger(cx, gpui::TouchPhase::Ended, at);
}

/// The conversations stand over the one shown beside the paper and filled
/// alike, and what a desktop has beside it is in the ring's card: every row
/// opens its page, and every page goes back to the rows.
#[gpui::test]
fn on_a_phone_the_rings_card_has_what_stands_beside_the_conversation(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let (id, title) = an_entry(&fixture);
    let answer = format!("[{title}](drifting:entry/{id})");
    let driver = Arc::new(ScriptedDriver::new(vec![reply(&answer), reply("旁答")]));
    let (views, cx) = open_on_a_phone(cx, &fixture, driver);
    say(&views.panel, &fixture.text[0], 1, cx);
    let main = snapshot(&views.panel, cx).unwrap().conversation.clone();
    let window = |cx: &mut VisualTestContext| {
        cx.update(|window, _| gpui::Bounds::new(Default::default(), window.viewport_size()))
    };
    for filled in [false, true] {
        let width = if filled { PHONE.0 } else { 341. };
        cx.simulate_resize(gpui::size(px(width), px(PHONE.1)));
        views.panel.update(cx, |panel, cx| {
            panel.set_fill_width(filled.then_some(width), cx)
        });
        draw(cx);
        assert!(cx.debug_bounds("agent-conversations").is_some());
        for gone in ["agent-aside", "agent-title-row", "agent-composer-config"] {
            assert!(cx.debug_bounds(gone).is_none(), "{gone} on a phone");
        }
        let ring = cx.debug_bounds("agent-context-ring").unwrap();
        // Its mark ends on the line of what is under it (the head the shell
        // gives it keeps 14 at each side).
        assert!(ring.size.width >= px(44.) && ring.right() <= px(width + 14.));

        tap(cx, "agent-context-ring");
        for name in [
            "context",
            "references",
            "side",
            // 「项目记忆」 is a page over the window (`home_cards.rs`).
            "working",
        ] {
            let row = leak(format!("agent-card-{name}"));
            assert!(cx.debug_bounds(row).unwrap().size.height >= px(44.));
            tap(cx, row);
            let page = leak(format!("agent-card-{name}-page"));
            wait(cx, |cx| cx.debug_bounds(page).is_some());
            let card = cx.debug_bounds("agent-card-card").unwrap();
            let window = window(cx);
            assert!(
                card.left() >= window.left()
                    && card.right() <= window.right()
                    && card.top() >= window.top()
                    && card.bottom() <= window.bottom(),
                "{name}: {card:?}"
            );
            tap(cx, "agent-card-back");
            assert!(cx.debug_bounds(page).is_none(), "{name} goes back");
            assert!(cx.debug_bounds(row).is_some());
        }
        // A press off the card puts it away.
        let off = gpui::point(px(20.), px(60.));
        finger(cx, gpui::TouchPhase::Started, off);
        finger(cx, gpui::TouchPhase::Ended, off);
        assert!(cx.debug_bounds("agent-card-card").is_none());
    }

    // A question on the side is begun there, and found there again.
    tap(cx, "agent-context-ring");
    tap(cx, "agent-card-side");
    tap(cx, "agent-card-new-side");
    assert!(cx.debug_bounds("agent-card-card").is_none());
    assert!(cx.debug_bounds("agent-back-to-main").is_some());
    send(&views.panel, "旁问", cx);
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(&views.panel, cx)
                .is_some_and(|s| s.conversation != main && s.messages.len() == 2)
    });
    let side = snapshot(&views.panel, cx).unwrap().conversation.clone();
    tap(cx, "agent-back-to-main");
    wait(cx, |cx| {
        views.panel.read_with(cx, |panel, _| panel.is_settled())
            && snapshot(&views.panel, cx).is_some_and(|s| s.conversation == main)
    });
    tap(cx, "agent-context-ring");
    tap(cx, "agent-card-side");
    tap(cx, leak(format!("agent-card-side-{side}")));
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.conversation == side)
    });
    assert!(cx.debug_bounds("agent-card-card").is_none());
    // The head keeps its room for the pills: a conversation of its own is
    // made of it in the card.
    assert!(cx.debug_bounds("agent-promote").is_none());
    tap(cx, "agent-context-ring");
    tap(cx, "agent-card-promote");
    wait(cx, |cx| cx.debug_bounds("agent-back-to-main").is_none());
    assert_eq!(snapshot(&views.panel, cx).unwrap().conversation, side);
    close(&views, &fixture, cx);
}

/// 「历史」 and the model are a press away beside the ring, not in its card;
/// each opens its page, which has nothing to go back to.
#[gpui::test]
fn on_a_phone_history_and_the_model_stand_beside_the_ring(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一")]));
    let (views, cx) = open_on_a_phone(cx, &fixture, driver);
    say(&views.panel, "问一", 1, cx);
    let ring = cx.debug_bounds("agent-context-ring").unwrap();
    let marks = ["agent-head-history", "agent-head-model"];
    let [history, model] = marks.map(|name| cx.debug_bounds(name).unwrap());
    assert!(history.right() <= model.left() && model.right() <= ring.left());
    assert!(history.size.width >= px(44.) && model.size.width >= px(44.));
    for (mark, page) in marks.into_iter().zip(["history", "model"]) {
        tap(cx, mark);
        let page = leak(format!("agent-card-{page}-page"));
        wait(cx, |cx| cx.debug_bounds(page).is_some());
        assert!(cx.debug_bounds("agent-card-back").is_none());
        let off = gpui::point(px(20.), px(60.));
        finger(cx, gpui::TouchPhase::Started, off);
        finger(cx, gpui::TouchPhase::Ended, off);
        assert!(cx.debug_bounds(page).is_none());
    }
    tap(cx, "agent-context-ring");
    for gone in ["agent-card-history", "agent-card-model"] {
        assert!(cx.debug_bounds(gone).is_none(), "{gone} is in the head");
    }
    close(&views, &fixture, cx);
}

/// The `+` has nothing to read before it turns to the new conversation: that
/// one is there with the next frame, and the one left goes out under it.
#[gpui::test]
fn a_new_conversation_is_shown_at_once(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一")]));
    let (views, cx) = open_on_a_phone(cx, &fixture, driver);
    say(&views.panel, "问一", 1, cx);
    let said = leak(format!(
        "agent-message-{}",
        snapshot(&views.panel, cx).unwrap().messages[0].id
    ));
    assert!(cx.debug_bounds(said).is_some());
    // One frame, before anything is read in the background.
    cx.update(|window, cx| {
        views
            .panel
            .update(cx, |panel, cx| panel.new_conversation(cx));
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("agent-empty").is_some());
    wait(cx, |cx| cx.debug_bounds(said).is_none());
    close(&views, &fixture, cx);
}

/// A name is written at the panel's head: what stands on the keyboard for
/// the composer stays at the foot for it.
#[gpui::test]
fn on_a_phone_a_rename_leaves_the_composer_where_it_is(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一")]));
    let (views, cx) = open_on_a_phone(cx, &fixture, driver);
    say(&views.panel, "问一", 1, cx);
    let id = snapshot(&views.panel, cx).unwrap().conversation.clone();
    let at_head = |cx: &mut VisualTestContext| cx.update(|_, cx| dr_ui::touch::writes_at_head(cx));
    // Only a window in front says where the focus went.
    cx.update(|window, _| window.activate_window());
    draw(cx);
    tap(cx, leak(format!("agent-session-{id}")));
    assert!(at_head(cx));
    // The caret goes on to the composer while the keyboard is up.
    tap(cx, "agent-composer-area");
    assert!(!at_head(cx));
    close(&views, &fixture, cx);
}

/// No pointer comes near a reply's end: a finger held on the turn opens a
/// card with the ways on from it.
#[gpui::test]
fn on_a_phone_a_held_message_opens_the_ways_on_from_it(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(["答一", "答二"].map(reply).into()));
    let (views, cx) = open_on_a_phone(cx, &fixture, driver);
    say(&views.panel, "问一", 1, cx);
    say(&views.panel, "问二", 2, cx);
    let shown = snapshot(&views.panel, cx).unwrap();
    let end = leak(format!("agent-reply-end-{}-1", shown.runs[0].session));
    assert!(cx.debug_bounds(end).is_none(), "no row under a pointer");
    let words = |i: usize| leak(format!("agent-message-{}", shown.messages[i].id));

    let last = cx.debug_bounds(words(2)).unwrap();
    hold(cx, last.center());
    assert!(cx.debug_bounds("agent-held-branch").is_some());
    assert!(cx.debug_bounds("agent-held-side").is_some());
    assert!(
        cx.debug_bounds("agent-held-rewind").is_none(),
        "nothing after the last"
    );
    let off = gpui::point(px(20.), px(60.));
    finger(cx, gpui::TouchPhase::Started, off);
    finger(cx, gpui::TouchPhase::Ended, off);
    assert!(cx.debug_bounds("agent-held-card").is_none());

    let first = cx.debug_bounds(words(0)).unwrap();
    hold(cx, first.center());
    tap(cx, "agent-held-rewind");
    assert!(cx.debug_bounds("agent-held-card").is_none());
    wait(cx, |cx| {
        snapshot(&views.panel, cx).is_some_and(|s| s.messages.len() == 2)
    });
    assert_eq!(text(&views.panel, cx), "问二");
    close(&views, &fixture, cx);
}

/// The field and its buttons are one row, over the keyboard when it is up;
/// so is the `/` list, whole in the window.
#[gpui::test]
fn on_a_phone_the_composer_stands_over_the_keyboard(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一")]));
    let (views, cx) = open_on_a_phone(cx, &fixture, driver);
    say(&views.panel, "问一", 1, cx);
    for keyboard in [0., 336.] {
        cx.update(|_, cx| cx.set_global(Keyboard(keyboard)));
        draw(cx);
        let foot = px(PHONE.1 - keyboard);
        let once = cx.debug_bounds("agent-composer-field").unwrap();
        draw(cx);
        // It comes to the keyboard in one step: the panel does not lift it
        // over what the shell has kept clear already (until 2026-12-27 it
        // stood twice as high for a frame).
        assert_eq!(cx.debug_bounds("agent-composer-field"), Some(once));
        let field = cx.debug_bounds("agent-composer-field").unwrap();
        let send = cx.debug_bounds("agent-send").unwrap();
        assert!(field.bottom() <= foot && send.bottom() <= foot);
        assert!(send.left() >= field.right() && send.size.width >= px(40.));
        assert!((send.bottom() - field.bottom()).abs() <= px(4.));

        let input = views.panel.read_with(cx, |panel, _| panel.composer());
        cx.update(|window, cx| input.focus_handle(cx).focus(window, cx));
        cx.simulate_input("/");
        wait(cx, |cx| cx.debug_bounds("agent-composer-at-0").is_some());
        let row = cx.debug_bounds("agent-composer-at-0").unwrap();
        let field = cx.debug_bounds("agent-composer-field").unwrap();
        assert!(row.top() >= px(0.) && row.bottom() <= field.top());
        assert!(row.left() >= px(0.) && row.right() <= px(341.));

        // One row while it is short; a long one scrolls in it, the caret
        // in sight.
        composer(&views.panel, "问", cx);
        draw(cx);
        let one = cx.debug_bounds("agent-composer-field").unwrap();
        assert!(one.size.height >= px(40.) && one.size.height <= px(48.));
        composer(&views.panel, &"问一句\n".repeat(20), cx);
        cx.simulate_keystrokes("end");
        cx.simulate_input("完");
        draw(cx);
        draw(cx);
        let long = cx.debug_bounds("agent-composer-field").unwrap();
        assert!(long.size.height > one.size.height * 2. && long.size.height <= px(140.));
        assert!(long.bottom() <= foot);
        let caret = input.read_with(cx, |field, _| {
            field.offset_bounds(field.composer().cursor()).unwrap()
        });
        assert!(caret.top() >= long.top() && caret.bottom() <= long.bottom());
        composer(&views.panel, "", cx);
        draw(cx);
    }
    close(&views, &fixture, cx);
}

/// AGT-038: a press on 「删除对话」 asks first, and signed in it says that the
/// other devices and the cloud lose it too.
#[gpui::test]
fn deleting_a_conversation_asks_first(cx: &mut TestAppContext) {
    use dr_i18n::keys::conversation_delete as k;
    use dr_shell::account::{self, AccountViewInfo};
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一")]));
    let (views, cx) = open(cx, &fixture, driver);
    say(&views.panel, "问一", 1, cx);
    let id = snapshot(&views.panel, cx).unwrap().conversation.clone();
    views
        .panel
        .update(cx, |panel, cx| panel.show_history(true, cx));
    let row = leak(format!("agent-history-new-{id}"));
    let delete = leak(format!("agent-history-delete-{id}"));
    wait(cx, |cx| cx.debug_bounds(delete).is_some());
    // The question is the workspace's, which is a window of its own here.
    let page = &mut VisualTestContext::from_window(*views.shell_window, cx);
    let asked = |page: &mut VisualTestContext| {
        draw(page);
        page.debug_bounds("agent-delete-about").is_some()
    };

    click_on(cx, delete);
    assert!(asked(page));
    page.simulate_keystrokes("escape");
    assert!(!asked(page));
    click_on(cx, delete);
    assert!(asked(page));
    click_on(page, "agent-delete-cancel");
    assert!(!asked(page));
    draw(cx);
    assert!(cx.debug_bounds(row).is_some(), "nothing was deleted");

    let said = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| dr_view_agent::delete_dialog::about(cx).to_string())
    };
    let words = |cx: &mut VisualTestContext, key| {
        cx.update(|_, cx| dr_shell::strings::t(cx, key).to_string())
    };
    assert_eq!(said(cx), words(cx, k::HERE));
    cx.update(|_, cx| {
        account::set_hook(cx, |_| AccountViewInfo {
            signed_in: true,
            ..Default::default()
        })
    });
    assert_eq!(said(cx), words(cx, k::ELSEWHERE));
    click_on(cx, delete);
    assert!(asked(page));
    click_on(page, "agent-delete-yes");
    wait(cx, |cx| cx.debug_bounds(row).is_none());
    assert!(!asked(page));
    close(&views, &fixture, cx);
}

/// X-w1-5: words sent from under 「历史」 went to the conversation it was
/// opened over, and the list stayed in front, as if nothing had happened.
#[gpui::test]
fn words_sent_from_the_history_are_shown_in_their_conversation(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![reply("答一"), reply("答二")]));
    let (views, cx) = open(cx, &fixture, driver);
    say(&views.panel, "问一", 1, cx);
    let id = snapshot(&views.panel, cx).unwrap().conversation.clone();
    let shown =
        |cx: &VisualTestContext| views.panel.read_with(cx, |panel, _| panel.history_shown());
    views
        .panel
        .update(cx, |panel, cx| panel.show_history(true, cx));
    // Nothing to send leaves it where it is.
    send(&views.panel, " ", cx);
    assert!(shown(cx));
    say(&views.panel, "在历史页里再说一句", 2, cx);
    assert!(!shown(cx));
    let snapshot = snapshot(&views.panel, cx).unwrap();
    assert_eq!(snapshot.conversation, id);
    // The list turns away.
    wait(cx, |cx| cx.debug_bounds("agent-history-search").is_none());
    close(&views, &fixture, cx);
}

/// Y-r2c-11: the panel went on writing to a conversation the settings had
/// cleared, or deleted since the App was last here, and could not.
#[gpui::test]
fn a_conversation_deleted_elsewhere_is_put_down(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let driver = Arc::new(ScriptedDriver::new(vec![
        reply("答一"),
        reply("答二"),
        reply("答三"),
    ]));
    let (views, cx) = open(cx, &fixture, driver);
    let controller = views
        .hub
        .read_with(cx, |hub, _| hub.controller.clone().unwrap());
    let empty = |cx: &mut VisualTestContext| {
        wait(cx, |cx| {
            views.panel.read_with(cx, |panel, _| {
                panel.is_settled() && panel.snapshot().is_none()
            })
        });
    };
    say(&views.panel, "问一", 1, cx);
    let first = snapshot(&views.panel, cx).unwrap().conversation.clone();

    controller.clear_history(&fixture.books[0]).unwrap();
    empty(cx);
    say(&views.panel, "问二", 1, cx);
    let second = snapshot(&views.panel, cx).unwrap().conversation.clone();
    assert_ne!(first, second);

    let turn_to = |book: usize, cx: &mut VisualTestContext| {
        views
            .shell_window
            .update(cx, |ws, window, cx| {
                ws.open_book(fixture.books[book].as_str(), window, cx)
            })
            .unwrap();
        wait(cx, |cx| {
            views.shell.read_with(cx, |ws, _| {
                ws.book_id == fixture.books[book].as_str() && !ws.book.is_empty()
            })
        });
    };
    turn_to(1, cx);
    empty(cx);
    controller
        .delete_conversation(&fixture.books[0], &second)
        .unwrap();
    turn_to(0, cx);
    empty(cx);
    say(&views.panel, "问三", 1, cx);
    assert_ne!(snapshot(&views.panel, cx).unwrap().conversation, second);
    close(&views, &fixture, cx);
}
