use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;

use dr_agent::{
    Cancellation, Driver, DriverEvent, DriverRequest, ModelErrorCategory, Provider, RunConfig,
    ToolAccess, ToolDescriptor, ToolPolicy,
};
use dr_agent_providers::{
    Endpoints, HttpClient, ProviderDriver, RetryPolicy,
    consent::{Consents, Recipient},
    credentials::{Credentials, StoredTokens},
    oauth::OAuthEndpoints,
};
use dr_model::conversation::{ConversationEntry, ConversationEntryKind};
use dr_platform::SecretStore;
use futures::StreamExt;
use serde_json::{Value, json};

struct Reply {
    status: u16,
    body: String,
}
struct Service {
    url: String,
    requests: Arc<Mutex<Vec<(String, Value)>>>,
    thread: Option<std::thread::JoinHandle<()>>,
    stop: Option<Arc<AtomicBool>>,
}

impl Service {
    fn new(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let thread = std::thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            for reply in replies {
                let deadline = std::time::Instant::now() + Duration::from_secs(10);
                let mut socket = loop {
                    match listener.accept() {
                        Ok((socket, _)) => break socket,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(
                                std::time::Instant::now() < deadline,
                                "request did not arrive"
                            );
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(error) => panic!("{error}"),
                    }
                };
                let (headers, body) = read_request(&mut socket);
                log.lock().unwrap().push((headers, body));
                let head = format!(
                    "HTTP/1.1 {} Test\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    reply.status,
                    reply.body.len()
                );
                socket.write_all(head.as_bytes()).unwrap();
                // Arbitrary transport fragmentation, including UTF-8 boundaries.
                for chunk in reply.body.as_bytes().chunks(7) {
                    let _ = socket.write_all(chunk);
                }
            }
        });
        Self {
            url,
            requests,
            thread: Some(thread),
            stop: None,
        }
    }
    fn join(&mut self) {
        if let Some(stop) = &self.stop {
            stop.store(true, Ordering::SeqCst);
        }
        self.thread.take().unwrap().join().unwrap();
    }

    /// Keep accepting while the driver runs, so an unwanted retry is counted
    /// rather than hidden by an already-closed test listener.
    fn repeat(reply: Reply) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let closing = stop.clone();
        let thread = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            while !closing.load(Ordering::SeqCst) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "single request did not settle"
                );
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        log.lock().unwrap().push(read_request(&mut socket));
                        let header = format!(
                            "HTTP/1.1 {} Test\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            reply.status,
                            reply.body.len()
                        );
                        let _ = socket.write_all(header.as_bytes());
                        let _ = socket.write_all(reply.body.as_bytes());
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("{error}"),
                }
            }
        });
        Self {
            url,
            requests,
            thread: Some(thread),
            stop: Some(stop),
        }
    }
}

/// All four are agreed to; what happens without is at the end of this file.
fn agreed() -> Consents {
    let consents = Consents::new();
    for provider in PROVIDERS {
        consents.agree(Recipient::Provider(provider));
    }
    consents
}
const PROVIDERS: [Provider; 4] = [
    Provider::Chatgpt,
    Provider::Deepseek,
    Provider::Anthropic,
    Provider::Openai,
];

fn read_request(socket: &mut TcpStream) -> (String, Value) {
    socket.set_nonblocking(false).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut bytes = Vec::new();
    let mut buffer = [0; 1024];
    loop {
        let count = socket.read(&mut buffer).unwrap();
        assert!(count > 0);
        bytes.extend_from_slice(&buffer[..count]);
        if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            let headers = String::from_utf8(bytes[..end].to_vec()).unwrap();
            let len: usize = headers
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length: ")
                        .map(str::to_owned)
                })
                .unwrap()
                .parse()
                .unwrap();
            if bytes.len() >= end + 4 + len {
                return (
                    headers,
                    serde_json::from_slice(&bytes[end + 4..end + 4 + len]).unwrap(),
                );
            }
        }
    }
}

