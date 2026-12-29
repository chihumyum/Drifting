//! Loopback fake Hosted Sync server (`127.0.0.1:0`) for automated tests and
//! local smoke runs. Never connects to `api.drifting.cc`.
//!
//! It answers the `loro-v2` contract as strictly as the service does (the
//! stream itself is in `log`): unknown request fields, version vectors that
//! are not canonical, cursors of another stream and missing bases are
//! refused, not smoothed over. On top of that a test can lose a reply, break
//! or slow a route, damage an object, restore an old backup or reset the
//! account.

mod log;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use loro::VersionVector;
use serde::Serialize;
use serde_json::{Map, Value, json};

use self::log::{Answer, Log, Refusal, refuse};
use crate::protocol::{
    BATCH_CONTENT_TYPE, CONTENT_SHA256_HEADER, Channel, DEFAULT_HARD_LIMIT_BYTES,
    DEFAULT_QUOTA_BYTES, FeedRecord, HostedUsage, MAX_CHANGES_PAGE, MAX_WAIT_SECONDS,
    OLD_NAMESPACE, SYNC_NAMESPACE_LORO_V2, SYNC_PROTOCOL, SYNC_PROTOCOL_HEADER, SYNC_STREAM_HEADER,
    frame_header, split_frame,
};

/// A copy of the account's stream as it was ([`FakeSyncServer::backup`]).
#[derive(Clone)]
pub struct StreamBackup(Log);

/// One request to a sync route, as the server saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenRequest {
    /// `commit`, `changes`, `fetch`, `objects`, `inventory`, `damaged` or
    /// `usage`.
    pub route: String,
    pub query: String,
    pub body_bytes: u64,
}

/// The code that deletes the synthetic account (no mail goes out here).
pub const DELETION_CODE: &str = "246810";

struct State {
    expected_token: String,
    revoke_token_on_sign_out: bool,
    revoked_tokens: BTreeSet<String>,
    synthetic_user_id: String,
    synthetic_email: String,
    synthetic_name: String,
    /// Its account is gone: every session is refused.
    account_deleted: bool,
    offline: bool,
    forced_status_error: Option<u16>,
    broken_routes: BTreeMap<String, u16>,
    lost_replies: BTreeMap<String, usize>,
    retry_after: Option<u64>,
    clock_ahead: Duration,
    request_delay: Duration,
    upload_rate: Option<u64>,
    remaining_ok_requests: Option<usize>,
    protocol: u32,
    requests: Vec<SeenRequest>,
    /// Requests held open for news.
    waiting: usize,
    log: Log,
    old_library_bytes: u64,
}

