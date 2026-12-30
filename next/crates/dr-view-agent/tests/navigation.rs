//! First-turn metadata receipts must reveal the changed object, not the book
//! document which stores it. All text comes from the shared tiny seed.

use std::{
    sync::Arc,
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
use dr_editor::decor::ReviewFocus;
use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace as ShellWorkspace,
    nav::{Open, Target},
};
use dr_testkit::seed::{self, Preset};
use dr_view_agent::{connection::PROVIDERS, onboarding, panel::AgentPanel, tools::CompanionTools};
use dr_workspace::{Actor, Workspace};
use futures::executor::block_on;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

struct Fixture {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: String,
    chapter: String,
    element: String,
    words: String,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::open_dir(dir.path(), "m31-navigation-test").unwrap();
        let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
        let book = seeded.books[0].book_id().to_string();
        let words = seeded.books[0]
            .groups()
            .values()
            .flatten()
            .find(|text| text.chars().count() >= 16)
            .unwrap()
            .chars()
            .take(16)
            .collect();
        seeded.write_to(ws.library()).unwrap();
        let chapter = json!({"output":dr_testkit::seed::acceptance::entries_by_template(&ws,&book,"tpl-chapter")})["output"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let element = json!({"output":dr_testkit::seed::acceptance::entries_by_template(&ws,&book,"tpl-character")})["output"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        Self {
            _dir: dir,
            ws,
            book,
            chapter,
            element,
            words,
        }
    }
}

fn tool(id: &str, name: &str, arguments: Value) -> Vec<Step> {
    vec![
        Step::Event(DriverEvent::ToolCall(ToolCall {
            id: id.into(),
            name: "call_tool".into(),
            arguments: json!({"name":name,"arguments":arguments}),
        })),
        Step::Event(DriverEvent::Finish(FinishReason::Tools)),
    ]
}

fn draw(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(20));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
        // The Agent and shell are separate real windows in this fixture.
        // Inspection acknowledgement belongs to the destination's drawn
        // card, so keep its frames advancing as the application would.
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
}

fn wait(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        draw(cx);
        if done(cx) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "metadata navigation did not settle"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    fixture: &Fixture,
    rounds: Vec<Vec<Step>>,
) -> (
    Entity<ShellWorkspace>,
    Entity<AgentPanel>,
    &'a mut VisualTestContext,
) {
    open_with(cx, fixture, rounds, CompanionTools::default())
}

fn open_with<'a>(
    cx: &'a mut TestAppContext,
    fixture: &Fixture,
    mut rounds: Vec<Vec<Step>>,
    tools: CompanionTools,
) -> (
    Entity<ShellWorkspace>,
    Entity<AgentPanel>,
    &'a mut VisualTestContext,
) {
    cx.executor().allow_parking();
    rounds.push(vec![
        Step::Event(DriverEvent::TextDelta {
            index: 0,
            text: fixture.words.clone(),
        }),
        Step::Event(DriverEvent::Finish(FinishReason::Complete)),
    ]);
    let (hub, connections) = cx.update(|cx| {
        let mut settings = SettingsFile::in_memory();
        settings.set_last_book(&fixture.book);
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "m31-navigation-test",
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
        let local = "http://127.0.0.1:9";
        let provider = ProviderDriver::with_endpoints(
            HttpClient::new().unwrap(),
            dr_agent_providers::consent::Consents::everyone(),
            Credentials::candidate(dr_agent::Provider::Deepseek, "synthetic-navigation-key")
                .unwrap(),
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
        );
        dr_view_agent::init_with(
            provider,
            Arc::new(ScriptedDriver::new(rounds)),
            Arc::new(tools),
            cx,
        );
        let views = cx.global::<dr_view_agent::AgentViews>();
        let (hub, connections) = (views.hub.clone(), views.connections.clone());
        for provider in PROVIDERS {
            connections.update(cx, |connections, _| {
                connections.set_catalog_endpoint(provider, format!("{local}/models"))
            });
        }
        onboarding::note(cx, onboarding::Event::Reset);
        (hub, connections)
    });
    let shell = cx.add_window(ShellWorkspace::new).root(cx).unwrap();
    let weak = shell.downgrade();
    let (view_hub, view_connections) = (hub.clone(), connections.clone());
    let (panel, cx) = cx.add_window_view(move |window, cx| {
        AgentPanel::new(weak, view_hub, view_connections, window, cx)
    });
    cx.simulate_resize(size(px(1000.), px(1400.)));
    wait(cx, |cx| {
        shell.read_with(cx, |shell, _| {
            shell.book_id == fixture.book && !shell.book.is_empty()
        }) && connections.read_with(cx, |connections, _| connections.usable() == Some(true))
            && hub.read_with(cx, |hub, _| hub.controller.is_some())
            && panel.read_with(cx, |panel, _| panel.is_settled())
    });
    shell.update(cx, |shell, cx| {
        shell.open(
            Target::Entry {
                id: fixture.chapter.parse().unwrap(),
                module: Some("mod-prose".parse().unwrap()),
            },
            Open::KEEP,
            cx,
        )
    });
    let composer = panel.read_with(cx, |panel, _| panel.composer());
    composer.update(cx, |field, cx| field.set_text(&fixture.words, cx));
    panel.update(cx, |panel, cx| panel.send(cx));
    wait(cx, |cx| {
        panel.read_with(cx, |panel, _| {
            panel.snapshot().is_some_and(|snapshot| {
                snapshot
                    .runs
                    .first()
                    .is_some_and(|run| run.state == State::Completed)
            })
        })
    });
    assert_eq!(
        cx.update(|_, cx| onboarding::step(cx)),
        onboarding::Step::Change
    );
    (shell, panel, cx)
}

