//! A tool's look at pictures (E.md G2, 作者 2026-12-17): through the real
//! runtime and a scripted model. A seeing route is asked once more, in a
//! request of its own that carries the pictures, and only its words come
//! back; a route that cannot see is not asked, and the call says so. The
//! pictures are dr-testkit's synthetic PNGs.

use std::sync::Arc;

use dr_agent::{
    driver::scripted::{ScriptedDriver, Step},
    look::{Look, MAX_OUTPUT_TOKENS, SYSTEM_PROMPT},
    tools::ToolOutput,
    *,
};
use dr_model::id::{BookId, ConversationId};
use dr_store::Library;
use dr_testkit::seed::{self, Preset};
use dr_workspace::{Workspace, WorkspaceOptions, library_options};
use futures::{FutureExt, future::BoxFuture};
use serde_json::{Value, json};

/// One tool that ends in a look at two pictures, telling whether it was
/// told the run sees.
struct Looking;
impl ToolExecutor for Looking {
    fn descriptors(&self) -> Vec<ToolDescriptor> {
        vec![ToolDescriptor {
            name: "look_fixture".into(),
            revision: "1".into(),
            description: "synthetic look".into(),
            input_schema: json!({"type":"object"}),
            access: ToolAccess::Read,
            policy: ToolPolicy::Local,
        }]
    }
    fn execute(
        &self,
        context: ToolContext,
        _call: ToolCall,
    ) -> BoxFuture<'static, Result<ToolOutput>> {
        let sees = context.sees_images();
        async move {
            Ok(ToolOutput::Look(Look {
                prompt: "Asset: synthetic map\n\nWhat is drawn?".into(),
                images: vec![
                    Arc::from(dr_testkit::media::png(32, 24).as_slice()),
                    Arc::from(dr_testkit::media::quadrants(20, 10).as_slice()),
                ],
                result: json!({"asset":"synthetic map","told_sees":sees}),
            }))
        }
        .boxed()
    }
}

fn setup() -> (tempfile::TempDir, Workspace, BookId) {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path(), library_options("look")).unwrap();
    let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
    let book = seeded.books[0].book_id().clone();
    seeded.write_to(&lib).unwrap();
    let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    (dir, ws, book)
}