struct Shared {
    state: Mutex<State>,
    /// Woken by every commit, for requests held open for news.
    news: Condvar,
    stop: AtomicBool,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Loopback server for `/api/sync/v1/usage` and `/api/sync/v1/loro-v2/...`,
/// plus synthetic `/api/auth/...` session routes and `/api/account/v1/deletion` for
/// window runs.
pub struct FakeSyncServer {
    base_url: String,
    shared: Arc<Shared>,
    handle: Option<JoinHandle<()>>,
}

impl FakeSyncServer {
    pub fn start(expected_token: impl Into<String>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback sync server");
        let addr = listener.local_addr().expect("local addr");
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                expected_token: expected_token.into(),
                revoke_token_on_sign_out: false,
                revoked_tokens: BTreeSet::new(),
                synthetic_user_id: "synthetic-sync-user-1".into(),
                synthetic_email: "synthetic-sync@loopback.invalid".into(),
                synthetic_name: "Synthetic Author".into(),
                account_deleted: false,
                offline: false,
                forced_status_error: None,
                broken_routes: BTreeMap::new(),
                lost_replies: BTreeMap::new(),
                retry_after: None,
                clock_ahead: Duration::ZERO,
                request_delay: Duration::ZERO,
                upload_rate: None,
                remaining_ok_requests: None,
                protocol: SYNC_PROTOCOL,
                requests: Vec::new(),
                waiting: 0,
                log: Log::new(DEFAULT_QUOTA_BYTES, DEFAULT_HARD_LIMIT_BYTES),
                old_library_bytes: 0,
            }),
            news: Condvar::new(),
            stop: AtomicBool::new(false),
        });
        let serving = Arc::clone(&shared);
        let handle = thread::spawn(move || {
            for stream in listener.incoming() {
                if serving.stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let shared = Arc::clone(&serving);
                thread::spawn(move || {
                    let _ = serve_connection(stream, &shared);
                });
            }
        });
        Self {
            base_url: format!("http://127.0.0.1:{}", addr.port()),
            shared,
            handle: Some(handle),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn set_offline(&self, offline: bool) {
        self.shared.state().offline = offline;
        self.shared.news.notify_all();
    }

    /// Allow `count` requests to succeed and then drop subsequent requests as
    /// network failures (simulating a mid-sync disconnect).
    pub fn set_fail_after_requests(&self, count: Option<usize>) {
        self.shared.state().remaining_ok_requests = count;
    }

    pub fn set_quota_bytes(&self, quota_bytes: u64, hard_limit_bytes: u64) {
        let mut state = self.shared.state();
        state.log.quota_bytes = quota_bytes;
        state.log.hard_limit_bytes = hard_limit_bytes;
    }

    pub fn set_used_bytes_override(&self, used_bytes: Option<u64>) {
        self.shared.state().log.used_override = used_bytes;
    }

    pub fn set_expected_token(&self, token: impl Into<String>) {
        self.shared.state().expected_token = token.into();
    }

    pub fn set_revoke_token_on_sign_out(&self, revoke: bool) {
        self.shared.state().revoke_token_on_sign_out = revoke;
    }

    pub fn is_token_revoked(&self, token: &str) -> bool {
        self.shared.state().revoked_tokens.contains(token)
    }

    pub fn set_synthetic_user(
        &self,
        id: impl Into<String>,
        email: impl Into<String>,
        name: impl Into<String>,
    ) {
        let mut state = self.shared.state();
        state.synthetic_user_id = id.into();
        state.synthetic_email = email.into();
        state.synthetic_name = name.into();
    }

    /// Deletes the account, as another device or the operator would.
    pub fn delete_account(&self) {
        self.shared.state().account_deleted = true;
    }

    /// Answer every sync request with `status`.
    pub fn set_forced_status_error(&self, status: Option<u16>) {
        self.shared.state().forced_status_error = status;
    }

    /// Answer one route (`commit`, `changes:assets`, `fetch`, …) with
    /// `status`; the others go on.
    pub fn break_route(&self, route: &str, status: Option<u16>) {
        let mut state = self.shared.state();
        match status {
            Some(status) => state.broken_routes.insert(route.to_owned(), status),
            None => state.broken_routes.remove(route),
        };
    }

    /// Do what the next `count` requests to `route` ask, and drop their
    /// answers.
    pub fn lose_replies(&self, route: &str, count: usize) {
        self.shared
            .state()
            .lost_replies
            .insert(route.to_owned(), count);
    }

    /// `Retry-After` of every injected server error.
    pub fn set_retry_after(&self, seconds: Option<u64>) {
        self.shared.state().retry_after = seconds;
    }

    /// The service's clock runs this far ahead of this computer's.
    pub fn set_clock_ahead(&self, ahead: Duration) {
        self.shared.state().clock_ahead = ahead;
    }

    /// Hold every answer back this long, as a long line would.
    pub fn set_request_delay(&self, delay: Duration) {
        self.shared.state().request_delay = delay;
    }

    /// Take in at most this many bytes a second of what of a request's body
    /// did not come with its head (0: none).
    pub fn set_upload_rate(&self, bytes_per_second: Option<u64>) {
        self.shared.state().upload_rate = bytes_per_second;
    }

    /// The protocol number the service speaks; another one gets `426`.
    pub fn set_protocol(&self, protocol: u32) {
        self.shared.state().protocol = protocol;
    }

    /// The account's stream as it is now, to put back later.
    pub fn backup(&self) -> StreamBackup {
        StreamBackup(self.shared.state().log.clone())
    }

    /// Put `backup` back, as a database restored from it: everything
    /// confirmed since is gone, and the lineage is another one.
    pub fn restore(&self, backup: StreamBackup) {
        self.shared.state().log.restore(backup.0);
        self.shared.news.notify_all();
    }

    /// An operator empties the account.
    pub fn reset_account(&self) {
        self.shared.state().log.reset();
        self.shared.news.notify_all();
    }

    pub fn sync_request_count(&self) -> usize {
        self.shared.state().requests.len()
    }

    /// Every sync request since the start or [`Self::forget_requests`].
    pub fn requests(&self) -> Vec<SeenRequest> {
        self.shared.state().requests.clone()
    }

    pub fn forget_requests(&self) {
        self.shared.state().requests.clear();
    }

    /// Requests held open for news now.
    pub fn waiting(&self) -> usize {
        self.shared.state().waiting
    }

    /// Objects and tombstones in the feed.
    pub fn stored_object_count(&self) -> usize {
        self.shared
            .state()
            .log
            .rows
            .iter()
            .filter(|r| !r.superseded)
            .count()
    }

    /// Bytes the account has in Drifting 0.1's namespace.
    pub fn set_old_library_bytes(&self, bytes: u64) {
        self.shared.state().old_library_bytes = bytes;
    }

    pub fn used_bytes(&self) -> u64 {
        self.shared.state().log.usage().used_bytes
    }

    /// The feed as devices read it, both channels in order.
    pub fn records(&self) -> Vec<FeedRecord> {
        self.shared
            .state()
            .log
            .rows
            .iter()
            .filter(|r| !r.superseded)
            .map(|r| FeedRecord {
                seq: r.seq,
                id: r.id.clone(),
                item: r.item.clone(),
            })
            .collect()
    }

    /// What the service has of a document.
    pub fn doc_vv(&self, doc_id: &str) -> VersionVector {
        self.shared.state().log.doc_vv(doc_id)
    }

    /// Whether the service asks for a document's complete history.
    pub fn wants(&self, doc_id: &str) -> bool {
        self.shared.state().log.wants(doc_id)
    }

    /// Leave a record out of the feed for now, so that a test can hand
    /// devices a gap the service itself never leaves.
    pub fn withhold(&self, seq: u64) {
        self.with_row(seq, |row| row.withheld = true);
    }

    /// Put a withheld record back where it was, behind devices that have
    /// read on.
    pub fn show(&self, seq: u64) {
        self.with_row(seq, |row| row.withheld = false);
    }

    /// Put every withheld record at the end of the feed, in order.
    pub fn release_withheld(&self) {
        let mut state = self.shared.state();
        let log = &mut state.log;
        let (held, mut rows): (Vec<_>, Vec<_>) = std::mem::take(&mut log.rows)
            .into_iter()
            .partition(|r| r.withheld);
        for mut row in held {
            log.head += 1;
            row.seq = log.head;
            row.withheld = false;
            rows.push(row);
        }
        log.rows = rows;
        drop(state);
        self.shared.news.notify_all();
    }

    /// Serve this object with a flipped byte (a bad line), or stop doing so.
    pub fn garble(&self, seq: u64, garbled: bool) {
        self.with_row(seq, |row| row.garbled = garbled);
    }

    /// Damage the stored bytes: the service then serves nothing for them.
    pub fn corrupt_stored(&self, seq: u64) {
        self.with_row(seq, |row| {
            if let Some(body) = &row.body {
                let mut bytes = (**body).clone();
                if let Some(byte) = bytes.last_mut() {
                    *byte ^= 0xff;
                }
                row.body = Some(Arc::new(bytes));
            }
        });
    }

    /// Lose everything about a document or attachment without a trace, as
    /// no service should.
    pub fn lose(&self, subject: &str) {
        self.shared.state().log.lose(subject);
    }

    /// A day goes by: the service heeds a damage report again.
    pub fn next_day(&self) {
        self.shared.state().log.next_day();
    }

    /// Release an object's bytes while its record stays in the feed.
    pub fn release_bytes(&self, seq: u64) {
        self.with_row(seq, |row| row.released = true);
    }

    fn with_row(&self, seq: u64, change: impl FnOnce(&mut log::Row)) {
        let mut state = self.shared.state();
        let row = state
            .log
            .rows
            .iter_mut()
            .find(|r| r.seq == seq)
            .expect("a record with this seq");
        change(row);
    }

    /// Put a record into the feed as another App version (or a damaged
    /// device) might have written it, past every check. Fills in `size` and
    /// `sha256`; returns its `seq`.
    pub fn insert_record(&self, item: Value, body: Option<Vec<u8>>) -> u64 {
        let mut item: Map<String, Value> = item.as_object().cloned().expect("an item");
        if let Some(body) = &body {
            item.entry("size").or_insert_with(|| body.len().into());
            item.entry("sha256")
                .or_insert_with(|| crate::protocol::sha256_digest(body).into());
        }
        let channel = match item.get("type").and_then(Value::as_str) {
            Some("asset" | "assetPurge") => Channel::Assets,
            _ => Channel::Docs,
        };
        let stored = self.shared.state().log.insert(item, channel, body);
        self.shared.news.notify_all();
        stored.seq.expect("stored")
    }
}

