#[path = "support/outbound.rs"]
mod support;

use dr_agent::{
    DriverEvent, Event, FinishReason, Options, Provider, RunConfig, Runtime, Start, State,
    ToolAccess, ToolCall, ToolExecutor, ToolPolicy, ToolStatus,
    driver::scripted::{ScriptedDriver, Step},
    events,
};
use dr_mcp::outbound::*;
use dr_model::id::ConversationId;
use futures::FutureExt;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use support::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cache_search_is_local_and_every_http_call_needs_permission_despite_read_hint() {
    let f = Fixture::new();
    let server = Server::new().await;
    let info = f
        .manager
        .save(f.book.to_string(), draft(&server.url, "same"))
        .await
        .unwrap();
    assert_eq!(info.status, Status::Ready);
    assert_eq!(info.tools.len(), 1);
    let descriptors = f.tools.descriptors();
    assert_eq!(descriptors.len(), 2);
    assert_eq!(
        (descriptors[1].policy, descriptors[1].access),
        (ToolPolicy::ExternalPlugin, ToolAccess::Write)
    );
    let requests = server.requests().len();
    let (runtime, run) = f.start(
        f.book.clone(),
        ToolCall {
            id: "search".into(),
            name: "mcp_search".into(),
            arguments: json!({"query":"echo"}),
        },
    );
    let session = run.session.clone();
    assert_eq!(finish(runtime, run).await, State::Completed);
    assert_eq!(server.requests().len(), requests);
    let log = events(f.ws.library(), &session, 0).unwrap();
    assert!(
        !log.iter()
            .any(|e| matches!(e.event, Event::PermissionAsked { .. }))
    );
    assert!(log.iter().any(|e|matches!(&e.event,Event::ToolFinished{result} if result.output["tools"][0]["revision"]==info.tools[0].revision)));
    for (allow, count) in [(false, 0), (true, 1), (false, 1)] {
        let (runtime, run) = f.start(f.book.clone(), call(&info, &f.text));
        let request = permission(&f, &run).await;
        assert_eq!(server.calls(), count - usize::from(allow));
        run.control.permit(request, allow).await.unwrap();
        assert_eq!(finish(runtime, run).await, State::Completed);
        assert_eq!(server.calls(), count);
    }
    f.shutdown().await;
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changed_configuration_invalidates_approval_without_retargeting_the_call() {
    let f = Fixture::new();
    let a = Server::new().await;
    let b = Server::new().await;
    let old = f
        .manager
        .save(f.book.to_string(), draft(&a.url, "same"))
        .await
        .unwrap();
    let (runtime, run) = f.start(f.book.clone(), call(&old, &f.text));
    let session = run.session.clone();
    let request = permission(&f, &run).await;
    let mut changed = draft(&b.url, "same");
    changed.expected_revision = Some(old.revision.clone());
    let changed = f.manager.save(f.book.to_string(), changed).await.unwrap();
    assert_ne!(old.tools[0].revision, changed.tools[0].revision);
    run.control.permit(request, true).await.unwrap();
    finish(runtime, run).await;
    assert_eq!((a.calls(), b.calls()), (0, 0));
    assert!(events(f.ws.library(), &session, 0).unwrap().iter().any(
        |e| matches!(&e.event,Event::ToolFinished{result} if result.status!=ToolStatus::Success)
    ));
    f.shutdown().await;
    a.close().await;
    b.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn books_with_identical_server_ids_keep_connections_and_authority_separate() {
    let f = Fixture::new();
    let a = Server::new().await;
    let b = Server::new().await;
    let first = f
        .manager
        .save(f.book.to_string(), draft(&a.url, "same"))
        .await
        .unwrap();
    let second = f
        .manager
        .save(f.other.to_string(), draft(&b.url, "same"))
        .await
        .unwrap();
    assert_ne!(first.tools[0].revision, second.tools[0].revision);
    a.behavior(Behavior {
        hold: true,
        ..Default::default()
    });
    let (runtime, run) = f.start(f.book.clone(), call(&first, &f.text));
    let request = permission(&f, &run).await;
    run.control.permit(request, true).await.unwrap();
    until(|| a.calls() == 1).await;
    f.manager.activate(Some(f.other.to_string())).await.unwrap();
    assert_eq!(f.manager.snapshot().book.as_deref(), Some(f.other.as_str()));
    a.release();
    finish(runtime, run).await;
    assert_eq!((a.calls(), b.calls()), (1, 0));
    // A's cached capability cannot authorize B, even after approving it.
    let (runtime, run) = f.start(f.other.clone(), call(&first, &f.text));
    let request = permission(&f, &run).await;
    run.control.permit(request, true).await.unwrap();
    finish(runtime, run).await;
    assert_eq!((a.calls(), b.calls()), (1, 0));
    let (runtime, run) = f.start(f.other.clone(), call(&second, &f.text));
    let request = permission(&f, &run).await;
    run.control.permit(request, true).await.unwrap();
    finish(runtime, run).await;
    assert_eq!((a.calls(), b.calls()), (1, 1));
    f.shutdown().await;
    a.close().await;
    b.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn secrets_are_versioned_local_refs_and_stale_edits_leave_current_credentials_intact() {
    let f = Fixture::new();
    let before =
        f.ws.library()
            .docs(None, None)
            .unwrap()
            .into_iter()
            .map(|d| {
                let value =
                    f.ws.library()
                        .load_copy(&d.doc_id)
                        .unwrap()
                        .get_deep_value();
                (d.doc_id, value)
            })
            .collect::<Vec<_>>();
    let mut initial = draft("https://example.com/mcp", "credential");
    initial.enabled = false;
    initial.transport = TransportDraft::Http {
        url: "https://example.com/mcp".into(),
        headers: BTreeMap::from([
            (
                "authorization".into(),
                SecretInput::Set("synthetic-old-secret".into()),
            ),
            (
                "x-public".into(),
                SecretInput::Public("visible-value".into()),
            ),
        ]),
    };
    let old = f.manager.save(f.book.to_string(), initial).await.unwrap();
    let TransportConfig::Http { headers, .. } = &old.transport else {
        panic!()
    };
    let ConfigValue::Secret { reference: old_ref } = &headers["authorization"] else {
        panic!()
    };
    assert_eq!(
        headers["x-public"],
        ConfigValue::Public("visible-value".into())
    );
    let mut replacement = draft("https://example.com/mcp", "credential");
    replacement.enabled = false;
    replacement.expected_revision = Some(old.revision.clone());
    replacement.transport = TransportDraft::Http {
        url: "https://example.com/mcp".into(),
        headers: BTreeMap::from([(
            "authorization".into(),
            SecretInput::Set("synthetic-new-secret".into()),
        )]),
    };
    let current = f
        .manager
        .save(f.book.to_string(), replacement.clone())
        .await
        .unwrap();
    let TransportConfig::Http { headers, .. } = &current.transport else {
        panic!()
    };
    let ConfigValue::Secret {
        reference: current_ref,
    } = &headers["authorization"]
    else {
        panic!()
    };
    assert_ne!(old_ref, current_ref);
    assert!(f.secrets.get(old_ref).unwrap().is_none());
    assert!(
        f.manager
            .save(f.book.to_string(), replacement)
            .await
            .is_err()
    );
    assert_eq!(
        f.secrets.get(current_ref).unwrap().as_deref(),
        Some("synthetic-new-secret")
    );
    let mut keep = draft("https://example.com/mcp", "credential");
    keep.enabled = false;
    keep.expected_revision = Some(current.revision.clone());
    keep.transport = TransportDraft::Http {
        url: "https://example.com/mcp".into(),
        headers: BTreeMap::from([("authorization".into(), SecretInput::Keep)]),
    };
    let kept = f.manager.save(f.book.to_string(), keep).await.unwrap();
    assert_eq!(kept.transport, current.transport);
    let local = f.ws.library().local_entries("mcp.outbound", None).unwrap();
    assert_eq!(local.len(), 1);
    assert!(!local[0].value.contains("synthetic-new-secret"));
    assert!(!local[0].value.contains("synthetic-old-secret"));
    for (id, value) in before {
        assert_eq!(
            f.ws.library().load_copy(&id).unwrap().get_deep_value(),
            value
        );
    }
    f.manager
        .remove(f.book.to_string(), kept.id, kept.revision)
        .await
        .unwrap();
    assert!(f.secrets.get(current_ref).unwrap().is_none());
    f.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bad_catalogs_are_rejected_atomically_and_reconnect_changes_tool_revision() {
    let f = Fixture::new();
    let server = Server::new().await;
    let first = f
        .manager
        .save(f.book.to_string(), draft(&server.url, "catalog"))
        .await
        .unwrap();
    assert_eq!(first.status, Status::Ready);
    for behavior in [
        Behavior {
            duplicate: true,
            ..Default::default()
        },
        Behavior {
            loop_cursor: true,
            ..Default::default()
        },
        Behavior {
            bad_schema: true,
            ..Default::default()
        },
        Behavior {
            tool_count: 257,
            ..Default::default()
        },
        Behavior {
            page_count: 17,
            ..Default::default()
        },
    ] {
        server.behavior(behavior);
        assert!(
            f.manager
                .reconnect(f.book.to_string(), first.id.clone(), first.revision.clone())
                .await
                .is_err()
        );
        let failed = f.manager.list(f.book.to_string()).await.unwrap().remove(0);
        assert!(matches!(failed.status, Status::Failed { .. }));
        assert_eq!(failed.tools, first.tools);
        assert_eq!(server.calls(), 0);
    }
    server.behavior(Behavior {
        page_count: 2,
        sse: true,
        ..Default::default()
    });
    f.manager
        .reconnect(f.book.to_string(), first.id.clone(), first.revision.clone())
        .await
        .unwrap();
    let ready = f.manager.list(f.book.to_string()).await.unwrap().remove(0);
    assert_eq!(ready.tools.len(), 2);
    assert_ne!(ready.tools[0].revision, first.tools[0].revision);
    f.shutdown().await;
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn response_limits_and_expired_sessions_never_replay_an_actual_tool_call() {
    let f = Fixture::new();
    let server = Server::new().await;
    for (id, behavior) in [
        (
            "large",
            Behavior {
                oversized: true,
                ..Default::default()
            },
        ),
        (
            "headers",
            Behavior {
                headers: 65,
                ..Default::default()
            },
        ),
    ] {
        server.behavior(behavior);
        let info = f
            .manager
            .save(f.book.to_string(), draft(&server.url, id))
            .await
            .unwrap();
        assert!(matches!(info.status, Status::Failed { .. }));
        assert!(info.tools.is_empty());
    }
    server.behavior(Behavior::default());
    let info = f
        .manager
        .save(f.book.to_string(), draft(&server.url, "expiry"))
        .await
        .unwrap();
    let initializes = server
        .requests()
        .iter()
        .filter(|r| r["method"] == "initialize")
        .count();
    server.behavior(Behavior {
        expire: true,
        ..Default::default()
    });
    let (runtime, run) = f.start(f.book.clone(), call(&info, &f.text));
    let request = permission(&f, &run).await;
    run.control.permit(request, true).await.unwrap();
    finish(runtime, run).await;
    assert_eq!(server.calls(), 1);
    assert_eq!(
        server
            .requests()
            .iter()
            .filter(|r| r["method"] == "initialize")
            .count(),
        initializes
    );
    f.shutdown().await;
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn input_required_is_returned_without_automatic_followup() {
    let f = Fixture::new();
    let server = Server::new().await;
    let info = f
        .manager
        .save(f.book.to_string(), draft(&server.url, "followup"))
        .await
        .unwrap();
    server.behavior(Behavior {
        followup: true,
        ..Default::default()
    });
    let (runtime, run) = f.start(f.book.clone(), call(&info, &f.text));
    let session = run.session.clone();
    let request = permission(&f, &run).await;
    run.control.permit(request, true).await.unwrap();
    finish(runtime, run).await;
    assert_eq!(server.calls(), 1);
    assert!(events(f.ws.library(), &session, 0).unwrap().iter().any(
        |e| matches!(&e.event,Event::ToolFinished{result} if result.output["outcome"]=="incomplete")
    ));
    f.shutdown().await;
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_close_ack_still_drains_an_entered_call_and_releases_library_clones() {
    let f = Fixture::new();
    let server = Server::new().await;
    let info = f
        .manager
        .save(f.book.to_string(), draft(&server.url, "close"))
        .await
        .unwrap();
    server.behavior(Behavior {
        hold: true,
        ..Default::default()
    });
    let (runtime, run) = f.start(f.book.clone(), call(&info, &f.text));
    let session = run.session.clone();
    let request = permission(&f, &run).await;
    run.control.permit(request, true).await.unwrap();
    until(|| server.calls() == 1).await;
    drop(f.manager.begin_close());
    assert!(f.manager.list(f.book.to_string()).await.is_err());
    tokio::time::timeout(Duration::from_secs(10), f.manager.begin_close())
        .await
        .unwrap()
        .unwrap();
    finish(runtime, run).await;
    assert!(events(f.ws.library(),&session,0).unwrap().iter().any(|e|matches!(&e.event,Event::ToolFinished{result} if result.output.to_string().contains("outcome is unknown"))));
    assert_eq!(server.calls(), 1);
    f.shutdown().await;
    server.close().await;
}

/// The App closes the manager when it quits: a server that takes the
/// handshake and says nothing, or only begins to, must not keep it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_silent_at_the_handshake_does_not_hold_the_close() {
    for stalled in [false, true] {
        let f = Fixture::new();
        let server = Server::new().await;
        server.behavior(Behavior {
            silent: !stalled,
            stalled,
            ..Default::default()
        });
        let saving = tokio::spawn(
            f.manager
                .save(f.book.to_string(), draft(&server.url, "silent")),
        );
        until(|| !server.requests().is_empty()).await;
        // Its headers are here, if it sends any.
        tokio::time::sleep(Duration::from_millis(100)).await;
        tokio::time::timeout(Duration::from_secs(10), f.manager.begin_close())
            .await
            .unwrap_or_else(|_| panic!("the server is not waited for ({stalled})"))
            .unwrap();
        let _ = saving.await.unwrap();
        f.shutdown().await;
        server.close().await;
    }
}

/// Nor must one that is being connected, however far that is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_close_in_the_middle_of_a_handshake_ends() {
    for step in 0..1000 {
        let f = Fixture::new();
        let server = Server::new().await;
        let saving = f
            .manager
            .save(f.book.to_string(), draft(&server.url, "busy"));
        let saving = tokio::spawn(saving);
        tokio::time::sleep(Duration::from_micros(50 * step)).await;
        let connected = saving.is_finished();
        tokio::time::timeout(Duration::from_secs(10), f.manager.begin_close())
            .await
            .expect("the close ends")
            .unwrap();
        let _ = saving.await.unwrap();
        f.shutdown().await;
        server.close().await;
        if connected {
            break;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_a_save_ack_does_not_abandon_queued_local_or_secret_writes() {
    let f = Fixture::new();
    let (entered, waiting) = tokio::sync::oneshot::channel();
    let (release, blocked) = std::sync::mpsc::channel();
    let library = f.ws.library().clone();
    let transaction = tokio::task::spawn_blocking(move || {
        library.local_write(|_| {
            entered.send(()).unwrap();
            blocked.recv_timeout(Duration::from_secs(10)).unwrap();
            Ok(())
        })
    });
    waiting.await.unwrap();
    let mut config = draft("https://example.com/mcp", "pending");
    config.enabled = false;
    config.transport = TransportDraft::Http {
        url: "https://example.com/mcp".into(),
        headers: BTreeMap::from([(
            "authorization".into(),
            SecretInput::Set("synthetic-save".into()),
        )]),
    };
    drop(f.manager.save(f.book.to_string(), config));
    let closed = f.manager.begin_close().shared();
    assert!(closed.clone().now_or_never().is_none());
    release.send(()).unwrap();
    transaction.await.unwrap().unwrap();
    closed.await.unwrap();
    assert_eq!(
        f.ws.library()
            .local_entries("mcp.outbound", Some(f.book.as_str()))
            .unwrap()
            .len(),
        1
    );
    f.shutdown().await;
}

#[cfg(unix)]
async fn read_pid(path: &std::path::Path) -> libc::pid_t {
    let mut pid = None;
    until(|| {
        pid = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| text.trim().parse::<libc::pid_t>().ok())
            .filter(|pid| *pid > 0);
        pid.is_some()
    })
    .await;
    pid.expect("complete positive fixture PID")
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdio_uses_real_protocol_drains_stderr_and_reaps_the_process_on_close() {
    let f = Fixture::new();
    let script = f._directory.path().join("peer.py");
    let marker = f._directory.path().join("calls");
    std::fs::write(&script, include_str!("fixtures/outbound.py")).unwrap();
    let info = f
        .manager
        .save(
            f.book.to_string(),
            ServerDraft {
                id: Some("stdio".into()),
                expected_revision: None,
                name: "Synthetic stdio".into(),
                enabled: true,
                transport: TransportDraft::Stdio {
                    command: "/usr/bin/python3".into(),
                    args: vec![
                        script.to_string_lossy().into_owned(),
                        marker.to_string_lossy().into_owned(),
                        "stderr".into(),
                    ],
                    cwd: Some(f._directory.path().to_string_lossy().into_owned()),
                    env: BTreeMap::new(),
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(info.status, Status::Ready);
    let pid = read_pid(&marker.with_extension("pid")).await;
    let (runtime, run) = f.start(f.book.clone(), call(&info, &f.text));
    let request = permission(&f, &run).await;
    assert!(!marker.exists());
    run.control.permit(request, true).await.unwrap();
    finish(runtime, run).await;
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "1");
    let child = read_pid(&marker.with_extension("child.pid")).await;
    assert_eq!(unsafe { libc::kill(child, 0) }, 0);
    f.manager.begin_close().await.unwrap();
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    until(|| unsafe { libc::kill(child, 0) } == -1).await;
    f.shutdown().await;
}

/// MCP-028: a command is found by its name as in the author's terminal, and
/// the settings are told which one was not.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_starts_by_its_commands_name_and_one_that_is_not_there_is_named() {
    use std::os::unix::fs::PermissionsExt as _;
    let f = Fixture::new();
    let file = |name: &str| f._directory.path().join(name);
    let text = |name: &str| file(name).to_string_lossy().into_owned();
    std::fs::write(file("peer.py"), include_str!("fixtures/outbound.py")).unwrap();
    std::fs::create_dir(file("bin")).unwrap();
    std::fs::write(
        file("bin/synthetic-npx"),
        "#!/bin/sh\nexec python3 \"$@\"\n",
    )
    .unwrap();
    std::fs::set_permissions(
        file("bin/synthetic-npx"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let start = async |command: String, path: Option<String>| {
        let env = path.map(|path| ("PATH".into(), SecretInput::Public(path)));
        let draft = ServerDraft {
            id: None,
            expected_revision: None,
            name: "Synthetic stdio".into(),
            enabled: true,
            transport: TransportDraft::Stdio {
                command,
                args: vec![text("peer.py"), text("named")],
                cwd: None,
                env: env.into_iter().collect(),
            },
        };
        let saved = f.manager.save(f.book.to_string(), draft).await;
        saved.unwrap().status
    };
    let missing = |name: &str| Status::Failed {
        message: format!("{NOT_FOUND}{name}"),
    };
    // With the login shell's PATH, and with one the author gives it.
    assert_eq!(start("python3".into(), None).await, Status::Ready);
    let own = format!("{}:/usr/bin:/bin", text("bin"));
    assert_eq!(
        start("synthetic-npx".into(), Some(own)).await,
        Status::Ready
    );
    assert_eq!(
        start("synthetic-npx".into(), None).await,
        missing("synthetic-npx")
    );
    let gone = text("bin/synthetic-gone");
    assert_eq!(start(gone.clone(), None).await, missing(&gone));
    f.shutdown().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_stdio_initialization_is_reaped_even_when_the_save_waiter_is_dropped() {
    let f = Fixture::new();
    let script = f._directory.path().join("peer.py");
    let marker = f._directory.path().join("hang");
    std::fs::write(&script, include_str!("fixtures/outbound.py")).unwrap();
    drop(f.manager.save(
        f.book.to_string(),
        ServerDraft {
            id: Some("hang".into()),
            expected_revision: None,
            name: "Synthetic waiting peer".into(),
            enabled: true,
            transport: TransportDraft::Stdio {
                command: "/usr/bin/python3".into(),
                args: vec![
                    script.to_string_lossy().into_owned(),
                    marker.to_string_lossy().into_owned(),
                    "hang".into(),
                ],
                cwd: None,
                env: BTreeMap::new(),
            },
        },
    ));
    let pid = read_pid(&marker.with_extension("pid")).await;
    tokio::time::timeout(Duration::from_secs(10), f.manager.begin_close())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    f.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn runtime_abort_settles_the_entered_plugin_as_unknown_without_retry() {
    let f = Fixture::new();
    let server = Server::new().await;
    let info = f
        .manager
        .save(f.book.to_string(), draft(&server.url, "abort"))
        .await
        .unwrap();
    server.behavior(Behavior {
        hold: true,
        ..Default::default()
    });
    let (runtime, run) = f.start(f.book.clone(), call(&info, &f.text));
    let session = run.session.clone();
    let request = permission(&f, &run).await;
    run.control.permit(request, true).await.unwrap();
    until(|| server.calls() == 1).await;
    run.control.abort().await.unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(10), finish(runtime, run))
            .await
            .unwrap(),
        State::Aborted
    );
    assert_eq!(server.calls(), 1);
    assert!(events(f.ws.library(), &session, 0).unwrap().iter().any(|e| matches!(&e.event, Event::ToolFinished { result } if result.output.to_string().contains("outcome is unknown"))));
    // The server is there again by itself (Y-r2c-6), and nothing was sent
    // to it a second time. What was looked up before is not current.
    let back = connected_again(&f, &info).await;
    assert_eq!(server.calls(), 1);
    server.behavior(Behavior::default());
    let (runtime, run) = f.start(f.book.clone(), call(&back, &f.text));
    let request = permission(&f, &run).await;
    run.control.permit(request, true).await.unwrap();
    assert_eq!(finish(runtime, run).await, State::Completed);
    assert_eq!(server.calls(), 2);
    f.shutdown().await;
    server.close().await;
}

/// The server of `info` once it is connected anew.
async fn connected_again(f: &Fixture, info: &ServerInfo) -> ServerInfo {
    let mut last = None;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let now = f.manager.list(f.book.to_string()).await.unwrap().remove(0);
            if now.status == Status::Ready && now.tools[0].revision != info.tools[0].revision {
                return now;
            }
            last = Some(now.status);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the server is not connected again: {last:?}"))
}

/// The list is read all the time while a server connects anew: what connected
/// is not taken for another configuration and closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reading_the_list_while_a_server_connects_does_not_disconnect_it() {
    let f = Fixture::new();
    let server = Server::new().await;
    let info = f
        .manager
        .save(f.book.to_string(), draft(&server.url, "listed"))
        .await
        .unwrap();
    let over = tokio_util::sync::CancellationToken::new();
    let readers = (0..4).map(|_| {
        let (manager, book, over) = (f.manager.clone(), f.book.to_string(), over.clone());
        tokio::spawn(async move {
            while !over.is_cancelled() {
                manager.list(book.clone()).await.unwrap();
            }
        })
    });
    let readers = readers.collect::<Vec<_>>();
    for round in 0..40 {
        f.manager
            .reconnect(f.book.to_string(), info.id.clone(), info.revision.clone())
            .await
            .unwrap();
        for _ in 0..3 {
            let now = f.manager.list(f.book.to_string()).await.unwrap().remove(0);
            assert_eq!(now.status, Status::Ready, "round {round}");
        }
    }
    over.cancel();
    for reader in readers {
        reader.await.unwrap();
    }
    let now = f.manager.list(f.book.to_string()).await.unwrap().remove(0);
    let (runtime, run) = f.start(f.book.clone(), call(&now, &f.text));
    let request = permission(&f, &run).await;
    run.control.permit(request, true).await.unwrap();
    assert_eq!(finish(runtime, run).await, State::Completed);
    assert_eq!(server.calls(), 1);
    f.shutdown().await;
    server.close().await;
}

/// 「停止」 ends a call that is not answered, and another conversation's
/// tools do not wait for it meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_that_does_not_answer_holds_up_neither_stop_nor_another_run() {
    let f = Fixture::new();
    let server = Server::new().await;
    let info = f
        .manager
        .save(f.book.to_string(), draft(&server.url, "stuck"))
        .await
        .unwrap();
    server.behavior(Behavior {
        hold: true,
        ..Default::default()
    });
    let search = ToolCall {
        id: "search".into(),
        name: "mcp_search".into(),
        arguments: json!({"query":"echo"}),
    };
    let asks = |call| {
        vec![
            Step::Event(DriverEvent::ToolCall(call)),
            Step::Event(DriverEvent::Finish(FinishReason::Tools)),
        ]
    };
    let driver = Arc::new(ScriptedDriver::new(vec![
        asks(call(&info, &f.text)),
        asks(search),
        vec![Step::Event(DriverEvent::Finish(FinishReason::Complete))],
    ]));
    let runtime = Runtime::new(f.ws.clone(), driver, f.tools.clone(), Options::default()).unwrap();
    let start = || {
        runtime
            .start(Start {
                skills: Vec::new(),
                book: f.book.clone(),
                conversation: ConversationId::new_v7(),
                input: f.text.clone(),
                config: RunConfig::new(Provider::Openai, "synthetic-model"),
            })
            .unwrap()
    };
    let run = start();
    let session = run.session.clone();
    let request = permission(&f, &run).await;
    run.control.permit(request, true).await.unwrap();
    until(|| server.calls() == 1).await;

    let other = start();
    let other = tokio::task::spawn_blocking(move || other.join().unwrap());
    let other = tokio::time::timeout(Duration::from_secs(10), other).await;
    assert_eq!(
        other.expect("the other run does not wait").unwrap(),
        State::Completed
    );

    run.control.stop_after_tool().await.unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(10), finish(runtime, run))
            .await
            .expect("Stop does not wait for the answer"),
        State::Stopped
    );
    assert_eq!(server.calls(), 1);
    assert!(events(f.ws.library(), &session, 0).unwrap().iter().any(|e| matches!(&e.event, Event::ToolFinished { result } if result.output.to_string().contains("outcome is unknown"))));
    f.shutdown().await;
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refreshed_catalog_invalidates_pending_approval_even_when_configuration_is_unchanged() {
    let f = Fixture::new();
    let server = Server::new().await;
    let first = f
        .manager
        .save(f.book.to_string(), draft(&server.url, "catalog-approval"))
        .await
        .unwrap();
    let (runtime, run) = f.start(f.book.clone(), call(&first, &f.text));
    let request = permission(&f, &run).await;
    f.manager
        .reconnect(f.book.to_string(), first.id.clone(), first.revision.clone())
        .await
        .unwrap();
    let current = f.manager.list(f.book.to_string()).await.unwrap().remove(0);
    assert_eq!(first.revision, current.revision);
    assert_ne!(first.tools[0].revision, current.tools[0].revision);
    run.control.permit(request, true).await.unwrap();
    finish(runtime, run).await;
    assert_eq!(server.calls(), 0);
    f.shutdown().await;
    server.close().await;
}

/// An MCP server on this computer is reached directly while the system is
/// set to a proxy (the test runs again with a fake proxy as the system's,
/// through its proxy variables): unlike the App's other clients, MCP's
/// takes no proxy at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_on_this_computer_never_takes_the_system_proxy() {
    let Some(proxy) = dr_platform::proxy::fake::rerun_through(
        "http_on_this_computer_never_takes_the_system_proxy",
    ) else {
        let f = Fixture::new();
        let server = Server::new().await;
        let info = f
            .manager
            .save(f.book.to_string(), draft(&server.url, "loopback"))
            .await
            .unwrap();
        assert_eq!(info.status, Status::Ready);
        assert!(!server.requests().is_empty());
        f.shutdown().await;
        server.close().await;
        return;
    };
    assert_eq!(proxy.seen(), vec![]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_root_url_without_trailing_slash_connects_and_reopens_from_stored_configuration() {
    let f = Fixture::new();
    let server = Server::new().await;
    let original = server.url.strip_suffix("/mcp").unwrap();
    let first = f
        .manager
        .save(f.book.to_string(), draft(original, "root-url"))
        .await
        .unwrap();
    assert_eq!(first.status, Status::Ready);
    let TransportConfig::Http { url, .. } = &first.transport else {
        panic!()
    };
    assert_eq!(url, original);
    f.manager.begin_close().await.unwrap();

    // Existing persisted records retain the author's spelling. A fresh manager
    // must derive the same canonical URI for the SDK and guarded HTTP client.
    let reopened = Manager::new(
        f.ws.library().clone(),
        f.secrets.clone(),
        tokio::runtime::Handle::current(),
    );
    let saved = reopened.list(f.book.to_string()).await.unwrap().remove(0);
    assert_eq!(saved.transport, first.transport);
    reopened
        .reconnect(f.book.to_string(), saved.id, saved.revision)
        .await
        .unwrap();
    let current = reopened.list(f.book.to_string()).await.unwrap().remove(0);
    assert_eq!(current.status, Status::Ready);
    f.slot.replace(Some(reopened.clone()));
    let (runtime, run) = f.start(f.book.clone(), call(&current, &f.text));
    let request = permission(&f, &run).await;
    assert_eq!(server.calls(), 0);
    run.control.permit(request, true).await.unwrap();
    finish(runtime, run).await;
    assert_eq!(server.calls(), 1);
    reopened.begin_close().await.unwrap();
    f.shutdown().await;
    server.close().await;
}

#[cfg(unix)]
#[test]
fn dropping_the_reactor_during_stdio_handshake_signals_the_whole_process_tree() {
    let reactor = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (fixture, pid, child) = reactor.block_on(async {
        let f = Fixture::new();
        let script = f._directory.path().join("peer.py");
        let marker = f._directory.path().join("shutdown");
        std::fs::write(&script, include_str!("fixtures/outbound.py")).unwrap();
        drop(f.manager.save(
            f.book.to_string(),
            ServerDraft {
                id: Some("shutdown".into()),
                expected_revision: None,
                name: "Synthetic interrupted reactor".into(),
                enabled: true,
                transport: TransportDraft::Stdio {
                    command: "/usr/bin/python3".into(),
                    args: vec![
                        script.to_string_lossy().into_owned(),
                        marker.to_string_lossy().into_owned(),
                        "hang-tree".into(),
                    ],
                    cwd: None,
                    env: BTreeMap::new(),
                },
            },
        ));
        let pid = read_pid(&marker.with_extension("pid")).await;
        let child = read_pid(&marker.with_extension("child.pid")).await;
        assert_eq!(unsafe { libc::kill(pid, 0) }, 0);
        assert_eq!(unsafe { libc::kill(child, 0) }, 0);
        (f, pid, child)
    });
    // No begin_close or live Tokio executor remains to run a newly enqueued
    // cleanup future. This tests emergency signalling, not durable settlement.
    drop(reactor);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        // Tokio's orphan reaper may have ended with the reactor. Reap only
        // this test's direct child; the grandchild must independently die from
        // the process-group signal (not a test-issued kill).
        let mut status = 0;
        unsafe {
            libc::waitpid(pid, &mut status, libc::WNOHANG);
        }
        if unsafe { libc::kill(pid, 0) } == -1 && unsafe { libc::kill(child, 0) } == -1 {
            break;
        }
        if std::time::Instant::now() >= deadline {
            // A failed regression must not strand its synthetic subprocesses.
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
                libc::waitpid(pid, &mut status, 0);
            }
            panic!("reactor shutdown left a synthetic process alive");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    drop(fixture);
}

// M32 (作者 2026-12-17; the 0.1 client's tool policy and durable grants):
// each external tool's level decides whether its call asks; the author's
// 本会话允许 / 本项目允许 answers the same exact call again without asking,
// until it is revoked (by the author, a level change, a configuration saved
// again, the server removed). Device-local (`local_state` scope
// `mcp.tools`), never synced.

fn asked(f: &Fixture, session: &str) -> bool {
    events(f.ws.library(), session, 0)
        .unwrap()
        .iter()
        .any(|e| matches!(e.event, Event::PermissionAsked { .. }))
}

fn settled(f: &Fixture, session: &str) -> (ToolStatus, Value) {
    events(f.ws.library(), session, 0)
        .unwrap()
        .into_iter()
        .find_map(|e| match e.event {
            Event::ToolFinished { result } => Some((result.status, result.output)),
            _ => None,
        })
        .unwrap()
}

/// Runs `call` in `conversation` and answers its question, if it asks,
/// with `answer`; whether it asked.
async fn run(
    f: &Fixture,
    conversation: &ConversationId,
    call: ToolCall,
    answer: impl FnOnce(&Fixture) -> Option<GrantScope>,
) -> bool {
    let (runtime, handle) = f.start_in(f.book.clone(), conversation.clone(), call.clone());
    let session = handle.session.clone();
    until(|| {
        handle.control.state() == State::AwaitingPermission
            || events(f.ws.library(), &session, 0)
                .unwrap()
                .iter()
                .any(|e| matches!(e.event, Event::ToolFinished { .. }))
    })
    .await;
    let asked = asked(f, &session);
    if asked {
        let request = permission(f, &handle).await;
        if let Some(scope) = answer(f) {
            f.manager
                .grant(f.book.to_string(), scope, call.arguments.clone())
                .await
                .unwrap();
        }
        handle.control.permit(request, true).await.unwrap();
    }
    assert_eq!(finish(runtime, handle).await, State::Completed);
    asked
}

fn rules(f: &Fixture) -> Vec<ToolRules> {
    f.manager.snapshot().rules
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tools_level_decides_whether_its_call_asks_and_disabled_is_hidden_and_refused() {
    let f = Fixture::new();
    let server = Server::new().await;
    let info = f
        .manager
        .save(f.book.to_string(), draft(&server.url, "levels"))
        .await
        .unwrap();
    f.manager.activate(Some(f.book.to_string())).await.unwrap();
    let tool = info.tools[0].name.clone();
    let c = ConversationId::new_v7();
    // 写入·询问 until the author says otherwise.
    assert!(rules(&f).is_empty());
    assert!(run(&f, &c, call(&info, &f.text), |_| None).await);
    assert_eq!(server.calls(), 1);

    // 只读·自动: runs without asking.
    f.manager
        .set_level(
            f.book.to_string(),
            info.id.clone(),
            tool.clone(),
            ToolLevel::AutoRead,
        )
        .await
        .unwrap();
    assert_eq!(rules(&f)[0].level, ToolLevel::AutoRead);
    assert!(!run(&f, &c, call(&info, &f.text), |_| None).await);
    assert_eq!(server.calls(), 2);

    // 只读·询问 asks again.
    f.manager
        .set_level(
            f.book.to_string(),
            info.id.clone(),
            tool.clone(),
            ToolLevel::AskRead,
        )
        .await
        .unwrap();
    assert!(run(&f, &c, call(&info, &f.text), |_| None).await);
    assert_eq!(server.calls(), 3);

    // 禁用: mcp_search leaves it out, a call is refused without asking.
    f.manager
        .set_level(
            f.book.to_string(),
            info.id.clone(),
            tool.clone(),
            ToolLevel::Disabled,
        )
        .await
        .unwrap();
    let (runtime, handle) = f.start_in(
        f.book.clone(),
        c.clone(),
        ToolCall {
            id: "search".into(),
            name: "mcp_search".into(),
            arguments: json!({}),
        },
    );
    let session = handle.session.clone();
    finish(runtime, handle).await;
    assert_eq!(settled(&f, &session).1["tools"], json!([]));
    let (runtime, handle) = f.start_in(f.book.clone(), c.clone(), call(&info, &f.text));
    let session = handle.session.clone();
    assert_eq!(finish(runtime, handle).await, State::Completed);
    assert!(!asked(&f, &session));
    assert_eq!(
        settled(&f, &session),
        (ToolStatus::Denied, json!({"error":DISABLED}))
    );
    assert_eq!(server.calls(), 3);
    f.shutdown().await;
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_durable_grant_answers_the_same_exact_call_until_it_is_taken_back() {
    let f = Fixture::new();
    let server = Server::new().await;
    let info = f
        .manager
        .save(f.book.to_string(), draft(&server.url, "grants"))
        .await
        .unwrap();
    f.manager.activate(Some(f.book.to_string())).await.unwrap();
    let tool = info.tools[0].name.clone();
    let (c1, c2) = (ConversationId::new_v7(), ConversationId::new_v7());
    let conversation = |c: &ConversationId| GrantScope::Conversation { id: c.to_string() };

    // 本会话允许: the same call in the same conversation does not ask again.
    let scope = conversation(&c1);
    assert!(run(&f, &c1, call(&info, &f.text), move |_| Some(scope)).await);
    assert!(!run(&f, &c1, call(&info, &f.text), |_| None).await);
    assert_eq!(server.calls(), 2);
    // Another conversation, or other arguments, still ask.
    assert!(run(&f, &c2, call(&info, &f.text), |_| None).await);
    assert!(run(&f, &c1, call(&info, "另一句"), |_| None).await);
    assert_eq!(server.calls(), 4);
    let grant = rules(&f)[0].grants[0].clone();
    assert_eq!(grant.scope, conversation(&c1));
    assert_eq!(grant.level, ToolLevel::AskWrite);
    assert!(grant.last_used_ms.is_some(), "the second call used it");

    // Stored on this device only, tied to the book, without the arguments.
    let stored =
        f.ws.library()
            .local_entries("mcp.tools", Some(f.book.as_str()))
            .unwrap();
    assert_eq!(stored.len(), 1);
    let words: String = f.text.chars().take(8).collect();
    assert!(!stored[0].value.contains(&words));
    assert!(
        f.ws.library()
            .local_entries("mcp.tools", Some(f.other.as_str()))
            .unwrap()
            .is_empty()
    );

    // 本项目允许 answers every conversation of the book.
    assert!(
        run(&f, &c2, call(&info, "另一句"), |_| Some(
            GrantScope::Book
        ))
        .await
    );
    assert!(
        !run(
            &f,
            &ConversationId::new_v7(),
            call(&info, "另一句"),
            |_| None
        )
        .await
    );

    // A fresh manager on the same library still knows them (the reconnect
    // gives the tool a new revision; the grant binds its definition).
    f.manager.begin_close().await.unwrap();
    let reopened = Manager::new(
        f.ws.library().clone(),
        f.secrets.clone(),
        tokio::runtime::Handle::current(),
    );
    reopened.activate(Some(f.book.to_string())).await.unwrap();
    f.slot.replace(Some(reopened.clone()));
    let current = reopened.list(f.book.to_string()).await.unwrap().remove(0);
    assert_ne!(current.tools[0].revision, info.tools[0].revision);
    let mut f = f;
    f.manager = reopened;
    assert!(!run(&f, &c1, call(&current, &f.text), |_| None).await);

    // The author takes the conversation's grant back: it asks again, and
    // the grant stays listed, revoked.
    f.manager
        .revoke(
            f.book.to_string(),
            current.id.clone(),
            tool.clone(),
            grant.id.clone(),
        )
        .await
        .unwrap();
    assert!(run(&f, &c1, call(&current, &f.text), |_| None).await);
    let listed = rules(&f)[0].clone();
    assert_eq!(listed.grants.len(), 2);
    assert_eq!(
        listed.grants[0].revoked.as_ref().map(|r| r.reason),
        Some(RevokeReason::Author)
    );
    assert!(listed.grants[1].is_active());

    // A level change takes back the rest.
    f.manager
        .set_level(
            f.book.to_string(),
            current.id.clone(),
            tool.clone(),
            ToolLevel::AskRead,
        )
        .await
        .unwrap();
    assert!(rules(&f)[0].grants.iter().all(|g| {
        g.revoked
            .as_ref()
            .is_some_and(|r| matches!(r.reason, RevokeReason::Author | RevokeReason::LevelChanged))
    }));
    assert!(run(&f, &c2, call(&current, "另一句"), |_| None).await);

    // Saving the configuration again (here: turning it off) takes back
    // the grants given since, and removing the server those after.
    let scope = conversation(&c2);
    assert!(run(&f, &c2, call(&current, "第三句"), move |_| Some(scope)).await);
    assert!(!run(&f, &c2, call(&current, "第三句"), |_| None).await);
    let mut off = draft(&server.url, "grants");
    off.expected_revision = Some(current.revision.clone());
    off.enabled = false;
    let off = f.manager.save(f.book.to_string(), off).await.unwrap();
    assert_eq!(
        rules(&f)[0]
            .grants
            .last()
            .and_then(|g| g.revoked.as_ref())
            .map(|r| r.reason),
        Some(RevokeReason::ConfigurationChanged)
    );
    let mut on = draft(&server.url, "grants");
    on.expected_revision = Some(off.revision.clone());
    let on = f.manager.save(f.book.to_string(), on).await.unwrap();
    let scope = conversation(&c2);
    assert!(run(&f, &c2, call(&on, "第三句"), move |_| Some(scope)).await);
    f.manager
        .remove(f.book.to_string(), on.id.clone(), on.revision.clone())
        .await
        .unwrap();
    let after = rules(&f);
    assert_eq!(
        after[0]
            .grants
            .last()
            .and_then(|g| g.revoked.as_ref())
            .map(|r| r.reason),
        Some(RevokeReason::ServerRemoved)
    );
    assert!(after[0].grants.iter().all(|g| !g.is_active()));
    f.shutdown().await;
    server.close().await;
}