fn changed(panel: &Entity<AgentPanel>, key: &str, cx: &mut VisualTestContext) -> String {
    let session = panel.read_with(cx, |panel, _| {
        let run = &panel.snapshot().unwrap().runs[0];
        assert!(!run.changes.is_empty());
        assert!(
            run.changes
                .iter()
                .all(|change| change.receipt.document.starts_with("book:")),
            "this must remain a metadata-only regression"
        );
        run.session.clone()
    });
    let id = format!("agent-change-{session}-1-{key}");
    assert!(
        cx.debug_bounds(Box::leak(
            format!("agent-history-{session}-1-{key}").into_boxed_str()
        ))
        .is_none(),
        "metadata has no prose-history button"
    );
    id
}

fn click(id: &str, cx: &mut VisualTestContext) {
    draw(cx);
    let bounds = cx
        .debug_bounds(Box::leak(id.to_owned().into_boxed_str()))
        .expect("changed object button");
    cx.simulate_click(bounds.center(), Modifiers::none());
}

fn close(fixture: &Fixture, cx: &mut VisualTestContext) {
    let hub = cx.update(|_, cx| cx.global::<dr_view_agent::AgentViews>().hub.clone());
    block_on(hub.update(cx, |hub, cx| hub.prepare_close(cx))).unwrap();
    fixture.ws.close();
}

fn comment_rounds(book: &str, chapter: &str, words: &str) -> Vec<Vec<Step>> {
    vec![
        tool(
            "module",
            "module.read",
            json!({"book":book,"entry":chapter,"module":"mod-prose"}),
        ),
        tool("comments", "comment.list", json!({"book":book,"all":true})),
        tool(
            "write",
            "comment.create",
            json!({"book":book,"target":{"kind":"entry","id":chapter},"module":"mod-prose","body":words}),
        ),
    ]
}

fn comment_change(panel: &Entity<AgentPanel>, cx: &mut VisualTestContext) -> (String, String) {
    let comment = panel.read_with(cx, |panel, _| {
        panel.snapshot().unwrap().runs[0]
            .tools
            .iter()
            .find_map(|tool| {
                tool.result.as_ref()?.output["effects"]
                    .as_array()?
                    .iter()
                    .find(|effect| effect["kind"] == "comment")?["id"]
                    .as_str()
                    .map(str::to_owned)
            })
            .unwrap()
    });
    let id = changed(panel, &format!("comment:{comment}"), cx);
    (comment, id)
}

