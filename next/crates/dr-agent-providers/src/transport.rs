use std::collections::HashMap;
use std::pin::Pin;
use std::sync::OnceLock;
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime};

use dr_agent::{
    Cancellation, Driver, DriverEvent, DriverRequest, Provider, RequestPurpose, RunConfig, Usage,
};
use dr_model::conversation::{ConversationEntry, ConversationEntryKind};
use futures::{SinkExt, Stream, StreamExt, channel::mpsc, stream::BoxStream};
use serde_json::{Value, json};

use crate::consent::Consents;
use crate::credentials::Credentials;
use crate::oauth::{OAuth, OAuthCancellation, OAuthEndpoints};
use crate::{ProviderError, Result, SseParser, anthropic, chat, deepseek, local, responses};

static EXECUTOR: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

fn executor() -> &'static tokio::runtime::Runtime {
    EXECUTOR.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("dr-model-http")
            .enable_all()
            .build()
            .expect("model HTTP executor")
    })
}

/// Clone the handle, not a client per provider, attempt, OAuth or catalog call.
#[derive(Clone)]
pub struct HttpClient {
    shared: reqwest::Client,
    /// Chat with a local model server: the same rules, but it may stay
    /// silent for [`crate::local::MODEL_WAIT`] while it loads a model.
    local: reqwest::Client,
    /// Tests only: `(origin, stand-in)` pairs ([`HttpClient::with_stand_in`]).
    #[cfg(any(test, feature = "test-support"))]
    stand_ins: std::sync::Arc<Vec<(String, String)>>,
}

impl HttpClient {
    pub fn new() -> Result<Self> {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = |read: Duration| {
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(20))
                .read_timeout(read)
                .redirect(reqwest::redirect::Policy::none())
                // The system's proxy for the providers, their sign-in and a
                // custom service on the internet; a model server on this
                // computer or the local network directly (`dr_platform::proxy`).
                .proxy(dr_platform::proxy::system())
                // Only the explicit model-attempt policy may repeat a POST.
                // A single request (and paid image requests sharing this
                // client) must not be replayed on a protocol NACK either.
                .retry(reqwest::retry::never())
                .build()
        };
        Ok(Self {
            shared: client(Duration::from_secs(90))?,
            local: client(crate::local::MODEL_WAIT)?,
            #[cfg(any(test, feature = "test-support"))]
            stand_ins: Default::default(),
        })
    }

    pub fn raw(&self) -> &reqwest::Client {
        &self.shared
    }

    /// Tests only: what is sent to `origin` (`https://api.example.com`) goes
    /// to `stand_in` (a loopback fake speaking plain HTTP) instead, as an
    /// injected name resolution would. Everything else, the address rules
    /// included, still sees `origin`. Applies to the model servers' requests
    /// ([`crate::local`] and a [`Provider::Local`] route's chat).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn with_stand_in(mut self, origin: &str, stand_in: &str) -> Self {
        std::sync::Arc::make_mut(&mut self.stand_ins).push((
            origin.trim_end_matches('/').to_owned(),
            stand_in.trim_end_matches('/').to_owned(),
        ));
        self
    }

    /// Where a request for `url` goes: `url` itself outside tests.
    pub(crate) fn destination(&self, url: String) -> String {
        #[cfg(any(test, feature = "test-support"))]
        for (origin, stand_in) in self.stand_ins.iter() {
            if let Some(rest) = url.strip_prefix(origin.as_str())
                && (rest.is_empty() || rest.starts_with('/'))
            {
                return format!("{stand_in}{rest}");
            }
        }
        url
    }

    /// GUI callers can await this handle on their own executor. Network I/O
    /// always runs on the shared Tokio reactor; no Tokio context is required.
    pub fn spawn<F>(&self, future: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        executor().spawn(future)
    }
}

#[derive(Clone, Debug)]
pub struct Endpoints {
    pub deepseek: String,
    pub anthropic: String,
    pub openai: String,
    pub chatgpt: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            deepseek: "https://api.deepseek.com/chat/completions".into(),
            anthropic: "https://api.anthropic.com/v1/messages".into(),
            openai: "https://api.openai.com/v1/responses".into(),
            chatgpt: "https://chatgpt.com/backend-api/codex/responses".into(),
        }
    }
}

impl Endpoints {
    fn get(&self, provider: Provider) -> &str {
        match provider {
            Provider::Deepseek => &self.deepseek,
            Provider::Anthropic => &self.anthropic,
            Provider::Openai => &self.openai,
            Provider::Chatgpt => &self.chatgpt,
            // A local route carries its own address (`ProviderDriver::endpoint`).
            Provider::Local => "",
        }
    }
}

/// The 0.1 pre-effect lease: six samples, exponential 250ms–4s, jitter,
/// Retry-After capped at 60s. Tool-free text is never automatically repeated.
#[derive(Clone, Debug)]
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
    pub jitter: bool,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 6,
            base_delay: Duration::from_millis(250),
            max_delay: Duration::from_secs(4),
            jitter: true,
        }
    }
}