fn sse(value: Value) -> String {
    format!("data: {value}\n\n")
}
fn source_text() -> String {
    let book = dr_testkit::samples::a_q().unwrap();
    book.groups()
        .values()
        .find_map(|parts| parts.first())
        .unwrap()
        .chars()
        .take(16)
        .collect()
}
fn request(provider: Provider, tools: bool) -> DriverRequest {
    let model = match provider {
        Provider::Anthropic => "claude-sonnet-5",
        Provider::Deepseek => "deepseek-flash",
        _ => "gpt-6.1-terra",
    };
    DriverRequest {
        purpose: dr_agent::RequestPurpose::Chat,
        config: Arc::new(RunConfig::new(provider, model)),
        session: "synthetic-session".into(),
        turn: 1,
        round: 1,
        conversation: vec![ConversationEntry {
            id: "user-1".into(),
            session: "synthetic-session".into(),
            turn: 1,
            kind: ConversationEntryKind::User,
            payload: json!({"text":source_text()}),
        }],
        tools: if tools {
            vec![ToolDescriptor {
                name: "read".into(),
                revision: "1".into(),
                description: "fixture".into(),
                input_schema: json!({"type":"object"}),
                access: ToolAccess::Read,
                policy: ToolPolicy::Local,
            }]
        } else {
            vec![]
        },
        images: Default::default(),
    }
}
fn driver(service: &Service) -> ProviderDriver {
    driver_for(service, agreed())
}
fn driver_for(service: &Service, consents: Consents) -> ProviderDriver {
    let store = Arc::new(SecretStore::in_memory());
    for p in [Provider::Anthropic, Provider::Openai, Provider::Deepseek] {
        store
            .set(&format!("byok.{}", p.as_str()), "synthetic-key")
            .unwrap();
    }
    store
        .set(
            "oauth.openai-codex",
            &serde_json::to_string(&StoredTokens {
                access_token: "synthetic-access".into(),
                refresh_token: "synthetic-refresh".into(),
                expires_at_ms: u64::MAX,
                id_token: None,
            })
            .unwrap(),
        )
        .unwrap();
    ProviderDriver::with_endpoints(
        HttpClient::new().unwrap(),
        consents,
        Credentials::new(store),
        Endpoints {
            deepseek: service.url.clone(),
            anthropic: service.url.clone(),
            openai: service.url.clone(),
            chatgpt: service.url.clone(),
        },
        OAuthEndpoints::at(&service.url).unwrap(),
        RetryPolicy {
            max_attempts: 2,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
            jitter: false,
        },
    )
}
fn collect(driver: &ProviderDriver, request: DriverRequest) -> Vec<dr_agent::Result<DriverEvent>> {
    futures::executor::block_on(driver.stream(request, Cancellation::default()).collect())
}
fn response(text: &str, tools: bool) -> String {
    let mut output = vec![
        json!({"id":"msg","type":"message","role":"assistant","content":[{"type":"output_text","text":text,"annotations":[]}]}),
    ];
    let mut stream = sse(
        json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":text}),
    );
    if tools {
        let call = json!({"id":"item","type":"function_call","call_id":"call-1","name":"read","arguments":"{}"});
        stream.push_str(&sse(
            json!({"type":"response.output_item.added","output_index":1,"item":call}),
        ));
        output.push(call);
    }
    stream
        + &sse(
            json!({"type":"response.completed","response":{"status":"completed","output":output,"usage":{"input_tokens":4,"output_tokens":3}}}),
        )
}

#[test]
fn single_request_never_retries_rate_limits_truncation_auth_or_provider_pauses() {
    let text = source_text();
    for (provider, reply) in [
        (
            Provider::Openai,
            Reply {
                status: 429,
                body: "{}".into(),
            },
        ),
        (
            Provider::Openai,
            Reply {
                status: 200,
                body: sse(
                    json!({"type":"response.output_text.delta","output_index":0,"delta":text}),
                ),
            },
        ),
        (
            Provider::Chatgpt,
            Reply {
                status: 401,
                body: "{}".into(),
            },
        ),
        (
            Provider::Anthropic,
            Reply {
                status: 200,
                body: anthropic_response(&text, "pause_turn"),
            },
        ),
    ] {
        let mut service = Service::repeat(reply);
        let mut input = request(provider, true);
        input.purpose = dr_agent::RequestPurpose::SingleRequest;
        input.tools.clear();
        let events = collect(&driver(&service), input);
        service.join();
        assert!(events.iter().any(Result::is_err), "{provider:?}");
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Ok(DriverEvent::ToolCall(_))))
        );
        assert_eq!(service.requests.lock().unwrap().len(), 1, "{provider:?}");
    }
}

#[test]
fn a_failed_tool_attempt_takes_its_text_back_and_never_repeats_a_call() {
    let text = source_text();
    let truncated = sse(json!({"type":"response.output_text.delta","output_index":0,"delta":text}));
    let mut service = Service::new(vec![
        Reply {
            status: 200,
            body: truncated,
        },
        Reply {
            status: 200,
            body: response(&text, true),
        },
    ]);
    let events = collect(&driver(&service), request(Provider::Openai, true));
    assert!(events.iter().all(Result::is_ok));
    let restarts: Vec<_> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e, Ok(DriverEvent::Restart)))
        .map(|(at, _)| at)
        .collect();
    let [restart] = restarts[..] else {
        panic!("one attempt broke off after its text, {restarts:?}");
    };
    let count = |events: &[dr_agent::Result<DriverEvent>], call: bool| {
        events
            .iter()
            .filter(|e| match e {
                Ok(DriverEvent::ToolCall(_)) => call,
                Ok(DriverEvent::TextDelta { .. }) => !call,
                _ => false,
            })
            .count()
    };
    assert_eq!(count(&events[..restart], false), 1, "shown as it came");
    assert_eq!(count(&events[..restart], true), 0);
    assert_eq!(count(&events[restart..], false), 1, "then once again");
    assert_eq!(count(&events[restart..], true), 1);
    service.join();
    assert_eq!(service.requests.lock().unwrap().len(), 2);
}

/// WIN-051: the network gone in the middle of an answer. The half already on
/// the panel used to be taken back before anything came in its place.
#[test]
fn a_half_answer_stays_when_no_other_attempt_gets_through() {
    let text = source_text();
    let truncated = sse(json!({"type":"response.output_text.delta","output_index":0,"delta":text}));
    let mut service = Service::new(vec![
        Reply {
            status: 200,
            body: truncated,
        },
        Reply {
            status: 503,
            body: "{}".into(),
        },
    ]);
    let events = collect(&driver(&service), request(Provider::Openai, true));
    service.join();
    assert!(matches!(
        &events[..],
        [Ok(DriverEvent::TextDelta { text: shown, .. }), Err(_)] if *shown == text
    ));
}