fn tool_round() -> Vec<Step> {
    vec![
        Step::Event(DriverEvent::ToolCall(ToolCall {
            id: "look-1".into(),
            name: "look_fixture".into(),
            arguments: json!({}),
        })),
        Step::Event(DriverEvent::Finish(FinishReason::Tools)),
    ]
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

fn config(image_input: Option<bool>) -> RunConfig {
    let mut config = RunConfig::new(Provider::Anthropic, "synthetic-model");
    config.system_prompt = "the run's own instructions".into();
    config.capabilities = Some(ModelCapabilities {
        context_window: Some(200_000),
        image_input,
        ..Default::default()
    });
    config
}

/// The look call's settled result.
fn result(ws: &Workspace, session: &str) -> ToolResult {
    events(ws.library(), session, 0)
        .unwrap()
        .into_iter()
        .find_map(|row| match row.event {
            Event::ToolFinished { result } if result.call == "look-1" => Some(result),
            _ => None,
        })
        .expect("the look call settled")
}

#[test]
fn a_seeing_model_is_asked_about_the_pictures_in_a_request_of_its_own() {
    let (_dir, ws, book) = setup();
    let driver = Arc::new(ScriptedDriver::new(vec![
        tool_round(),
        reply("  一座灯塔，塔下写着「北角」。\n"),
        reply("看完了"),
    ]));
    let runtime = Runtime::new(
        ws.clone(),
        driver.clone(),
        Arc::new(Looking),
        Options::default(),
    )
    .unwrap();
    let run = runtime
        .start(Start {
            skills: Vec::new(),
            config: config(Some(true)),
            book: book.clone(),
            conversation: ConversationId::new_v7(),
            input: "看看这张地图".into(),
        })
        .unwrap();
    let session = run.session.clone();
    assert_eq!(run.join().unwrap(), State::Completed);

    let requests = driver.requests();
    assert_eq!(requests.len(), 3, "chat, look, chat");
    let look = &requests[1];
    assert!(look.purpose.is_single());
    assert!(look.tools.is_empty());
    assert_eq!(look.config.system_prompt, SYSTEM_PROMPT);
    assert_eq!(look.config.max_output_tokens, Some(MAX_OUTPUT_TOKENS));
    assert!(!look.config.web_search);
    assert_eq!(look.conversation.len(), 1, "nothing of the conversation");
    let entry = &look.conversation[0];
    assert_eq!(
        entry.payload["text"],
        "Asset: synthetic map\n\nWhat is drawn?"
    );
    let named = images::payload_images(&entry.payload);
    assert_eq!(named.len(), 2);
    assert_eq!(look.images.len(), 2, "the bytes travel with the request");
    assert_eq!(
        look.images.get(&entry.id, 0).unwrap(),
        dr_testkit::media::png(32, 24).as_slice()
    );
    assert_eq!(
        look.images.get(&entry.id, 1).unwrap(),
        dr_testkit::media::quadrants(20, 10).as_slice()
    );

    let settled = result(&ws, &session);
    assert_eq!(settled.status, ToolStatus::Success);
    assert_eq!(
        settled.output,
        json!({"asset":"synthetic map","told_sees":true,"answer":"一座灯塔，塔下写着「北角」。"})
    );
    // The next chat request carries the words, never the pictures.
    let next = &requests[2];
    assert!(next.images.is_empty());
    assert!(
        next.conversation
            .iter()
            .any(|e| e.payload.to_string().contains("塔下写着「北角」"))
    );
    assert!(!next.conversation.iter().any(|e| e.id.ends_with(":look")));
}

#[test]
fn a_model_that_cannot_see_is_not_asked_and_the_call_says_so() {
    for image_input in [None, Some(false)] {
        let (_dir, ws, book) = setup();
        let driver = Arc::new(ScriptedDriver::new(vec![tool_round(), reply("好的")]));
        let runtime = Runtime::new(
            ws.clone(),
            driver.clone(),
            Arc::new(Looking),
            Options::default(),
        )
        .unwrap();
        let run = runtime
            .start(Start {
                skills: Vec::new(),
                config: config(image_input),
                book: book.clone(),
                conversation: ConversationId::new_v7(),
                input: "看看这张地图".into(),
            })
            .unwrap();
        let session = run.session.clone();
        assert_eq!(run.join().unwrap(), State::Completed);
        let requests = driver.requests();
        assert_eq!(requests.len(), 2, "no look request");
        assert!(requests.iter().all(|r| r.images.is_empty()));
        let settled = result(&ws, &session);
        assert_eq!(settled.status, ToolStatus::Error);
        let error = settled.output["error"].as_str().unwrap();
        assert!(
            error.starts_with("The current model (synthetic-model) cannot view images"),
            "{error}"
        );
        assert!(settled.output.get("answer").is_none());
    }
}

#[test]
fn a_look_that_fails_or_answers_nothing_is_an_error() {
    for script in [
        vec![Step::Fail("synthetic outage".into())],
        reply("   "),
        vec![Step::Event(DriverEvent::TextDelta {
            index: 0,
            text: "cut".into(),
        })],
    ] {
        let (_dir, ws, book) = setup();
        let driver = Arc::new(ScriptedDriver::new(vec![tool_round(), script, reply("好")]));
        let runtime =
            Runtime::new(ws.clone(), driver, Arc::new(Looking), Options::default()).unwrap();
        let run = runtime
            .start(Start {
                skills: Vec::new(),
                config: config(Some(true)),
                book: book.clone(),
                conversation: ConversationId::new_v7(),
                input: "看看这张地图".into(),
            })
            .unwrap();
        let session = run.session.clone();
        assert_eq!(run.join().unwrap(), State::Completed);
        let settled = result(&ws, &session);
        assert_eq!(settled.status, ToolStatus::Error);
        assert!(settled.output["error"].is_string());
        assert_eq!(settled.output.get("answer"), None::<&Value>);
    }
}
