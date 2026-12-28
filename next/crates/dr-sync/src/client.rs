//! HTTP transport of the `loro-v2` contract ([`crate::protocol`]).
//!
//! Calls block their caller, but run on one small async runtime so that a
//! transfer can be judged by its progress instead of a total time (an
//! attachment on a slow line may take minutes), cancelled at once (a request
//! held open for news must not delay quitting), and downloaded several at a
//! time while the caller imports what has arrived.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::future::Future;
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

use bytes::Bytes;
use reqwest::{Method, Response};
use serde::de::DeserializeOwned;
use tokio::runtime::Runtime;
use tokio::sync::watch;
use tokio::task::JoinSet;
use url::Url;

use crate::protocol::{
    BATCH_CONTENT_TYPE, ChangesPage, Channel, CommitHeader, CommitReply, DamageReason, FetchHeader,
    FetchStatus, HostedUsage, InventoryPage, MAX_BATCH_BYTES, MAX_BATCH_HEADER_BYTES,
    MAX_BATCH_ITEMS, MAX_FETCH_OBJECT_BYTES, MAX_OBJECT_BYTES, OLD_NAMESPACE,
    SYNC_NAMESPACE_LORO_V2, SYNC_PROTOCOL, SYNC_PROTOCOL_HEADER, SYNC_STREAM_HEADER, SyncError,
    SyncItem, error_for_response, frame_header, split_frame, validate_sync_url,
    verify_payload_integrity,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// A transfer that moves nothing for this long is given up.
const STALL_LIMIT: Duration = Duration::from_secs(30);
/// Upload bytes handed over at a time; each hand-over counts as progress.
const UPLOAD_CHUNK: usize = 64 * 1024;
/// What the system may still hold of an upload after the last chunk was
/// handed over, and the slowest line it is given time for.
const SEND_BUFFER_BYTES: u64 = 4 * 1024 * 1024;
const SLOWEST_BYTES_PER_SECOND: u64 = 16 * 1024;
/// Downloads under way at once.
const PARALLEL_DOWNLOADS: usize = 4;
/// How often the caller of a long transfer gets to do something else.
const MEANWHILE: Duration = Duration::from_secs(5);

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("dr-sync:io")
            .enable_all()
            .build()
            .expect("sync transport runtime")
    })
}

fn ensure_rustls_provider() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// Stops the transfers of one engine at once, wherever they are.
#[derive(Clone, Debug)]
pub struct CancelToken(Arc<watch::Sender<bool>>);

impl Default for CancelToken {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(false)))
    }
}

impl CancelToken {
    pub fn cancel(&self) {
        self.0.send_replace(true);
    }

    /// Let transfers run again.
    pub fn reset(&self) {
        self.0.send_replace(false);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow()
    }

    pub fn check(&self) -> Result<(), SyncError> {
        if self.is_cancelled() {
            return Err(SyncError::Cancelled);
        }
        Ok(())
    }

    async fn cancelled(&self) {
        let mut seen = self.0.subscribe();
        let _ = seen.wait_for(|cancelled| *cancelled).await;
    }
}

/// When a transfer has stood still for too long.
struct Progress {
    limit: Duration,
    given_up: Mutex<Instant>,
}

impl Progress {
    fn new(limit: Duration) -> Arc<Self> {
        Arc::new(Self {
            limit,
            given_up: Mutex::new(Instant::now() + limit),
        })
    }

    /// Something moved; the next move may take `extra` longer than usual.
    fn moved(&self, extra: Duration) {
        *self.given_up.lock().unwrap_or_else(|e| e.into_inner()) =
            Instant::now() + self.limit + extra;
    }

    async fn stalled(&self) {
        loop {
            let at = *self.given_up.lock().unwrap_or_else(|e| e.into_inner());
            let left = at.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            tokio::time::sleep(left).await;
        }
    }
}

/// An object to download, as its record describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectRef {
    pub id: String,
    pub size: u64,
    pub sha256: String,
}

/// What a download came to.
#[derive(Clone, Debug)]
pub enum Download {
    Object(Bytes),
    /// Superseded and released, or never there.
    Gone,
    /// Not the object its record names.
    Damaged(String),
}

/// What a download hands its caller.
pub enum Arrival {
    Object(ObjectRef, Download),
    /// Nothing arrived for a while; other work need not wait.
    Meanwhile,
}

