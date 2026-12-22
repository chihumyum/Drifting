//! The book's structure goes ahead of the author's request, in a record of its
//! own, so the author's next message still starts with the same bytes and a
//! provider's prompt cache can serve them. The App's tools, the real runtime
//! and a scripted driver over a synthetic book.

use std::sync::Arc;

use dr_agent::driver::scripted::{ScriptedDriver, Step};
use dr_agent::{
    DriverEvent, FinishReason, ModelCapabilities, Options, Provider, RunConfig, Runtime, Start,
    State,
};
use dr_agent_tools::structure::STRUCTURE_CONTEXT_SOURCE;
use dr_model::id::{BookId, ConversationId};
use dr_store::Library;
use dr_testkit::seed::{self, Preset};
use dr_view_agent::tools::CompanionTools;
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use serde_json::{Value, json};

struct Fixture {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: BookId,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let lib =
            Library::open(dir.path().join("lib"), library_options("structure-first")).unwrap();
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

fn reply(text: &str) -> Vec<Step> {
    vec![
        Step::Event(DriverEvent::TextDelta {
            index: 0,
            text: text.into(),
        }),
        Step::Event(DriverEvent::Finish(FinishReason::Complete)),
    ]
}

#[test]
fn the_next_message_starts_with_the_same_structure_record() {
    let f = Fixture::new();
    let conversation = ConversationId::new_v7();
    let (runtime, driver) = f.runtime(vec![reply("好。"), reply("好。"), reply("好。")]);
    let ask = |input: &str| {
        let run = runtime
            .start(Start {
                config: config(),
                book: f.book.clone(),
                conversation: conversation.clone(),
                input: input.into(),
                skills: Vec::new(),
            })
            .unwrap();
        assert_eq!(run.join().unwrap(), State::Completed);
    };
    ask("先看第一章。");
    ask("再看第二章。");

    let requests = driver.requests();
    let (first, second) = (&requests[0], &requests[1]);
    assert_ne!(first.session, second.session);
    assert_eq!(first.config.system_prompt, second.config.system_prompt);
    assert_eq!(first.tools, second.tools);
    // Everything up to the author's words is the same, byte for byte.
    assert_eq!(first.conversation[0], second.conversation[0]);
    let structure: Value =
        serde_json::from_str(first.conversation[0].payload["text"].as_str().unwrap()).unwrap();
    assert_eq!(structure["source"], STRUCTURE_CONTEXT_SOURCE);
    assert!(structure["text"]["templates"].is_array());
    for (request, words) in [(first, "先看第一章。"), (second, "再看第二章。")] {
        let pins: Value =
            serde_json::from_str(request.conversation[1].payload["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(pins["original_author_request"], words);
        // Sent once, not in both records.
        assert!(!pins.to_string().contains("BOOK_STRUCTURE.json"));
    }

    // A change of the structure reaches the same conversation at once.
    f.call(
        "entry.create",
        json!({ "book": f.book, "template": dr_doc::v3::novel::TPL_CHAPTER, "title": "合成新章" }),
    );
    ask("看到新的一章了吗？");
    let requests = driver.requests();
    assert_ne!(requests[2].conversation[0], second.conversation[0]);
}