impl Drop for FakeSyncServer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.news.notify_all();
        let _ = TcpStream::connect(self.base_url.trim_start_matches("http://"));
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

struct Request {
    method: String,
    path: String,
    query: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    /// The query's fields; one outside `known` or repeated is refused.
    fn query(&self, known: &[&str]) -> Answer<BTreeMap<String, String>> {
        let mut fields = BTreeMap::new();
        for (key, value) in url::form_urlencoded::parse(self.query.as_bytes()) {
            if !known.contains(&&*key)
                || fields.insert(key.to_string(), value.to_string()).is_some()
            {
                return Err(refuse(400, "INVALID_REQUEST", format!("query field {key}")));
            }
        }
        Ok(fields)
    }

    /// The JSON body, exactly the fields in `known`.
    fn json(&self, known: &[&str]) -> Answer<Map<String, Value>> {
        let bad = |message: String| refuse(400, "INVALID_REQUEST", message);
        let body: Map<String, Value> =
            serde_json::from_slice(&self.body).map_err(|e| bad(e.to_string()))?;
        match body.keys().find(|k| !known.contains(&k.as_str())) {
            Some(field) => Err(bad(format!("unknown field {field}"))),
            None => Ok(body),
        }
    }
}

enum Reply {
    Json(Value),
    Bytes {
        content_type: &'static str,
        sha256: Option<String>,
        parts: Vec<Arc<Vec<u8>>>,
    },
}