impl RetryPolicy {
    fn delay(&self, attempt: u32, hint: Option<Duration>) -> Duration {
        let delay = self
            .base_delay
            .saturating_mul(2u32.saturating_pow(attempt))
            .min(self.max_delay);
        let delay = if self.jitter {
            let fraction = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .subsec_nanos()
                % 1000;
            delay.mul_f64(0.5 + f64::from(fraction) / 2000.0)
        } else {
            delay
        };
        delay.max(hint.unwrap_or_default().min(Duration::from_secs(60)))
    }
}

/// The one way out to the models. Everything that can carry the author's
/// words (a turn, the look at a picture, a conversation's title, a check-in)
/// is a [`DriverRequest`] given to [`Driver::stream`], and it leaves only for
/// a recipient in [`Consents`]. [`ProviderDriver::check`] alone goes without,
/// and nobody can put words of theirs in it.
#[derive(Clone)]
pub struct ProviderDriver {
    http: HttpClient,
    consents: Consents,
    credentials: Credentials,
    oauth: OAuth,
    endpoints: Endpoints,
    retry: RetryPolicy,
}

/// What a request carries, which decides whether its recipient has to have
/// been agreed to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Carries {
    /// Possibly the author's words, or what the Agent read of the project.
    Content,
    /// The fixed words of [`ProviderDriver::check`].
    Nothing,
}

/// What a provider would not take of a request, and is asked without from
/// then on.
struct Without {
    /// Its own search tool (Anthropic's, on a model that has none).
    search: bool,
    /// The thinking of earlier rounds: at Anthropic what a change in the
    /// history before it made invalid ([`anthropic::history_changed`]), at a
    /// custom service all it had sent beside its answers
    /// ([`chat::refuses_what_it_sent`]).
    thinking: bool,
}

/// What one attempt at a response has done with its events.
#[derive(Default)]
struct Sent {
    /// Held back until the whole response is checked.
    pending: Vec<DriverEvent>,
    /// Whether any text or thinking is already with the runtime.
    shown: bool,
    /// Whether the runtime still shows what an earlier attempt had said.
    void: bool,
}

impl Sent {
    /// Hands `event` on. What an attempt that broke off had shown goes only
    /// now that there is something to put in its place: should no other
    /// attempt get this far, it stays.
    async fn show(
        &mut self,
        sender: &mut mpsc::Sender<dr_agent::Result<DriverEvent>>,
        event: DriverEvent,
    ) -> Result<()> {
        if std::mem::take(&mut self.void) {
            publish(sender, DriverEvent::Restart).await?;
        }
        publish(sender, event).await
    }
}

impl ProviderDriver {
    /// `consents`: whom the author has agreed to send content to.
    pub fn new(http: HttpClient, consents: Consents, credentials: Credentials) -> Self {
        Self::with_endpoints(
            http,
            consents,
            credentials,
            Endpoints::default(),
            OAuthEndpoints::default(),
            RetryPolicy::default(),
        )
    }

    /// Overrides are for an explicitly configured gateway or a loopback test
    /// service. Credentials never follow HTTP redirects.
    pub fn with_endpoints(
        http: HttpClient,
        consents: Consents,
        credentials: Credentials,
        endpoints: Endpoints,
        oauth_endpoints: OAuthEndpoints,
        retry: RetryPolicy,
    ) -> Self {
        let oauth = OAuth::new(credentials.clone(), oauth_endpoints);
        Self {
            http,
            consents,
            credentials,
            oauth,
            endpoints,
            retry,
        }
    }

    pub fn http(&self) -> &HttpClient {
        &self.http
    }
    pub fn oauth(&self) -> &OAuth {
        &self.oauth
    }
    pub fn credentials(&self) -> &Credentials {
        &self.credentials
    }
    /// Whom this driver, and every clone of it, may send content to.
    pub fn consents(&self) -> &Consents {
        &self.consents
    }

