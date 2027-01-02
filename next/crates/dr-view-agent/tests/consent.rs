//! 「把内容发给 X？」 (`dr_view_agent::consent`): the author is asked before
//! anything of theirs goes to a model provider. The real provider driver and
//! controller in the workspace's own window, and a service on this computer
//! that keeps everything it is sent. No provider is reached and no key is
//! real.
//!
//! What every case comes down to is the count of requests at the service:
//! none before the author agrees, whichever way it was asked for.

use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use dr_agent::{
    Provider, RunConfig, Start, State,
    proactive::{CardStatus, CheckinCard, CheckinOutcome, ProactiveStore, SuggestionStart},
};
use dr_agent_providers::{
    Endpoints, HttpClient, ProviderDriver, RetryPolicy,
    consent::{Consents, Recipient},
    credentials::Credentials,
    oauth::OAuthEndpoints,
};
use dr_doc::v3::novel::{MOD_PROSE, TPL_CHAPTER};
use dr_model::id::{BookId, ConversationId, new_uuid_v7};
use dr_platform::SecretStore;
use dr_shell::review_agent::{self as agent_bridge, CommentAgentRequest};
use dr_shell::{
    Services, Settings, SettingsFile, ShellInfo, Workspace,
    settings::registry,
    workspace::{RightTab, Side, phone::stand::Stand},
};
use dr_testkit::seed::{self, Preset};
use dr_view_agent::{
    connection::{Connections, PROVIDERS, Readiness},
    consent,
    controller::AgentController,
    home_cards::HomeCards,
    hub::AgentHub,
    panel::AgentPanel,
    tools::CompanionTools,
};
use dr_view_home::AgentCards;
use dr_workspace::{Actor, Workspace as Library};
use futures::executor::block_on;
use gpui::{
    AppContext as _, Entity, Focusable as _, Modifiers, TestAppContext, VisualTestContext, point,
    px, size,
};
use serde_json::{Value, json};

// ----- the service --------------------------------------------------------

/// Speaks DeepSeek's wire and keeps each request's body.
struct Service {
    url: String,
    seen: Arc<Mutex<Vec<Value>>>,
    stop: Arc<AtomicBool>,
}

impl Service {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<Value>>> = Default::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (keep, stopped) = (seen.clone(), stop.clone());
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(mut socket) = socket else { continue };
                let Some(body) = body(&mut socket) else {
                    continue;
                };
                let asked = body.to_string();
                keep.lock().unwrap().push(body);
                let answer = if asked.contains("Response schema") {
                    json!({"cards":[{"title":"一张合成卡","detail":"依据。",
                        "instruction":"合成的任务。"}]})
                    .to_string()
                } else {
                    "合成的回答".into()
                };
                let said = format!(
                    "data: {}\n\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
                    json!({"choices":[{"index":0,"delta":{"content":answer},"finish_reason":null}]}),
                    json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
                    json!({"choices":[],"usage":{"prompt_tokens":3,"completion_tokens":1}}),
                );
                let _ = write!(
                    socket,
                    "HTTP/1.1 200 Test\r\nContent-Type: text/event-stream\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{said}",
                    said.len()
                );
            }
        });
        Self { url, seen, stop }
    }

    fn seen(&self) -> Vec<Value> {
        self.seen.lock().unwrap().clone()
    }

    fn count(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    fn driver(&self, credentials: Credentials, consents: Consents) -> ProviderDriver {
        ProviderDriver::with_endpoints(
            HttpClient::new().unwrap(),
            consents,
            credentials,
            Endpoints {
                deepseek: self.url.clone(),
                anthropic: self.url.clone(),
                openai: self.url.clone(),
                chatgpt: self.url.clone(),
            },
            OAuthEndpoints::at(&self.url).unwrap(),
            RetryPolicy {
                max_attempts: 1,
                ..Default::default()
            },
        )
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = std::net::TcpStream::connect(self.url.trim_start_matches("http://"));
    }
}

/// A request's JSON body; `None` for a connection that sends none.
fn body(socket: &mut std::net::TcpStream) -> Option<Value> {
    socket.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let count = socket.read(&mut buffer).ok().filter(|count| *count > 0)?;
        bytes.extend_from_slice(&buffer[..count]);
        let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let length: usize = String::from_utf8_lossy(&bytes[..end])
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length: ")
                    .map(str::to_owned)
            })?
            .parse()
            .ok()?;
        if bytes.len() >= end + 4 + length {
            return serde_json::from_slice(&bytes[end + 4..end + 4 + length]).ok();
        }
    }
}