/// 2026-12-23 (the author: replies did not stream): every chat request
/// carries tools, and such a reply used to arrive in one piece at its end.
#[test]
fn a_reply_with_tools_shows_its_text_while_the_call_waits_for_the_whole_response() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (go_on, wait) = mpsc::channel::<()>();
    let text = source_text();
    let body = response(&text, true);
    let split = body.find("\n\n").unwrap() + 2;
    let (first, rest) = (body[..split].to_owned(), body[split..].to_owned());
    let calls = rest.find("response.completed").unwrap();
    assert!(rest[..calls].contains("function_call"));
    let thread = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        read_request(&mut socket);
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n")
            .unwrap();
        let mut send = |part: &str| {
            write!(socket, "{:x}\r\n{part}\r\n", part.len()).unwrap();
            socket.flush().unwrap();
        };
        send(&first);
        wait.recv_timeout(Duration::from_secs(10)).unwrap();
        send(&rest);
        send("");
    });
    let service = Service {
        url,
        requests: Arc::default(),
        thread: None,
        stop: None,
    };
    let mut stream =
        driver(&service).stream(request(Provider::Openai, true), Cancellation::default());
    // The response is still open: the server sends the rest only after this.
    let shown = futures::executor::block_on(stream.next()).unwrap().unwrap();
    assert!(matches!(shown, DriverEvent::TextDelta { text: shown, .. } if shown == text));
    go_on.send(()).unwrap();
    let rest: Vec<_> = futures::executor::block_on(stream.collect());
    assert!(rest.iter().all(Result::is_ok));
    assert!(
        !rest
            .iter()
            .any(|e| matches!(e, Ok(DriverEvent::TextDelta { .. } | DriverEvent::Restart)))
    );
    assert_eq!(
        rest.iter()
            .filter(|e| matches!(e, Ok(DriverEvent::ToolCall(_))))
            .count(),
        1
    );
    assert!(matches!(rest.last(), Some(Ok(DriverEvent::Finish(_)))));
    thread.join().unwrap();
}

#[test]
fn trailing_truncated_frame_after_finish_never_releases_unvalidated_tools() {
    let text = source_text();
    let mut service = Service::new(vec![
        Reply {
            status: 200,
            body: response(&text, true) + "data: {",
        },
        Reply {
            status: 200,
            body: response(&text, true),
        },
    ]);
    let events = collect(&driver(&service), request(Provider::Openai, true));
    assert!(events.iter().all(Result::is_ok));
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Ok(DriverEvent::ToolCall(_))))
            .count(),
        1
    );
    service.join();
}

#[test]
fn aborting_runtime_during_retry_after_settles_without_waiting_for_the_delay() {
    struct NoTools;
    impl dr_agent::ToolExecutor for NoTools {
        fn descriptors(&self) -> Vec<ToolDescriptor> {
            request(Provider::Openai, true).tools
        }
        fn execute(
            &self,
            _: dr_agent::ToolContext,
            _: dr_agent::ToolCall,
        ) -> futures::future::BoxFuture<'static, dr_agent::Result<dr_agent::tools::ToolOutput>>
        {
            Box::pin(async { panic!("no tool should execute") })
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        read_request(&mut socket);
        socket.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 60\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        tx.send(()).unwrap();
    });
    let service = Service {
        url,
        requests: Arc::default(),
        thread: None,
        stop: None,
    };
    let dir = tempfile::tempdir().unwrap();
    let library =
        dr_store::Library::open(dir.path(), dr_workspace::library_options("m28-cancel")).unwrap();
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = seed.books[0].book_id().clone();
    seed.write_to(&library).unwrap();
    let workspace =
        dr_workspace::Workspace::open(library, dr_workspace::WorkspaceOptions::default()).unwrap();
    let runtime = dr_agent::Runtime::new(
        workspace.clone(),
        Arc::new(driver(&service)),
        Arc::new(NoTools),
        dr_agent::Options::default(),
    )
    .unwrap();
    let run = runtime
        .start(dr_agent::Start {
            skills: Vec::new(),
            book,
            conversation: dr_model::id::ConversationId::new_v7(),
            input: source_text(),
            config: RunConfig::new(Provider::Openai, "gpt-6.1-terra"),
        })
        .unwrap();
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let before = std::time::Instant::now();
    futures::executor::block_on(run.control.abort()).unwrap();
    assert_eq!(run.join().unwrap(), dr_agent::State::Aborted);
    assert!(before.elapsed() < Duration::from_secs(3));
    thread.join().unwrap();
    drop(runtime);
    workspace.shutdown().unwrap();
}

#[test]
fn tool_free_disconnect_does_not_retry_visible_output() {
    let text = source_text();
    let mut service = Service::new(vec![Reply {
        status: 200,
        body: sse(json!({"type":"response.output_text.delta","output_index":0,"delta":text})),
    }]);
    let events = collect(&driver(&service), request(Provider::Openai, false));
    assert!(matches!(
        events.first(),
        Some(Ok(DriverEvent::TextDelta { .. }))
    ));
    assert!(events.last().unwrap().is_err());
    service.join();
    assert_eq!(service.requests.lock().unwrap().len(), 1);
}

