use super::*;
use crate::{
    driver::scripted::{ScriptedDriver, Step as Script},
    tools::ToolOutput,
    *,
};
use dr_model::id::{BookId, ConversationId};
use dr_store::Library;
use dr_testkit::seed::{self, Preset};
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use futures::{FutureExt, future::BoxFuture};
use serde_json::json;
use std::sync::Arc;

struct NoTools;
impl ToolExecutor for NoTools {
    fn descriptors(&self) -> Vec<ToolDescriptor> {
        Vec::new()
    }
    fn execute(&self, _: ToolContext, _: ToolCall) -> BoxFuture<'static, Result<ToolOutput>> {
        async { panic!("no tools") }.boxed()
    }
}
struct Fixture {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: BookId,
    session: String,
    chain: String,
    store: Store,
}
impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path(), library_options("m30-plan")).unwrap();
        let book = {
            let seed = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
            seed.write_to(&lib).unwrap();
            seed.books[0].book_id().clone()
        };
        let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
        let driver = Arc::new(ScriptedDriver::new(vec![vec![Script::Event(
            DriverEvent::Finish(FinishReason::Complete),
        )]]));
        let runtime =
            Runtime::new(ws.clone(), driver, Arc::new(NoTools), Options::default()).unwrap();
        let run = runtime
            .start(Start {
                skills: Vec::new(),
                book: book.clone(),
                conversation: ConversationId::new_v7(),
                input: "fixture request".into(),
                config: RunConfig::new(Provider::Openai, "synthetic-model"),
            })
            .unwrap();
        let session = run.session.clone();
        assert_eq!(run.join().unwrap(), State::Completed);
        drop(runtime);
        let store = Store::new(ws.library().clone());
        let chain = store.chain_for_session(&session).unwrap().unwrap();
        Self {
            _dir: dir,
            ws,
            book,
            session,
            chain,
            store,
        }
    }
    fn apply(&self, call: &str, command: Command) -> Result<CommandReceipt> {
        self.store.apply(&self.session, 1, call, command)
    }
    fn snapshot(&self) -> ChainSnapshot {
        self.store.snapshot(&self.chain).unwrap()
    }
    fn plan(&self) -> Plan {
        self.snapshot().plan.unwrap()
    }
    fn create(&self, kind: WorkKind) {
        self.apply(
            "create",
            Command::Create {
                objective: "fixture task".into(),
                scope: Scope::WholeBook,
                work_kind: kind,
                targets: vec![],
            },
        )
        .unwrap();
    }
    fn step(
        &self,
        call: &str,
        id: &str,
        status: StepStatus,
        review: Option<ReviewResult>,
    ) -> Result<CommandReceipt> {
        self.apply(
            call,
            Command::Step {
                expected_revision: self.plan().revision,
                step: id.into(),
                status,
                note: None,
                review,
            },
        )
    }
    fn read(&self, step: &Step, partial: bool) -> ReviewResult {
        let doc = step.target.doc.as_ref().unwrap();
        let copy = self.ws.library().load_copy(doc).unwrap();
        let version = crate::evidence::version(&copy.oplog_frontiers());
        let paragraphs = crate::evidence::paragraphs(self.ws.library(), doc, &version).unwrap();
        let quote = paragraphs.iter().find(|p| !p.text.is_empty()).unwrap();
        let review = ReviewResult {
            outcome: "reviewed".into(),
            claims: vec![ReviewClaim {
                text: "verified source".into(),
                citations: vec![Citation {
                    paragraph: quote.index,
                    quote: quote.text.clone(),
                }],
            }],
            findings: vec![],
        };
        let observation = crate::evidence::ReadObservation {
            doc: doc.clone(),
            version,
            total: paragraphs.len(),
            paragraphs: if partial {
                paragraphs.into_iter().take(1).collect()
            } else {
                paragraphs
            },
        };
        let proof = crate::evidence::verify_read(
            self.ws.library(),
            &self.book,
            &self.session,
            1,
            if partial { "partial" } else { "full" },
            observation,
        )
        .unwrap();
        self.ws
            .library()
            .local_write(|tx| persist_read(tx, &proof))
            .unwrap();
        review
    }
}

