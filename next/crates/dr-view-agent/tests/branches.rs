//! Branches and side chats (`m27-conversation-schema.md` 「分支与旁聊」) and
//! the drafts a conversation keeps, through the panel's service with an
//! offline driver. Prose comes from F8's seed.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use dr_agent::{
    driver::scripted::{ScriptedDriver, Step},
    *,
};
use dr_model::{
    conversation::ConversationEntryKind,
    id::{BookId, ConversationId},
};
use dr_store::Library;
use dr_testkit::seed::{self, Preset};
use dr_view_agent::{
    controller::AgentController,
    state::{ChatSnapshot, MessageContent},
    tools::CompanionTools,
};
use dr_workspace::{Workspace, WorkspaceOptions, library_options};
use futures::executor::block_on;
use serde_json::{Value, json};

struct Fixture {
    _dir: tempfile::TempDir,
    book: BookId,
    driver: Arc<ScriptedDriver>,
    controller: AgentController,
    ws: Workspace,
}

impl Fixture {
    fn new(scripts: Vec<Vec<Step>>) -> Self {
        let driver = Arc::new(ScriptedDriver::new(scripts));
        Self::build(driver.clone(), driver)
    }

    /// `driver` answers what `through` hands it.
    fn build(driver: Arc<ScriptedDriver>, through: Arc<dyn Driver>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path(), library_options("m31-branches")).unwrap();
        let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
        let book = seeded.books[0].book_id().clone();
        seeded.write_to(&lib).unwrap();
        let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
        let controller =
            AgentController::new(ws.clone(), through, Arc::new(CompanionTools::default())).unwrap();
        Self {
            _dir: dir,
            book,
            driver,
            controller,
            ws,
        }
    }

    fn start(&self, conversation: &ConversationId, input: &str) -> String {
        let mut config = RunConfig::new(Provider::Openai, "synthetic-model");
        config.capabilities = Some(ModelCapabilities {
            context_window: Some(262_144),
            ..Default::default()
        });
        self.controller
            .start(Start {
                skills: Vec::new(),
                config,
                book: self.book.clone(),
                conversation: conversation.clone(),
                input: input.into(),
            })
            .unwrap()
    }

    fn say(&self, conversation: &ConversationId, input: &str) -> String {
        let session = self.start(conversation, input);
        wait(|| self.controller.active_count() == 0);
        session
    }

    fn snapshot(&self, conversation: &ConversationId) -> ChatSnapshot {
        self.controller.snapshot(&self.book, conversation).unwrap()
    }

    /// What the last request told the model, as text.
    fn asked(&self) -> String {
        let requests = self.driver.requests();
        serde_json::to_string(&requests.last().unwrap().conversation).unwrap()
    }
}

fn wait(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(5));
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

fn calls(calls: &[(&str, &str, Value)]) -> Vec<Step> {
    calls
        .iter()
        .map(|(id, name, arguments)| {
            Step::Event(DriverEvent::ToolCall(ToolCall {
                id: (*id).into(),
                name: (*name).into(),
                arguments: arguments.clone(),
            }))
        })
        .chain([Step::Event(DriverEvent::Finish(FinishReason::Tools))])
        .collect()
}