#[test]
fn subscription_uses_same_parser_with_native_headers_and_no_output_ceiling() {
    let mut service = Service::new(vec![Reply {
        status: 200,
        body: response(&source_text(), true),
    }]);
    let events = collect(&driver(&service), request(Provider::Chatgpt, true));
    assert!(events.iter().all(Result::is_ok));
    assert!(
        events.iter().any(
            |e| matches!(e,Ok(DriverEvent::Replay{replay})if replay.provider==Provider::Chatgpt)
        )
    );
    service.join();
    let requests = service.requests.lock().unwrap();
    let headers = requests[0].0.to_ascii_lowercase();
    assert!(headers.contains("authorization: bearer synthetic-access"));
    assert!(headers.contains("originator: codex_cli_rs"));
    assert!(requests[0].1.get("max_output_tokens").is_none());
    assert_eq!(
        requests[0].1["tools"].as_array().unwrap().last().unwrap()["external_web_access"],
        true
    );
}

#[test]
fn authentication_is_not_retried_and_error_body_is_not_exposed() {
    let mut service = Service::new(vec![Reply {
        status: 401,
        body: "synthetic-secret-in-provider-body".into(),
    }]);
    let events = collect(&driver(&service), request(Provider::Openai, true));
    assert_eq!(events.len(), 1);
    let error = events[0].as_ref().unwrap_err();
    assert!(
        matches!(error,dr_agent::Error::Provider(f)if f.category==ModelErrorCategory::Authentication)
    );
    assert!(!error.to_string().contains("synthetic-secret"));
    service.join();
}

#[test]
fn dropping_stream_closes_the_active_http_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (sent, received) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        read_request(&mut socket);
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
        sent.send(()).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let result = socket.read(&mut [0; 1]);
        assert!(
            matches!(result, Ok(0))
                || result.is_err_and(|e| e.kind() != std::io::ErrorKind::WouldBlock
                    && e.kind() != std::io::ErrorKind::TimedOut)
        );
    });
    let service = Service {
        url,
        requests: Arc::default(),
        thread: None,
        stop: None,
    };
    let stream = driver(&service).stream(request(Provider::Openai, true), Cancellation::default());
    received.recv_timeout(Duration::from_secs(5)).unwrap();
    drop(stream);
    thread.join().unwrap();
}

fn anthropic_response(text: &str, reason: &str) -> String {
    [
        json!({"type":"message_start","message":{"usage":{"input_tokens":2,"output_tokens":0}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":text}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":reason},"usage":{"output_tokens":3}}),
        json!({"type":"message_stop"}),
    ]
    .into_iter()
    .map(sse)
    .collect()
}

#[test]
fn anthropic_search_fallback_continuations_replay_order_and_usage() {
    let text = source_text();
    let mut service = Service::new(vec![
        Reply {
            status: 400,
            body: "web_search is not supported".into(),
        },
        Reply {
            status: 200,
            body: anthropic_response(&text, "pause_turn"),
        },
        Reply {
            status: 200,
            body: anthropic_response(&text, "end_turn"),
        },
        Reply {
            status: 200,
            body: anthropic_response(&text, "end_turn"),
        },
    ]);
    let events = collect(&driver(&service), request(Provider::Anthropic, true));
    assert!(events.iter().all(Result::is_ok), "{events:?}");
    let indices: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Ok(DriverEvent::TextDelta { index, .. }) => Some(*index),
            _ => None,
        })
        .collect();
    assert_eq!(indices, vec![0, 1]);
    let replay = events
        .iter()
        .find_map(|e| match e {
            Ok(DriverEvent::Replay { replay }) => Some(replay),
            _ => None,
        })
        .unwrap();
    assert_eq!(replay.items.len(), 2);
    assert_eq!(replay.native_search, Some(false));
    assert!(events.iter().any(|e|matches!(e,Ok(DriverEvent::Usage(usage))if usage.input_tokens==4&&usage.output_tokens==6)));
    let mut next = request(Provider::Anthropic, true);
    next.round = 2;
    next.conversation.push(ConversationEntry {
        id: "assistant-1".into(),
        session: next.session.clone(),
        turn: 1,
        kind: ConversationEntryKind::Assistant,
        payload: serde_json::to_value(dr_agent::AssistantMessage {
            replay: Some(replay.clone()),
            complete: true,
            ..Default::default()
        })
        .unwrap(),
    });
    assert!(collect(&driver(&service), next).iter().all(Result::is_ok));
    service.join();
    let requests = service.requests.lock().unwrap();
    assert_eq!(requests[0].1["tools"].as_array().unwrap().len(), 2);
    assert_eq!(requests[1].1["tools"].as_array().unwrap().len(), 1);
    assert_eq!(
        requests[2].1["messages"]
            .as_array()
            .unwrap()
            .last()
            .unwrap(),
        &replay.items[0]
    );
    assert_eq!(requests[3].1["tools"].as_array().unwrap().len(), 1);
}

