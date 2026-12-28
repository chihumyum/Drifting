//! M31, 2026-12-17: the words of the Agent's replies and of the author's
//! own messages are selected with the pointer and copied with ⌘C (Ctrl+C);
//! a reply's link to paragraphs opens their entry with them selected, and
//! when they are gone, the entry. The prose comes from the shared tiny
//! seed; the reply and the question are synthetic.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use dr_agent::{
    DriverEvent, FinishReason, State,
    driver::scripted::{ScriptedDriver, Step},
};
use dr_agent_providers::{
    Endpoints, HttpClient, ProviderDriver, RetryPolicy, credentials::Credentials,
    oauth::OAuthEndpoints,
};
use dr_shell::{Services, SettingsFile, ShellInfo, Workspace as ShellWorkspace, nav::Target};
use dr_testkit::seed::{self, Preset};
use dr_view_agent::{
    connection::PROVIDERS, onboarding, panel::AgentPanel, state::MessageContent,
    tools::CompanionTools,
};
use dr_workspace::{Actor, Workspace};
use futures::executor::block_on;
use gpui::{
    Bounds, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, TestAppContext,
    VisualTestContext, point, px, size,
};
use serde_json::{Value, json};

const QUESTION: &str = "Where does the passage turn?";

struct Fixture {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: String,
    chapter: String,
    /// The chapter's paragraphs as `prose.read` gives them.
    paragraphs: Vec<Value>,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::open_dir(dir.path(), "m31-reply-text-test").unwrap();
        let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
        let book = seeded.books[0].book_id().to_string();
        seeded.write_to(ws.library()).unwrap();
        let chapter = dr_testkit::seed::acceptance::entries_by_template(&ws, &book, "tpl-chapter")
            [0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let paragraphs = ws
            .call(
                &Actor::User,
                "prose.read",
                json!({"doc":format!("body:{chapter}/mod-prose"),"limit":1000}),
            )
            .unwrap()["output"]["paragraphs"]
            .as_array()
            .unwrap()
            .clone();
        assert!(paragraphs.len() >= 3, "the seed chapter has paragraphs");
        Self {
            _dir: dir,
            ws,
            book,
            chapter,
            paragraphs,
        }
    }

    fn block(&self, n: usize) -> &str {
        self.paragraphs[n]["block_id"].as_str().unwrap()
    }

    fn text(&self, n: usize) -> &str {
        self.paragraphs[n]["text"].as_str().unwrap()
    }