fn begin_comment_without_paint(panel: &Entity<AgentPanel>, cx: &mut VisualTestContext) -> String {
    let (comment, id) = comment_change(panel, cx);
    // GPUI draws what changed after every update, and the comment's card is
    // in sight once the sidebar has slid open: the slide is held at its
    // start, so this request cannot have a display acknowledgement.
    dr_ui::anim::freeze(Some(dr_ui::anim::now()));
    click(&id, cx);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if cx.update(|_, cx| {
            ReviewFocus::get(cx)
                .jump
                .is_some_and(|jump| jump.comment == comment)
        }) {
            break;
        }
        assert!(Instant::now() < deadline, "comment reveal did not begin");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!panel.read_with(cx, |panel, _| panel.is_settled()));
    assert_eq!(
        cx.update(|_, cx| onboarding::step(cx)),
        onboarding::Step::Change
    );
    dr_ui::anim::freeze(None);
    id
}

fn cancelled_navigation_settles(panel: &Entity<AgentPanel>, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        draw(cx);
        if panel.read_with(cx, |panel, _| panel.is_settled()) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "hidden or stale navigation kept waiting"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        cx.update(|_, cx| onboarding::step(cx)),
        onboarding::Step::Change
    );
}

#[gpui::test]
fn switching_books_cancels_unpainted_navigation_without_canceling_the_new_books_request(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new();
    let second = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED + 1).unwrap();
    let book = second.books[0].book_id().to_string();
    second.write_to(fixture.ws.library()).unwrap();
    let chapter = dr_testkit::seed::acceptance::entries_by_template(
        &fixture.ws,
        &book,
        "tpl-chapter",
    )[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut rounds = comment_rounds(&fixture.book, &fixture.chapter, &fixture.words);
    rounds.push(vec![Step::Event(DriverEvent::Finish(
        FinishReason::Complete,
    ))]);
    rounds.extend(comment_rounds(&book, &chapter, &fixture.words));
    let (shell, panel, cx) = open(cx, &fixture, rounds);
    begin_comment_without_paint(&panel, cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.open_book(&book, window, cx);
        shell
            .right
            .panes
            .reveal(dr_shell::workspace::RightTab::Companion);
        cx.notify();
    });
    cancelled_navigation_settles(&panel, cx);
    assert_eq!(shell.read_with(cx, |shell, _| shell.book_id.clone()), book);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.right.panes.focused_tab()),
        dr_shell::workspace::RightTab::Companion
    );
    assert!(shell.read_with(cx, |shell, _| shell.nav.current().is_none()));
    let composer = panel.read_with(cx, |panel, _| panel.composer());
    composer.update(cx, |field, cx| field.set_text(&fixture.words, cx));
    panel.update(cx, |panel, cx| panel.send(cx));
    wait(cx, |cx| {
        panel.read_with(cx, |panel, _| {
            panel.snapshot().is_some_and(|snapshot| {
                snapshot
                    .runs
                    .first()
                    .is_some_and(|run| run.state == State::Completed)
            })
        })
    });
    let (comment, id) = comment_change(&panel, cx);
    click(&id, cx);
    wait(cx, |cx| {
        cx.update(|_, cx| onboarding::step(cx)) == onboarding::Step::Done
    });
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.nav.current().cloned()),
        Some(Target::Entry {
            id: chapter.parse().unwrap(),
            module: Some("mod-prose".parse().unwrap())
        })
    );
    assert_eq!(
        cx.update(|_, cx| ReviewFocus::get(cx).jump.unwrap().comment),
        comment
    );
    close(&fixture, cx);
}

fn hides_review_before_paint(cx: &mut TestAppContext, close_sidebar: bool) {
    let fixture = Fixture::new();
    let rounds = comment_rounds(&fixture.book, &fixture.chapter, &fixture.words);
    let (shell, panel, cx) = open(cx, &fixture, rounds);
    let id = begin_comment_without_paint(&panel, cx);
    shell.update_in(cx, |shell, window, cx| {
        if close_sidebar {
            shell.toggle_right(window, cx);
        } else {
            shell
                .right
                .panes
                .reveal(dr_shell::workspace::RightTab::Companion);
            cx.notify();
        }
    });
    cancelled_navigation_settles(&panel, cx);
    // A later deliberate inspection is a fresh request, and an old task
    // finishing late must not remove it or consume its acknowledgement.
    click(&id, cx);
    wait(cx, |cx| {
        cx.update(|_, cx| onboarding::step(cx)) == onboarding::Step::Done
    });
    close(&fixture, cx);
}

#[gpui::test]
fn closing_review_cancels_unpainted_navigation_and_allows_a_new_inspection(
    cx: &mut TestAppContext,
) {
    hides_review_before_paint(cx, true);
}