    /// The connection check: one short exchange over `config`'s route, to see
    /// that the key and the model answer. It says only "Return exactly OK.",
    /// whatever `config` holds, so it needs no consent.
    pub fn check(
        &self,
        mut config: RunConfig,
        max_output_tokens: u32,
        cancel: Cancellation,
    ) -> BoxStream<'static, dr_agent::Result<DriverEvent>> {
        const WORDS: &str = "Return exactly OK.";
        const SESSION: &str = "connectivity-check";
        config.system_prompt = WORDS.into();
        config.web_search = false;
        config.max_model_rounds = Some(1);
        config.max_output_tokens = Some(max_output_tokens);
        let request = DriverRequest {
            purpose: RequestPurpose::Chat,
            config: std::sync::Arc::new(config),
            session: SESSION.into(),
            turn: 1,
            round: 1,
            conversation: vec![ConversationEntry {
                id: format!("{SESSION}:1"),
                session: SESSION.into(),
                turn: 1,
                kind: ConversationEntryKind::User,
                payload: json!({"text": WORDS}),
            }],
            tools: Vec::new(),
            images: Default::default(),
        };
        self.send(request, Carries::Nothing, cancel)
    }

    /// Whether the author still agrees to `request`'s recipient.
    fn allowed(&self, request: &DriverRequest, carries: Carries) -> Result<()> {
        match carries {
            Carries::Content => self.consents.allow(&request.config.route),
            Carries::Nothing => self.consents.open(),
        }
    }

    /// Uses candidate BYOK credentials with the same HTTP client and endpoints.
    /// OAuth remains the original subscription connection; this is for API-key
    /// connectivity checks, not for creating another subscription identity.
    pub fn with_credentials(&self, credentials: Credentials) -> Self {
        Self {
            credentials,
            ..self.clone()
        }
    }

    /// The configured endpoint, or a local route's own server. Both are
    /// checked before any request: HTTPS or this computer for the four
    /// providers; for a route's own server, this computer or the local
    /// network, or HTTPS on the internet.
    fn endpoint(&self, request: &DriverRequest) -> Result<String> {
        let route = &request.config.route;
        if route.provider == Provider::Local {
            let local = route.local.as_ref().ok_or_else(|| {
                ProviderError::new(dr_agent::ModelErrorCategory::Unsupported, false)
            })?;
            let endpoint = local::chat_endpoint(&local.base_url);
            local::validate_endpoint(&endpoint)?;
            return Ok(self.http.destination(endpoint));
        }
        let endpoint = self.endpoints.get(route.provider);
        validate_endpoint(endpoint)?;
        Ok(endpoint.to_owned())
    }

    async fn run(
        &self,
        request: DriverRequest,
        carries: Carries,
        sender: &mut mpsc::Sender<dr_agent::Result<DriverEvent>>,
    ) -> Result<()> {
        self.allowed(&request, carries)?;
        let endpoint = self.endpoint(&request)?;
        let single = single_request(&request)?;
        // With tools, what the runtime acts on (calls, usage, replay, the end)
        // waits for the whole checked response; text and thinking are shown
        // as they come (2026-12-23 作者: 「没有流式传输」), and taken back by
        // a `Restart` once the response asked for again begins to come.
        let checked = !request.tools.is_empty();
        let mut without = Without {
            search: single || !request.config.web_search || search_was_rejected(&request),
            thinking: active_anthropic_replays(&request).any(|r| r.drop_thinking)
                || chat::refused_before(&request),
        };
        let attempts = if checked && !single {
            self.retry.max_attempts.max(1)
        } else {
            1
        };
        let mut void = false;
        for attempt in 0..attempts {
            let mut sent = Sent {
                void,
                ..Sent::default()
            };
            match self
                .attempt(
                    &request,
                    carries,
                    &endpoint,
                    checked,
                    sender,
                    &mut sent,
                    &mut without,
                )
                .await
            {
                Ok(()) => {
                    for event in std::mem::take(&mut sent.pending) {
                        sent.show(sender, event).await?;
                    }
                    return Ok(());
                }
                Err(error) if checked && error.retryable && attempt + 1 < attempts => {
                    void = sent.shown || sent.void;
                    tokio::time::sleep(self.retry.delay(attempt, error.retry_after)).await;
                }
                Err(error) => return Err(error),
            }
        }
        unreachable!("at least one provider attempt")
    }

    #[allow(clippy::too_many_arguments)]
    async fn attempt(
        &self,
        request: &DriverRequest,
        carries: Carries,
        endpoint: &str,
        checked: bool,
        sender: &mut mpsc::Sender<dr_agent::Result<DriverEvent>>,
        sent: &mut Sent,
        without: &mut Without,
    ) -> Result<()> {
        let provider = request.config.route.provider;
        let mut body = wire_request(request, without)?;
        let mut pause_count = 0;
        let mut prior_replay = Vec::new();
        let mut prior_usage = Usage::default();
        let mut searches = search_queries(request);
        let mut index_offset = 0;
        let mut auth_retry = false;
        let mut refreshed = false;
        let oauth_cancel = OAuthCancellation::default();
        loop {
            let client = if provider == Provider::Local {
                &self.http.local
            } else {
                self.http.raw()
            };
            let mut http = client
                .post(endpoint)
                .header("accept", "text/event-stream")
                .json(&body);
            if provider == Provider::Chatgpt {
                let auth = self
                    .oauth
                    .authorization(self.http.raw(), auth_retry && !refreshed, &oauth_cancel)
                    .await?;
                refreshed |= auth_retry;
                http = auth.apply(http);
            } else if provider == Provider::Local {
                let local = request.config.route.local.as_ref();
                let server = local.map(|local| local.server.as_str()).unwrap_or_default();
                match self.credentials.local_key(server).await? {
                    Some(key) => http = http.bearer_auth(key),
                    None if local.is_some_and(|local| local.has_key) => {
                        return Err(ProviderError::from_status(401, ""));
                    }
                    // Most local servers take no key.
                    None => {}
                }
            } else {
                let key = self
                    .credentials
                    .api_key(provider)
                    .await?
                    .ok_or_else(|| ProviderError::from_status(401, ""))?;
                http = if provider == Provider::Anthropic {
                    let http = http
                        .header("x-api-key", key)
                        .header("anthropic-version", "2023-06-01");
                    if body["thinking"].get("block_binding").is_some() {
                        http.header("anthropic-beta", anthropic::THINKING_BINDING)
                    } else {
                        http
                    }
                } else {
                    http.bearer_auth(key)
                };
            }
            // Every way through this loop posts here: the first time, again
            // after a refreshed sign-in, without a refused search tool,
            // without thinking that no longer holds, with the limit's other
            // name, and to go on after a pause.
            self.allowed(request, carries)?;
            let response = http.send().await?;
            let status = response.status().as_u16();
            if !(200..300).contains(&status) {
                let retry_after = response
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(retry_after);
                let text = error_body(response).await.unwrap_or_default();
                if status == 401
                    && provider == Provider::Chatgpt
                    && !auth_retry
                    && pause_count == 0
                    && !request.purpose.is_single()
                {
                    auth_retry = true;
                    continue;
                }
                if status == 400
                    && provider == Provider::Anthropic
                    && !without.search
                    && pause_count == 0
                    && active_anthropic_replays(request).next().is_none()
                    && mentions_web_search(&text)
                    && !request.purpose.is_single()
                {
                    without.search = true;
                    body = wire_request(request, without)?;
                    continue;
                }
                if status == 400
                    && provider == Provider::Anthropic
                    && !without.thinking
                    && body["thinking"]["type"] == "adaptive"
                    && anthropic::history_changed(&text)
                    && !request.purpose.is_single()
                {
                    without.thinking = true;
                    anthropic::drop_changed_thinking(&mut body);
                    continue;
                }
                if matches!(status, 400 | 422)
                    && provider == Provider::Local
                    && !without.thinking
                    && chat::refuses_what_it_sent(&body, &text)
                    && !request.purpose.is_single()
                {
                    without.thinking = true;
                    body = wire_request(request, without)?;
                    continue;
                }
                // OpenAI's newer models, and what passes requests on to them,
                // take the limit under its newer name alone; other servers
                // know only the older one.
                if matches!(status, 400 | 422)
                    && provider == Provider::Local
                    && text.contains("max_completion_tokens")
                    && let Some(max) = body.as_object_mut().and_then(|b| b.remove("max_tokens"))
                {
                    body["max_completion_tokens"] = max;
                    continue;
                }
                let mut error = ProviderError::from_status(status, &text);
                error.retry_after = retry_after;
                return Err(error);
            }
            let mut parser = SseParser::default();
            let mut decoder = Decoder::new(request, index_offset);
            let mut stream = response.bytes_stream().fuse();
            let mut terminal = Vec::new();
            let mut current_usage = Usage::default();
            let mut open = true;
            let mut rest = provider == Provider::Local;
            while open {
                let wires = match stream.next().await {
                    Some(chunk) => parser.push(&chunk?)?,
                    None if std::mem::take(&mut rest) => parser.rest()?.into_iter().collect(),
                    None => {
                        open = false;
                        parser.finish()?;
                        decoder.last_word().into_iter().collect()
                    }
                };
                for wire in wires {
                    for mut event in decoder.push(&wire)? {
                        if let DriverEvent::ToolCall(call) = &event
                            && !request.tools.iter().any(|tool| tool.name == call.name)
                        {
                            return Err(ProviderError::protocol(
                                "model called an unavailable tool",
                            ));
                        }
                        match &mut event {
                            DriverEvent::ProviderTool { activity } => {
                                if let Some(query) = &activity.query {
                                    searches.insert(activity.id.clone(), query.clone());
                                } else {
                                    activity.query = searches.get(&activity.id).cloned();
                                }
                            }
                            DriverEvent::Usage(usage) => {
                                current_usage = *usage;
                                *usage = add_usage(prior_usage, *usage);
                            }
                            DriverEvent::Replay { replay } => {
                                replay.native_search = Some(!without.search);
                                replay.drop_thinking = without.thinking;
                                let mut items = prior_replay.clone();
                                items.append(&mut replay.items);
                                replay.items = items;
                            }
                            _ => {}
                        }
                        if matches!(event, DriverEvent::Finish(_) | DriverEvent::Replay { .. }) {
                            terminal.push(event);
                        } else if checked
                            && !matches!(
                                event,
                                DriverEvent::TextDelta { .. }
                                    | DriverEvent::ThinkingDelta { .. }
                                    | DriverEvent::ThinkingSignature { .. }
                            )
                        {
                            sent.pending.push(event);
                        } else {
                            sent.shown = true;
                            sent.show(sender, event).await?;
                        }
                    }
                }
            }
            if let Some(content) = decoder.finish()? {
                if request.purpose.is_single() {
                    return Err(ProviderError::protocol(
                        "single request cannot continue a paused model response",
                    ));
                }
                if pause_count == 4 {
                    let mut error = ProviderError::protocol("Anthropic pause continuation limit");
                    error.retryable = false;
                    return Err(error);
                }
                pause_count += 1;
                index_offset = decoder.next_index();
                prior_usage = add_usage(prior_usage, current_usage);
                let message = json!({"role":"assistant","content":content});
                prior_replay.push(message.clone());
                body["messages"]
                    .as_array_mut()
                    .ok_or_else(|| ProviderError::protocol("missing Messages request"))?
                    .push(message);
                continue;
            }
            for event in terminal {
                if checked {
                    sent.pending.push(event);
                } else {
                    publish(sender, event).await?;
                }
            }
            return Ok(());
        }
    }
}