/// A record the runtime keeps in front of the conversation changed between
/// two rounds: Anthropic refuses the thinking after it. It is asked once more
/// to leave that thinking out, and from then on is asked so at once.
#[test]
fn thinking_a_changed_history_made_invalid_is_left_out() {
    let text = source_text();
    let refusal = json!({"type":"error","error":{"type":"invalid_request_error","message":
        "messages.1.content.0: `thinking` block is bound to a different conversation"}});
    let answered = || Reply {
        status: 200,
        body: anthropic_response(&text, "end_turn"),
    };
    let refused = || Reply {
        status: 400,
        body: refusal.to_string(),
    };
    let ask = |replay: Option<dr_agent::ProviderReplay>| {
        let mut input = request(Provider::Anthropic, true);
        let config = Arc::make_mut(&mut input.config);
        config.route.model = "claude-opus-5-6".into();
        config.route.thinking = dr_agent::ThinkingLevel::High;
        if let Some(replay) = replay {
            input.round = 2;
            input.conversation.push(ConversationEntry {
                id: "assistant-1".into(),
                session: input.session.clone(),
                turn: 1,
                kind: ConversationEntryKind::Assistant,
                payload: serde_json::to_value(dr_agent::AssistantMessage {
                    replay: Some(replay),
                    complete: true,
                    ..Default::default()
                })
                .unwrap(),
            });
        }
        input
    };
    let replayed = |events: &[dr_agent::Result<DriverEvent>]| {
        events
            .iter()
            .find_map(|event| match event {
                Ok(DriverEvent::Replay { replay }) => Some(replay.clone()),
                _ => None,
            })
            .unwrap()
    };
    let mut service = Service::new(vec![answered(), refused(), answered(), answered()]);
    let driver = driver(&service);
    let first = replayed(&collect(&driver, ask(None)));
    assert!(!first.drop_thinking);
    let events = collect(&driver, ask(Some(first)));
    assert!(events.iter().all(Result::is_ok), "{events:?}");
    let second = replayed(&events);
    assert!(second.drop_thinking);
    let events = collect(&driver, ask(Some(second)));
    assert!(events.iter().all(Result::is_ok), "{events:?}");
    service.join();
    let requests = service.requests.lock().unwrap();
    let asked: Vec<_> = requests
        .iter()
        .map(|(headers, body)| {
            (
                headers.contains("thinking-binding-controls-2026-08-01"),
                body["thinking"]["block_binding"]["prefix_mismatch_behavior"] == "drop_block",
            )
        })
        .collect();
    assert_eq!(
        asked,
        [(false, false), (false, false), (true, true), (true, true)]
    );
    drop(requests);

    // Refused again all the same, it is not asked a third time.
    let service = Service::repeat(refused());
    let events = collect(&driver_for(&service, agreed()), ask(None));
    assert!(events.last().unwrap().is_err());
    assert_eq!(service.requests.lock().unwrap().len(), 2);
    let mut service = service;
    service.join();
}

#[test]
fn anthropic_allows_at_most_four_pause_continuations_and_no_partial_tools_escape() {
    let mut service = Service::new(
        (0..5)
            .map(|_| Reply {
                status: 200,
                body: anthropic_response(&source_text(), "pause_turn"),
            })
            .collect(),
    );
    let driver = driver(&service);
    let events = collect(&driver, request(Provider::Anthropic, true));
    // Five messages of text were shown; nothing the runtime acts on was.
    let (last, shown) = events.split_last().unwrap();
    assert!(last.is_err());
    assert_eq!(shown.len(), 5);
    assert!(
        shown
            .iter()
            .all(|e| matches!(e, Ok(DriverEvent::TextDelta { .. })))
    );
    service.join();
    assert_eq!(service.requests.lock().unwrap().len(), 5);
}

#[test]
fn search_tool_list_bound_to_active_replay_cannot_change_on_a_later_400() {
    let mut service = Service::new(vec![Reply {
        status: 400,
        body: "web_search is not supported".into(),
    }]);
    let mut next = request(Provider::Anthropic, true);
    next.conversation.push(ConversationEntry {
        id: "assistant-1".into(),
        session: next.session.clone(),
        turn: 1,
        kind: ConversationEntryKind::Assistant,
        payload: serde_json::to_value(dr_agent::AssistantMessage {
            replay: Some(dr_agent::ProviderReplay {
                provider: Provider::Anthropic,
                items: vec![
                    json!({"role":"assistant","content":[{"type":"text","text":source_text()}]}),
                ],
                native_search: Some(true),
                drop_thinking: false,
            }),
            complete: true,
            ..Default::default()
        })
        .unwrap(),
    });
    let events = collect(&driver(&service), next);
    assert_eq!(events.len(), 1);
    assert!(
        matches!(&events[0],Err(dr_agent::Error::Provider(failure))if failure.category==ModelErrorCategory::Unsupported)
    );
    service.join();
    assert_eq!(service.requests.lock().unwrap().len(), 1);
}