#[gpui::test]
fn changing_right_tab_cancels_unpainted_navigation_and_allows_a_new_inspection(
    cx: &mut TestAppContext,
) {
    hides_review_before_paint(cx, false);
}

fn relation_rounds(fixture: &Fixture) -> (Vec<Vec<Step>>, String) {
    let entries = dr_testkit::seed::acceptance::entries_by_template(
        &fixture.ws,
        &fixture.book,
        "tpl-character",
    );
    let left = entries[0]["id"].as_str().unwrap().to_owned();
    let right = entries[1]["id"].as_str().unwrap();
    let ty = fixture
        .ws
        .call(
            &Actor::User,
            "relation_type.create",
            json!({"book":fixture.book,"name":"Synthetic navigation relation"}),
        )
        .unwrap()["output"]["id"]
        .clone();
    (
        vec![
            tool(
                "entries",
                "entry.list",
                json!({"book":fixture.book,"all":true}),
            ),
            tool("types", "relation_type.list", json!({"book":fixture.book})),
            tool(
                "write",
                "relation_row.create_pair",
                json!({"book":fixture.book,"left":left,"right":right,"relation_type":ty}),
            ),
        ],
        left,
    )
}

fn created_relation(panel: &Entity<AgentPanel>, cx: &VisualTestContext) -> String {
    panel.read_with(cx, |panel, _| {
        let run = &panel.snapshot().unwrap().runs[0];
        let effects = run
            .tools
            .iter()
            .filter_map(|tool| tool.result.as_ref())
            .flat_map(|result| result.output["effects"].as_array().into_iter().flatten())
            .collect::<Vec<_>>();
        assert_eq!(effects.len(), 1, "the first run only creates a relation");
        assert_eq!(effects[0]["kind"], "relation_row");
        effects[0]["id"].as_str().unwrap().to_owned()
    })
}

#[gpui::test]
fn first_relation_only_change_opens_its_live_endpoint_without_prose_history(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new();
    let (rounds, endpoint) = relation_rounds(&fixture);
    let (shell, panel, cx) = open(cx, &fixture, rounds);
    let relation = created_relation(&panel, cx);
    let id = changed(&panel, &format!("relation_row:{relation}"), cx);
    click(&id, cx);
    wait(cx, |cx| {
        cx.update(|_, cx| onboarding::step(cx)) == onboarding::Step::Done
    });
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.nav.current().cloned()),
        Some(Target::Entry {
            id: endpoint.parse().unwrap(),
            module: None
        })
    );
    assert!(shell.read_with(cx, |shell, _| shell.history.is_none()));
    close(&fixture, cx);
}

#[gpui::test]
fn agent_entry_history_effect_reveals_the_restored_metadata_without_prose_history(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new();
    let book = fixture.book.parse().unwrap();
    let tools = dr_agent_tools::AgentTools::new();
    let actor = Actor::agent("metadata-source", 1, "rename");
    let before = fixture
        .ws
        .observe(&format!("book:{}", fixture.book))
        .unwrap()
        .version;
    let original = fixture
        .ws
        .call(
            &Actor::User,
            "entry.get",
            json!({"book":fixture.book,"id":fixture.element}),
        )
        .unwrap()["output"]["title"]
        .clone();
    let invoke = |name: &str, args: Value| {
        tools
            .invoke(
                &fixture.ws,
                &book,
                &actor,
                dr_agent_tools::CallRequest {
                    name: name.into(),
                    arguments: args,
                    revision: None,
                    edited_text: None,
                },
            )
            .unwrap()
    };
    invoke("entry.get", json!({"id":fixture.element}));
    invoke(
        "entry.update",
        json!({"id":fixture.element,"title":format!("{} revised",original.as_str().unwrap())}),
    );
    let (shell, panel, cx) = open(
        cx,
        &fixture,
        vec![
            tool("entry", "entry.get", json!({"id":fixture.element})),
            tool("version", "entry_history.version", json!({})),
            tool(
                "restore",
                "entry_history.restore",
                json!({"at":before,"targets":[{"collection":"entries","id":fixture.element}]}),
            ),
        ],
    );
    assert_eq!(
        fixture
            .ws
            .call(
                &Actor::User,
                "entry.get",
                json!({"book":fixture.book,"id":fixture.element})
            )
            .unwrap()["output"]["title"],
        original
    );
    let id = changed(&panel, &format!("entry:{}", fixture.element), cx);
    click(&id, cx);
    wait(cx, |cx| {
        cx.update(|_, cx| onboarding::step(cx)) == onboarding::Step::Done
    });
    assert_eq!(
        shell.read_with(cx, |s, _| s.nav.current().cloned()),
        Some(Target::Entry {
            id: fixture.element.parse().unwrap(),
            module: None
        })
    );
    assert!(shell.read_with(cx, |s, _| s.history.is_none()));
    close(&fixture, cx);
}