#[test]
fn plan_cas_idempotency_atomicity_and_one_active_step() {
    let f = Fixture::new();
    f.create(WorkKind::Edit);
    let plan = f.plan();
    assert_eq!(plan.revision, 1);
    assert!(!plan.steps.is_empty());
    let first = &plan.steps[0];
    f.step("start", &first.id, StepStatus::InProgress, None)
        .unwrap();
    let at = f.plan().steps[0].started_ms;
    f.step("restate", &first.id, StepStatus::InProgress, None)
        .unwrap();
    assert_eq!(f.plan().steps[0].started_ms, at);
    if plan.steps.len() > 1 {
        assert!(
            f.step("second", &plan.steps[1].id, StepStatus::InProgress, None)
                .is_err()
        );
    }
    assert!(
        f.step("forge", &first.id, StepStatus::Completed, None)
            .is_err()
    );
    let revision = f.plan().revision;
    assert!(
        f.apply(
            "stale",
            Command::Update {
                expected_revision: 1,
                objective: None,
                status: Some(TaskStatus::Completed)
            }
        )
        .is_err()
    );
    assert_eq!(f.plan().revision, revision);
    let command = Command::Constraint {
        expected_revision: revision,
        id: None,
        text: "explicit constraint".into(),
        active: true,
    };
    let receipt = f.apply("constraint", command.clone()).unwrap();
    assert_eq!(f.apply("constraint", command).unwrap().id, receipt.id);
    assert_eq!(f.snapshot().constraints.len(), 1);
    assert!(
        f.apply(
            "constraint",
            Command::Update {
                expected_revision: revision,
                objective: Some("changed".into()),
                status: None
            }
        )
        .is_err()
    );
    let fingerprint = f.store.continuation(&f.session).unwrap().fingerprint;
    f.apply(
        "rename",
        Command::Update {
            expected_revision: f.plan().revision,
            objective: Some("rename only".into()),
            status: None,
        },
    )
    .unwrap();
    assert_eq!(
        f.store.continuation(&f.session).unwrap().fingerprint,
        fingerprint
    );
}

#[test]
fn review_rejects_partial_reads_forged_quotes_and_newer_content() {
    let f = Fixture::new();
    f.create(WorkKind::Review);
    let step = f.plan().steps[0].clone();
    let review = f.read(&step, true);
    assert!(
        f.step("partial", &step.id, StepStatus::Completed, Some(review))
            .is_err()
    );
    let review = f.read(&step, false);
    let mut forged = review.clone();
    forged.claims[0].citations[0].quote = "not present in the seeded source".into();
    assert!(
        f.step("forged", &step.id, StepStatus::Completed, Some(forged))
            .is_err()
    );
    f.step(
        "complete",
        &step.id,
        StepStatus::Completed,
        Some(review.clone()),
    )
    .unwrap();
    assert!(
        f.step("current", &step.id, StepStatus::Pending, None)
            .is_err()
    );
    let before = &review.claims[0].citations[0].quote;
    f.ws.call(&Actor::User,"prose.replace",json!({"doc":step.target.doc,"find":before,"replace":before.chars().rev().collect::<String>()})).unwrap();
    assert!(
        f.apply(
            "finalize",
            Command::Update {
                expected_revision: f.plan().revision,
                objective: None,
                status: Some(TaskStatus::Completed)
            }
        )
        .is_err()
    );
    f.step("reopen", &step.id, StepStatus::Pending, None)
        .unwrap();
    assert!(f.plan().steps[0].evidence.is_none());
}

#[test]
fn manifest_reconciliation_retires_and_restores_without_false_completion() {
    let f = Fixture::new();
    f.create(WorkKind::Edit);
    let original = f.plan().steps[0].clone();
    f.ws.call(
        &Actor::User,
        "entry.update",
        json!({"book":f.book,"id":original.target.id.split('/').next().unwrap(),"title":"renamed fixture"}),
    )
    .unwrap();
    assert!(f.snapshot().manifest_state.drifted);
    f.apply(
        "reconcile",
        Command::ReconcileManifest {
            expected_revision: f.plan().revision,
        },
    )
    .unwrap();
    assert!(!f.snapshot().manifest_state.drifted);
    assert_eq!(f.plan().steps[0].id, original.id);
    f.ws.call(
        &Actor::User,
        "entry.trash",
        json!({"book":f.book,"id":original.target.id.split('/').next().unwrap()}),
    )
    .unwrap();
    if f.plan().steps.len() > 1 {
        f.apply(
            "remove",
            Command::ReconcileManifest {
                expected_revision: f.plan().revision,
            },
        )
        .unwrap();
        assert_eq!(
            f.plan()
                .steps
                .iter()
                .find(|s| s.id == original.id)
                .unwrap()
                .status,
            StepStatus::Retired
        );
    } else {
        assert!(
            f.apply(
                "empty",
                Command::ReconcileManifest {
                    expected_revision: f.plan().revision
                }
            )
            .is_err()
        );
    }
    f.ws.call(
        &Actor::User,
        "entry.restore",
        json!({"book":f.book,"id":original.target.id.split('/').next().unwrap()}),
    )
    .unwrap();
    f.apply(
        "restore",
        Command::ReconcileManifest {
            expected_revision: f.plan().revision,
        },
    )
    .unwrap();
    assert_eq!(
        f.plan()
            .steps
            .iter()
            .find(|s| s.id == original.id)
            .unwrap()
            .status,
        StepStatus::Pending
    );
}