#[test]
fn search_result_keeps_query_after_pause_and_after_the_next_model_round() {
    fn search_stream(block: Value, reason: &str) -> String {
        [json!({"type":"message_start","message":{"usage":{"input_tokens":1,"output_tokens":0}}}),
         json!({"type":"content_block_start","index":0,"content_block":block}),
         json!({"type":"content_block_stop","index":0}),
         json!({"type":"message_delta","delta":{"stop_reason":reason},"usage":{"output_tokens":1}}),
         json!({"type":"message_stop"})].into_iter().map(sse).collect()
    }
    let query = source_text();
    let started = json!({"type":"server_tool_use","id":"search-1","name":"web_search","input":{"query":query}});
    let completed = json!({"type":"web_search_tool_result","tool_use_id":"search-1","content":[{"type":"web_search_result","url":"https://example.invalid","title":query,"encrypted_content":"synthetic"}]});
    let mut service = Service::new(vec![
        Reply {
            status: 200,
            body: search_stream(started, "pause_turn"),
        },
        Reply {
            status: 200,
            body: search_stream(completed.clone(), "end_turn"),
        },
        Reply {
            status: 200,
            body: search_stream(completed, "end_turn"),
        },
    ]);
    let events = collect(&driver(&service), request(Provider::Anthropic, true));
    assert!(events.iter().all(Result::is_ok), "{events:?}");
    assert!(events.iter().any(|e|matches!(e,Ok(DriverEvent::ProviderTool{activity})if activity.status==dr_agent::ProviderToolStatus::Completed&&activity.query.as_deref()==Some(query.as_str()))));
    let replay = events
        .iter()
        .find_map(|e| match e {
            Ok(DriverEvent::Replay { replay }) => Some(replay.clone()),
            _ => None,
        })
        .unwrap();
    let mut next = request(Provider::Anthropic, true);
    next.round = 2;
    next.conversation.push(ConversationEntry {
        id: "assistant".into(),
        session: next.session.clone(),
        turn: 1,
        kind: ConversationEntryKind::Assistant,
        payload: serde_json::to_value(dr_agent::AssistantMessage {
            replay: Some(replay),
            complete: true,
            ..Default::default()
        })
        .unwrap(),
    });
    let events = collect(&driver(&service), next);
    assert!(events.iter().all(Result::is_ok), "{events:?}");
    assert!(events.iter().any(|e|matches!(e,Ok(DriverEvent::ProviderTool{activity})if activity.query.as_deref()==Some(query.as_str()))));
    service.join();
}

#[test]
fn deepseek_wire_ignores_search_and_streams_text_usage_without_tool_round_retry() {
    let text = source_text();
    let body = sse(json!({"choices":[{"index":0,"delta":{"content":text},"finish_reason":null}]}))
        + &sse(json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}))
        + &sse(json!({"choices":[],"usage":{"prompt_tokens":4,"completion_tokens":2}}))
        + "data: [DONE]\n\n";
    let mut service = Service::new(vec![Reply { status: 200, body }]);
    let events = collect(&driver(&service), request(Provider::Deepseek, false));
    assert!(events.iter().all(Result::is_ok), "{events:?}");
    assert!(
        events
            .iter()
            .any(|e| matches!(e,Ok(DriverEvent::TextDelta{text:t,..})if t==&text))
    );
    service.join();
    assert!(
        service.requests.lock().unwrap()[0]
            .1
            .to_string()
            .find("web_search")
            .is_none()
    );
}