impl Driver for ProviderDriver {
    fn stream(
        &self,
        request: DriverRequest,
        cancel: Cancellation,
    ) -> BoxStream<'static, dr_agent::Result<DriverEvent>> {
        self.send(request, Carries::Content, cancel)
    }
}

impl ProviderDriver {
    fn send(
        &self,
        request: DriverRequest,
        carries: Carries,
        cancel: Cancellation,
    ) -> BoxStream<'static, dr_agent::Result<DriverEvent>> {
        let driver = self.clone();
        let watched = self.clone();
        let route = request.config.clone();
        let (mut tx, rx) = mpsc::channel(64);
        let task = self.http.spawn(async move {
            // Cancelled, or the author took their consent back: the request
            // under way ends with it.
            let stopped = async {
                loop {
                    if cancel.is_cancelled() {
                        return ProviderError::cancelled();
                    }
                    let still = match carries {
                        Carries::Content => watched.consents.allow(&route.route),
                        Carries::Nothing => watched.consents.open(),
                    };
                    if let Err(error) = still {
                        return error;
                    }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            };
            let result = tokio::select! {
                result = driver.run(request, carries, &mut tx) => result,
                error = stopped => Err(error),
            };
            if let Err(error) = result {
                let _ = tx.send(Err(error.into())).await;
            }
        });
        Box::pin(TransportStream {
            receiver: rx,
            task,
            receiver_ended: false,
            joined: false,
        })
    }
}