#[test]
fn durable_writes_complete_only_the_exact_target_once_and_survive_reopen() {
    let f = Fixture::new();
    f.create(WorkKind::Edit);
    for (i, step) in f.plan().steps.iter().enumerate() {
        let doc = step.target.doc.as_ref().unwrap();
        let text =
            f.ws.call(&Actor::User, "prose.read", json!({"doc":doc}))
                .unwrap();
        let text = text["output"]["paragraphs"][1]["text"].as_str().unwrap();
        let call = format!("write-{i}");
        f.ws.call(
            &Actor::Agent {
                session: f.session.clone(),
                turn: 1,
                call: call.clone(),
            },
            "prose.replace",
            json!({"doc":doc,"find":text,"replace":text.chars().rev().collect::<String>()}),
        )
        .unwrap();
        let proof = crate::evidence::write_proof(f.ws.library(), &f.session, 1, &call)
            .unwrap()
            .unwrap();
        f.ws.library()
            .local_write(|tx| persist_writes(tx, &proof))
            .unwrap();
        f.step(&format!("done-{i}"), &step.id, StepStatus::Completed, None)
            .unwrap();
    }
    f.apply(
        "finish",
        Command::Update {
            expected_revision: f.plan().revision,
            objective: None,
            status: Some(TaskStatus::Completed),
        },
    )
    .unwrap();
    assert!(matches!(
        f.store.continuation(&f.session).unwrap().decision,
        Decision::Off { .. }
    ));
    assert!(
        f.apply(
            "late",
            Command::Update {
                expected_revision: f.plan().revision,
                objective: None,
                status: Some(TaskStatus::Active)
            }
        )
        .is_err()
    );
    let path = f._dir.path().to_owned();
    let chain = f.chain.clone();
    drop(f.store);
    f.ws.shutdown().unwrap();
    let lib = Library::open(&path, library_options("m30-plan")).unwrap();
    assert_eq!(
        Store::new(lib)
            .snapshot(&chain)
            .unwrap()
            .plan
            .unwrap()
            .status,
        TaskStatus::Completed
    );
}