/// CM4a: each protocol writes an author message's images its own way, as
/// its provider's documentation shows: Anthropic image blocks (base64
/// source) before the words; Responses `input_image` data URLs after
/// `input_text`, the same for the ChatGPT subscription; DeepSeek, which
/// takes no images, a line of text. An image the request does not carry,
/// and every image for a model that cannot see, is a line of text too.
#[test]
fn each_protocol_writes_images_its_own_way() {
    use base64::Engine as _;
    let text = source_text();
    let png = dr_testkit::media::png(32, 24);
    let quadrants = dr_testkit::media::quadrants(20, 10);
    let encoded = base64::engine::general_purpose::STANDARD.encode(&png);
    let named = [
        dr_agent::images::inspect(&png).unwrap(),
        dr_agent::images::inspect(&quadrants).unwrap(),
    ];
    let input = |provider: Provider, sees: bool, words: &str| {
        let mut input = request(provider, false);
        input.conversation[0].payload = dr_agent::images::user_payload(words, &named, &[]);
        // Only the first image's bytes travel with this request.
        input
            .images
            .insert("user-1", 0, std::sync::Arc::from(png.as_slice()));
        Arc::make_mut(&mut input.config).capabilities = Some(dr_agent::ModelCapabilities {
            image_input: Some(sees),
            ..Default::default()
        });
        input
    };
    let not_included =
        "[The author attached an image (PNG, 20×10 px) here. It is not included in this request.]";
    let cannot = "The current model cannot view images, so it was not sent.]";
    let deepseek_body =
        sse(json!({"choices":[{"index":0,"delta":{"content":text},"finish_reason":null}]}))
            + &sse(json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}))
            + &sse(json!({"choices":[],"usage":{"prompt_tokens":4,"completion_tokens":2}}))
            + "data: [DONE]\n\n";
    let cases = [
        (
            Provider::Anthropic,
            true,
            text.as_str(),
            anthropic_response(&text, "end_turn"),
        ),
        (
            Provider::Anthropic,
            true,
            "",
            anthropic_response(&text, "end_turn"),
        ),
        (
            Provider::Anthropic,
            false,
            text.as_str(),
            anthropic_response(&text, "end_turn"),
        ),
        (
            Provider::Openai,
            true,
            text.as_str(),
            response(&text, false),
        ),
        (Provider::Chatgpt, true, "", response(&text, false)),
        (
            Provider::Deepseek,
            true,
            text.as_str(),
            deepseek_body.clone(),
        ),
        (Provider::Deepseek, false, text.as_str(), deepseek_body),
    ];
    for (provider, sees, words, reply) in cases {
        let mut service = Service::new(vec![Reply {
            status: 200,
            body: reply,
        }]);
        let events = collect(&driver(&service), input(provider, sees, words));
        service.join();
        assert!(events.iter().all(Result::is_ok), "{provider:?}: {events:?}");
        let body = service.requests.lock().unwrap()[0].1.clone();
        let case = format!("{provider:?} sees={sees} words={words:?}");
        match (provider, sees) {
            (Provider::Anthropic, true) => {
                let content = &body["messages"][0]["content"];
                assert_eq!(
                    content[0],
                    json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":encoded}}),
                    "{case}"
                );
                let words_block = format!(
                    "{}{not_included}",
                    if words.is_empty() {
                        String::new()
                    } else {
                        format!("{words}\n\n")
                    }
                );
                assert_eq!(content[1]["type"], "text", "{case}");
                assert_eq!(content[1]["text"], words_block, "{case}");
                assert_eq!(content.as_array().unwrap().len(), 2, "{case}");
                // The latest author block still marks the cache.
                assert_eq!(content[1]["cache_control"]["type"], "ephemeral");
            }
            (Provider::Anthropic, false) => {
                let content = &body["messages"][0]["content"];
                assert_eq!(content.as_array().unwrap().len(), 1, "{case}");
                let only = content[0]["text"].as_str().unwrap();
                assert!(
                    only.starts_with(&format!(
                        "{words}\n\n[The author attached an image (PNG, 32×24 px) here."
                    )),
                    "{case}: {only}"
                );
                assert_eq!(only.matches(cannot).count(), 2, "{case}: {only}");
                assert!(!body.to_string().contains(&encoded));
            }
            (Provider::Openai | Provider::Chatgpt, _) => {
                let mut expected = Vec::new();
                let words_part = if words.is_empty() {
                    not_included.to_owned()
                } else {
                    format!("{words}\n\n{not_included}")
                };
                expected.push(json!({"type":"input_text","text":words_part}));
                expected.push(json!({"type":"input_image","image_url":format!("data:image/png;base64,{encoded}")}));
                assert_eq!(body["input"][0]["role"], "user", "{case}");
                assert_eq!(body["input"][0]["content"], json!(expected), "{case}");
            }
            (Provider::Deepseek, true) => {
                assert_eq!(
                    body["messages"][1]["content"],
                    json!([
                        {"type":"text","text":format!("{words}\n\n{not_included}")},
                        {"type":"image_url","image_url":{"url":format!("data:image/png;base64,{encoded}")}},
                    ]),
                    "{case}"
                );
            }
            (Provider::Deepseek, false) => {
                let content = body["messages"][1]["content"].as_str().unwrap();
                assert!(
                    content.starts_with(&format!("{words}\n\n[The author attached")),
                    "{case}"
                );
                assert_eq!(content.matches(cannot).count(), 2, "{case}: {content}");
                assert!(!body.to_string().contains(&encoded), "{case}");
            }
            _ => unreachable!(),
        }
    }
}

/// A tool's look at pictures (E.md G2, 作者 2026-12-17): the look request
/// (`dr_agent::look::request`) goes out on each route that sees like an
/// author message with images: the pictures as each protocol writes them,
/// then the words; its own instructions, no tools, no web search, the
/// 0.1 client's 4000-token ceiling where the route sends one.
#[test]
fn a_look_carries_its_pictures_on_every_route_that_sees() {
    use base64::Engine as _;
    let text = source_text();
    let (map, quadrants) = (
        dr_testkit::media::png(32, 24),
        dr_testkit::media::quadrants(20, 10),
    );
    let data = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let look = dr_agent::look::Look {
        prompt: format!("Asset: {text}\n\nWhat is drawn?"),
        images: vec![Arc::from(map.as_slice()), Arc::from(quadrants.as_slice())],
        result: json!({}),
    };
    for provider in [Provider::Anthropic, Provider::Openai, Provider::Chatgpt] {
        let mut config = (*request(provider, true).config).clone();
        config.system_prompt = "the run's own instructions".into();
        config.capabilities = Some(dr_agent::ModelCapabilities {
            image_input: Some(true),
            ..Default::default()
        });
        assert!(config.sees_images());
        let input =
            dr_agent::look::request(&config, "synthetic-session", 1, "call-1", &look).unwrap();
        let reply = match provider {
            Provider::Anthropic => anthropic_response(&text, "end_turn"),
            _ => response(&text, false),
        };
        let mut service = Service::new(vec![Reply {
            status: 200,
            body: reply,
        }]);
        let events = collect(&driver(&service), input);
        service.join();
        assert!(events.iter().all(Result::is_ok), "{provider:?}: {events:?}");
        let body = service.requests.lock().unwrap()[0].1.clone();
        let words = format!("Asset: {text}\n\nWhat is drawn?");
        assert!(body.get("tools").is_none(), "{provider:?}");
        assert!(
            !body.to_string().contains("the run's own instructions"),
            "{provider:?}"
        );
        assert!(
            body.to_string()
                .contains("You look at images from a novelist's research library"),
            "{provider:?}"
        );
        match provider {
            Provider::Anthropic => {
                assert_eq!(body["max_tokens"], 4000);
                let content = &body["messages"][0]["content"];
                assert_eq!(
                    content[0],
                    json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":data(&map)}})
                );
                assert_eq!(
                    content[1],
                    json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":data(&quadrants)}})
                );
                assert_eq!(content[2]["text"], words);
                assert_eq!(content.as_array().unwrap().len(), 3);
            }
            _ => {
                // With a key the instructions are the first message.
                let at = usize::from(provider == Provider::Openai);
                assert_eq!(
                    body["input"][at]["content"],
                    json!([
                        {"type":"input_text","text":words},
                        {"type":"input_image","image_url":format!("data:image/png;base64,{}", data(&map))},
                        {"type":"input_image","image_url":format!("data:image/png;base64,{}", data(&quadrants))},
                    ])
                );
                if provider == Provider::Openai {
                    assert_eq!(body["max_output_tokens"], 4000);
                } else {
                    assert!(body.get("max_output_tokens").is_none());
                }
            }
        }
    }
}