// ----- the library --------------------------------------------------------

struct Fixture {
    _dir: tempfile::TempDir,
    lib: Library,
    book: BookId,
    entry: String,
}

impl Fixture {
    /// The tiny seed with one paragraph of a chapter just revised, so there
    /// is something for the Agent to look at.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open_dir(dir.path(), "ai-consent").unwrap();
        lib.set_auto_links(false);
        let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
        let book = seeded.books[0].book_id().clone();
        let entry = seeded.books[0]
            .book
            .view()
            .entries()
            .into_iter()
            .find(|e| {
                e.template
                    .as_ref()
                    .is_some_and(|t| t.as_str() == TPL_CHAPTER)
            })
            .unwrap()
            .id
            .to_string();
        seeded.write_to(lib.library()).unwrap();
        lib.library().rebuild_stale_indexes().unwrap();
        let doc = format!("body:{entry}/{MOD_PROSE}");
        let prose = out(&lib, "prose.read", json!({"doc": doc, "limit": 1000}));
        let p = &prose["paragraphs"][1];
        out(
            &lib,
            "prose.replace",
            json!({"doc": doc, "block_id": p["block_id"], "find": p["text"],
                   "replace": "合成的作者修改，给 Agent 看的改动。"}),
        );
        Self {
            _dir: dir,
            lib,
            book,
            entry,
        }
    }

    fn stored(&self) -> dr_agent::proactive::ProactiveState {
        ProactiveStore::load(self.lib.library(), &self.book).unwrap()
    }

    /// One card a look left ten minutes ago.
    fn recent_card(&self) {
        let lib = self.lib.library();
        let state = self.stored();
        let ticket = ProactiveStore::begin_checkin(
            lib,
            &self.book,
            &SuggestionStart {
                expected_revision: state.revision,
                id: new_uuid_v7(),
                now_ms: chrono::Utc::now().timestamp_millis() - 10 * 60 * 1000,
                enabled: true,
                coverage: Default::default(),
            },
        )
        .unwrap()
        .unwrap();
        let cards = vec![CheckinCard {
            id: new_uuid_v7(),
            title: "上一次的合成卡".into(),
            detail: "依据。".into(),
            instruction: "合成的任务。".into(),
            target: None,
        }];
        ProactiveStore::complete_checkin(
            lib,
            &self.book,
            &ticket,
            &CheckinOutcome {
                cards,
                ..Default::default()
            },
        )
        .unwrap();
    }

    fn comment(&self) -> CommentAgentRequest {
        let made = out(
            &self.lib,
            "comment.create",
            json!({"book": self.book.as_str(), "target": {"kind": "entry", "id": self.entry},
                   "body": "这里的年数对一下。"}),
        );
        CommentAgentRequest {
            book_id: self.book.to_string(),
            book_name: "测试书".into(),
            comment_id: made["id"].as_str().unwrap().into(),
            existing_conversation: None,
            header: "批注".into(),
            quote: None,
            body: "这里的年数对一下。".into(),
            extra_note: String::new(),
        }
    }
}

fn out(lib: &Library, name: &str, input: Value) -> Value {
    lib.call(&Actor::User, name, input).unwrap()["output"].clone()
}

// ----- the window ---------------------------------------------------------

struct Opened {
    ws: Entity<Workspace>,
    hub: Entity<AgentHub>,
    connections: Entity<Connections>,
}

