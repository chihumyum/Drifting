//! `view_asset` (E.md G2, 作者 2026-12-17) through the real runtime, the
//! in-app tools and a scripted model: an image and pages of a PDF in the
//! asset library reach a model that sees as JPEG pictures in a look request
//! of their own, and only the words come back; a model that cannot see is
//! not asked. The image and the PDF are dr-testkit's synthetic ones.

use std::sync::Arc;

use dr_agent::{
    DriverEvent, FinishReason, ModelCapabilities, Provider, RunConfig, Runtime, Start, State,
    ToolCall,
    driver::scripted::{ScriptedDriver, Step},
    look::{MAX_OUTPUT_TOKENS, SYSTEM_PROMPT},
};
use dr_model::id::{BookId, ConversationId};
use dr_store::Library;
use dr_testkit::seed::{self, Preset};
use dr_view_agent::{tools::CompanionTools, view_asset};
use dr_workspace::{Workspace, WorkspaceOptions, library_options};
use serde_json::{Value, json};

struct Fixture {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: BookId,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path(), library_options("view-asset")).unwrap();
        let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
        let book = seeded.books[0].book_id().clone();
        seeded.write_to(&lib).unwrap();
        let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
        for (bytes, title) in [
            (dr_testkit::media::png(2400, 1200), "北角灯塔"),
            (dr_testkit::media::sample_pdf(), "城门巡夜记录"),
        ] {
            dr_view_material::import::import_bytes(&ws, book.as_str(), None, bytes, title).unwrap();
        }
        Self {
            _dir: dir,
            ws,
            book,
        }
    }

    /// One `view_asset` call with `arguments`, then the model's last words.
    fn run(&self, image_input: Option<bool>, arguments: Value) -> (Arc<ScriptedDriver>, Value) {
        let driver = Arc::new(ScriptedDriver::new(vec![
            vec![
                Step::Event(DriverEvent::ToolCall(ToolCall {
                    id: "view-1".into(),
                    name: view_asset::NAME.into(),
                    arguments,
                })),
                Step::Event(DriverEvent::Finish(FinishReason::Tools)),
            ],
            reply("画面上是一座灯塔。"),
            reply("看完了"),
        ]));
        let runtime = Runtime::new(
            self.ws.clone(),
            driver.clone(),
            Arc::new(CompanionTools::default()),
            dr_agent::Options::default(),
        )
        .unwrap();
        let mut config = RunConfig::new(Provider::Anthropic, "synthetic-model");
        config.capabilities = Some(ModelCapabilities {
            context_window: Some(200_000),
            image_input,
            ..Default::default()
        });
        let run = runtime
            .start(Start {
                skills: Vec::new(),
                config,
                book: self.book.clone(),
                conversation: ConversationId::new_v7(),
                input: "看看素材库里的图".into(),
            })
            .unwrap();
        let session = run.session.clone();
        assert_eq!(run.join().unwrap(), State::Completed);
        let result = dr_agent::events(self.ws.library(), &session, 0)
            .unwrap()
            .into_iter()
            .find_map(|row| match row.event {
                dr_agent::Event::ToolFinished { result } if result.call == "view-1" => {
                    Some(json!({"status": format!("{:?}", result.status), "output": result.output}))
                }
                _ => None,
            })
            .expect("view_asset settled");
        (driver, result)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.ws.close();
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

/// The look request's pictures, decoded: (format, width, height).
fn pictures(request: &dr_agent::DriverRequest) -> Vec<(image::ImageFormat, u32, u32)> {
    let entry = &request.conversation[0];
    (0..request.images.len())
        .map(|i| {
            let bytes = request.images.get(&entry.id, i).unwrap();
            let decoded = image::load_from_memory(bytes).unwrap();
            (
                image::guess_format(bytes).unwrap(),
                decoded.width(),
                decoded.height(),
            )
        })
        .collect()
}

#[test]
fn an_image_reaches_a_seeing_model_and_only_the_words_come_back() {
    let f = Fixture::new();
    let (driver, result) = f.run(
        Some(true),
        json!({"asset":"北角灯塔","question":"塔下写着什么？"}),
    );
    let requests = driver.requests();
    assert_eq!(requests.len(), 3);
    let look = &requests[1];
    assert!(look.purpose.is_single());
    assert!(look.tools.is_empty());
    assert_eq!(look.config.system_prompt, SYSTEM_PROMPT);
    assert_eq!(look.config.max_output_tokens, Some(MAX_OUTPUT_TOKENS));
    assert_eq!(
        look.conversation[0].payload["text"],
        "An image in the author's asset library: \u{201c}北角灯塔\u{201d}.\n\n塔下写着什么？"
    );
    // 2400×1200 sent at 1600 on the long side, as JPEG.
    assert_eq!(pictures(look), vec![(image::ImageFormat::Jpeg, 1600, 800)]);
    assert_eq!(result["status"], "Success");
    assert_eq!(result["output"]["asset"], "北角灯塔");
    assert_eq!(result["output"]["kind"], "image");
    assert_eq!(result["output"]["answer"], "画面上是一座灯塔。");
    assert!(requests[2].images.is_empty());
}

#[test]
fn pdf_pages_reach_a_seeing_model_at_most_four_from_the_one_asked() {
    let f = Fixture::new();
    let (driver, result) = f.run(Some(true), json!({"asset":"城门巡夜记录","pages":"2-9"}));
    let look = &driver.requests()[1];
    let sent = pictures(look);
    // The sample has three A5 pages (420×595 pt): pages 2 and 3, each at
    // 1600 px on the long side.
    assert_eq!(sent.len(), 2, "{sent:?}");
    for (format, w, h) in sent {
        assert_eq!(format, image::ImageFormat::Jpeg);
        assert_eq!(h, 1600);
        assert!((1125..=1131).contains(&w), "{w}");
    }
    let words = look.conversation[0].payload["text"].as_str().unwrap();
    assert!(
        words.starts_with("Page 2-3 (of 3) of the PDF \u{201c}城门巡夜记录\u{201d}"),
        "{words}"
    );
    assert!(words.ends_with(view_asset::DEFAULT_QUESTION), "{words}");
    assert_eq!(result["status"], "Success");
    assert_eq!(result["output"]["pages"], "2-3");
    assert_eq!(result["output"]["page_count"], 3);
}

#[test]
fn a_model_that_cannot_see_is_not_asked_and_the_tool_says_so() {
    let f = Fixture::new();
    let (driver, result) = f.run(None, json!({"asset":"北角灯塔"}));
    let requests = driver.requests();
    assert_eq!(requests.len(), 2, "no look request");
    assert!(requests.iter().all(|r| r.images.is_empty()));
    assert_eq!(result["status"], "Error");
    assert!(
        result["output"]["error"]
            .as_str()
            .unwrap()
            .contains("cannot view images"),
        "{result}"
    );
}

#[test]
fn an_unknown_asset_or_page_is_an_error_before_any_look() {
    let f = Fixture::new();
    for (arguments, says) in [
        (json!({"asset":"不存在的图"}), "no asset named"),
        (
            json!({"asset":"城门巡夜记录","pages":"7"}),
            "this PDF has only 3 pages",
        ),
        (
            json!({"asset":"城门巡夜记录","pages":"3-1"}),
            "pages must be",
        ),
    ] {
        let (driver, result) = f.run(Some(true), arguments.clone());
        assert_eq!(driver.requests().len(), 2, "{arguments}");
        assert_eq!(result["status"], "Error", "{arguments}");
        let message = result["output"]["error"]["message"].as_str().unwrap();
        assert!(message.contains(says), "{arguments}: {message}");
    }
}