fn is_consent(event: &dr_agent::Result<DriverEvent>) -> bool {
    matches!(
        event,
        Err(dr_agent::Error::Provider(failure)) if failure.category == ModelErrorCategory::Consent
    )
}

/// The gate below every caller: whatever kind of request it is (a turn, a
/// turn with tools, a title or a check-in), a provider the author has not
/// agreed to gets no request at all, and agreeing to one is not agreeing to
/// another.
#[test]
fn a_provider_the_author_has_not_agreed_to_gets_no_request() {
    for provider in PROVIDERS {
        let mut service = Service::repeat(Reply {
            status: 200,
            body: String::new(),
        });
        let consents = agreed();
        consents.withdraw(&Recipient::Provider(provider));
        let driver = driver_for(&service, consents.clone());
        for (tools, purpose) in [
            (false, dr_agent::RequestPurpose::Chat),
            (true, dr_agent::RequestPurpose::Chat),
            (false, dr_agent::RequestPurpose::SingleRequest),
        ] {
            let mut asked = request(provider, tools);
            asked.purpose = purpose;
            let events = collect(&driver, asked);
            assert_eq!(events.len(), 1, "{provider:?}: {events:?}");
            assert!(is_consent(&events[0]), "{provider:?}: {events:?}");
        }
        assert_eq!(service.requests.lock().unwrap().len(), 0, "{provider:?}");
        // Agreed to, the same request goes out.
        consents.agree(Recipient::Provider(provider));
        collect(&driver, request(provider, false));
        service.join();
        assert_eq!(service.requests.lock().unwrap().len(), 1, "{provider:?}");
    }
}

/// Taken back while an answer is coming in: it ends there, and what would
/// have asked again does not.
#[test]
fn consent_taken_back_ends_the_request_under_way() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (began, begun) = mpsc::channel();
    let posts = Arc::new(Mutex::new(0));
    let count = posts.clone();
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let mut socket = socket.unwrap();
            read_request(&mut socket);
            *count.lock().unwrap() += 1;
            // Longer than the test: the answer never finishes by itself.
            let head = "HTTP/1.1 200 Test\r\nContent-Type: text/event-stream\r\nContent-Length: 100000\r\n\r\n";
            socket.write_all(head.as_bytes()).unwrap();
            began.send(socket).unwrap();
        }
    });
    let service = Service {
        url,
        requests: Arc::default(),
        thread: None,
        stop: None,
    };
    let consents = agreed();
    let driver = driver_for(&service, consents.clone());
    let stream = driver.stream(request(Provider::Openai, true), Cancellation::default());
    let _socket = begun.recv_timeout(Duration::from_secs(10)).unwrap();
    consents.withdraw(&Recipient::Provider(Provider::Openai));
    let (done, ended) = mpsc::channel();
    std::thread::spawn(move || {
        let events: Vec<_> = futures::executor::block_on(stream.collect());
        let _ = done.send(events);
    });
    let events = ended
        .recv_timeout(Duration::from_secs(10))
        .expect("the request goes on after the consent was withdrawn");
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(is_consent(&events[0]), "{events:?}");
    assert_eq!(*posts.lock().unwrap(), 1);
}

/// The connection check goes out before anything is agreed to, so it can
/// hold nothing of the author's, whatever it is handed.
#[test]
fn the_connection_check_needs_no_consent_and_carries_nothing() {
    let secret = "a line of the manuscript";
    for provider in PROVIDERS {
        let mut service = Service::repeat(Reply {
            status: 200,
            body: String::new(),
        });
        let driver = driver_for(&service, Consents::new());
        let mut config = (*request(provider, true).config).clone();
        config.system_prompt = secret.into();
        config.web_search = true;
        let _: Vec<_> = futures::executor::block_on(
            driver
                .check(config, 32, Cancellation::default())
                .collect::<Vec<_>>(),
        );
        service.join();
        let requests = service.requests.lock().unwrap();
        assert_eq!(requests.len(), 1, "{provider:?}");
        let body = requests[0].1.to_string();
        assert!(body.contains("Return exactly OK."), "{body}");
        assert!(!body.contains(secret), "{body}");
        assert!(!body.contains("web_search"), "{body}");
    }
}