/// A key in the credential store, as 0.1 left it, and nothing agreed to.
fn stored_key() -> Credentials {
    let store = Arc::new(SecretStore::in_memory());
    store.set("byok.deepseek", "synthetic-consent-key").unwrap();
    Credentials::new(store)
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    f: &Fixture,
    service: &Service,
    credentials: Credentials,
    settings: SettingsFile,
) -> (Opened, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    let (hub, connections) = cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "ai-consent-test",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(f.lib.clone()),
                book: Some(f.book.to_string()),
                ..Services::default()
            },
            settings,
            cx,
        );
        let driver = service.driver(credentials, Consents::new());
        // As `dr_view_agent::init` does it: one driver under everything,
        // and conversations named by their models.
        dr_view_agent::init_with(
            driver.clone(),
            Arc::new(driver),
            Arc::new(CompanionTools::default()),
            cx,
        );
        dr_view_home::init(cx);
        dr_view_home::set_agent_cards(cx, move |host, _, cx| {
            let cards = cx.new(|cx| HomeCards::new(host.workspace, cx));
            AgentCards::new(cards, HomeCards::drawn, HomeCards::shown)
        });
        let views = cx.global::<dr_view_agent::AgentViews>();
        let (hub, connections) = (views.hub.clone(), views.connections.clone());
        hub.update(cx, |hub, _| hub.set_titles_enabled(true));
        for p in PROVIDERS {
            connections.update(cx, |c, _| {
                c.set_catalog_endpoint(p, "http://127.0.0.1:9/models".into())
            });
        }
        (hub, connections)
    });
    let (ws, vcx) = cx.add_window_view(Workspace::new);
    vcx.simulate_resize(size(px(1280.0), px(1600.0)));
    vcx.update(|window, _| window.activate_window());
    wait(vcx, "the project", |vcx| {
        ws.read_with(vcx, |ws, _| {
            ws.book.id == f.book.as_str() && ws.book.v3().is_some() && ws.v3_home.is_some()
        }) && hub.read_with(vcx, |h, _| h.controller.is_some())
            && connections.read_with(vcx, |c, _| c.usable().is_some())
    });
    (
        Opened {
            ws,
            hub,
            connections,
        },
        vcx,
    )
}

/// Settings with 主动建议 as asked, in Chinese.
fn settings(proactive: bool) -> SettingsFile {
    let mut settings = SettingsFile::in_memory();
    settings
        .set(registry::UI_LOCALE, "zh-CN".into(), None)
        .unwrap();
    settings
        .set(registry::AGENT_PROACTIVE, proactive.into(), None)
        .unwrap();
    settings
}

impl Opened {
    fn controller(&self, cx: &mut VisualTestContext) -> AgentController {
        self.hub
            .read_with(cx, |hub, _| hub.controller.clone().unwrap())
    }

    /// The Agent in the right sidebar, settled on the book.
    fn panel(&self, cx: &mut VisualTestContext) -> Entity<AgentPanel> {
        self.ws
            .update_in(cx, |ws, window, cx| ws.reveal_companion(window, cx));
        wait(cx, "the panel settled", |cx| {
            cx.update(|_, cx| {
                let panels = dr_view_agent::panels(cx);
                !panels.is_empty() && panels.iter().all(|p| p.read(cx).is_settled())
            })
        });
        cx.update(|_, cx| dr_view_agent::panels(cx)[0].clone())
    }

    /// Nothing runs, and no conversation is being named.
    fn idle(&self, cx: &mut VisualTestContext) {
        let controller = self.controller(cx);
        wait(cx, "the Agent at rest", |_| {
            controller.active_count() == 0 && !controller.is_naming()
        });
    }

    fn asked(&self, cx: &mut VisualTestContext) -> bool {
        self.ws.read_with(cx, |ws, _| ws.modal()) && cx.debug_bounds("ai-consent-about").is_some()
    }

    fn config(&self, cx: &mut VisualTestContext) -> RunConfig {
        self.connections
            .read_with(cx, |c, _| c.run_config().unwrap())
    }

    fn agree(&self, cx: &mut VisualTestContext) {
        self.connections.update(cx, |c, cx| c.agree(deepseek(), cx));
    }

    /// A look at what was written, asked for here. Home looks by itself too,
    /// and there is one at a time: this one waits for its own turn.
    fn look(&self, f: &Fixture, config: &RunConfig, now: i64, cx: &mut VisualTestContext) {
        let controller = self.controller(cx);
        wait(cx, "a look of its own", |_| {
            let look = controller.trigger_suggestions(f.book.clone(), Some(config.clone()), now);
            match block_on(look) {
                Ok(()) => true,
                Err(e) if e.contains("already running") => false,
                Err(e) => panic!("{e}"),
            }
        });
    }

    fn withdraw(&self, cx: &mut VisualTestContext) {
        self.connections
            .update(cx, |c, cx| c.withdraw(&deepseek(), cx));
    }
}

fn deepseek() -> Recipient {
    Recipient::Provider(Provider::Deepseek)
}

/// What this device remembers having been agreed to.
fn kept(cx: &mut VisualTestContext) -> Option<Value> {
    cx.update(|_, cx| Settings::read(cx).device_memory(consent::KEEP).cloned())
}