fn serve_connection(mut stream: TcpStream, shared: &Shared) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut buffered = Vec::new();
    while !shared.stop.load(Ordering::SeqCst) {
        let Some(request) = read_request(&mut stream, &mut buffered, shared)? else {
            return Ok(());
        };
        let delay = shared.state().request_delay;
        thread::sleep(delay);
        {
            let mut state = shared.state();
            if state.offline {
                // Close socket abruptly to simulate network offline error.
                return Ok(());
            }
            if let Some(rem) = &mut state.remaining_ok_requests {
                if *rem == 0 {
                    return Ok(());
                }
                *rem -= 1;
            }
        }
        let route = route_of(&request);
        let answer = answer(&request, route.as_deref(), shared, &stream);
        if let Some(route) = &route {
            let mut state = shared.state();
            if let Some(left) = state.lost_replies.get_mut(route)
                && *left > 0
            {
                *left -= 1;
                return Ok(());
            }
            if state.offline {
                return Ok(());
            }
        }
        let (retry_after, clock_ahead) = {
            let state = shared.state();
            (state.retry_after, state.clock_ahead)
        };
        write_answer(&mut stream, answer, retry_after, clock_ahead)?;
    }
    Ok(())
}

/// Reads one request; `None` at the end of the connection.
fn read_request(
    stream: &mut TcpStream,
    buffered: &mut Vec<u8>,
    shared: &Shared,
) -> std::io::Result<Option<Request>> {
    let mut chunk = [0u8; 16 * 1024];
    let header_end = loop {
        if let Some(pos) = buffered.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        match stream.read(&mut chunk)? {
            0 => return Ok(None),
            n => buffered.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buffered[..header_end]).into_owned();
    let mut lines = head.lines();
    let mut start = lines.next().unwrap_or("").split_whitespace();
    let method = start.next().unwrap_or("").to_owned();
    let target = start.next().unwrap_or("").to_owned();
    let headers: BTreeMap<String, String> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let length: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    // The service reads bodies by their length only.
    assert!(
        !headers.contains_key("transfer-encoding"),
        "a request body without a Content-Length"
    );
    // By the clock and not by the length of a nap, which is many times what was
    // asked for on some machines.
    let mut due = Instant::now();
    while buffered.len() < header_end + length {
        let rate = shared.state().upload_rate;
        let most = match rate {
            None => chunk.len(),
            Some(0) => {
                if shared.stop.load(Ordering::SeqCst) {
                    return Ok(None);
                }
                thread::sleep(Duration::from_millis(20));
                continue;
            }
            Some(rate) => {
                let most = usize::try_from(rate / 50)
                    .unwrap_or(1)
                    .clamp(1, chunk.len());
                let now = Instant::now();
                thread::sleep(due.saturating_duration_since(now));
                // Time in which nothing came is not made up for.
                due = due.max(now.checked_sub(Duration::from_millis(100)).unwrap_or(now));
                most
            }
        };
        match stream.read(&mut chunk[..most])? {
            0 => return Ok(None),
            n => {
                buffered.extend_from_slice(&chunk[..n]);
                if let Some(rate) = rate {
                    due += Duration::from_secs_f64(n as f64 / rate as f64);
                }
            }
        }
    }
    let rest = buffered.split_off(header_end + length);
    let body = buffered.split_off(header_end);
    *buffered = rest;
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    Ok(Some(Request {
        method,
        path: path.to_owned(),
        query: query.to_owned(),
        headers,
        body,
    }))
}

/// The sync route a request goes to, if it is one.
fn route_of(request: &Request) -> Option<String> {
    let path = request.path.strip_prefix("/api/sync/v1/")?;
    let path = path
        .strip_prefix(SYNC_NAMESPACE_LORO_V2)
        .and_then(|p| p.strip_prefix('/'))
        .unwrap_or(path);
    let route = path.split('/').next().unwrap_or(path);
    let assets =
        matches!(route, "changes" | "inventory") && request.query.contains("channel=assets");
    Some(if assets {
        format!("{route}:assets")
    } else {
        route.to_owned()
    })
}

/// Whether the other end has hung up.
fn hung_up(stream: &TcpStream) -> bool {
    let quiet = stream.set_nonblocking(true).is_ok()
        && matches!(stream.peek(&mut [0]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock);
    let _ = stream.set_nonblocking(false);
    !quiet
}

fn answer(
    request: &Request,
    route: Option<&str>,
    shared: &Shared,
    stream: &TcpStream,
) -> Answer<Reply> {
    if request.method == "GET" && request.path == "/api/auth/providers" {
        return Ok(Reply::Json(json!({ "providers": [] })));
    }
    let mut state = shared.state();
    let token = request
        .header("authorization")
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if request.method == "POST" && request.path == "/api/account/v1/deletion/status" {
        let asked: Value = serde_json::from_slice(&request.body).unwrap_or_default();
        let deleted = state.account_deleted && asked["userId"] == state.synthetic_user_id;
        return Ok(Reply::Json(json!({ "deleted": deleted })));
    }
    if token != state.expected_token
        || state.revoked_tokens.contains(token)
        || state.account_deleted
    {
        return Err(refuse(401, "UNAUTHORIZED", "Invalid bearer token"));
    }
    if request.method == "POST" && request.path == "/api/account/v1/deletion/code" {
        return Ok(Reply::Json(json!({ "expiresIn": 600 })));
    }
    if request.method == "POST" && request.path == "/api/account/v1/deletion" {
        let sent: Value = serde_json::from_slice(&request.body).unwrap_or_default();
        if sent["code"] != DELETION_CODE {
            return Err(refuse(400, "INVALID_CODE", "Another code"));
        }
        state.account_deleted = true;
        return Ok(Reply::Json(json!({ "deleted": true })));
    }
    if request.method == "GET" && request.path == "/api/auth/get-session" {
        return Ok(Reply::Json(json!({
            "user": {
                "id": state.synthetic_user_id,
                "email": state.synthetic_email,
                "name": state.synthetic_name,
                "emailVerified": true
            },
            "session": { "id": "synthetic-loopback-session" }
        })));
    }
    if request.method == "POST" && request.path == "/api/auth/sign-out" {
        if state.revoke_token_on_sign_out {
            state.revoked_tokens.insert(token.to_owned());
        }
        return Ok(Reply::Json(json!({ "success": true })));
    }

    let Some(route) = route else {
        return Err(refuse(404, "NOT_FOUND", "Unknown route"));
    };
    state.requests.push(SeenRequest {
        route: route.split(':').next().unwrap_or(route).to_owned(),
        query: request.query.clone(),
        body_bytes: request.body.len() as u64,
    });
    let broken = state
        .forced_status_error
        .or_else(|| state.broken_routes.get(route).copied());
    if let Some(status) = broken {
        return Err(refuse(status, "UPSTREAM_ERROR", "Injected server error"));
    }
    let spoken = request
        .header(SYNC_PROTOCOL_HEADER)
        .and_then(|v| v.parse::<u32>().ok());
    if spoken != Some(state.protocol) {
        return Err(Refusal {
            status: 426,
            body: json!({
                "code": "CLIENT_UPGRADE_REQUIRED",
                "minimum": state.protocol,
                "current": state.protocol,
            }),
        });
    }
    state.log.check_stream(request.header(SYNC_STREAM_HEADER))?;

    match (request.method.as_str(), route) {
        ("GET", "usage") => {
            let usage = state.log.usage();
            let old = HostedUsage {
                used_bytes: state.old_library_bytes,
                ..usage
            };
            let mut body = json!(usage);
            body["namespaces"] = json!({ OLD_NAMESPACE: old, SYNC_NAMESPACE_LORO_V2: usage });
            Ok(reply(&body))
        }
        ("POST", "commit") => {
            if request.header("content-type") != Some(BATCH_CONTENT_TYPE) {
                return Err(refuse(415, "INVALID_CONTENT_TYPE", "a framed batch"));
            }
            let (header, bodies) = split_frame(&request.body)
                .ok_or_else(|| refuse(400, "INVALID_BATCH", "no header"))?;
            let committed = state.log.commit(header, bodies)?;
            shared.news.notify_all();
            Ok(reply(&committed))
        }
        ("GET", "changes" | "changes:assets") => {
            let query = request.query(&["channel", "cursor", "limit", "wait"])?;
            let channel = channel(&query)?;
            let limit = number(&query, "limit", 500)?;
            let wait = number(&query, "wait", 0)?;
            if limit > MAX_CHANGES_PAGE || wait > MAX_WAIT_SECONDS as usize {
                return Err(refuse(400, "INVALID_REQUEST", "limit or wait"));
            }
            let cursor = query.get("cursor").map(String::as_str);
            let until = Instant::now() + Duration::from_secs(wait as u64);
            let mut asked_before = None;
            loop {
                let page = state.log.changes(channel, cursor, limit)?;
                let asked = asked_before.get_or_insert_with(|| page.wanted.clone());
                let left = until.saturating_duration_since(Instant::now());
                if !page.records.is_empty()
                    || page.wanted.iter().any(|w| !asked.contains(w))
                    || left.is_zero()
                    || state.offline
                    || shared.stop.load(Ordering::SeqCst)
                    || hung_up(stream)
                {
                    return Ok(reply(&page));
                }
                state.waiting += 1;
                state = shared
                    .news
                    .wait_timeout(state, left.min(Duration::from_millis(50)))
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
                state.waiting -= 1;
            }
        }
        ("POST", "fetch") => {
            let body = request.json(&["ids"])?;
            let ids: Vec<String> = body
                .get("ids")
                .and_then(|ids| serde_json::from_value(ids.clone()).ok())
                .ok_or_else(|| refuse(400, "INVALID_REQUEST", "ids"))?;
            let (header, bodies) = state.log.fetch(&ids)?;
            let header = frame_header(&header).map_err(|e| refuse(500, "FRAME", e.to_string()))?;
            Ok(Reply::Bytes {
                content_type: BATCH_CONTENT_TYPE,
                sha256: None,
                parts: std::iter::once(Arc::new(header)).chain(bodies).collect(),
            })
        }
        ("GET", "objects") => {
            let id = request.path.rsplit('/').next().unwrap_or_default();
            let (body, sha256) = state
                .log
                .object(id)
                .ok_or_else(|| refuse(404, "OBJECT_NOT_FOUND", id))?;
            Ok(Reply::Bytes {
                content_type: "application/octet-stream",
                sha256: Some(sha256),
                parts: vec![body],
            })
        }
        ("GET", "inventory" | "inventory:assets") => {
            let query = request.query(&["channel", "after", "limit"])?;
            let channel = channel(&query)?;
            let limit = number(&query, "limit", 1000)?;
            let after = query.get("after").map_or("", String::as_str);
            Ok(Reply::Json(state.log.inventory(channel, after, limit)?))
        }
        ("POST", "damaged") => {
            let body = request.json(&["id", "reason"])?;
            let (Some(id), Some(_)) = (
                body.get("id").and_then(Value::as_str),
                body.get("reason").and_then(Value::as_str),
            ) else {
                return Err(refuse(400, "INVALID_REQUEST", "id and reason"));
            };
            state.log.damaged(id);
            shared.news.notify_all();
            Ok(Reply::Json(json!({ "stream": state.log.stream() })))
        }
        _ => Err(refuse(404, "NOT_FOUND", "Unknown route")),
    }
}

fn reply(value: &impl Serialize) -> Reply {
    Reply::Json(serde_json::to_value(value).expect("an answer serializes"))
}

fn channel(query: &BTreeMap<String, String>) -> Answer<Channel> {
    match query.get("channel").map(String::as_str) {
        Some("docs") => Ok(Channel::Docs),
        Some("assets") => Ok(Channel::Assets),
        _ => Err(refuse(400, "INVALID_REQUEST", "channel")),
    }
}

fn number(query: &BTreeMap<String, String>, field: &str, default: usize) -> Answer<usize> {
    query.get(field).map_or(Ok(default), |v| {
        v.parse().map_err(|_| refuse(400, "INVALID_REQUEST", field))
    })
}

fn write_answer(
    stream: &mut TcpStream,
    answer: Answer<Reply>,
    retry_after: Option<u64>,
    clock_ahead: Duration,
) -> std::io::Result<()> {
    let (status, content_type, sha256, parts) = match answer {
        Ok(Reply::Json(value)) => (200, "application/json", None, vec![Arc::new(bytes(&value))]),
        Ok(Reply::Bytes {
            content_type,
            sha256,
            parts,
        }) => (200, content_type, sha256, parts),
        Err(refusal) => (
            refusal.status,
            "application/json",
            None,
            vec![Arc::new(bytes(&refusal.body))],
        ),
    };
    let length: usize = parts.iter().map(|p| p.len()).sum();
    // The service sends large bytes in pieces, without their length.
    let chunked = content_type != "application/json" && length > 64 * 1024;
    write!(
        stream,
        "HTTP/1.1 {status} {}\r\nDate: {}\r\nContent-Type: {content_type}\r\n",
        if status == 200 { "OK" } else { "Refused" },
        httpdate::fmt_http_date(std::time::SystemTime::now() + clock_ahead),
    )?;
    if chunked {
        write!(stream, "Transfer-Encoding: chunked\r\n")?;
    } else {
        write!(stream, "Content-Length: {length}\r\n")?;
    }
    if let Some(sha256) = sha256 {
        write!(stream, "{CONTENT_SHA256_HEADER}: {sha256}\r\n")?;
    }
    if status >= 429
        && let Some(seconds) = retry_after
    {
        write!(stream, "Retry-After: {seconds}\r\n")?;
    }
    write!(stream, "\r\n")?;
    for part in &parts {
        if !chunked {
            stream.write_all(part)?;
            continue;
        }
        for piece in part.chunks(64 * 1024) {
            write!(stream, "{:x}\r\n", piece.len())?;
            stream.write_all(piece)?;
            write!(stream, "\r\n")?;
        }
    }
    if chunked {
        write!(stream, "0\r\n\r\n")?;
    }
    stream.flush()
}

fn bytes(value: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_default()
}
