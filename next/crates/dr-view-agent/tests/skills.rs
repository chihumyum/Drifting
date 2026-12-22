//! Imported Skills in the in-app Agent (`docs/rust-rewrite/skills.md` §4,
//! §7): the list and `read_skill` only in a book with a Skill on, the
//! model reading one, and the Skills an author names read before the model
//! is asked. The App's tools (`CompanionTools`), the real runtime and a
//! scripted driver; every Skill is synthetic, written by the test itself.

use std::sync::Arc;

use dr_agent::driver::scripted::{ScriptedDriver, Step};
use dr_agent::{
    DriverEvent, Event, FinishReason, ModelCapabilities, NamedSkill, Options, Provider, RunConfig,
    Runtime, Start, State, ToolCall, ToolExecutor as _, ToolStatus, conversation, events,
};
use dr_model::conversation::ConversationEntryKind;
use dr_model::id::{BookId, ConversationId, SkillId};
use dr_store::Library;
use dr_testkit::seed::{self, Preset};
use dr_view_agent::tools::CompanionTools;
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use serde_json::{Value, json};

const BODY: &str = "# 去 AI 味\n\n少用排比，删掉空洞的总结。\n";

struct Fixture {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: BookId,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path().join("lib"), library_options("skills")).unwrap();
        let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
        let book = seeded.books[0].book_id().clone();
        seeded.write_to(&lib).unwrap();
        let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
        ws.set_auto_links(false);
        Self {
            _dir: dir,
            ws,
            book,
        }
    }

    fn call(&self, name: &str, input: Value) -> Value {
        self.ws.call(&Actor::User, name, input).unwrap()["output"].clone()
    }

    /// Import a Skill `name` (with an attached file and a script left out).
    fn skill(&self, name: &str, description: &str) -> SkillId {
        let folder = self._dir.path().join("sources").join(name);
        std::fs::create_dir_all(folder.join("refs")).unwrap();
        std::fs::create_dir_all(folder.join("scripts")).unwrap();
        let md = format!("---\nname: {name}\ndescription: {description}\n---\n{BODY}");
        std::fs::write(folder.join("SKILL.md"), md).unwrap();
        std::fs::write(folder.join("refs/套话.md"), "- 综上所述\n").unwrap();
        std::fs::write(folder.join("scripts/check.py"), "print(1)\n").unwrap();
        let out = self.call("skill.import", json!({ "path": folder }));
        assert_eq!(out["outcome"], "imported", "{out}");
        SkillId::parse(out["skill"]["id"].as_str().unwrap()).unwrap()
    }

    fn runtime(&self, scripts: Vec<Vec<Step>>) -> (Runtime, Arc<ScriptedDriver>) {
        let driver = Arc::new(ScriptedDriver::new(scripts));
        let runtime = Runtime::new(
            self.ws.clone(),
            driver.clone(),
            Arc::new(CompanionTools::default()),
            Options::default(),
        )
        .unwrap();
        (runtime, driver)
    }
}

fn config() -> RunConfig {
    let mut c = RunConfig::new(Provider::Openai, "synthetic-model");
    c.capabilities = Some(ModelCapabilities {
        context_window: Some(262_144),
        ..Default::default()
    });
    c
}