fn said(snapshot: &ChatSnapshot) -> Vec<&str> {
    snapshot
        .messages
        .iter()
        .filter_map(|m| match &m.content {
            MessageContent::User { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_branch_goes_on_from_its_turn_and_leaves_the_other_as_it_was() {
    let f = Fixture::new(vec![reply("答一"), reply("答二"), reply("答三")]);
    let main = ConversationId::new_v7();
    let first = f.say(&main, "问一");
    f.say(&main, "问二");
    f.controller
        .rename_conversation(&f.book, &main, "作者起的名")
        .unwrap();
    let before = f.snapshot(&main);
    assert!(before.origin.is_none());

    let branch = f
        .controller
        .begin_branch(&f.book, &main, Some((&first, 1)), false)
        .unwrap();
    let begun = f.snapshot(&branch);
    assert_eq!(said(&begun), ["问一"], "all of it shows, up to that turn");
    assert!(begun.runs.is_empty(), "receipts and usage stay behind");
    let origin = begun.origin.unwrap();
    assert_eq!((&origin.conversation, origin.side), (&main, false));

    f.say(&branch, "换个问法");
    let asked = f.asked();
    assert!(asked.contains("答一") && !asked.contains("问二"));
    assert!(!asked.contains("SIDE_CHAT"));
    assert_eq!(said(&f.snapshot(&branch)), ["问一", "换个问法"]);
    assert_eq!(f.snapshot(&main).entries, before.entries);

    let list = f.controller.list(&f.book).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].id, branch, "the newest first");
    assert_eq!(list[0].title, "作者起的名");
    assert!(list[0].branch && !list[1].branch, "and says it is a branch");
    assert!(list[0].last_created_ms > 0);
    // Either goes without the other.
    f.controller.delete_conversation(&f.book, &main).unwrap();
    assert_eq!(f.controller.list(&f.book).unwrap().len(), 1);
    assert_eq!(said(&f.snapshot(&branch)).len(), 2);
    block_on(f.controller.close()).unwrap();
}

/// AGT-039, X-agt2-8, X-agt2-9: a deleted conversation is gone from the
/// library with the images sent in it, not only from the history: it does
/// not go out with the project's file, and nothing opens it again.
#[test]
fn a_deleted_conversation_leaves_nothing_behind() {
    let f = Fixture::new(vec![reply("答一"), reply("答二"), reply("答三")]);
    let ids = [(); 3].map(|()| ConversationId::new_v7());
    for (id, words) in ids.iter().zip(["暗号甲", "暗号乙", "暗号丙"]) {
        f.say(id, words);
    }
    let lib = f.ws.library();
    let doc = |id: &ConversationId| format!("conversation:{id}");
    let images = |id: &ConversationId| lib.paths().root.join("agent-images").join(id.as_str());
    for id in &ids {
        std::fs::create_dir_all(images(id)).unwrap();
        std::fs::write(images(id).join("sent.png"), b"synthetic").unwrap();
    }
    let gone = |id: &ConversationId| {
        let sessions = lib.agent_sessions(Some(f.book.as_str())).unwrap();
        // What was asked is kept in the records of its request too.
        let kept = lib.local_entries("agent.task.chains", None).unwrap();
        let members = lib.local_entries("agent.task.members", None).unwrap();
        lib.doc_info(&doc(id)).unwrap().is_none()
            && kept.iter().all(|e| !e.value.contains(id.as_str()))
            && members.len() == kept.len()
            && !images(id).exists()
            && sessions.iter().all(|s| s.conversation != doc(id))
    };
    f.controller
        .rename_conversation(&f.book, &ids[0], "起的名")
        .unwrap();
    f.controller.delete_conversation(&f.book, &ids[0]).unwrap();
    assert!(gone(&ids[0]) && !gone(&ids[1]));
    assert!(f.controller.is_deleted(&ids[0]) && !f.controller.is_deleted(&ids[1]));

    // One being read as it is deleted is out of the history at once, and
    // goes at the next start.
    let read = lib
        .open_doc(&doc(&ids[1]), dr_store::OpenDoc::Existing)
        .unwrap();
    f.controller.delete_conversation(&f.book, &ids[1]).unwrap();
    let listed = f.controller.list(&f.book).unwrap();
    assert_eq!(listed.len(), 1);
    assert!(!gone(&ids[1]) && f.controller.is_deleted(&ids[1]));
    drop(read);
    block_on(f.controller.close()).unwrap();
    let again = AgentController::new(
        f.ws.clone(),
        f.driver.clone(),
        Arc::new(CompanionTools::default()),
    )
    .unwrap();
    assert!(gone(&ids[1]) && !gone(&ids[2]));
    assert_eq!(again.clear_history(&f.book).unwrap(), 1);
    assert!(gone(&ids[2]));
    block_on(again.close()).unwrap();
}

#[test]
fn a_side_chat_can_be_asked_while_the_other_still_runs_and_shows_only_its_own() {
    let (release, blocked) = futures::channel::oneshot::channel();
    let f = Fixture::new(vec![
        reply("答一"),
        vec![
            Step::Wait(blocked),
            Step::Event(DriverEvent::TextDelta {
                index: 0,
                text: "答二".into(),
            }),
            Step::Event(DriverEvent::Finish(FinishReason::Complete)),
        ],
        reply("旁答"),
        reply("旁答二"),
    ]);
    let main = ConversationId::new_v7();
    f.say(&main, "问一");
    f.start(&main, "问二");
    wait(|| f.driver.requests().len() == 2);
    // Its last turn so far is the one still running.
    let side = f
        .controller
        .begin_branch(&f.book, &main, None, true)
        .unwrap();
    assert!(f.snapshot(&side).messages.is_empty());
    f.start(&side, "这个词什么意思");
    wait(|| !f.controller.is_conversation_active(&side));
    let asked = f.asked();
    assert!(asked.contains("答一") && asked.contains("SIDE_CHAT"));
    assert!(asked.contains(dr_agent::branch::SIDE_CHAT_NOTE));
    assert!(
        f.controller.is_conversation_active(&main),
        "nothing stopped the other"
    );
    release.send(()).unwrap();
    wait(|| f.controller.active_count() == 0);
    // It goes on like any conversation, and lists by its own first words.
    f.say(&side, "再说一句");
    let snapshot = f.snapshot(&side);
    assert_eq!(said(&snapshot), ["这个词什么意思", "再说一句"]);
    assert!(snapshot.origin.unwrap().side);
    let list = f.controller.list(&f.book).unwrap();
    let line = list.iter().find(|line| line.id == side).unwrap();
    assert_eq!(line.title, "这个词什么意思");
    assert_eq!(line.message_count, 4);
    assert!(line.origin.as_ref().is_some_and(|o| o.side));
    assert_eq!(said(&f.snapshot(&main)), ["问一", "问二"]);
    block_on(f.controller.close()).unwrap();
}

/// 「转为正式对话」: the same conversation, called as it was, whole, and no
/// longer told it is a side chat; also while it answers.
#[test]
fn a_side_chat_is_made_an_ordinary_conversation_while_it_answers() {
    let (release, blocked) = futures::channel::oneshot::channel();
    let f = Fixture::new(vec![
        reply("答一"),
        vec![
            Step::Wait(blocked),
            Step::Event(DriverEvent::TextDelta {
                index: 0,
                text: "旁答".into(),
            }),
            Step::Event(DriverEvent::Finish(FinishReason::Complete)),
        ],
        reply("接着答"),
    ]);
    let main = ConversationId::new_v7();
    f.say(&main, "问一");
    let side = f
        .controller
        .begin_branch(&f.book, &main, None, true)
        .unwrap();
    f.start(&side, "这个词什么意思");
    wait(|| f.driver.requests().len() == 2);
    assert!(f.asked().contains("SIDE_CHAT"));
    f.controller.promote_side_chat(&f.book, &side).unwrap();
    assert!(f.controller.is_conversation_active(&side), "it goes on");
    release.send(()).unwrap();
    wait(|| f.controller.active_count() == 0);
    let snapshot = f.snapshot(&side);
    assert_eq!(said(&snapshot), ["问一", "这个词什么意思"]);
    assert_eq!(snapshot.messages.len(), 4, "the answer came too");
    let list = f.controller.list(&f.book).unwrap();
    let line = list.iter().find(|line| line.id == side).unwrap();
    assert_eq!(line.title, "这个词什么意思", "not its first message now");
    assert!(!line.branch, "nor called a branch");
    assert!(line.origin.as_ref().is_some_and(|o| o.promoted && !o.side));

    f.say(&side, "那就照这个改");
    let asked = f.asked();
    assert!(!asked.contains("SIDE_CHAT"));
    assert!(asked.contains("答一") && asked.contains("旁答"));
    assert_eq!(said(&f.snapshot(&main)), ["问一"]);
    // The author's own name for it stays as well.
    f.controller
        .rename_conversation(&f.book, &side, "词义")
        .unwrap();
    f.controller.promote_side_chat(&f.book, &side).unwrap();
    let list = f.controller.list(&f.book).unwrap();
    assert_eq!(list.iter().find(|l| l.id == side).unwrap().title, "词义");
    block_on(f.controller.close()).unwrap();
}

#[test]
fn drafts_are_kept_with_the_conversation_and_go_with_a_branch() {
    let f = Fixture::new(vec![
        calls(&[
            (
                "a",
                "write_draft",
                json!({"title":"开头","text":"风起了。雨也来了。"}),
            ),
            (
                "b",
                "edit_draft",
                json!({"draft":"d1","old_text":"雨也来了","new_text":"雨还没来"}),
            ),
        ]),
        reply("写好了"),
        calls(&[
            ("c", "read_draft", json!({"draft":"d1"})),
            (
                "d",
                "edit_draft",
                json!({"draft":"d1","old_text":"没有的","new_text":"x"}),
            ),
            (
                "e",
                "write_draft",
                json!({"draft":"d1","title":"开头","text":"重写。"}),
            ),
        ]),
        reply("改好了"),
        reply("在分支里"),
    ]);
    let main = ConversationId::new_v7();
    let first = f.say(&main, "写一个开头");
    let drafts = dr_agent::drafts::of(&f.snapshot(&main).entries);
    assert_eq!(drafts.len(), 1);
    assert_eq!(
        (drafts[0].text.as_str(), drafts[0].revision),
        ("风起了。雨还没来。", 2),
        "calls of one message settle in order"
    );
    f.say(&main, "改一下");
    let snapshot = f.snapshot(&main);
    let results: Vec<_> = snapshot
        .entries
        .iter()
        .filter(|e| e.kind == ConversationEntryKind::ToolResult && e.session != first)
        .map(|e| (e.payload["status"].as_str().unwrap(), &e.payload["output"]))
        .collect();
    assert_eq!(results[0].1["text"], "风起了。雨还没来。");
    assert_eq!(results[1].0, "error");
    let drafts = dr_agent::drafts::of(&snapshot.entries);
    assert_eq!((drafts[0].text.as_str(), drafts[0].revision), ("重写。", 3));

    // A branch from the first turn has the draft as it was then.
    let branch = f
        .controller
        .begin_branch(&f.book, &main, Some((&first, 1)), false)
        .unwrap();
    f.say(&branch, "接着写");
    let drafts = dr_agent::drafts::of(&f.snapshot(&branch).entries);
    assert_eq!(drafts[0].text, "风起了。雨还没来。");
    block_on(f.controller.close()).unwrap();
}

/// The turns and the requests beside them go at once, each with answers of
/// its own.
struct Beside {
    turns: Arc<ScriptedDriver>,
    titles: Arc<ScriptedDriver>,
}

impl Driver for Beside {
    fn stream(
        &self,
        request: DriverRequest,
        cancel: Cancellation,
    ) -> futures::stream::BoxStream<'static, Result<DriverEvent>> {
        if request.purpose == RequestPurpose::SingleRequest {
            self.titles.stream(request, cancel)
        } else {
            self.turns.stream(request, cancel)
        }
    }
}

/// 2026-12-24 (the author): a conversation is named by its model beside the
/// turn, once it is clear what it is about; the author's own name stands; a
/// branch is asked about again.
#[test]
fn a_conversation_is_named_once_and_a_branch_gets_a_name_of_its_own() {
    let turns = ["你好", "看过了", "再看", "换一种", "接着换"].map(reply);
    let turns = Arc::new(ScriptedDriver::new(turns.into()));
    let asked = Arc::new(ScriptedDriver::new(vec![
        reply("NONE"),
        reply("「第一章的节奏」"),
        reply("结尾的写法"),
    ]));
    let f = Fixture::build(
        turns.clone(),
        Arc::new(Beside {
            turns,
            titles: asked.clone(),
        }),
    );
    f.controller.set_titles_enabled(true);
    let titles = |f: &Fixture| -> Vec<(ConversationId, String, bool)> {
        f.controller
            .list(&f.book)
            .unwrap()
            .into_iter()
            .map(|c| (c.id, c.title, c.branch))
            .collect()
    };
    let main = ConversationId::new_v7();
    let named = || asked.requests().len();
    f.say(&main, "你好");
    wait(|| named() == 1 && !f.controller.is_naming());
    assert_eq!(titles(&f)[0].1, "你好", "nothing to name yet");
    let first = f.say(&main, "看看第一章的节奏");
    wait(|| named() == 2 && !f.controller.is_naming());
    assert_eq!(titles(&f)[0].1, "第一章的节奏");
    let request = &asked.requests()[1];
    assert!(request.tools.is_empty());
    let text = request.conversation[0].payload["text"].as_str().unwrap();
    assert!(text.contains("你好") && text.contains("看看第一章的节奏"));
    f.say(&main, "再看一遍");
    wait(|| !f.controller.is_naming());
    assert_eq!(named(), 2, "it has its name");

    let branch = f
        .controller
        .begin_branch(&f.book, &main, Some((&first, 1)), false)
        .unwrap();
    assert_eq!(
        titles(&f)[0],
        (branch.clone(), "第一章的节奏".into(), true),
        "called as the other until it has its own"
    );
    f.say(&branch, "改问结尾怎么写");
    wait(|| named() == 3 && !f.controller.is_naming());
    assert_eq!(titles(&f)[0], (branch.clone(), "结尾的写法".into(), true));

    // The author's name is the name, as typed.
    f.controller
        .rename_conversation(&f.book, &branch, "我的叫法")
        .unwrap();
    f.say(&branch, "继续");
    wait(|| !f.controller.is_naming());
    assert_eq!(titles(&f)[0], (branch, "我的叫法".into(), false));
    assert_eq!(named(), 3);
    // Nothing of it is in the conversation or its usage.
    assert_eq!(f.snapshot(&main).messages.len(), 6);
    block_on(f.controller.close()).unwrap();
}

/// 「引用」: the drafts, what was changed, then what the replies name, each
/// the newest first. A thing a tool read counts when the reply says its
/// name; what that thing only points at does not.
#[test]
fn the_references_of_a_conversation_are_its_drafts_changes_and_mentions() {
    use dr_view_agent::references::{self, Section};
    let f = Fixture::new(vec![]);
    let call = |name: &str, mut input: Value| {
        input["book"] = json!(f.book.as_str());
        let out = f.ws.call(&dr_workspace::Actor::User, name, input).unwrap();
        out["output"].clone()
    };
    // An entry, and the level it lives in.
    let mut levels = call("entry.list", json!({})).as_array().cloned().unwrap();
    let (level, named, read) = loop {
        let level = levels.pop().expect("a level with two entries");
        let inside = call("entry.list", json!({"parent": level["id"]}));
        let inside = inside.as_array().unwrap();
        levels.extend(inside.iter().filter(|e| e["level"] == true).cloned());
        let mut plain = inside.iter().filter(|e| e["level"] != true);
        if let (Some(a), Some(b)) = (plain.next(), plain.next()) {
            break (level, a.clone(), b.clone());
        }
    };
    let id = |e: &Value| e["id"].as_str().unwrap().to_owned();
    let title = |e: &Value| e["title"].as_str().unwrap().to_owned();
    // The same seed again, now with what the model answers.
    let f = Fixture::new(vec![
        calls(&[
            (
                "read",
                "call_tool",
                json!({"name": "entry.get", "arguments": {"book": f.book.as_str(), "id": id(&read)}}),
            ),
            (
                "draft",
                "write_draft",
                json!({"title": "提纲", "text": "# 提纲\n\n- 先写河，再写人"}),
            ),
        ]),
        calls(&[(
            "write",
            "call_tool",
            json!({"name": "entry.update", "arguments": {
                "book": f.book.as_str(), "id": id(&read), "title": "改过的名字"}}),
        )]),
        reply(&format!(
            "[{}](drifting:entry/{}) 和改过的名字，都在{}里。[不在了](drifting:entry/{})",
            title(&named),
            id(&named),
            title(&level),
            ConversationId::new_v7(),
        )),
    ]);
    let main = ConversationId::new_v7();
    f.say(&main, "问一");
    let rows = references::read(&f.ws, f.book.as_str(), &f.snapshot(&main)).unwrap();
    let got: Vec<_> = rows
        .iter()
        .map(|row| (row.section, row.name.as_str(), row.excerpt.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            (Section::Drafts, "提纲", Some("先写河，再写人")),
            (Section::Changed, "改过的名字", None),
            (Section::Mentioned, title(&named).as_str(), None),
        ]
    );
}