struct TransportStream {
    receiver: mpsc::Receiver<dr_agent::Result<DriverEvent>>,
    task: tokio::task::JoinHandle<()>,
    receiver_ended: bool,
    joined: bool,
}

impl Stream for TransportStream {
    type Item = dr_agent::Result<DriverEvent>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.joined {
            return Poll::Ready(None);
        }
        if !self.receiver_ended {
            match Pin::new(&mut self.receiver).poll_next(cx) {
                Poll::Ready(None) => self.receiver_ended = true,
                other => return other,
            }
        }
        match Pin::new(&mut self.task).poll(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(result) => {
                self.joined = true;
                Poll::Ready(result.err().map(|_| {
                    Err(ProviderError::protocol("model transport worker ended unexpectedly").into())
                }))
            }
        }
    }
}
impl Drop for TransportStream {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn publish(
    sender: &mut mpsc::Sender<dr_agent::Result<DriverEvent>>,
    event: DriverEvent,
) -> Result<()> {
    sender
        .send(Ok(event))
        .await
        .map_err(|_| ProviderError::cancelled())
}

fn wire_request(request: &DriverRequest, without: &Without) -> Result<Value> {
    let search = !without.search;
    match request.config.route.provider {
        Provider::Anthropic => {
            let mut body = anthropic::request(request, search)?;
            if without.thinking {
                anthropic::drop_changed_thinking(&mut body);
            }
            Ok(body)
        }
        Provider::Deepseek => deepseek::request(request, search),
        Provider::Openai | Provider::Chatgpt => responses::request(request, search),
        Provider::Local => chat::request(request, without.thinking),
    }
}

pub(crate) fn single_request(request: &DriverRequest) -> Result<bool> {
    let single = request.purpose.is_single();
    if single && !request.tools.is_empty() {
        return Err(ProviderError::protocol("single request cannot offer tools"));
    }
    Ok(single)
}

fn active_anthropic_replays(
    request: &DriverRequest,
) -> impl Iterator<Item = dr_agent::ProviderReplay> + '_ {
    request
        .conversation
        .iter()
        .rev()
        .take_while(|entry| !crate::conversation::user_boundary(entry))
        .filter(|entry| {
            request.config.route.provider == Provider::Anthropic
                && entry.session == request.session
                && entry.turn == request.turn
        })
        .filter_map(|entry| {
            serde_json::from_value::<dr_agent::AssistantMessage>(entry.payload.clone()).ok()
        })
        .filter_map(|message| message.replay)
        .filter(|replay| replay.provider == Provider::Anthropic)
}