/// An item to commit with its body; tombstones have none.
#[derive(Clone, Debug)]
pub struct Outgoing {
    pub item: SyncItem,
    pub body: Option<Bytes>,
}

/// A request body in pieces, so that nothing is copied to be sent.
struct Upload {
    parts: Vec<Bytes>,
    size: u64,
    content_type: &'static str,
}

/// Client for `/api/sync/v1/loro-v2/...`.
#[derive(Clone)]
pub struct SyncHttpClient {
    base_url: String,
    http: reqwest::Client,
    cancel: CancelToken,
    stream: Arc<Mutex<Option<String>>>,
    /// The service's clock in its last answer (Unix milliseconds).
    service_ms: Arc<Mutex<Option<u64>>>,
    stall_limit: Duration,
}

impl SyncHttpClient {
    pub fn new(base_url: impl Into<String>) -> Result<Self, SyncError> {
        ensure_rustls_provider();
        let base_url = base_url.into().trim_end_matches('/').to_string();
        let probe = format!("{base_url}/api/sync/v1/{SYNC_NAMESPACE_LORO_V2}/");
        validate_sync_url(&base_url, &probe)?;
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            // The system's proxy; a development origin on this computer
            // directly (`dr_platform::proxy`).
            .proxy(dr_platform::proxy::system())
            .build()
            .map_err(|e| SyncError::Offline(e.to_string()))?;
        Ok(Self {
            base_url,
            http,
            cancel: CancelToken::default(),
            stream: Arc::new(Mutex::new(None)),
            service_ms: Arc::new(Mutex::new(None)),
            stall_limit: STALL_LIMIT,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn cancel_token(&self) -> &CancelToken {
        &self.cancel
    }

    /// The same connection with a cancellation of its own.
    pub fn with_cancel(&self, cancel: CancelToken) -> Self {
        Self {
            cancel,
            ..self.clone()
        }
    }

    /// The stream this device's memory belongs to, sent with every request
    /// from now on (`None` before the first contact).
    pub fn set_stream(&self, stream: Option<String>) {
        *self.stream.lock().unwrap_or_else(|e| e.into_inner()) = stream;
    }

    /// What time it was at the service when it last answered (Unix
    /// milliseconds, to the second); `None` when that answer did not say.
    pub fn service_ms(&self) -> Option<u64> {
        *self.service_ms.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Give up on a transfer that moves nothing for `limit` instead of the
    /// default (tests).
    pub fn set_stall_limit(&mut self, limit: Duration) {
        self.stall_limit = limit;
    }

    /// Runs `request` to its end unless the client is cancelled first.
    fn run<T>(&self, request: impl Future<Output = Result<T, SyncError>>) -> Result<T, SyncError> {
        runtime().block_on(async {
            tokio::select! {
                biased;
                () = self.cancel.cancelled() => Err(SyncError::Cancelled),
                done = request => done,
            }
        })
    }

    fn url(&self, path_and_query: &str) -> Result<Url, SyncError> {
        validate_sync_url(
            &self.base_url,
            &format!("{}{path_and_query}", self.base_url),
        )
    }

    fn log_url(&self, path_and_query: &str) -> Result<Url, SyncError> {
        self.url(&format!(
            "/api/sync/v1/{SYNC_NAMESPACE_LORO_V2}/{path_and_query}"
        ))
    }

    /// Sends one request and returns its successful response, body unread.
    /// `held` is how long the service may hold the answer back on purpose.
    async fn send(
        &self,
        access_token: &str,
        method: Method,
        url: Url,
        upload: Option<Upload>,
        held: Duration,
    ) -> Result<Response, SyncError> {
        let mut request = self
            .http
            .request(method, url)
            .bearer_auth(access_token)
            .header(SYNC_PROTOCOL_HEADER, SYNC_PROTOCOL);
        let stream = self
            .stream
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(stream) = stream {
            request = request.header(SYNC_STREAM_HEADER, stream);
        }
        let progress = Progress::new(self.stall_limit + held);
        let mut large = false;
        if let Some(upload) = upload {
            large = upload.size > UPLOAD_CHUNK as u64;
            let moving = Arc::clone(&progress);
            let mut left = upload.size;
            let chunks = upload
                .parts
                .into_iter()
                .flat_map(chunked)
                .map(move |chunk| {
                    left -= chunk.len() as u64;
                    let buffered = if left == 0 {
                        upload.size.min(SEND_BUFFER_BYTES)
                    } else {
                        0
                    };
                    moving.moved(Duration::from_secs(buffered / SLOWEST_BYTES_PER_SECOND));
                    Ok::<_, Infallible>(chunk)
                });
            request = request
                .header(reqwest::header::CONTENT_TYPE, upload.content_type)
                .header(reqwest::header::CONTENT_LENGTH, upload.size)
                .body(reqwest::Body::wrap_stream(futures::stream::iter(chunks)));
        }
        let response = tokio::select! {
            sent = request.send() => sent.map_err(|e| transport_error(&e, large))?,
            () = progress.stalled() => {
                return Err(SyncError::Interrupted(format!(
                    "nothing moved for {:?}",
                    self.stall_limit
                )));
            }
        };
        let status = response.status().as_u16();
        if response.status().is_success() {
            *self.service_ms.lock().unwrap_or_else(|e| e.into_inner()) = response
                .headers()
                .get(reqwest::header::DATE)
                .and_then(|v| httpdate::parse_http_date(v.to_str().ok()?).ok())
                .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|at| at.as_millis() as u64);
            return Ok(response);
        }
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse().ok())
            .map(Duration::from_secs);
        // What went wrong stays known even when its text does not arrive.
        let body = self.read(response, 64 * 1024).await.unwrap_or_default();
        Err(error_for_response(status, retry_after, &body))
    }

    /// Reads a response of at most `most` bytes.
    async fn read(&self, mut response: Response, most: u64) -> Result<Bytes, SyncError> {
        let mut body = Vec::with_capacity(
            response
                .content_length()
                .unwrap_or(0)
                .min(most)
                .try_into()
                .unwrap_or(0),
        );
        loop {
            let chunk = tokio::time::timeout(self.stall_limit, response.chunk())
                .await
                .map_err(|_| {
                    SyncError::Interrupted(format!("nothing moved for {:?}", self.stall_limit))
                })?
                .map_err(|e| SyncError::Interrupted(describe(&e)))?;
            let Some(chunk) = chunk else {
                return Ok(body.into());
            };
            if body.len() as u64 + chunk.len() as u64 > most {
                return Err(SyncError::ObjectTooLarge {
                    size: body.len() as u64 + chunk.len() as u64,
                    limit: most,
                });
            }
            body.extend_from_slice(&chunk);
        }
    }

    async fn json<T: DeserializeOwned>(&self, response: Response) -> Result<T, SyncError> {
        let status = response.status().as_u16();
        let body = self.read(response, 64 * 1024 * 1024).await?;
        serde_json::from_slice(&body).map_err(|e| SyncError::Server {
            status,
            code: None,
            message: format!("invalid response JSON: {e}"),
            retry_after: None,
        })
    }

    fn get<T: DeserializeOwned>(
        &self,
        access_token: &str,
        url: Url,
        held: Duration,
    ) -> Result<T, SyncError> {
        self.run(async {
            let response = self
                .send(access_token, Method::GET, url, None, held)
                .await?;
            self.json(response).await
        })
    }

    /// `GET /usage`.
    pub fn fetch_usage(&self, access_token: &str) -> Result<HostedUsage, SyncError> {
        self.get(access_token, self.log_url("usage")?, Duration::ZERO)
    }

    /// How much Drifting 0.1 keeps in the account's cloud: `GET /usage` names
    /// its namespace beside this client's own, and nothing else here does.
    pub fn old_library_bytes(&self, access_token: &str) -> Result<u64, SyncError> {
        #[derive(serde::Deserialize)]
        struct Reply {
            #[serde(default)]
            namespaces: std::collections::BTreeMap<String, HostedUsage>,
        }
        let reply: Reply = self.get(access_token, self.log_url("usage")?, Duration::ZERO)?;
        Ok(reply
            .namespaces
            .get(OLD_NAMESPACE)
            .map_or(0, |n| n.used_bytes))
    }

    /// `POST /commit`: one transaction, one result per item. While a large
    /// body is on its way, `meanwhile` runs now and then on this thread; its
    /// error gives the transfer up.
    pub fn commit(
        &self,
        access_token: &str,
        expect_empty: bool,
        items: &[Outgoing],
        meanwhile: &mut dyn FnMut() -> Result<(), SyncError>,
    ) -> Result<CommitReply, SyncError> {
        let header = frame_header(&CommitHeader {
            expect_empty,
            items: items.iter().map(|i| &i.item).collect(),
        })?;
        let mut parts = vec![Bytes::from(header)];
        parts.extend(items.iter().filter_map(|i| i.body.clone()));
        let upload = Upload {
            size: parts.iter().map(|p| p.len() as u64).sum(),
            parts,
            content_type: BATCH_CONTENT_TYPE,
        };
        let url = self.log_url("commit")?;
        let (client, token) = (self.clone(), access_token.to_owned());
        // Dropping the set (an error, a cancelled engine) aborts the request.
        let mut sending: JoinSet<Result<CommitReply, SyncError>> = JoinSet::new();
        sending.spawn_on(
            async move {
                let response = client
                    .send(&token, Method::POST, url, Some(upload), Duration::ZERO)
                    .await?;
                client.json(response).await
            },
            runtime().handle(),
        );
        let reply = loop {
            match self.next(&mut sending)? {
                Next::Done(reply) => break reply?,
                Next::Meanwhile => meanwhile()?,
                Next::Finished => return Err(SyncError::Cancelled),
            }
        };
        if reply.results.len() != items.len() {
            return Err(SyncError::Server {
                status: 200,
                code: None,
                message: format!("{} results for {} items", reply.results.len(), items.len()),
                retry_after: None,
            });
        }
        Ok(reply)
    }

    /// `GET /changes` after `cursor` (from the beginning without one). With
    /// `wait`, an answer with nothing new is held back that many seconds.
    pub fn changes(
        &self,
        access_token: &str,
        channel: Channel,
        cursor: Option<&str>,
        limit: usize,
        wait: u32,
    ) -> Result<ChangesPage, SyncError> {
        let mut url = self.log_url("changes")?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("channel", channel.as_str());
            if let Some(cursor) = cursor {
                query.append_pair("cursor", cursor);
            }
            query.append_pair("limit", &limit.to_string());
            if wait > 0 {
                query.append_pair("wait", &wait.to_string());
            }
        }
        self.get(access_token, url, Duration::from_secs(wait.into()))
    }

    /// Whether this account's stream holds nothing at all: no object and no
    /// tombstone in either channel. Asked once; an unreachable server or an
    /// expired session is an error, never "empty".
    pub fn stream_is_empty(&self, access_token: &str) -> Result<bool, SyncError> {
        for channel in [Channel::Docs, Channel::Assets] {
            let page = self.changes(access_token, channel, None, 1, 0)?;
            if !page.records.is_empty() || page.has_more {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Every page of `GET /inventory`.
    pub(crate) fn inventory(
        &self,
        access_token: &str,
        channel: Channel,
        limit: usize,
    ) -> Result<InventoryPage, SyncError> {
        let mut all: Option<InventoryPage> = None;
        loop {
            let mut url = self.log_url("inventory")?;
            {
                let mut query = url.query_pairs_mut();
                query.append_pair("channel", channel.as_str());
                query.append_pair("limit", &limit.to_string());
                if let Some(after) = all.as_ref().and_then(|a| a.after.as_deref()) {
                    query.append_pair("after", after);
                }
            }
            let page: InventoryPage = self.get(access_token, url, Duration::ZERO)?;
            let merged = match all.take() {
                None => page,
                Some(mut so_far) => {
                    so_far.docs.extend(page.docs);
                    so_far.books.extend(page.books);
                    so_far.assets.extend(page.assets);
                    so_far.after = page.after;
                    so_far.has_more = page.has_more;
                    so_far
                }
            };
            if !merged.has_more || merged.after.is_none() {
                return Ok(merged);
            }
            all = Some(merged);
        }
    }

    /// `POST /damaged`: an object whose bytes cannot be used.
    pub fn report_damaged(
        &self,
        access_token: &str,
        id: &str,
        reason: DamageReason,
    ) -> Result<(), SyncError> {
        let body = serde_json::to_vec(&serde_json::json!({ "id": id, "reason": reason }))?;
        let upload = Upload {
            size: body.len() as u64,
            parts: vec![Bytes::from(body)],
            content_type: "application/json",
        };
        let url = self.log_url("damaged")?;
        self.run(async {
            self.send(
                access_token,
                Method::POST,
                url,
                Some(upload),
                Duration::ZERO,
            )
            .await
            .map(drop)
        })
    }

    /// The next finished task, at the latest after [`MEANWHILE`].
    fn next<T: 'static>(
        &self,
        tasks: &mut JoinSet<Result<T, SyncError>>,
    ) -> Result<Next<T>, SyncError> {
        self.run(async {
            Ok(
                match tokio::time::timeout(MEANWHILE, tasks.join_next()).await {
                    Err(_) => Next::Meanwhile,
                    Ok(None) => Next::Finished,
                    Ok(Some(Ok(done))) => Next::Done(done),
                    Ok(Some(Err(e))) => Next::Done(Err(SyncError::Interrupted(e.to_string()))),
                },
            )
        })
    }

    /// Downloads `objects`, several requests at a time, and hands each to
    /// `arrived` on this thread as soon as its request is done (in no
    /// particular order). A failed request or an error from `arrived` stops
    /// the rest.
    pub fn download(
        &self,
        access_token: &str,
        objects: Vec<ObjectRef>,
        arrived: &mut dyn FnMut(Arrival) -> Result<(), SyncError>,
    ) -> Result<(), SyncError> {
        let mut waiting = plan_downloads(objects);
        // Dropping the set (an error, a cancelled engine) aborts the rest.
        let mut running: JoinSet<Result<Vec<(ObjectRef, Fetched)>, SyncError>> = JoinSet::new();
        loop {
            while running.len() < PARALLEL_DOWNLOADS
                && let Some(request) = waiting.pop_front()
            {
                let client = self.clone();
                let token = access_token.to_owned();
                running.spawn_on(
                    async move { client.download_one(&token, request).await },
                    runtime().handle(),
                );
            }
            let done = match self.next(&mut running)? {
                Next::Done(done) => done?,
                Next::Finished => return Ok(()),
                Next::Meanwhile => {
                    arrived(Arrival::Meanwhile)?;
                    continue;
                }
            };
            let mut again = Vec::new();
            for (object, fetched) in done {
                match fetched {
                    Fetched::Done(download) => arrived(Arrival::Object(object, download))?,
                    Fetched::Deferred => again.push(object),
                }
            }
            waiting.extend(plan_downloads(again));
        }
    }

    async fn download_one(
        &self,
        access_token: &str,
        mut request: Vec<ObjectRef>,
    ) -> Result<Vec<(ObjectRef, Fetched)>, SyncError> {
        if request.len() == 1 && request[0].size > MAX_FETCH_OBJECT_BYTES {
            let object = request.remove(0);
            let download = self.object(access_token, &object).await?;
            return Ok(vec![(object, Fetched::Done(download))]);
        }
        let ids: Vec<&str> = request.iter().map(|o| o.id.as_str()).collect();
        let body = serde_json::to_vec(&serde_json::json!({ "ids": ids }))?;
        let upload = Upload {
            size: body.len() as u64,
            parts: vec![Bytes::from(body)],
            content_type: "application/json",
        };
        let response = self
            .send(
                access_token,
                Method::POST,
                self.log_url("fetch")?,
                Some(upload),
                Duration::ZERO,
            )
            .await?;
        let framed = self
            .read(
                response,
                4 + MAX_BATCH_HEADER_BYTES as u64 + MAX_BATCH_BYTES,
            )
            .await?;
        split_fetch(request, &framed)
    }

    async fn object(&self, access_token: &str, object: &ObjectRef) -> Result<Download, SyncError> {
        if object.size > MAX_OBJECT_BYTES {
            return Ok(Download::Damaged(format!("{} bytes", object.size)));
        }
        let url = self.log_url(&format!("objects/{}", object.id))?;
        let response = match self
            .send(access_token, Method::GET, url, None, Duration::ZERO)
            .await
        {
            Ok(response) => response,
            Err(SyncError::Server { status: 404, .. }) => return Ok(Download::Gone),
            Err(e) => return Err(e),
        };
        match self.read(response, object.size).await {
            Ok(body) => Ok(judge(object, body)),
            Err(SyncError::ObjectTooLarge { size, .. }) => {
                Ok(Download::Damaged(format!("{size} bytes and more")))
            }
            Err(e) => Err(e),
        }
    }
}

enum Fetched {
    Done(Download),
    Deferred,
}

enum Next<T> {
    Done(Result<T, SyncError>),
    Meanwhile,
    /// No task is left.
    Finished,
}

/// One request per object too large for a batch, and as few batches as the
/// limits allow for the others, in order.
fn plan_downloads(objects: Vec<ObjectRef>) -> VecDeque<Vec<ObjectRef>> {
    let mut requests = VecDeque::new();
    let mut batch: Vec<ObjectRef> = Vec::new();
    let mut bytes = 0;
    for object in objects {
        if object.size > MAX_FETCH_OBJECT_BYTES {
            requests.push_back(vec![object]);
            continue;
        }
        if batch.len() == MAX_BATCH_ITEMS || bytes + object.size > MAX_BATCH_BYTES {
            requests.push_back(std::mem::take(&mut batch));
            bytes = 0;
        }
        bytes += object.size;
        batch.push(object);
    }
    if !batch.is_empty() {
        requests.push_back(batch);
    }
    requests
}

fn split_fetch(
    request: Vec<ObjectRef>,
    framed: &Bytes,
) -> Result<Vec<(ObjectRef, Fetched)>, SyncError> {
    let broken = |message: &str| SyncError::Server {
        status: 200,
        code: None,
        message: format!("invalid batch: {message}"),
        retry_after: None,
    };
    let (header, bodies) = split_frame(framed).ok_or_else(|| broken("no header"))?;
    let header: FetchHeader = serde_json::from_slice(header).map_err(|e| broken(&e.to_string()))?;
    let mut bodies = framed.slice_ref(bodies);
    let mut answers = std::collections::HashMap::new();
    for object in header.objects {
        let fetched = match object.status {
            FetchStatus::Gone => Fetched::Done(Download::Gone),
            FetchStatus::Deferred => Fetched::Deferred,
            FetchStatus::Ok => {
                let size = object.size.and_then(|s| usize::try_from(s).ok());
                let Some(size) = size.filter(|s| *s <= bodies.len()) else {
                    return Err(broken("a body is cut short"));
                };
                Fetched::Done(Download::Object(bodies.split_to(size)))
            }
        };
        answers.insert(object.id, fetched);
    }
    let answered = answers.values().any(|f| matches!(f, Fetched::Done(_)));
    request
        .into_iter()
        .map(|object| {
            let fetched = match answers.remove(&object.id) {
                Some(Fetched::Done(Download::Object(body))) => Fetched::Done(judge(&object, body)),
                // An answer that defers everything would be asked for ever.
                Some(Fetched::Deferred) if !answered => return Err(broken("nothing in it")),
                Some(fetched) => fetched,
                None => return Err(broken("an object is missing")),
            };
            Ok((object, fetched))
        })
        .collect()
}

fn judge(object: &ObjectRef, body: Bytes) -> Download {
    match verify_payload_integrity(&body, &object.sha256, object.size) {
        Ok(()) => Download::Object(body),
        Err(e) => Download::Damaged(e.to_string()),
    }
}

fn chunked(mut part: Bytes) -> impl Iterator<Item = Bytes> + Send {
    std::iter::from_fn(move || {
        (!part.is_empty()).then(|| part.split_to(part.len().min(UPLOAD_CHUNK)))
    })
}

/// A request that got no answer: the service was not reached, unless a large
/// body was already on its way (a proxy or the service may drop just that).
fn transport_error(e: &reqwest::Error, large: bool) -> SyncError {
    if large && !e.is_connect() {
        return SyncError::Interrupted(describe(e));
    }
    SyncError::Offline(describe(e))
}

/// The error with its causes, without the address it went to.
fn describe(e: &reqwest::Error) -> String {
    use std::error::Error as _;
    let mut out = String::new();
    let mut cause = e.source();
    while let Some(err) = cause {
        if !out.is_empty() {
            out.push_str(": ");
        }
        out.push_str(&err.to_string());
        cause = err.source();
    }
    if out.is_empty() {
        out = "the request failed".into();
    }
    out
}