    /// The reply: a paragraph, a list, a table, a link to the second and
    /// third paragraphs and a link to a paragraph that is not there.
    fn reply(&self) -> String {
        let link = format!("drifting:entry/{}/mod-prose", self.chapter);
        format!(
            "First paragraph words alpha beta gamma.\n\n\
             - list item one\n- list item two\n\n\
             | A | B |\n|---|---|\n| cell one | cell two |\n\n\
             [the passage]({link}#{}..{}) is where it turns.\n\n\
             [gone]({link}#999999@999999) is not there.",
            self.block(1),
            self.block(2),
        )
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(20));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
        // The Agent and the shell are separate windows in this fixture.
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

fn wait(
    cx: &mut VisualTestContext,
    what: &str,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        draw(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    fixture: &Fixture,
) -> (
    Entity<ShellWorkspace>,
    Entity<AgentPanel>,
    &'a mut VisualTestContext,
) {
    cx.executor().allow_parking();
    let rounds = vec![vec![
        Step::Event(DriverEvent::TextDelta {
            index: 0,
            text: fixture.reply(),
        }),
        Step::Event(DriverEvent::Finish(FinishReason::Complete)),
    ]];
    let (hub, connections) = cx.update(|cx| {
        let mut settings = SettingsFile::in_memory();
        settings.set_last_book(&fixture.book);
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "m31-reply-text-test",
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
        // The entry page and its prose editor, as the app has them.
        dr_view_page::init(cx);
        let local = "http://127.0.0.1:9";
        let provider = ProviderDriver::with_endpoints(
            HttpClient::new().unwrap(),
            dr_agent_providers::consent::Consents::everyone(),
            Credentials::candidate(dr_agent::Provider::Deepseek, "synthetic-reply-text-key")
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
            Arc::new(CompanionTools::default()),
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
    wait(cx, "the book and the panel are ready", |cx| {
        shell.read_with(cx, |shell, _| {
            shell.book_id == fixture.book && !shell.book.is_empty()
        }) && connections.read_with(cx, |connections, _| connections.usable() == Some(true))
            && hub.read_with(cx, |hub, _| hub.controller.is_some())
            && panel.read_with(cx, |panel, _| panel.is_settled())
    });
    let composer = panel.read_with(cx, |panel, _| panel.composer());
    composer.update(cx, |field, cx| field.set_text(QUESTION, cx));
    panel.update(cx, |panel, cx| panel.send(cx));
    wait(cx, "the reply is in", |cx| {
        panel.read_with(cx, |panel, _| {
            panel.snapshot().is_some_and(|snapshot| {
                snapshot
                    .runs
                    .first()
                    .is_some_and(|run| run.state == State::Completed)
                    && snapshot
                        .messages
                        .iter()
                        .any(|m| matches!(m.content, MessageContent::Assistant { .. }))
            })
        }) && panel.read_with(cx, |panel, _| panel.is_settled())
    });
    (shell, panel, cx)
}

/// The reply's selection group (`panel.rs`'s assistant id).
fn reply_group(panel: &Entity<AgentPanel>, cx: &mut VisualTestContext) -> String {
    let session = panel.read_with(cx, |panel, _| {
        panel.snapshot().unwrap().runs[0].session.clone()
    });
    format!("assistant:{session}:1:0")
}

fn piece(cx: &mut VisualTestContext, group: &str, n: usize) -> Bounds<Pixels> {
    cx.debug_bounds(Box::leak(format!("{group}:p{n}").into_boxed_str()))
        .unwrap_or_else(|| panic!("piece {n} of {group} is drawn"))
}

/// The middle of a piece's first row, `x` in from its left.
fn at(bounds: Bounds<Pixels>, x: f32) -> gpui::Point<Pixels> {
    point(bounds.left() + px(x), bounds.top() + px(8.))
}

fn drag(cx: &mut VisualTestContext, from: gpui::Point<Pixels>, to: gpui::Point<Pixels>) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    draw(cx);
}

fn copied(cx: &mut VisualTestContext) -> Option<String> {
    cx.simulate_keystrokes("secondary-c");
    draw(cx);
    cx.read_from_clipboard().and_then(|c| c.text())
}

fn close(fixture: &Fixture, cx: &mut VisualTestContext) {
    let hub = cx.update(|_, cx| cx.global::<dr_view_agent::AgentViews>().hub.clone());
    block_on(hub.update(cx, |hub, cx| hub.prepare_close(cx))).unwrap();
    fixture.ws.close();
}

#[gpui::test]
fn reply_and_question_words_are_selected_by_drag_and_copied(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let (_shell, panel, cx) = open(cx, &fixture);
    let group = reply_group(&panel, cx);

    // A drag from the first paragraph into the list: the words, paragraphs
    // apart by a blank line.
    let first = piece(cx, &group, 0);
    let one = piece(cx, &group, 1);
    drag(cx, at(first, 0.5), at(one, one.size.width.into()));
    assert_eq!(
        copied(cx).as_deref(),
        Some("First paragraph words alpha beta gamma.\n\nlist item one")
    );

    // From the second item up through the table: items a line apart,
    // cells a tab apart; the drag ran backwards.
    let two = piece(cx, &group, 2);
    let last_cell = piece(cx, &group, 6);
    drag(
        cx,
        at(last_cell, f32::from(last_cell.size.width) - 1.),
        at(two, 0.5),
    );
    assert_eq!(
        copied(cx).as_deref(),
        Some("list item two\n\nA\tB\ncell one\tcell two")
    );

    // A double press selects the word under it.
    let word = at(first, 3.);
    cx.simulate_event(MouseDownEvent {
        position: word,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position: word,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
    });
    draw(cx);
    assert_eq!(copied(cx).as_deref(), Some("First"));

    // A press between the words clears the selection; ⌘C then leaves the
    // clipboard as it was. Until the page has turned (by the wall clock) a
    // press on nothing is the turning page's.
    std::thread::sleep(dr_ui::tokens::motion::PAGE_BLEND.duration * 2);
    draw(cx);
    cx.simulate_click(
        point(first.left() + px(4.), first.bottom() + px(4.)),
        Modifiers::none(),
    );
    draw(cx);
    assert_eq!(panel.read_with(cx, |panel, _| panel.selected_words()), None);
    assert_eq!(copied(cx).as_deref(), Some("First"));

    // The author's own message is selected the same way.
    let question = panel.read_with(cx, |panel, _| {
        panel
            .snapshot()
            .unwrap()
            .messages
            .iter()
            .find(|m| matches!(m.content, MessageContent::User { .. }))
            .unwrap()
            .id
            .clone()
    });
    let words = piece(cx, &format!("user:{question}"), 0);
    drag(cx, at(words, 0.5), at(words, words.size.width.into()));
    assert_eq!(copied(cx).as_deref(), Some(QUESTION));

    // A link is copied as its words (a press on the link itself opens it, so
    // the drag starts in the cell before).
    let link = piece(cx, &group, 7);
    drag(cx, at(last_cell, 0.5), at(link, link.size.width.into()));
    assert_eq!(
        copied(cx).as_deref(),
        Some("cell two\n\nthe passage is where it turns.")
    );
    close(&fixture, cx);
}

#[gpui::test]
fn a_reply_link_to_paragraphs_opens_them_selected_or_else_their_entry(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let (shell, panel, cx) = open(cx, &fixture);
    let group = reply_group(&panel, cx);
    let module = Target::Entry {
        id: fixture.chapter.parse().unwrap(),
        module: Some("mod-prose".parse().unwrap()),
    };
    assert_ne!(
        shell.read_with(cx, |shell, _| shell.nav.current().cloned()),
        Some(module.clone())
    );

    // The paragraph is gone: the entry opens, nothing selected.
    let gone = piece(cx, &group, 8);
    cx.simulate_click(at(gone, 20.), Modifiers::none());
    wait(cx, "the entry opens", |cx| {
        shell.read_with(cx, |shell, _| {
            shell.nav.current() == Some(&module) && shell.editor_of(&module).is_some()
        })
    });
    let selected = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            shell
                .editor_of(&module)
                .unwrap()
                .read(cx)
                .editor()
                .read(cx)
                .selected_text()
        })
    };
    assert_eq!(selected(cx), "");
    // A press on a link selects none of the reply.
    assert_eq!(panel.read_with(cx, |panel, _| panel.selected_words()), None);

    // The passage: its two paragraphs, selected in the open entry.
    let passage = piece(cx, &group, 7);
    cx.simulate_click(at(passage, 30.), Modifiers::none());
    wait(cx, "the paragraphs are selected", |cx| {
        !selected(cx).is_empty()
    });
    assert_eq!(
        selected(cx),
        format!("{}\n{}", fixture.text(1), fixture.text(2))
    );
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.nav.current().cloned()),
        Some(module)
    );
    close(&fixture, cx);
}