#[test]
fn edit_steps_need_content_writes_not_comments_relations_or_titles() {
    let f = Fixture::new();
    let entries =
        f.ws.call(
            &Actor::User,
            "entry.list",
            json!({"book":f.book,"all":true}),
        )
        .unwrap();
    let id_of = |template: &str, nth: usize| {
        entries["output"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["template"] == template)
            .nth(nth)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (character, chapter, legacy) = (
        id_of("tpl-character", 0),
        id_of("tpl-chapter", 0),
        id_of("tpl-chapter", 1),
    );
    f.apply(
        "create",
        Command::Create {
            objective: "fixture task".into(),
            scope: Scope::Targets,
            work_kind: WorkKind::Edit,
            targets: [&character, &chapter, &legacy]
                .into_iter()
                .map(|id| TargetSpec {
                    kind: "entry".into(),
                    name: id.clone(),
                })
                .collect(),
        },
    )
    .unwrap();
    let step = |entry: &str| {
        f.plan()
            .steps
            .into_iter()
            .find(|step| step.target.id == entry)
            .unwrap()
    };
    let write = |call: &str, command: &str, input: serde_json::Value| {
        let actor = Actor::Agent {
            session: f.session.clone(),
            turn: 1,
            call: call.into(),
        };
        f.ws.call(&actor, command, input).unwrap();
        let proof = crate::evidence::write_proof(f.ws.library(), &f.session, 1, call)
            .unwrap()
            .unwrap();
        f.ws.library()
            .local_write(|tx| persist_writes(tx, &proof))
            .unwrap();
        proof
    };

    // Writes that only anchor to the entry name it and complete nothing.
    let anchored = [
        write(
            "comment",
            "comment.create",
            json!({"book":f.book,"target":{"kind":"entry","id":character},"body":"fixture comment"}),
        ),
        write(
            "relation",
            "relation_row.create_pair",
            json!({"book":f.book,"left":character,"right":chapter,"new_type":{"name":"fixture relation","direction":"symmetric"}}),
        ),
        write(
            "title",
            "entry.update",
            json!({"book":f.book,"id":character,"title":"Updated character title"}),
        ),
    ];
    let key = format!("entry:{character}");
    for proof in &anchored {
        assert!(proof.targets.contains(&key), "{:?}", proof.targets);
        assert!(!proof.content.as_ref().unwrap().contains(&key));
    }
    assert!(
        f.step(
            "anchored-done",
            &step(&character).id,
            StepStatus::Completed,
            None
        )
        .is_err()
    );

    // A patch is content of the entry's patches module.
    let patch = write(
        "patch",
        "module.put_patch",
        json!({"book":f.book,"entry":character,"module":"mod-patches","body":"fixture patch"}),
    );
    f.step(
        "patch-done",
        &step(&character).id,
        StepStatus::Completed,
        None,
    )
    .unwrap();
    assert_eq!(step(&character).evidence, Some(patch.id));

    // A prose write still completes its entry.
    let doc = format!("body:{chapter}/mod-prose");
    let text =
        f.ws.call(&Actor::User, "prose.read", json!({"doc":doc}))
            .unwrap();
    let text = text["output"]["paragraphs"][1]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let body = write(
        "body",
        "prose.replace",
        json!({"doc":doc,"find":text,"replace":text.chars().rev().collect::<String>()}),
    );
    f.step("body-done", &step(&chapter).id, StepStatus::Completed, None)
        .unwrap();
    assert_eq!(step(&chapter).evidence, Some(body.id));

    // A proof stored before content was recorded still reads, and is matched
    // by the exact target key in its targets.
    let mut old = write(
        "legacy-title",
        "entry.update",
        json!({"book":f.book,"id":legacy,"title":"Updated chapter title"}),
    );
    assert!(
        f.step("legacy-new", &step(&legacy).id, StepStatus::Completed, None)
            .is_err()
    );
    old.content = None;
    f.ws.library()
        .local_write(|tx| persist_writes(tx, &old))
        .unwrap();
    f.step("legacy-old", &step(&legacy).id, StepStatus::Completed, None)
        .unwrap();
    assert_eq!(step(&legacy).evidence, Some(old.id));
}

#[test]
fn bounded_context_keeps_pins_and_never_splits_call_result_groups() {
    use dr_model::conversation::{ConversationEntry, ConversationEntryKind as Kind};
    let f = Fixture::new();
    f.create(WorkKind::Review);
    f.apply(
        "constraint",
        Command::Constraint {
            expected_revision: 1,
            id: None,
            text: "persistent constraint".into(),
            active: true,
        },
    )
    .unwrap();
    let snapshot = f.snapshot();
    let call = ToolCall {
        id: "read".into(),
        name: "fixture".into(),
        arguments: json!({}),
    };
    let row = |id: &str, kind, payload| ConversationEntry {
        id: id.into(),
        session: f.session.clone(),
        turn: 1,
        kind,
        payload,
    };
    let history = vec![
        row(
            "assistant",
            Kind::Assistant,
            serde_json::to_value(AssistantMessage {
                complete: true,
                blocks: vec![ContentBlock::ToolCall { call }],
                ..Default::default()
            })
            .unwrap(),
        ),
        row(
            "result",
            Kind::ToolResult,
            json!({"call":"read","output":"a".repeat(20000)}),
        ),
        row("recent", Kind::User, json!({"text":"recent steering"})),
    ];
    let mut config = RunConfig::new(Provider::Openai, "synthetic-model");
    config.capabilities = Some(ModelCapabilities {
        context_window: Some(10_000),
        ..Default::default()
    });
    config.max_output_tokens = Some(4096);
    let crate::context::Prepared::Ready {
        conversation,
        checkpoint,
    } = crate::context::prepare(&config, &snapshot, history.clone(), &[], vec![]).unwrap()
    else {
        panic!("bounded context")
    };
    assert_eq!(checkpoint.covered_count, 2);
    assert!(
        !conversation
            .iter()
            .any(|e| matches!(e.kind, Kind::Assistant | Kind::ToolResult))
    );
    let pins = conversation[0].payload["text"].as_str().unwrap();
    assert!(pins.contains("persistent constraint"));
    assert!(pins.contains("fixture request"));
    assert!(!pins.contains(snapshot.book.as_str()));
    assert!(crate::context::validate_checkpoint(&checkpoint, &snapshot, &history, &[]).unwrap());
    let mut tampered = history;
    tampered[0].payload["changed"] = true.into();
    assert!(!crate::context::validate_checkpoint(&checkpoint, &snapshot, &tampered, &[]).unwrap());
    let mut large = snapshot;
    large.original_request = "a".repeat(20000);
    assert!(matches!(
        crate::context::prepare(&config, &large, vec![], &[], vec![]).unwrap(),
        crate::context::Prepared::TooLarge { .. }
    ));
}

#[test]
fn bounded_discovery_retains_the_request_and_callable_schema_without_losing_real_results() {
    use crate::context::{Prepared, prepare};
    use dr_model::conversation::{ConversationEntry, ConversationEntryKind as Kind};
    let f = Fixture::new();
    let snapshot = f.snapshot();
    let row = |id: &str, kind, payload| ConversationEntry {
        id: id.into(),
        session: f.session.clone(),
        turn: 1,
        kind,
        payload,
    };
    let history = vec![
        row(
            "request",
            Kind::User,
            json!({"text":"List entries, read only."}),
        ),
        row(
            "assistant",
            Kind::Assistant,
            json!({"complete":true,"blocks":[
                {"kind":"tool_call","call":{"id":"find","name":"tool_search","arguments":{"query":"entry.list"}}},
                {"kind":"tool_call","call":{"id":"read","name":"call_tool","arguments":{}}}
            ]}),
        ),
        row(
            "search",
            Kind::ToolResult,
            json!({"call":"find","status":"success","output":{
                "tools":[{"name":"entry.list","revision":"r1","input_schema":{"type":"object"},"output_schema":{"description":"x".repeat(24_000)}}],
                "total":1,"next_offset":null
            }}),
        ),
        row(
            "result",
            Kind::ToolResult,
            json!({"call":"read","status":"success","output":{
                "tools":[{"input_schema":{},"output_schema":{"author":"keep this"}}]
            }}),
        ),
    ];
    let mut config = RunConfig::new(Provider::Local, "synthetic-model");
    let Prepared::Ready {
        conversation: full, ..
    } = prepare(&config, &snapshot, history.clone(), &[], vec![]).unwrap()
    else {
        panic!("full history fits")
    };
    assert_eq!(&full[1..], &history);
    config.capabilities = Some(ModelCapabilities {
        context_window: Some(10_000),
        ..Default::default()
    });
    let Prepared::Ready {
        conversation,
        checkpoint,
    } = prepare(&config, &snapshot, history.clone(), &[], vec![]).unwrap()
    else {
        panic!("search fits without the output schema")
    };
    assert_eq!(checkpoint.covered_count, 0);
    assert!(checkpoint.estimated_input_tokens <= checkpoint.input_budget);
    assert_eq!(&conversation[1..3], &history[..2]);
    let search = &conversation[3].payload["output"];
    assert_eq!(search["output_schemas_omitted"], true);
    assert_eq!(search["tools"][0]["revision"], "r1");
    assert_eq!(search["tools"][0]["input_schema"], json!({"type":"object"}));
    assert!(search["tools"][0].get("output_schema").is_none());
    assert_eq!(conversation[4], history[3]);
    assert!(crate::context::validate_checkpoint(&checkpoint, &snapshot, &history, &[]).unwrap());
    let mut huge = history;
    huge[3].payload["output"] = json!("x".repeat(28_000));
    assert!(matches!(
        prepare(&config, &snapshot, huge, &[], vec![]).unwrap(),
        Prepared::TooLarge { .. }
    ));
}

/// A chapter read whole into a small context: the model is told to read less,
/// and the task goes on. What a write did is never left out.
#[test]
fn a_read_that_does_not_fit_is_answered_with_an_error() {
    use crate::context::{Prepared, prepare};
    use dr_model::conversation::{ConversationEntry, ConversationEntryKind as Kind};
    let f = Fixture::new();
    let snapshot = f.snapshot();
    let row = |id: &str, kind, payload| ConversationEntry {
        id: id.into(),
        session: f.session.clone(),
        turn: 1,
        kind,
        payload,
    };
    let result = |call: &str, effects: serde_json::Value, text: String| {
        row(
            call,
            Kind::ToolResult,
            json!({"call":call,"status":"success","settlements":[],"output":{
                "output":{"text":text},"effects":effects
            }}),
        )
    };
    let history = vec![
        row("request", Kind::User, json!({"text":"Go on."})),
        row(
            "assistant",
            Kind::Assistant,
            json!({"complete":true,"blocks":[
                {"kind":"tool_call","call":{"id":"read","name":"call_tool","arguments":{}}},
                {"kind":"tool_call","call":{"id":"write","name":"call_tool","arguments":{}}}
            ]}),
        ),
        result("read", json!([]), "x".repeat(28_000)),
        result(
            "write",
            json!([{"action":"updated","kind":"entry","id":"e"}]),
            "done".into(),
        ),
    ];
    let mut config = RunConfig::new(Provider::Local, "synthetic-model");
    config.capabilities = Some(ModelCapabilities {
        context_window: Some(10_000),
        ..Default::default()
    });
    let Prepared::Ready {
        conversation,
        checkpoint,
    } = prepare(&config, &snapshot, history.clone(), &[], vec![]).unwrap()
    else {
        panic!("the read is answered with an error instead")
    };
    assert!(checkpoint.estimated_input_tokens <= checkpoint.input_budget);
    let at = |id: &str| conversation.iter().find(|e| e.id == id).unwrap();
    assert_eq!(at("read").payload["status"], "error");
    assert_eq!(at("read").payload["output"]["error"]["code"], "too_large");
    assert_eq!(at("write"), &history[3]);

    let mut wrote = history;
    wrote[2].payload["output"]["effects"] = json!([{"action":"updated","kind":"entry","id":"e"}]);
    assert!(matches!(
        prepare(&config, &snapshot, wrote, &[], vec![]).unwrap(),
        Prepared::TooLarge { .. }
    ));
}

#[test]
fn v3_manifest_keeps_each_body_and_retained_module_as_a_distinct_target() {
    use dr_doc::v3::novel::{MOD_PROSE, TPL_CHAPTER};
    let f = Fixture::new();
    f.create(WorkKind::Review);
    let plan = f.plan();
    assert!(plan.manifest.iter().all(|m| m.target.kind == "module"));
    let original = plan.steps[0].clone();
    let entry = original.target.id.split('/').next().unwrap();
    let templates =
        f.ws.call(&Actor::User, "entry_template.list", json!({"book":f.book}))
            .unwrap();
    let template = templates["output"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == TPL_CHAPTER)
        .unwrap();
    let mut module = template["modules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == MOD_PROSE)
        .unwrap()
        .clone();
    module["id"] = json!("synthetic-second-body");
    f.ws.call(
        &Actor::User,
        "entry_template.put_module",
        json!({"book":f.book,"template":TPL_CHAPTER,"module":module}),
    )
    .unwrap();
    assert!(f.snapshot().manifest_state.drifted);
    f.apply(
        "reconcile-v3",
        Command::ReconcileManifest {
            expected_revision: f.plan().revision,
        },
    )
    .unwrap();
    let plan = f.plan();
    assert!(
        plan.manifest
            .iter()
            .any(|m| m.target.id == format!("{entry}/{MOD_PROSE}"))
    );
    assert!(
        plan.manifest
            .iter()
            .any(|m| m.target.id == format!("{entry}/synthetic-second-body"))
    );
    f.ws.call(
        &Actor::User,
        "entry_template.remove_module",
        json!({"book":f.book,"template":TPL_CHAPTER,"module":MOD_PROSE}),
    )
    .unwrap();
    // Original data stays named by its own module even after its definition goes.
    f.apply(
        "retained-v3",
        Command::ReconcileManifest {
            expected_revision: f.plan().revision,
        },
    )
    .unwrap();
    assert!(
        f.plan()
            .manifest
            .iter()
            .any(|m| m.target.doc == original.target.doc)
    );
    let review = f.read(&original, false);
    f.step(
        "review-v3",
        &original.id,
        StepStatus::Completed,
        Some(review),
    )
    .unwrap();
    let memory = crate::memory::project(&f.ws, &f.book).unwrap();
    assert_eq!(
        memory.version,
        f.ws.observe(&format!("book:{}", f.book)).unwrap().version
    );
    f.ws.close();
}

#[test]
fn without_a_manuscript_the_book_text_is_every_content_entrys_prose_whatever_its_switch() {
    use dr_doc::v3::novel::{MOD_DESCRIPTION, MOD_PROSE, TPL_IDEA, TPL_IDEAS, TPL_MANUSCRIPT};
    let f = Fixture::new();
    let call = |name: &str, input: serde_json::Value| {
        f.ws.call(&Actor::User, name, input).unwrap()["output"].clone()
    };
    let entries = call("entry.list", json!({"book":f.book,"all":true}));
    let find = |template: &str| {
        entries
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["template"] == template)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (manuscript, ideas, idea) = (find(TPL_MANUSCRIPT), find(TPL_IDEAS), find(TPL_IDEA));
    call("project.update", json!({"book":f.book,"has_book":false}));
    call(
        "entry.set_level",
        json!({"book":f.book,"id":idea,"level":true}),
    );
    f.create(WorkKind::Review);
    let manifest: std::collections::BTreeSet<String> = f
        .plan()
        .manifest
        .iter()
        .map(|m| m.target.id.clone())
        .collect();
    // An idea is content whether or not its switch is on; the ideas board
    // organises, so its description is not the book's text.
    assert!(manifest.contains(&format!("{idea}/{MOD_PROSE}")));
    assert!(!manifest.contains(&format!("{ideas}/{MOD_DESCRIPTION}")));
    assert!(!manifest.contains(&format!("{manuscript}/{MOD_DESCRIPTION}")));
    f.ws.close();
}

#[test]
fn write_proof_skips_side_docs_and_retired_about_body() {
    let f = Fixture::new();
    let entries =
        f.ws.call(
            &Actor::User,
            "entry.list",
            json!({"book":f.book,"all":true}),
        )
        .unwrap();
    let character = entries["output"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["template"] == "tpl-character")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let manuscript = entries["output"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["template"] == "tpl-manuscript")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // A checkpoint-only call settles `checkpoints:<book>`, which must not
    // count as authored write proof.
    f.ws.call(
        &Actor::Agent {
            session: f.session.clone(),
            turn: 1,
            call: "checkpoint-only".into(),
        },
        "entry_snapshot.create_with_receipt",
        json!({"book":f.book,"entry":manuscript}),
    )
    .unwrap();
    assert!(
        crate::evidence::write_proof(f.ws.library(), &f.session, 1, "checkpoint-only")
            .unwrap()
            .is_none()
    );

    // Updating entries alongside checkpoints claims their active prose modules
    // (`mod-description` on manuscript, `mod-prose` on character), never
    // `checkpoints:<book>`, `stats:<book>`, or retired `body:<id>/about`.
    let actor = Actor::Agent {
        session: f.session.clone(),
        turn: 2,
        call: "update-entries".into(),
    };
    f.ws.call(
        &actor,
        "entry_snapshot.create_with_receipt",
        json!({"book":f.book,"entry":manuscript}),
    )
    .unwrap();
    f.ws.call(
        &actor,
        "entry.update",
        json!({"book":f.book,"id":manuscript,"title":"Updated manuscript title"}),
    )
    .unwrap();
    f.ws.call(
        &actor,
        "entry.update",
        json!({"book":f.book,"id":character,"title":"Updated character title"}),
    )
    .unwrap();
    let proof = crate::evidence::write_proof(f.ws.library(), &f.session, 2, "update-entries")
        .unwrap()
        .unwrap();
    assert!(proof.targets.contains(&format!("entry:{manuscript}")));
    assert!(
        proof
            .targets
            .contains(&format!("body:{manuscript}/mod-description"))
    );
    assert!(proof.targets.contains(&format!("entry:{character}")));
    assert!(
        proof
            .targets
            .contains(&format!("body:{character}/mod-prose"))
    );
    assert!(
        !proof.targets.iter().any(|t| t.starts_with("checkpoints:")
            || t.starts_with("stats:")
            || t.ends_with("/about")),
        "unexpected targets: {:?}",
        proof.targets
    );
    f.ws.close();
}