#[gpui::test]
fn a_relation_deleted_before_inspection_does_not_open_an_endpoint_or_finish_the_guide(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new();
    let (rounds, _) = relation_rounds(&fixture);
    let (shell, panel, cx) = open(cx, &fixture, rounds);
    let relation = created_relation(&panel, cx);
    let id = changed(&panel, &format!("relation_row:{relation}"), cx);
    fixture
        .ws
        .call(
            &Actor::User,
            "relation_row.delete",
            json!({"book":fixture.book,"id":relation}),
        )
        .unwrap();
    click(&id, cx);
    wait(cx, |cx| panel.read_with(cx, |panel, _| panel.is_settled()));
    assert_eq!(
        cx.update(|_, cx| onboarding::step(cx)),
        onboarding::Step::Change
    );
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.nav.current().cloned()),
        Some(Target::Entry {
            id: fixture.chapter.parse().unwrap(),
            module: Some("mod-prose".parse().unwrap())
        })
    );
    assert!(shell.read_with(cx, |shell, _| shell.history.is_none()));
    close(&fixture, cx);
}

#[gpui::test]
fn first_book_metadata_change_opens_home_without_prose_history(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let rounds = vec![
        tool("read", "book.get", json!({"book":fixture.book,"all":true})),
        tool(
            "write",
            "book.update",
            json!({"book":fixture.book,"name":fixture.words}),
        ),
    ];
    let (shell, panel, cx) = open(cx, &fixture, rounds);
    let id = changed(&panel, &format!("book:{}", fixture.book), cx);
    click(&id, cx);
    wait(cx, |cx| {
        cx.update(|_, cx| onboarding::step(cx)) == onboarding::Step::Done
    });
    assert!(shell.read_with(cx, |shell, _| shell.nav.current().is_none()));
    assert!(shell.read_with(cx, |shell, _| shell.history.is_none()));
    close(&fixture, cx);
}

#[gpui::test]
fn first_element_metadata_change_opens_the_element_without_prose_history(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let rounds = vec![
        tool(
            "read",
            "module.read",
            json!({"book":fixture.book,"entry":fixture.element,"module":"mod-fields"}),
        ),
        tool(
            "write",
            "module.set_field",
            json!({"book":fixture.book,"entry":fixture.element,"module":"mod-fields","field":"summary","value":fixture.words}),
        ),
    ];
    let (shell, panel, cx) = open(cx, &fixture, rounds);
    let id = changed(&panel, &format!("entry:{}", fixture.element), cx);
    click(&id, cx);
    wait(cx, |cx| {
        cx.update(|_, cx| onboarding::step(cx)) == onboarding::Step::Done
    });
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.nav.current().cloned()),
        Some(Target::Entry {
            id: fixture.element.parse().unwrap(),
            module: None
        })
    );
    assert!(shell.read_with(cx, |shell, _| shell.history.is_none()));
    close(&fixture, cx);
}

#[gpui::test]
fn a_changed_object_deleted_before_inspection_does_not_complete_the_guide(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let rounds = vec![
        tool(
            "read",
            "module.read",
            json!({"book":fixture.book,"entry":fixture.element,"module":"mod-fields"}),
        ),
        tool(
            "write",
            "module.set_field",
            json!({"book":fixture.book,"entry":fixture.element,"module":"mod-fields","field":"summary","value":fixture.words}),
        ),
    ];
    let (shell, panel, cx) = open(cx, &fixture, rounds);
    let id = changed(&panel, &format!("entry:{}", fixture.element), cx);
    fixture
        .ws
        .call(
            &Actor::User,
            "entry.trash",
            json!({"book":fixture.book,"id":fixture.element}),
        )
        .unwrap();
    wait(cx, |cx| {
        shell.read_with(cx, |shell, _| {
            shell
                .book
                .entry(&Target::Entry {
                    id: fixture.element.parse().unwrap(),
                    module: None,
                })
                .is_none()
        })
    });
    click(&id, cx);
    wait(cx, |cx| panel.read_with(cx, |panel, _| panel.is_settled()));
    assert_eq!(
        cx.update(|_, cx| onboarding::step(cx)),
        onboarding::Step::Change
    );
    assert!(shell.read_with(cx, |shell, _| shell.history.is_none()));
    close(&fixture, cx);
}