fn search_was_rejected(request: &DriverRequest) -> bool {
    active_anthropic_replays(request).any(|replay| replay.native_search == Some(false))
}

fn search_queries(request: &DriverRequest) -> HashMap<String, String> {
    let mut queries = HashMap::new();
    for replay in active_anthropic_replays(request) {
        for message in replay.items {
            for block in message["content"].as_array().into_iter().flatten() {
                if block["type"] == "server_tool_use"
                    && block["name"] == "web_search"
                    && let (Some(id), Some(query)) =
                        (block["id"].as_str(), block["input"]["query"].as_str())
                {
                    queries.insert(id.into(), query.into());
                }
            }
        }
    }
    queries
}

enum Decoder {
    Anthropic(anthropic::Decoder),
    Deepseek(deepseek::Decoder),
    Responses(responses::Decoder),
    Local(chat::Decoder),
}

impl Decoder {
    fn new(request: &DriverRequest, offset: u32) -> Self {
        let route = &request.config.route;
        match route.provider {
            Provider::Anthropic => Self::Anthropic(anthropic::Decoder::new(offset)),
            Provider::Deepseek => Self::Deepseek(deepseek::Decoder::new(offset)),
            Provider::Openai | Provider::Chatgpt => {
                Self::Responses(responses::Decoder::with_provider(offset, route.provider))
            }
            Provider::Local => Self::Local(chat::Decoder::new(offset, request)),
        }
    }
    fn push(&mut self, event: &crate::SseEvent) -> Result<Vec<DriverEvent>> {
        match self {
            Self::Anthropic(d) => d.push(event),
            Self::Deepseek(d) => d.push(event),
            Self::Responses(d) => d.push(event),
            Self::Local(d) => d.push(event),
        }
    }
    /// The end a server left out when it closed the connection.
    fn last_word(&self) -> Option<crate::SseEvent> {
        match self {
            Self::Local(d) if d.is_done() => Some(crate::SseEvent {
                event: None,
                data: "[DONE]".into(),
            }),
            _ => None,
        }
    }
    fn finish(&self) -> Result<Option<Vec<Value>>> {
        match self {
            Self::Anthropic(d) => d.finish(),
            Self::Deepseek(d) => d.finish(),
            Self::Responses(d) => d.finish(),
            Self::Local(d) => d.finish(),
        }
    }
    fn next_index(&self) -> u32 {
        match self {
            Self::Anthropic(d) => d.next_index(),
            _ => 0,
        }
    }
}

fn add_usage(a: Usage, b: Usage) -> Usage {
    Usage {
        input_tokens: a.input_tokens.saturating_add(b.input_tokens),
        output_tokens: a.output_tokens.saturating_add(b.output_tokens),
        cached_input_tokens: a.cached_input_tokens.saturating_add(b.cached_input_tokens),
        cache_write_tokens: a.cache_write_tokens.saturating_add(b.cache_write_tokens),
        reasoning_tokens: a.reasoning_tokens.saturating_add(b.reasoning_tokens),
    }
}

fn mentions_web_search(body: &str) -> bool {
    let text = body.to_ascii_lowercase();
    text.contains("web_search") || text.contains("web search")
}

fn validate_endpoint(endpoint: &str) -> Result<()> {
    let url = reqwest::Url::parse(endpoint).map_err(ProviderError::network)?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if !url.username().is_empty()
        || url.password().is_some()
        || (url.scheme() != "https" && !(url.scheme() == "http" && local))
    {
        return Err(ProviderError::new(
            dr_agent::ModelErrorCategory::Unsupported,
            false,
        ));
    }
    Ok(())
}