fn start(book: &BookId, input: &str, skills: Vec<NamedSkill>) -> Start {
    Start {
        config: config(),
        book: book.clone(),
        conversation: ConversationId::new_v7(),
        input: input.into(),
        skills,
    }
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

fn tool_names(request: &dr_agent::DriverRequest) -> Vec<String> {
    request.tools.iter().map(|t| t.name.clone()).collect()
}

/// The request's state and local context (the pins, after the book's
/// structure).
fn pins(request: &dr_agent::DriverRequest) -> String {
    request.conversation[1].payload["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn ask_once(f: &Fixture, book: &BookId) -> dr_agent::DriverRequest {
    let (runtime, driver) = f.runtime(vec![reply("好。")]);
    let run = runtime
        .start(start(book, "看看这一章。", Vec::new()))
        .unwrap();
    assert_eq!(run.join().unwrap(), State::Completed);
    let request = driver.requests().remove(0);
    drop(runtime);
    request
}

#[test]
fn only_a_book_with_a_skill_on_gets_the_list_and_read_skill() {
    let f = Fixture::new();
    let other = BookId::parse(
        f.call("project.create", json!({"name": "第二本"}))["id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();

    let none = ask_once(&f, &f.book);
    assert!(!tool_names(&none).contains(&"read_skill".to_owned()));
    assert!(!pins(&none).contains("IMPORTED_SKILLS"));

    let id = f.skill("去 AI 味", "改稿时去掉套话和排比。");
    let on = ask_once(&f, &f.book);
    assert_eq!(tool_names(&on).last().unwrap(), "read_skill");
    assert_eq!(
        tool_names(&on).len(),
        tool_names(&none).len() + 1,
        "one tool more, nothing else"
    );
    let listed = pins(&on);
    assert!(
        listed.contains(dr_agent::skills::CONTEXT_SOURCE),
        "{listed}"
    );
    assert!(
        listed.contains("- 去 AI 味: 改稿时去掉套话和排比。"),
        "{listed}"
    );
    assert!(
        !listed.contains("少用排比"),
        "only the name and the description"
    );

    f.call(
        "skill.set_on",
        json!({"book": f.book, "skill": id, "on": false}),
    );
    let off = ask_once(&f, &f.book);
    assert_eq!(tool_names(&off), tool_names(&none));
    assert!(!pins(&off).contains("IMPORTED_SKILLS"));
    let elsewhere = ask_once(&f, &other);
    assert!(tool_names(&elsewhere).contains(&"read_skill".to_owned()));
    assert!(pins(&elsewhere).contains("去 AI 味"));

    // Neither the tools every run (and MCP) shares nor the book's catalog
    // has it.
    let shared = CompanionTools::default();
    assert!(!shared.descriptors().iter().any(|d| d.name == "read_skill"));
    f.ws.shutdown().unwrap();
}

#[test]
fn the_model_opens_a_skill_and_an_attached_file() {
    let f = Fixture::new();
    f.skill("去 AI 味", "改稿时去掉套话和排比。");
    let read = |id: &str, args: Value| {
        Step::Event(DriverEvent::ToolCall(ToolCall {
            id: id.into(),
            name: "read_skill".into(),
            arguments: args,
        }))
    };
    let (runtime, _driver) = f.runtime(vec![
        vec![
            read("r1", json!({})),
            read("r2", json!({"name": "去 AI 味"})),
            read("r3", json!({"name": "去 AI 味", "file": "refs/套话.md"})),
            read(
                "r4",
                json!({"name": "去 AI 味", "file": "scripts/check.py"}),
            ),
            read("r5", json!({"name": "打斗戏"})),
            Step::Event(DriverEvent::Finish(FinishReason::Tools)),
        ],
        reply("读完了。"),
    ]);
    let run = runtime
        .start(start(&f.book, "改改这段。", Vec::new()))
        .unwrap();
    let session = run.session.clone();
    assert_eq!(run.join().unwrap(), State::Completed);
    let results: Vec<_> = events(f.ws.library(), &session, 0)
        .unwrap()
        .into_iter()
        .filter_map(|row| match row.event {
            Event::ToolFinished { result } => Some((result.call, result.status, result.output)),
            _ => None,
        })
        .collect();
    let by = |id: &str| results.iter().find(|r| r.0 == id).unwrap().clone();
    assert_eq!(
        by("r1").2,
        json!({"skills": [{"name": "去 AI 味", "description": "改稿时去掉套话和排比。"}]})
    );
    let opened = by("r2").2;
    assert_eq!(opened["instructions"], BODY);
    assert_eq!(opened["files"], json!(["refs/套话.md"]));
    assert_eq!(opened["not_imported"], json!(["scripts/check.py"]));
    assert_eq!(by("r3").2["text"], "- 综上所述\n");
    assert_eq!(by("r4").1, ToolStatus::Error);
    assert_eq!(by("r4").2["error"]["code"], "not_imported");
    assert_eq!(by("r5").1, ToolStatus::Error);
    assert_eq!(by("r5").2["error"]["message"], "no such skill");
    drop(runtime);
    f.ws.shutdown().unwrap();
}

#[test]
fn a_named_skill_is_read_before_the_model_is_asked() {
    let f = Fixture::new();
    let named = f.skill("去 AI 味", "改稿时去掉套话和排比。");
    let off = f.skill("打斗戏", "写打斗。");
    f.call(
        "skill.set_on",
        json!({"book": f.book, "skill": off, "on": false}),
    );
    // Renamed after the author picked it: it is read by what it is now.
    f.call("skill.update", json!({"skill": named, "name": "去套话"}));
    let (runtime, driver) = f.runtime(vec![
        vec![
            Step::Event(DriverEvent::ToolCall(ToolCall {
                id: "own".into(),
                name: "read_skill".into(),
                arguments: json!({}),
            })),
            Step::Event(DriverEvent::Finish(FinishReason::Tools)),
        ],
        reply("照这份改。"),
    ]);
    let picked = vec![
        NamedSkill {
            id: named.clone(),
            name: "去 AI 味".into(),
        },
        NamedSkill {
            id: off.clone(),
            name: "打斗戏".into(),
        },
    ];
    let start = start(&f.book, "按这个改第一章。", picked.clone());
    let conversation_id = start.conversation.clone();
    let run = runtime.start(start).unwrap();
    let session = run.session.clone();
    assert_eq!(run.join().unwrap(), State::Completed);

    // Real calls, journaled like the model's (the first request below
    // already carries their results).
    let log = events(f.ws.library(), &session, 0).unwrap();
    let at = |pred: &dyn Fn(&Event) -> bool| log.iter().position(|row| pred(&row.event)).unwrap();
    let message = at(&|e| matches!(e, Event::UserMessage { skills, .. } if *skills == picked));
    let runtime_message =
        at(&|e| matches!(e, Event::AssistantMessage { message } if message.runtime));
    // Read side by side, as the model's reads are: each result is matched
    // to its call by the name it asked for, not by where it landed.
    let asked = |id: &str| {
        log.iter().find_map(|row| match &row.event {
            Event::ToolProposed { call } if call.id == id => {
                call.arguments["name"].as_str().map(str::to_owned)
            }
            _ => None,
        })
    };
    let finished: Vec<_> = log
        .iter()
        .enumerate()
        .filter_map(|(i, row)| match &row.event {
            Event::ToolFinished { result } if result.call.starts_with("named-skill-") => {
                Some((i, asked(&result.call), result.status, result.output.clone()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(finished.len(), 2);
    assert!(message < runtime_message && finished.iter().all(|(i, ..)| *i > runtime_message));
    let read = |name: &str| {
        finished
            .iter()
            .find(|(_, asked, ..)| asked.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("{name} was read"))
    };
    assert_eq!(read("去套话").2, ToolStatus::Success);
    assert_eq!(read("去套话").3["name"], "去套话");
    assert_eq!(read("去套话").3["instructions"], BODY);
    assert_eq!(read("打斗戏").2, ToolStatus::Error, "off in this book");
    assert_eq!(read("打斗戏").3["error"]["message"], "no such skill");

    // The conversation keeps them as calls (the panel's `read_skill` rows)
    // and the author's message keeps what it named.
    let kept = conversation(f.ws.library(), &conversation_id).unwrap();
    assert_eq!(kept[0].kind, ConversationEntryKind::User);
    assert_eq!(dr_agent::skills::payload_skills(&kept[0].payload), picked);
    assert_eq!(kept[0].payload["text"], "按这个改第一章。");
    assert_eq!(kept[1].payload["runtime"], true);
    assert_eq!(kept[1].payload["blocks"][0]["call"]["name"], "read_skill");
    assert_eq!(kept[2].kind, ConversationEntryKind::ToolResult);

    // No request shows them as calls: their results are in the author's
    // message, in this run's every request; the model's own call stays one.
    let requests = driver.requests();
    assert_eq!(requests.len(), 2);
    for (n, request) in requests.iter().enumerate() {
        let author: Vec<_> = request
            .conversation
            .iter()
            .filter(|e| e.kind == ConversationEntryKind::User)
            .collect();
        assert_eq!(author.len(), 1);
        let text = author[0].payload["text"].as_str().unwrap();
        assert!(text.starts_with("按这个改第一章。"), "{text}");
        assert!(text.contains("少用排比"), "{text}");
        assert!(text.contains("no such skill"), "{text}");
        let calls: Vec<_> = request
            .conversation
            .iter()
            .filter(|e| e.kind == ConversationEntryKind::Assistant)
            .flat_map(|e| e.payload["blocks"].as_array().unwrap().clone())
            .filter_map(|b| b["call"]["id"].as_str().map(str::to_owned))
            .collect();
        let results = request
            .conversation
            .iter()
            .filter(|e| e.kind == ConversationEntryKind::ToolResult)
            .count();
        let own: &[&str] = if n == 0 { &[] } else { &["own"] };
        assert_eq!(calls, own, "request {n}");
        assert_eq!(results, own.len(), "request {n}");
    }
    drop(runtime);
    f.ws.shutdown().unwrap();
}

#[test]
fn a_named_skill_in_a_book_with_none_on_reads_nothing() {
    let f = Fixture::new();
    let id = f.skill("去 AI 味", "改稿时去掉套话和排比。");
    f.call(
        "skill.set_on",
        json!({"book": f.book, "skill": id, "on": false}),
    );
    let (runtime, driver) = f.runtime(vec![reply("好。")]);
    let picked = vec![NamedSkill {
        id,
        name: "去 AI 味".into(),
    }];
    let run = runtime
        .start(start(&f.book, "改改。", picked.clone()))
        .unwrap();
    let session = run.session.clone();
    assert_eq!(run.join().unwrap(), State::Completed);
    let log = events(f.ws.library(), &session, 0).unwrap();
    assert!(
        !log.iter()
            .any(|row| matches!(row.event, Event::ToolProposed { .. }))
    );
    let request = &driver.requests()[0];
    assert!(!tool_names(request).contains(&"read_skill".to_owned()));
    assert_eq!(
        request.conversation.last().unwrap().payload["text"],
        "改改。"
    );
    drop(runtime);
    f.ws.shutdown().unwrap();
}