/// A view, a comment and a memory have no history and no Recently Deleted:
/// the turn that deleted them says which they were and gives them back.
#[gpui::test]
fn what_a_turn_deleted_is_named_and_comes_back_by_its_button(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let book = fixture.book.clone();
    let user = |command: &str, input: Value| {
        fixture.ws.call(&Actor::User, command, input).unwrap()["output"].clone()
    };
    let words = fixture.words.clone();
    let memory = user("memory.add", json!({"book":book,"body":words}))["id"].clone();
    let comment = user(
        "comment.create",
        json!({"book":book,"target":{"kind":"entry","id":fixture.chapter},"module":"mod-prose","body":words}),
    )["id"]
        .clone();
    let view = user("timeline_view.list", json!({"book":book}))[0].clone();
    let all = |book: &str| {
        let list = |command: &str| {
            fixture
                .ws
                .call(&Actor::User, command, json!({"book":book}))
                .unwrap()["output"]
                .clone()
        };
        (
            list("memory.list"),
            fixture
                .ws
                .call(
                    &Actor::User,
                    "comment.list",
                    json!({"book":book,"all":true}),
                )
                .unwrap()["output"]
                .clone(),
            list("timeline_view.list"),
        )
    };
    let before = all(&book);
    let rounds = vec![
        tool("memories", "memory.list", json!({"book":book})),
        tool("comments", "comment.list", json!({"book":book,"all":true})),
        tool("views", "timeline_view.list", json!({"book":book})),
        tool("forget", "memory.remove", json!({"book":book,"id":memory})),
        tool("clean", "comment.delete", json!({"book":book,"id":comment})),
        tool(
            "drop",
            "timeline_view.delete",
            json!({"book":book,"id":view["id"]}),
        ),
    ];
    let (_shell, panel, cx) = open(cx, &fixture, rounds);
    let removed = |name: &str| format!("Deleted “{name}”");
    let labels = panel.read_with(cx, |panel, cx| panel.change_labels(cx));
    // A label is one line.
    let said = words.split_whitespace().collect::<Vec<_>>().join(" ");
    for name in [&said, view["name"].as_str().unwrap()] {
        assert!(
            labels.iter().any(|label| *label == removed(name)),
            "{labels:?}"
        );
    }
    assert_eq!(labels.len(), 3);

    let session = panel.read_with(cx, |panel, _| {
        panel.snapshot().unwrap().runs[0].session.clone()
    });
    for (kind, id) in [
        ("memory", &memory),
        ("comment", &comment),
        ("timeline_view", &view["id"]),
    ] {
        let id = id.as_str().unwrap();
        let button = format!("agent-restore-{session}-1-{kind}:{id}");
        click(&button, cx);
        let button: &'static str = Box::leak(button.into_boxed_str());
        wait(cx, |cx| cx.debug_bounds(button).is_none());
    }
    assert_eq!(all(&book), before);
    close(&fixture, cx);
}