async fn error_body(response: reqwest::Response) -> Result<String> {
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        let remaining = 64 * 1024 - body.len();
        body.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
        if body.len() == 64 * 1024 {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

fn retry_after(value: &str) -> Option<Duration> {
    if let Ok(seconds) = value.trim().parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    // HTTP-date is parsed by the same HTTP stack's RFC 7231 helper.
    let when = httpdate::parse_http_date(value).ok()?;
    when.duration_since(SystemTime::now()).ok()
}

#[cfg(test)]
mod single_tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    use dr_agent::{
        ModelCapabilities, RequestPurpose, RunConfig, ThinkingLevel, ToolAccess, ToolDescriptor,
        ToolPolicy,
    };
    use dr_model::conversation::{ConversationEntry, ConversationEntryKind};
    use futures::{FutureExt, channel::oneshot};

    use super::*;

    fn request(provider: Provider, thinking: ThinkingLevel) -> DriverRequest {
        let mut config = RunConfig::new(provider, "synthetic-model");
        config.route.thinking = thinking;
        config.capabilities = Some(ModelCapabilities {
            thinking_levels: vec![ThinkingLevel::Off, ThinkingLevel::High],
            supports_thinking_off: Some(true),
            ..ModelCapabilities::default()
        });
        DriverRequest {
            purpose: RequestPurpose::SingleRequest,
            config: Arc::new(config),
            session: "fixture".into(),
            turn: 1,
            round: 1,
            conversation: Vec::new(),
            tools: Vec::new(),
            images: Default::default(),
        }
    }

    fn with(search: bool) -> Without {
        Without {
            search: !search,
            thinking: false,
        }
    }

    #[test]
    fn single_request_offers_no_tools_or_search_and_rejects_tools() {
        for provider in [
            Provider::Anthropic,
            Provider::Deepseek,
            Provider::Openai,
            Provider::Chatgpt,
        ] {
            let mut input = request(provider, ThinkingLevel::High);
            let body = wire_request(&input, &with(true)).unwrap();
            assert!(body.get("tools").is_none());
            assert!(body.get("tool_choice").is_none());
            input.tools.push(ToolDescriptor {
                name: "fixture".into(),
                revision: "v1".into(),
                description: String::new(),
                input_schema: json!({}),
                access: ToolAccess::Read,
                policy: ToolPolicy::Local,
            });
            assert!(wire_request(&input, &with(true)).is_err());
        }
    }

    fn hidden(kind: &str, payload: Value) -> ConversationEntry {
        ConversationEntry {
            id: kind.into(),
            session: "fixture".into(),
            turn: 1,
            kind: ConversationEntryKind::Other(kind.into()),
            payload,
        }
    }

    #[test]
    fn hidden_runtime_records_are_versioned_and_continuation_is_a_user_message() {
        let sample = dr_testkit::samples::a_q().unwrap();
        let text: String = sample
            .groups()
            .values()
            .find_map(|parts| parts.first())
            .unwrap()
            .chars()
            .take(32)
            .collect();
        for provider in [
            Provider::Anthropic,
            Provider::Deepseek,
            Provider::Openai,
            Provider::Chatgpt,
        ] {
            let mut input = request(provider, ThinkingLevel::Off);
            input.conversation = vec![
                hidden(
                    dr_agent::long_task::CHECKPOINT_ENTRY_KIND,
                    json!({"version":1,"reason":"fixture checkpoint"}),
                ),
                hidden(
                    dr_agent::long_task::CONTINUATION_ENTRY_KIND,
                    json!({"version":1,"text":text}),
                ),
                hidden("future_extension", json!({"text":"not a user message"})),
            ];
            let original = input.conversation.clone();
            let body = wire_request(&input, &with(false)).unwrap();
            let user = match provider {
                Provider::Anthropic => &body["messages"][0]["content"][0]["text"],
                Provider::Deepseek => &body["messages"][1]["content"],
                _ => &body["input"][0]["content"],
            };
            assert_eq!(user, &json!(text));
            assert!(!body.to_string().contains("fixture checkpoint"));
            assert!(!body.to_string().contains("not a user message"));
            assert_eq!(
                input.conversation, original,
                "projection does not alter durable entries"
            );
            input.conversation[0].payload["version"] = 2.into();
            assert!(wire_request(&input, &with(false)).is_err());
            input.conversation.remove(0);
            input.conversation[0].payload["text"] = Value::Null;
            assert!(wire_request(&input, &with(false)).is_err());
        }
    }

    /// The next author message (a new session) shares the cached structure:
    /// Anthropic has a mark right after it, and OpenAI the same cache key.
    #[test]
    fn a_leading_record_is_cached_across_the_authors_messages() {
        let ask_model = |provider, model: &str, session: &str, conversation: &str, words: &str| {
            let mut input = request(provider, ThinkingLevel::Off);
            input.purpose = RequestPurpose::Chat;
            input.session = session.into();
            let config = Arc::make_mut(&mut input.config);
            config.system_prompt = "synthetic system".into();
            config.route.model = model.into();
            input.tools.push(ToolDescriptor {
                name: "fixture".into(),
                revision: "v1".into(),
                description: String::new(),
                input_schema: json!({"type":"object"}),
                access: ToolAccess::Read,
                policy: ToolPolicy::Local,
            });
            let kind = dr_agent::long_task::CONTINUATION_ENTRY_KIND;
            let mut structure = hidden(
                kind,
                json!({"version":1,"text":"synthetic structure","leading":true}),
            );
            structure.session = conversation.into();
            input.conversation = vec![
                structure,
                hidden(kind, json!({"version":1,"text":format!("state: {words}")})),
                ConversationEntry {
                    kind: ConversationEntryKind::User,
                    ..hidden("author", json!({"text":words}))
                },
            ];
            wire_request(&input, &with(false)).unwrap()
        };
        let ask = |provider, session: &str, conversation: &str, words: &str| {
            ask_model(provider, "synthetic-model", session, conversation, words)
        };

        let first = ask(Provider::Anthropic, "s1", "c1", "one");
        let second = ask(Provider::Anthropic, "s2", "c1", "two");
        let mark = json!({"type":"ephemeral"});
        assert_eq!(first["messages"][0], second["messages"][0]);
        assert_eq!(
            first["messages"][0]["content"],
            json!([{"type":"text","text":"synthetic structure","cache_control":mark}])
        );
        assert!(first["messages"][1]["content"][0]["cache_control"].is_null());
        assert_eq!(first["messages"][2]["content"][0]["cache_control"], mark);
        // Anthropic refuses a request with more than four marks.
        assert_eq!(first.to_string().matches("cache_control").count(), 4);

        for provider in [Provider::Openai, Provider::Chatgpt] {
            let first = ask(provider, "s1", "c1", "one");
            let second = ask(provider, "s2", "c1", "two");
            let other = ask(provider, "s3", "c2", "one");
            // With a key the instructions are the first message.
            let at = usize::from(provider == Provider::Openai);
            assert_eq!(first["input"][0], second["input"][0]);
            assert_eq!(first["input"][at], second["input"][at]);
            assert_eq!(
                first["input"][at],
                json!({"role":"user","content":"synthetic structure"})
            );
            assert_eq!(first["prompt_cache_key"], second["prompt_cache_key"]);
            assert_ne!(first["prompt_cache_key"], other["prompt_cache_key"]);
        }
        // GPT-5.6 and later need a mark of their own; the subscription's
        // service is never sent it.
        for (provider, marked) in [(Provider::Openai, true), (Provider::Chatgpt, false)] {
            let body = ask_model(provider, "gpt-6-astra", "s1", "c1", "one");
            let text = "synthetic structure";
            let expected = if marked {
                json!([{"type":"input_text","text":text,"prompt_cache_breakpoint":{"mode":"explicit"}}])
            } else {
                json!(text)
            };
            assert_eq!(
                body["input"][usize::from(marked)]["content"],
                expected,
                "{provider:?}"
            );
            let marks = body.to_string().matches("prompt_cache_breakpoint").count();
            assert_eq!(marks, usize::from(marked), "{provider:?}");
        }
        let deepseek = ask(Provider::Deepseek, "s1", "c1", "one");
        assert_eq!(
            deepseek["messages"][1],
            json!({"role":"user","content":"synthetic structure"})
        );
    }

    #[test]
    fn continuation_is_also_a_native_search_replay_boundary() {
        let mut input = request(Provider::Anthropic, ThinkingLevel::Off);
        input.conversation.push(ConversationEntry {
            id: "assistant".into(),
            session: input.session.clone(),
            turn: input.turn,
            kind: ConversationEntryKind::Assistant,
            payload: serde_json::to_value(dr_agent::AssistantMessage {
                complete: true,
                replay: Some(dr_agent::ProviderReplay {
                    provider: Provider::Anthropic,
                    items: vec![json!({"role":"assistant","content":[]})],
                    native_search: Some(false),
                    drop_thinking: false,
                }),
                ..Default::default()
            })
            .unwrap(),
        });
        assert!(search_was_rejected(&input));
        input.conversation.push(hidden(
            dr_agent::long_task::CONTINUATION_ENTRY_KIND,
            json!({"version":1,"text":"runtime continuation"}),
        ));
        assert!(!search_was_rejected(&input));
    }

    #[test]
    fn eof_waits_for_worker_completion_after_its_sender_is_gone() {
        struct Lease(Arc<AtomicBool>);
        impl Drop for Lease {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let released = Arc::new(AtomicBool::new(false));
        let lease = Lease(released.clone());
        let (tx, rx) = mpsc::channel(1);
        let (release, wait) = oneshot::channel::<()>();
        let (entered_tx, entered) = std::sync::mpsc::channel();
        let task = HttpClient::new().unwrap().spawn(async move {
            drop(tx);
            entered_tx.send(()).unwrap();
            let _ = wait.await;
            drop(lease);
        });
        let mut stream = TransportStream {
            receiver: rx,
            task,
            receiver_ended: false,
            joined: false,
        };
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(stream.next().now_or_never().is_none());
        assert!(stream.receiver_ended);
        assert!(!released.load(Ordering::SeqCst));
        release.send(()).unwrap();
        assert!(futures::executor::block_on(stream.next()).is_none());
        assert!(released.load(Ordering::SeqCst));
        assert!(futures::executor::block_on(stream.next()).is_none());
    }

    #[test]
    fn worker_panic_is_an_error_before_final_eof() {
        let (tx, rx) = mpsc::channel(1);
        let task = HttpClient::new().unwrap().spawn(async move {
            drop(tx);
            panic!("synthetic worker failure");
        });
        let mut stream = TransportStream {
            receiver: rx,
            task,
            receiver_ended: false,
            joined: false,
        };
        assert!(futures::executor::block_on(stream.next()).unwrap().is_err());
        assert!(futures::executor::block_on(stream.next()).is_none());
    }
}