fn close(w: &Opened, cx: &mut VisualTestContext, f: &Fixture) {
    let closing = w.hub.update(cx, |h, cx| h.prepare_close(cx));
    block_on(closing).unwrap();
    cx.run_until_parked();
    cx.update(|_, cx| dr_view_home::clear_agent_cards(cx));
    f.lib.close();
}

fn draw(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(40));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn wait(
    cx: &mut VisualTestContext,
    stage: &str,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        draw(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out: {stage}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    wait(cx, selector, |cx| cx.debug_bounds(selector).is_some());
    let at = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
}

fn written(panel: &Entity<AgentPanel>, cx: &mut VisualTestContext) -> String {
    let field = panel.read_with(cx, |panel, _| panel.composer());
    field.read_with(cx, |field, _| field.text())
}

fn write(panel: &Entity<AgentPanel>, text: &str, cx: &mut VisualTestContext) {
    let field = panel.read_with(cx, |panel, _| panel.composer());
    field.update(cx, |field, cx| field.set_text(text, cx));
    cx.update(|window, cx| field.focus_handle(cx).focus(window, cx));
    draw(cx);
}

fn composing(panel: &Entity<AgentPanel>, cx: &mut VisualTestContext) -> bool {
    let field = panel.read_with(cx, |panel, _| panel.composer());
    cx.update(|window, cx| field.focus_handle(cx).is_focused(window))
}

// ----- the cases ----------------------------------------------------------

/// A connection that is already there (carried over from 0.1): ↵ asks and
/// sends nothing; Esc and 「暂不」 leave the words and the connection as they
/// were; 「同意」 sends the message by itself, and it is not asked again.
#[gpui::test]
fn a_message_waits_for_the_author_and_then_goes_by_itself(cx: &mut TestAppContext) {
    let (f, service) = (Fixture::new(), Service::new());
    let (w, cx) = open(cx, &f, &service, stored_key(), settings(false));
    let panel = w.panel(cx);
    let line = "这一段写得对吗？";
    write(&panel, line, cx);
    cx.simulate_keystrokes("enter");
    wait(cx, "the question", |cx| w.asked(cx));
    cx.update(|_, cx| {
        let title = dr_shell::strings::tf(
            cx,
            dr_i18n::keys::ai_consent::TITLE,
            &[("provider", &consent::name(&deepseek()))],
        );
        assert_eq!(title.as_ref(), "把内容发给 DeepSeek？");
    });
    // The keyboard is the question's: another ↵ agrees to nothing.
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(w.asked(cx));
    cx.simulate_keystrokes("escape");
    wait(cx, "Esc: not now", |cx| !w.asked(cx));
    assert_eq!(written(&panel, cx), line);
    assert!(composing(&panel, cx), "back where it was being written");

    cx.simulate_keystrokes("enter");
    wait(cx, "asked again", |cx| w.asked(cx));
    click(cx, "ai-consent-not-now");
    wait(cx, "not now", |cx| !w.asked(cx));
    assert_eq!(written(&panel, cx), line);
    assert_eq!(service.count(), 0, "nothing was sent");
    assert_eq!(kept(cx), None);
    assert!(panel.read_with(cx, |panel, _| panel.snapshot().is_none()));
    assert_eq!(
        w.connections
            .read_with(cx, |c, _| c.readiness(Provider::Deepseek)),
        Readiness::Ready,
        "the connection stays"
    );

    cx.simulate_keystrokes("enter");
    wait(cx, "asked a third time", |cx| w.asked(cx));
    click(cx, "ai-consent-agree");
    wait(cx, "answered", |cx| {
        panel.read_with(cx, |panel, _| {
            panel
                .snapshot()
                .is_some_and(|s| s.runs.iter().any(|run| run.state == State::Completed))
        })
    });
    w.idle(cx);
    assert!(!w.asked(cx));
    assert_eq!(written(&panel, cx), "");
    let seen = service.seen();
    assert_eq!(seen.len(), 2, "the message, and its conversation's name");
    assert!(seen.iter().all(|body| body.to_string().contains(line)));
    let kept = kept(cx).unwrap();
    assert_eq!(kept["deepseek"]["version"], consent::VERSION);
    assert!(kept["deepseek"]["at"].as_i64().unwrap() > 0);

    write(&panel, "再说一句", cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(!w.asked(cx), "once for each provider");
    wait(cx, "the second answer", |cx| {
        panel.read_with(cx, |panel, _| {
            panel.snapshot().is_some_and(|s| s.runs.len() == 2)
        })
    });
    w.idle(cx);
    assert_eq!(service.count(), 3);
    close(&w, cx, &f);
}

/// Every way a request can leave, tried after the author took the consent
/// back: from what they press (which asks), and straight from the
/// controller, as something that forgot to ask would (which is refused
/// below). Not one request arrives.
#[gpui::test]
fn nothing_leaves_from_any_entry_until_the_author_agrees(cx: &mut TestAppContext) {
    let (f, service) = (Fixture::new(), Service::new());
    f.recent_card();
    let (w, cx) = open(cx, &f, &service, stored_key(), settings(true));
    let panel = w.panel(cx);
    let controller = w.controller(cx);
    // A conversation to go on with, from when it was agreed to.
    w.agree(cx);
    write(&panel, "先聊一句", cx);
    cx.simulate_keystrokes("enter");
    wait(cx, "a conversation", |cx| {
        panel.read_with(cx, |panel, _| {
            panel
                .snapshot()
                .is_some_and(|s| s.runs.iter().any(|run| run.state == State::Completed))
        })
    });
    w.idle(cx);
    let conversation = panel.read_with(cx, |p, _| p.snapshot().unwrap().conversation.clone());
    let session = panel.read_with(cx, |p, _| p.snapshot().unwrap().runs[0].session.clone());
    let before = service.count();
    assert!(before >= 2);
    w.withdraw(cx);
    assert_eq!(kept(cx), None);

    // The composer.
    write(&panel, "再聊一句", cx);
    cx.simulate_keystrokes("enter");
    wait(cx, "the composer asks", |cx| w.asked(cx));
    click(cx, "ai-consent-not-now");
    assert_eq!(written(&panel, cx), "再聊一句");
    write(&panel, "", cx);

    // A card on Project Home.
    wait(cx, "a card", |cx| {
        cx.debug_bounds("home-agent-card-0").is_some()
    });
    let card = cx.debug_bounds("home-agent-card-0").unwrap();
    cx.simulate_click(
        point(card.left() + px(20.0), card.top() + px(20.0)),
        Modifiers::none(),
    );
    wait(cx, "the card asks", |cx| w.asked(cx));
    click(cx, "ai-consent-not-now");
    assert_eq!(f.stored().cards[0].status, CardStatus::Open);

    // A comment handed over.
    let comment = f.comment();
    let (went, again) = (Arc::new(AtomicBool::new(false)), comment.clone());
    let went_on = went.clone();
    let ready = cx.update(|_, cx| {
        agent_bridge::ready(
            move |cx| {
                went_on.store(true, Ordering::SeqCst);
                agent_bridge::dispatch(again, cx).unwrap();
            },
            cx,
        )
    });
    assert!(!ready);
    wait(cx, "the comment asks", |cx| w.asked(cx));
    click(cx, "ai-consent-not-now");
    draw(cx);
    assert!(!went.load(Ordering::SeqCst));

    // A side chat asks its question from its own composer, which keeps it.
    panel.update_in(cx, |panel, window, cx| {
        panel.start_side(Some("旁边问一句".into()), window, cx)
    });
    wait(cx, "the side chat asks", |cx| w.asked(cx));
    click(cx, "ai-consent-not-now");
    assert_eq!(written(&panel, cx), "旁边问一句");
    assert_eq!(service.count(), before, "the author's own presses");

    // Straight from the controller. Each start would also have the
    // conversation named.
    let config = w.config(cx);
    let start = |conversation: ConversationId| Start {
        config: config.clone(),
        book: f.book.clone(),
        conversation,
        input: "没问就发".into(),
        skills: Vec::new(),
    };
    // `runs`: how many the conversation has with this one, which failed.
    let refused = |cx: &mut VisualTestContext, id: &ConversationId, runs: usize, what: &str| {
        wait(cx, what, |_| {
            controller.snapshot(&f.book, id).is_ok_and(|s| {
                s.runs.len() == runs && s.runs.last().unwrap().state == State::Failed
            })
        });
        w.idle(cx);
        assert_eq!(service.count(), before, "{what}");
    };
    let fresh = ConversationId::new_v7();
    controller.start(start(fresh.clone())).unwrap();
    refused(cx, &fresh, 1, "a new conversation");
    controller.start(start(conversation.clone())).unwrap();
    refused(cx, &conversation, 2, "the next message");
    let handed = cx
        .update(|_, cx| agent_bridge::dispatch(comment, cx))
        .unwrap();
    refused(cx, &handed.parse().unwrap(), 1, "a comment");
    // What a long task goes on with.
    let chain = dr_agent::long_task::Store::new(f.lib.library().clone())
        .chain_for_session(&session)
        .unwrap()
        .unwrap();
    block_on(controller.resume_job(conversation.clone(), chain, config.clone(), None)).unwrap();
    refused(cx, &conversation, 3, "a task resumed");
    let id = f.stored().cards[0].card.id.clone();
    let now = chrono::Utc::now().timestamp_millis();
    let started = block_on(controller.open_suggestion(f.book.clone(), id, config, now)).unwrap();
    refused(cx, &started, 1, "a card");
    close(&w, cx, &f);
}

/// RMS-023: with no model connected, 「交给 Agent」 on a comment did nothing at
/// all. It opens the Agent, where one is connected.
#[gpui::test]
fn a_comment_handed_over_with_nothing_connected_opens_the_agent(cx: &mut TestAppContext) {
    let (f, service) = (Fixture::new(), Service::new());
    let credentials = Credentials::new(Arc::new(SecretStore::in_memory()));
    let (w, cx) = open(cx, &f, &service, credentials, settings(false));
    assert!(cx.update(|_, cx| dr_view_agent::panels(cx).is_empty()));
    let went = Arc::new(AtomicBool::new(false));
    let went_on = went.clone();
    let ready =
        cx.update(|_, cx| agent_bridge::ready(move |_| went_on.store(true, Ordering::SeqCst), cx));
    assert!(!ready, "what was written stays with the comment");
    wait(cx, "the Agent", |cx| {
        cx.update(|_, cx| !dr_view_agent::panels(cx).is_empty())
    });
    assert!(!w.asked(cx), "there is no one to agree to yet");
    assert!(!went.load(Ordering::SeqCst));
    assert_eq!(service.count(), 0);
    close(&w, cx, &f);
}

/// Project Home coming to the front looks at what was written by itself. It
/// neither does so nor asks while the author has not agreed, and a look
/// that is asked for anyway is given back: no failure on the page, and it
/// does not count against the 90 minutes.
#[gpui::test]
fn home_does_not_look_and_does_not_ask(cx: &mut TestAppContext) {
    let (f, service) = (Fixture::new(), Service::new());
    let (w, cx) = open(cx, &f, &service, stored_key(), settings(true));
    wait(cx, "Home was opened", |_| {
        f.stored().last_opened_ms.is_some()
    });
    w.idle(cx);
    assert!(!w.asked(cx));
    assert_eq!(service.count(), 0);
    assert_eq!(f.stored().last_attempt_ms, None);

    let config = w.config(cx);
    let now = chrono::Utc::now().timestamp_millis();
    w.look(&f, &config, now, cx);
    assert_eq!(service.count(), 0);
    let stored = f.stored();
    assert!(stored.active.is_none() && stored.error.is_none());
    assert_eq!(stored.last_attempt_ms, None);

    // The same look, agreed to, does arrive.
    w.agree(cx);
    w.look(&f, &config, now, cx);
    assert_eq!(service.count(), 1);
    assert_eq!(f.stored().cards.len(), 1);
    close(&w, cx, &f);
}

/// A key saved in Settings is asked about there and then; its row says how
/// things stand and takes it back; removing the key takes it along.
#[gpui::test]
fn settings_asks_once_connected_and_takes_it_back(cx: &mut TestAppContext) {
    let (f, service) = (Fixture::new(), Service::new());
    let credentials = Credentials::new(Arc::new(SecretStore::in_memory()));
    let (w, cx) = open(cx, &f, &service, credentials, settings(false));
    cx.update(|window, cx| dr_shell::settings::open_section(registry::Section::Models, window, cx));
    click(cx, "connection-row-deepseek");
    cx.simulate_input("synthetic-consent-key");
    cx.simulate_keystrokes("enter");
    wait(cx, "asked once connected", |cx| w.asked(cx));
    let seen = service.seen();
    assert_eq!(seen.len(), 1, "the check of the key alone");
    assert!(seen[0].to_string().contains("Return exactly OK."));
    assert!(!seen[0].to_string().contains(f.book.as_str()));
    click(cx, "ai-consent-not-now");
    wait(cx, "the row, not agreed", |cx| {
        !w.asked(cx) && cx.debug_bounds("consent-ask-deepseek").is_some()
    });
    assert_eq!(kept(cx), None);
    assert_eq!(
        w.connections
            .read_with(cx, |c, _| c.readiness(Provider::Deepseek)),
        Readiness::Ready
    );

    click(cx, "consent-ask-deepseek");
    wait(cx, "asked from its row", |cx| w.asked(cx));
    click(cx, "ai-consent-agree");
    wait(cx, "the row, agreed", |cx| {
        !w.asked(cx) && cx.debug_bounds("consent-withdraw-deepseek").is_some()
    });
    assert!(kept(cx).unwrap()["deepseek"].is_object());
    click(cx, "consent-withdraw-deepseek");
    assert_eq!(kept(cx), None);
    assert_eq!(
        w.connections.read_with(cx, |c, _| c.consent_wanted()),
        Some(deepseek()),
        "the next thing sent asks"
    );

    w.agree(cx);
    w.connections
        .update(cx, |c, cx| c.remove_key(Provider::Deepseek, cx));
    wait(cx, "the key gone", |cx| {
        w.connections
            .read_with(cx, |c, _| c.readiness(Provider::Deepseek))
            == Readiness::Missing
    });
    assert_eq!(kept(cx), None);
    assert!(!w.connections.read_with(cx, |c, _| c.consented(&deepseek())));
    close(&w, cx, &f);
}

/// ACC-012: another account's key, agreed to on this device, waits for
/// whoever signed in now to say whether to go on with it. Until then
/// nothing leaves with it, nor to a server of theirs; 「全部移除」 takes the
/// key and the server along. The agreement is not whoever signed in now's:
/// it is asked for again.
#[gpui::test]
fn what_another_account_left_sends_nothing_and_can_be_removed(cx: &mut TestAppContext) {
    use dr_shell::left_over;
    let (f, service) = (Fixture::new(), Service::new());
    let mut settings = settings(true);
    settings.set_device_memory(
        dr_view_agent::local::SERVERS_KEY,
        Some(json!([{
            "id": "synthetic-server", "base_url": "http://localhost:9", "label": "Theirs",
            "has_key": true, "models": [{"id": "m"}],
        }])),
    );
    let store = Arc::new(SecretStore::in_memory());
    store.set("byok.deepseek", "synthetic-consent-key").unwrap();
    store
        .set("byok.local.synthetic-server", "synthetic-server-key")
        .unwrap();
    let credentials = Credentials::new(store.clone());
    let (w, cx) = open(cx, &f, &service, credentials, settings);
    w.agree(cx);
    let config = w.config(cx);
    cx.update(|_, cx| left_over::hold(true, cx));
    cx.run_until_parked();
    assert_eq!(kept(cx), None, "the other account's agreement");
    assert!(
        w.connections
            .read_with(cx, |c, _| c.agreed_run_config())
            .is_none(),
        "nothing runs by itself"
    );
    let now = chrono::Utc::now().timestamp_millis();
    w.look(&f, &config, now, cx);
    w.connections
        .update(cx, |c, cx| c.retest(Provider::Deepseek, cx));
    wait(cx, "the check of the key", |cx| {
        w.connections.read_with(cx, |c, _| c.operation.is_none())
    });
    assert_eq!(service.count(), 0, "not even a check of the key");

    let there = |cx: &mut VisualTestContext| {
        let looked = cx.update(|_, cx| left_over::there(cx));
        cx.foreground_executor().block_test(looked)
    };
    assert_eq!(there(cx), ["模型密钥"]);
    let removed = cx.update(|_, cx| left_over::remove_all(cx));
    assert!(cx.foreground_executor().block_test(removed));
    assert!(there(cx).is_empty());
    assert_eq!(store.get("byok.deepseek").unwrap(), None);
    assert_eq!(store.get("byok.local.synthetic-server").unwrap(), None);
    assert_eq!(kept(cx), None);
    w.connections.read_with(cx, |c, _| {
        assert!(c.local_servers().is_empty());
        assert_eq!(c.readiness(Provider::Deepseek), Readiness::Missing);
    });

    // Kept instead, it goes on once whoever signed in agrees.
    cx.update(|_, cx| left_over::hold(false, cx));
    store.set("byok.deepseek", "synthetic-consent-key").unwrap();
    let ask = |cx: &mut VisualTestContext| {
        w.look(&f, &config, now, cx);
        cx.run_until_parked();
    };
    ask(cx);
    assert_eq!(service.count(), 0);
    w.agree(cx);
    ask(cx);
    assert_eq!(service.count(), 1);
    close(&w, cx, &f);
}

/// What is remembered counts for the provider and the words it was given
/// for: agreed to in the words in use now, it is not asked again after a
/// start; agreed to in older words, it is.
#[gpui::test]
fn older_words_are_asked_about_again(cx: &mut TestAppContext) {
    let (f, service) = (Fixture::new(), Service::new());
    let mut settings = settings(false);
    settings.set_device_memory(
        consent::KEEP,
        Some(json!({
            "deepseek": {"at": 1, "version": consent::VERSION - 1},
            "anthropic": {"at": 1, "version": consent::VERSION},
        })),
    );
    let (w, cx) = open(cx, &f, &service, stored_key(), settings);
    w.connections.read_with(cx, |c, _| {
        assert!(c.consented(&Recipient::Provider(Provider::Anthropic)));
        assert!(!c.consented(&deepseek()));
        assert!(!c.consented(&Recipient::Provider(Provider::Openai)));
        assert_eq!(c.consent_wanted(), Some(deepseek()));
    });
    let panel = w.panel(cx);
    write(&panel, "换了说法", cx);
    cx.simulate_keystrokes("enter");
    wait(cx, "asked in the new words", |cx| w.asked(cx));
    assert_eq!(service.count(), 0);
    click(cx, "ai-consent-agree");
    w.idle(cx);
    let kept = kept(cx).unwrap();
    assert_eq!(kept["deepseek"]["version"], consent::VERSION);
    assert!(kept["anthropic"].is_object());
    close(&w, cx, &f);
}

const PHONE: (f32, f32) = (393.0, 852.0);

fn finger(cx: &mut VisualTestContext, phase: gpui::TouchPhase, at: gpui::Point<gpui::Pixels>) {
    let touch = gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase,
        position: at,
        ..Default::default()
    };
    cx.update(|window, cx| window.dispatch_event(gpui::PlatformInput::Touch(touch), cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    wait(cx, selector, |cx| cx.debug_bounds(selector).is_some());
    let at = cx.debug_bounds(selector).unwrap().center();
    finger(cx, gpui::TouchPhase::Started, at);
    finger(cx, gpui::TouchPhase::Ended, at);
}

/// On a phone it is a card at the foot, all of it on the screen, with
/// buttons a finger finds; a tap off it is a no.
#[gpui::test]
fn on_a_phone_the_question_is_a_card_at_the_foot(cx: &mut TestAppContext) {
    let (f, service) = (Fixture::new(), Service::new());
    cx.update(|cx| dr_ui::touch::set_phone(true, cx));
    let (w, cx) = open(cx, &f, &service, stored_key(), settings(false));
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    cx.simulate_resize(size(px(PHONE.0), px(PHONE.1)));
    w.ws.update_in(cx, |ws, window, cx| {
        ws.right.panes.reveal(RightTab::Companion);
        ws.stand_at(Stand::Side(Side::Right), window, cx);
    });
    let panel = w.panel(cx);
    write(&panel, "手机上问一句", cx);
    panel.update(cx, |panel, cx| panel.send(cx));
    wait(cx, "the card", |cx| w.asked(cx));
    for part in [
        "ai-consent-about",
        "ai-consent-privacy",
        "ai-consent-not-now",
        "ai-consent-agree",
    ] {
        let at = cx.debug_bounds(part).unwrap();
        assert!(
            at.left() >= px(0.0)
                && at.right() <= px(PHONE.0)
                && at.top() >= px(0.0)
                && at.bottom() <= px(PHONE.1),
            "{part}: {at:?}"
        );
    }
    for button in ["ai-consent-not-now", "ai-consent-agree"] {
        assert!(cx.debug_bounds(button).unwrap().size.height >= px(40.0));
    }
    let off = point(px(200.0), px(70.0));
    finger(cx, gpui::TouchPhase::Started, off);
    finger(cx, gpui::TouchPhase::Ended, off);
    wait(cx, "no", |cx| !w.asked(cx));
    assert_eq!(written(&panel, cx), "手机上问一句");
    assert_eq!(service.count(), 0);
    panel.update(cx, |panel, cx| panel.send(cx));
    wait(cx, "the card again", |cx| w.asked(cx));
    tap(cx, "ai-consent-agree");
    wait(cx, "sent", |_| service.count() >= 1);
    w.idle(cx);
    assert_eq!(written(&panel, cx), "");
    close(&w, cx, &f);
}