/// One of my project templates a turn saved over is named and given back: it
/// has no history of its own, and no page of the book shows it, so its name
/// is not a button.
#[gpui::test]
fn a_project_template_a_turn_saved_over_comes_back_by_its_button(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let book = fixture.book.clone();
    let user = |command: &str, input: Value| {
        fixture.ws.call(&Actor::User, command, input).unwrap()["output"].clone()
    };
    let template = user(
        "project_template.save",
        json!({"book":book,"name":"双线长篇","description":"两条线"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let held = || {
        let mut held = user("project_template.get", json!({"id":template}))["value"].clone();
        held.as_object_mut().unwrap().remove("revision");
        held
    };
    let before = held();
    let rounds = vec![
        tool("templates", "project_template.list", json!({})),
        tool(
            "over",
            "project_template.save",
            json!({"replace":template,"name":"单线短篇"}),
        ),
    ];
    // The App's own switch is on: a release gives the Agent none of these.
    let tools = CompanionTools::shared(
        dr_agent_tools::AgentTools::with_custom_modules(),
        Default::default(),
    );
    let (_shell, panel, cx) = open_with(cx, &fixture, rounds, tools);
    assert_ne!(held(), before);
    let labels = panel.read_with(cx, |panel, cx| panel.change_labels(cx));
    assert_eq!(labels, ["Project template · 单线短篇"]);
    let key = format!("project_template:{template}");
    let name: &'static str = Box::leak(format!("agent-change-{key}").into_boxed_str());
    assert!(cx.debug_bounds(name).is_some(), "it is named");

    let session = panel.read_with(cx, |panel, _| {
        panel.snapshot().unwrap().runs[0].session.clone()
    });
    let button = format!("agent-restore-{session}-1-{key}");
    click(&button, cx);
    let button: &'static str = Box::leak(button.into_boxed_str());
    wait(cx, |cx| cx.debug_bounds(button).is_none());
    assert_eq!(held(), before);
    close(&fixture, cx);
}

#[gpui::test]
fn a_comment_receipt_reveals_its_actual_chapter_and_review_focus(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let rounds = comment_rounds(&fixture.book, &fixture.chapter, &fixture.words);
    let (shell, panel, cx) = open(cx, &fixture, rounds);
    let comment = panel.read_with(cx, |panel, _| {
        panel.snapshot().unwrap().runs[0]
            .tools
            .iter()
            .find_map(|tool| {
                tool.result.as_ref()?.output["effects"]
                    .as_array()?
                    .iter()
                    .find(|effect| effect["kind"] == "comment")?["id"]
                    .as_str()
                    .map(str::to_owned)
            })
            .unwrap()
    });
    let id = changed(&panel, &format!("comment:{comment}"), cx);
    click(&id, cx);
    wait(cx, |cx| {
        cx.update(|_, cx| onboarding::step(cx)) == onboarding::Step::Done
    });
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.nav.current().cloned()),
        Some(Target::Entry {
            id: fixture.chapter.parse().unwrap(),
            module: Some("mod-prose".parse().unwrap())
        })
    );
    assert_eq!(
        cx.update(|_, cx| ReviewFocus::get(cx).jump.unwrap().comment),
        comment
    );
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.right.panes.focused_tab()),
        dr_shell::workspace::RightTab::Review
    );
    close(&fixture, cx);
}

#[gpui::test]
fn project_memory_receipt_reveals_its_entry_and_removed_memory_never_completes_the_guide(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new();
    let rounds = vec![
        tool("list", "memory.list", json!({"book": fixture.book})),
        tool(
            "add",
            "memory.add",
            json!({"book": fixture.book, "body": fixture.words}),
        ),
    ];
    let (_shell, panel, cx) = open(cx, &fixture, rounds);
    let mem_id = panel.read_with(cx, |panel, _| {
        panel.snapshot().unwrap().runs[0]
            .tools
            .iter()
            .find_map(|tool| {
                tool.result.as_ref()?.output["effects"]
                    .as_array()?
                    .iter()
                    .find(|effect| effect["kind"] == "memory")?["id"]
                    .as_str()
                    .map(str::to_owned)
            })
            .unwrap()
    });
    let button_id = changed(&panel, &format!("memory:{mem_id}"), cx);

    // If removed first, clicking must not complete the guide; then restore and reveal!
    fixture
        .ws
        .call(
            &Actor::User,
            "memory.remove",
            json!({"book": fixture.book, "id": mem_id}),
        )
        .unwrap();
    click(&button_id, cx);
    wait(cx, |cx| panel.read_with(cx, |panel, _| panel.is_settled()));
    assert_eq!(
        cx.update(|_, cx| onboarding::step(cx)),
        onboarding::Step::Change
    );

    fixture
        .ws
        .call(
            &Actor::User,
            "memory.restore",
            json!({"book": fixture.book, "id": mem_id}),
        )
        .unwrap();
    click(&button_id, cx);
    let selector: &'static str = Box::leak(format!("project-memory-{mem_id}").into_boxed_str());
    wait(cx, |cx| {
        cx.debug_bounds(selector).is_some()
            && cx.update(|_, cx| onboarding::step(cx)) == onboarding::Step::Done
    });
    close(&fixture, cx);
}
