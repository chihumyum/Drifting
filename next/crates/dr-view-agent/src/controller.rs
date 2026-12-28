//! Library-scoped Agent service, independent of GPUI.
//!
//! Construct, start and read snapshots on a background executor. Views
//! subscribe only for wakeups and own no runtime handles. `close` freezes
//! starts immediately; awaiting it is the boundary after which the shell may
//! release the library, including reads and starts already in progress.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, Mutex, Weak},
};

use dr_agent::{
    Control, Driver, ExternalScope, ExternalStart, Options, RunHandle, Runtime, Start, ToolExecutor,
};
use dr_model::{
    DocId,
    conversation::ConversationEntry,
    id::{BookId, ConversationId},
};
use dr_store::{Library, LibrarySubscription, StoreEvent};
use dr_workspace::Workspace;
use futures::{
    FutureExt, StreamExt,
    channel::{mpsc, oneshot},
    future::{BoxFuture, Shared, join_all},
    stream::FuturesUnordered,
};

use crate::state::{
    ChatMessage, ChatSnapshot, ChatState, ConversationSummary, RunSnapshot, Withdrawn,
};

mod long_tasks;
pub mod proactive;
mod summaries;
mod titles;
pub use long_tasks::TaskView;

type Completion = Shared<BoxFuture<'static, Result<(), String>>>;
type Listener = Arc<dyn Fn() + Send + Sync>;

const TITLE_SCOPE: &str = "agent.conversation_title";
const DELETED_SCOPE: &str = "agent.conversation_deleted";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsageTotals {
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub cache_write_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub conversations: usize,
    pub turns: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookAgentUsage {
    pub month: UsageTotals,
    pub all: UsageTotals,
}

#[derive(Clone)]
pub struct AgentController {
    inner: Arc<Inner>,
}

struct Inner {
    summaries: Mutex<summaries::Summaries>,
    state: Mutex<ServiceState>,
    listeners: Mutex<BTreeMap<u64, Listener>>,
    next_listener: std::sync::atomic::AtomicU64,
}

struct ServiceState {
    resources: Option<Arc<Resources>>,
    runs: HashMap<String, ActiveRun>,
    external: HashMap<String, ExternalScope>,
    starting: HashSet<ConversationId>,
    authorizations: HashMap<ConversationId, long_tasks::Authorization>,
    suggestion_jobs: HashMap<BookId, proactive::SuggestionStop>,
    proactive_enabled: bool,
    /// The conversations being named, and whether any are ([`titles`]).
    naming: HashMap<ConversationId, dr_agent::Cancellation>,
    titles_enabled: bool,
    close: Option<Completion>,
}

struct Resources {
    workspace: Workspace,
    runtime: Runtime,
    driver: Arc<dyn Driver>,
    monitor: mpsc::UnboundedSender<WatchedRun>,
    _subscription: Option<LibrarySubscription>,
    reads: Arc<ReadTracker>,
}

#[derive(Default)]
struct ReadTracker {
    state: Mutex<ReadCount>,
}

#[derive(Default)]
struct ReadCount {
    active: usize,
    drained: Vec<oneshot::Sender<()>>,
}

struct ReadLease {
    resources: Option<Arc<Resources>>,
    tracker: Arc<ReadTracker>,
}

impl ReadTracker {
    fn enter(&self) {
        self.state.lock().expect("Agent reads").active += 1;
    }

    fn leave(&self) {
        let mut state = self.state.lock().expect("Agent reads");
        state.active -= 1;
        if state.active == 0 {
            for waiter in std::mem::take(&mut state.drained) {
                let _ = waiter.send(());
            }
        }
    }

    fn drained(&self) -> BoxFuture<'static, Result<(), String>> {
        let mut state = self.state.lock().expect("Agent reads");
        if state.active == 0 {
            return async { Ok(()) }.boxed();
        }
        let (send, receive) = oneshot::channel();
        state.drained.push(send);
        async move {
            receive
                .await
                .map_err(|_| "Agent read barrier ended early".to_owned())
        }
        .boxed()
    }
}

impl ReadLease {
    fn resources(&self) -> &Resources {
        self.resources.as_deref().expect("active read lease")
    }
}

impl Drop for ReadLease {
    fn drop(&mut self) {
        // The final waiter must never outrun this lease's Workspace reference.
        drop(self.resources.take());
        self.tracker.leave();
    }
}

struct ActiveRun {
    conversation: ConversationId,
    control: Control,
    completion: Completion,
    authorization: String,
    automatic: bool,
}

struct WatchedRun {
    handle: RunHandle,
    completed: oneshot::Sender<()>,
}

/// Drop to stop receiving wakeups. It keeps no library or runtime alive.
pub struct Subscription {
    inner: Weak<Inner>,
    id: u64,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.upgrade() {
            inner
                .listeners
                .lock()
                .expect("Agent listeners")
                .remove(&self.id);
        }
    }
}

impl AgentController {
    /// Recover once before allowing starts. Supplying the driver and tools
    /// makes the complete service usable with the offline scripted driver.
    pub fn new(
        workspace: Workspace,
        driver: Arc<dyn Driver>,
        tools: Arc<dyn ToolExecutor>,
    ) -> Result<Self, String> {
        // What was deleted while it could not be removed yet.
        clear_deleted(workspace.library());
        let runtime = Runtime::new(workspace.clone(), driver.clone(), tools, Options::default())
            .map_err(string)?;
        runtime.recover().map_err(string)?;
        runtime.recover_external().map_err(string)?;
        for doc in workspace
            .library()
            .docs(None, Some("book"))
            .map_err(string)?
        {
            if let Ok(DocId::Book(book)) = DocId::parse(&doc.doc_id) {
                dr_agent::proactive::ProactiveStore::recover(workspace.library(), &book)
                    .map_err(string)?;
            }
        }
        let (monitor, incoming) = mpsc::unbounded();
        let inner = Arc::new(Inner {
            state: Mutex::new(ServiceState {
                resources: Some(Arc::new(Resources {
                    workspace,
                    runtime,
                    driver,
                    monitor,
                    _subscription: None,
                    reads: Arc::default(),
                })),
                runs: HashMap::new(),
                external: HashMap::new(),
                starting: HashSet::new(),
                authorizations: HashMap::new(),
                suggestion_jobs: HashMap::new(),
                proactive_enabled: true,
                naming: HashMap::new(),
                titles_enabled: false,
                close: None,
            }),
            summaries: Mutex::default(),
            listeners: Mutex::new(BTreeMap::new()),
            next_listener: std::sync::atomic::AtomicU64::new(0),
        });
        let weak = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("dr-agent-monitor".into())
            .spawn(move || monitor_runs(incoming, weak))
            .map_err(string)?;
        let weak = Arc::downgrade(&inner);
        {
            let mut state = inner.state.lock().expect("Agent service");
            let resources = Arc::get_mut(state.resources.as_mut().expect("new service"))
                .expect("unshared new service");
            resources._subscription = Some(resources.workspace.library().subscribe(move |event| {
                // The conversation document or session it changed.
                let mut changed = None;
                let relevant = match event {
                    StoreEvent::Doc(event) => {
                        let relevant = event.doc_id.starts_with("conversation:");
                        changed = relevant.then_some(&*event.doc_id);
                        relevant
                    }
                    StoreEvent::Local(change) => {
                        let journal = matches!(
                            change.table.as_str(),
                            dr_store::agent::SESSION_TABLE | dr_store::agent::EVENT_TABLE
                        );
                        if journal {
                            // An event's key is `<session>/<sequence>`.
                            changed = change.key.split('/').next();
                        }
                        journal
                            || (change.table == "local_state"
                                && (change.key.starts_with(TITLE_SCOPE)
                                    || change.key.starts_with(titles::MADE_SCOPE)
                                    || change.key.starts_with(DELETED_SCOPE)
                                    || change.key.starts_with("agent.context")))
                    }
                };
                if relevant && let Some(inner) = weak.upgrade() {
                    if let Some(key) = changed {
                        inner.summaries.lock().expect("Agent list").change(key);
                    }
                    inner.notify();
                }
            }));
        }
        Ok(Self { inner })
    }

    /// Background synchronous entry. UI callers use `start_job`, which
    /// reserves its close lease before scheduling any background work.
    pub fn start(&self, start: Start) -> Result<String, String> {
        self.start_with_images(start, dr_agent::ImageAttachments::default())
    }

    /// An author message with images (CM4a): the bytes are kept on this
    /// device, the message names them; see [`dr_agent::images`].
    pub fn start_with_images(
        &self,
        start: Start,
        images: dr_agent::ImageAttachments,
    ) -> Result<String, String> {
        self.prepare_start(long_tasks::StartRequest::Author(start, images), None)?
            .run()
    }

    pub fn start_job(&self, start: Start) -> BoxFuture<'static, Result<String, String>> {
        self.start_job_with_images(start, dr_agent::ImageAttachments::default())
    }

    pub fn start_job_with_images(
        &self,
        start: Start,
        images: dr_agent::ImageAttachments,
    ) -> BoxFuture<'static, Result<String, String>> {
        let conversation = start.conversation.clone();
        self.start_after_the_last(
            &conversation,
            long_tasks::StartRequest::Author(start, images),
        )
    }

    /// Starts what the author asks for in `conversation`. Its last turn is
    /// over for its reader a moment before its worker is let go: what is
    /// asked in that moment waits for it.
    fn start_after_the_last(
        &self,
        conversation: &ConversationId,
        request: long_tasks::StartRequest,
    ) -> BoxFuture<'static, Result<String, String>> {
        let ending = {
            let state = self.inner.state.lock().expect("Agent service");
            (state.runs.values())
                .find(|run| &run.conversation == conversation && run.control.is_over())
                .map(|run| run.completion.clone())
        };
        let Some(ending) = ending else {
            return long_tasks::spawn_start(self.prepare_start(request, None));
        };
        let controller = self.clone();
        async move {
            let _ = ending.await;
            long_tasks::spawn_start(controller.prepare_start(request, None)).await
        }
        .boxed()
    }

    /// The bytes of `image` in `conversation`, when this device holds them
    /// (CM4a). A background read.
    pub fn read_image(
        &self,
        conversation: &ConversationId,
        image: &dr_agent::ImageRef,
    ) -> Result<Option<Vec<u8>>, String> {
        let lease = self.read_lease()?;
        Ok(dr_agent::images::read(
            lease.resources().workspace.library(),
            conversation,
            image,
        ))
    }

    pub fn control(&self, session: &str) -> Option<Control> {
        self.inner
            .state
            .lock()
            .expect("Agent service")
            .runs
            .get(session)
            .map(|run| run.control.clone())
    }

    pub fn is_conversation_active(&self, conversation: &ConversationId) -> bool {
        let state = self.inner.state.lock().expect("Agent service");
        state.starting.contains(conversation)
            || state
                .runs
                .values()
                .any(|run| &run.conversation == conversation)
    }

    pub fn active_control_for_conversation(
        &self,
        conversation: &ConversationId,
    ) -> Option<Control> {
        self.inner
            .state
            .lock()
            .expect("Agent service")
            .runs
            .values()
            .find(|run| &run.conversation == conversation)
            .map(|run| run.control.clone())
    }

    /// Background initialization with the same opening reservation as chat
    /// starts. Public scopes contain no Workspace once their worker closes.
    pub fn open_external(&self, start: ExternalStart) -> Result<ExternalScope, String> {
        let lease = self.read_lease()?;
        let scope = lease
            .resources()
            .runtime
            .open_external(start)
            .map_err(string)?;
        let mut state = self.inner.state.lock().expect("Agent service");
        if state.resources.is_none() {
            drop(state);
            futures::executor::block_on(scope.close()).map_err(string)?;
            return Err(closed());
        }
        // Closed handles carry no library resources. Discard their registry
        // slots when the next connection arrives; callers may retain clones.
        state.external.retain(|_, scope| !scope.is_settled());
        state
            .external
            .insert(scope.session().to_owned(), scope.clone());
        Ok(scope)
    }

    pub fn external_sessions(
        &self,
        book: Option<&BookId>,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<dr_agent::ExternalSessionPage, String> {
        let lease = self.read_lease()?;
        dr_agent::external_sessions(lease.resources().workspace.library(), book, cursor, limit)
            .map_err(string)
    }

    pub fn external_events(
        &self,
        session: &str,
        after_seq: u64,
        limit: usize,
    ) -> Result<dr_agent::ExternalEventPage, String> {
        let lease = self.read_lease()?;
        dr_agent::external_events(
            lease.resources().workspace.library(),
            session,
            after_seq,
            limit,
        )
        .map_err(string)
    }

    pub fn is_closed(&self) -> bool {
        self.inner
            .state
            .lock()
            .expect("Agent service")
            .resources
            .is_none()
    }

    pub fn active_count(&self) -> usize {
        let state = self.inner.state.lock().expect("Agent service");
        state.runs.len() + state.starting.len() + state.suggestion_jobs.len()
    }

    /// The callback can run on a store or monitor thread. It must only signal
    /// a wakeup, never synchronously read this service or a GPUI entity.
    pub fn subscribe(&self, listener: Listener) -> Subscription {
        use std::sync::atomic::Ordering;
        let id = self.inner.next_listener.fetch_add(1, Ordering::Relaxed);
        self.inner
            .listeners
            .lock()
            .expect("Agent listeners")
            .insert(id, listener);
        Subscription {
            inner: Arc::downgrade(&self.inner),
            id,
        }
    }

    pub fn list(&self, book: &BookId) -> Result<Vec<ConversationSummary>, String> {
        let lease = self.read_lease()?;
        let resources = lease.resources();
        let lib = resources.workspace.library();
        let deleted: HashSet<String> = lib
            .local_entries(DELETED_SCOPE, Some(book.as_str()))
            .map_err(string)?
            .into_iter()
            .map(|entry| entry.key)
            .collect();
        let titles = titles::Titles::of(lib, book)?;
        let sessions = lib.agent_sessions(Some(book.as_str())).map_err(string)?;
        let mut ids = BTreeMap::new();
        for doc in lib
            .docs(Some(book.as_str()), Some("conversation"))
            .map_err(string)?
        {
            let id = conversation_id(&doc.doc_id)?;
            if !deleted.contains(id.as_str()) {
                ids.insert(id, 0_i64);
            }
        }
        let mut by_doc: HashMap<&str, Vec<String>> = HashMap::new();
        for session in &sessions {
            by_doc
                .entry(&session.conversation)
                .or_default()
                .push(session.session.clone());
            let id = conversation_id(&session.conversation)?;
            if deleted.contains(id.as_str()) {
                continue;
            }
            let time = ids.entry(id).or_default();
            *time = (*time).max(session.created_ms);
        }
        let mut list = Vec::with_capacity(ids.len());
        for (id, last_created_ms) in ids {
            let doc = DocId::Conversation(id.clone()).to_string();
            let own = by_doc.remove(doc.as_str()).unwrap_or_default();
            let (seen, kept) = {
                let all = self.inner.summaries.lock().expect("Agent list");
                (all.seen(), all.get(&id, &doc, &own))
            };
            let line = match kept {
                Some(line) => line,
                None => {
                    let line = summaries::Line::of(&read_snapshot(resources, book, &id)?);
                    self.inner.summaries.lock().expect("Agent list").keep(
                        id.clone(),
                        seen,
                        own,
                        line.clone(),
                    );
                    line
                }
            };
            let title = titles.get(&id).map_or(line.title, str::to_owned);
            let branch =
                line.origin.as_ref().is_some_and(|o| o.is_branch()) && !titles.is_named(&id);
            let last_created_ms =
                last_created_ms.max(line.origin.as_ref().map_or(0, |o| o.created_ms));
            let active = self
                .inner
                .state
                .lock()
                .expect("Agent service")
                .runs
                .iter()
                .filter(|(_, run)| run.conversation == id)
                .map(|(session, _)| session.clone())
                .collect();
            list.push(ConversationSummary {
                id,
                title,
                branch,
                message_count: line.message_count,
                active,
                interrupted: line.interrupted,
                last_created_ms,
                origin: line.origin,
            });
        }
        list.sort_by(|a, b| {
            b.last_created_ms
                .cmp(&a.last_created_ms)
                .then_with(|| b.id.cmp(&a.id))
        });
        Ok(list)
    }

    /// Begins a branch of `from`, or a side chat beside it, at the end of
    /// `at`'s turn or of the conversation so far ([`dr_agent::branch`]). A
    /// branch is called as the other is until it has a title of its own
    /// ([`titles`]). A background write.
    pub fn begin_branch(
        &self,
        book: &BookId,
        from: &ConversationId,
        at: Option<(&str, u32)>,
        side: bool,
    ) -> Result<ConversationId, String> {
        let lease = self.read_lease()?;
        let lib = lease.resources().workspace.library();
        let id = dr_agent::branch::begin(lib, book, from, at, side).map_err(string)?;
        if !side && let Some(title) = titles::Titles::of(lib, book)?.get(from) {
            let title = title.to_owned();
            titles::keep(
                lib,
                book,
                &id,
                &titles::Made {
                    title,
                    inherited: true,
                },
            )?;
        }
        self.inner.notify();
        Ok(id)
    }

    /// Takes the conversation back to the end of `at`'s turn
    /// ([`dr_agent::rewind`]); not while it is running. A background write.
    pub fn rewind_conversation(
        &self,
        book: &BookId,
        id: &ConversationId,
        at: (&str, u32),
    ) -> Result<(), String> {
        self.with_still_conversation(book, id, |lib| dr_agent::rewind::rewind(lib, id, at))
    }

    /// Takes the last rewind back. A background write.
    pub fn restore_conversation(
        &self,
        book: &BookId,
        id: &ConversationId,
        rewound: &str,
    ) -> Result<(), String> {
        self.with_still_conversation(book, id, |lib| dr_agent::rewind::restore(lib, id, rewound))
    }

    fn with_still_conversation(
        &self,
        book: &BookId,
        id: &ConversationId,
        write: impl FnOnce(&Library) -> dr_agent::Result<()>,
    ) -> Result<(), String> {
        let lease = self.read_lease()?;
        let resources = lease.resources();
        // Of this book, and nothing of it still to be written.
        let snapshot = read_snapshot(resources, book, id)?;
        if (snapshot.runs.iter()).any(|run| !run.state.is_terminal()) {
            return Err("the conversation is running".into());
        }
        write(resources.workspace.library()).map_err(string)?;
        self.inner.notify();
        Ok(())
    }

    /// Makes the side chat `id` an ordinary conversation
    /// ([`dr_agent::branch::promote`]), called as it was: without a title
    /// of its own it was listed by its first question, which is not its
    /// first message any more. A background write.
    pub fn promote_side_chat(&self, book: &BookId, id: &ConversationId) -> Result<(), String> {
        let lease = self.read_lease()?;
        let resources = lease.resources();
        let lib = resources.workspace.library();
        if titles::Titles::of(lib, book)?.get(id).is_none() {
            let title = summaries::Line::of(&read_snapshot(resources, book, id)?).title;
            if !title.is_empty() {
                // Not one its model gave it: that one is still to come.
                let made = titles::Made {
                    title,
                    inherited: true,
                };
                titles::keep(lib, book, id, &made)?;
            }
        }
        dr_agent::branch::promote(lib, id).map_err(string)?;
        self.inner.notify();
        Ok(())
    }

    pub fn rename_conversation(
        &self,
        book: &BookId,
        id: &ConversationId,
        title: &str,
    ) -> Result<(), String> {
        let lease = self.read_lease()?;
        let lib = lease.resources().workspace.library();
        let trimmed = title.trim();
        let capped: String = trimmed.chars().take(120).collect();
        lib.local_set(TITLE_SCOPE, id.as_str(), &capped, Some(book.as_str()))
            .map_err(string)?;
        self.inner.notify();
        Ok(())
    }

    pub fn delete_conversation(&self, book: &BookId, id: &ConversationId) -> Result<(), String> {
        drop(self.stop_conversation(id));
        let lease = self.read_lease()?;
        let lib = lease.resources().workspace.library();
        lib.local_set(DELETED_SCOPE, id.as_str(), "1", Some(book.as_str()))
            .map_err(string)?;
        self.inner.notify();
        clear_deleted(lib);
        Ok(())
    }

    /// Whether the author deleted this conversation, here or on another
    /// device.
    pub fn is_deleted(&self, id: &ConversationId) -> bool {
        self.read_lease().is_ok_and(|lease| {
            let lib = lease.resources().workspace.library();
            let doc = DocId::Conversation(id.clone()).to_string();
            matches!(lib.local_get(DELETED_SCOPE, id.as_str()), Ok(Some(_)))
                || matches!(lib.purged(&doc), Ok(Some(_)))
        })
    }

    pub fn clear_history(&self, book: &BookId) -> Result<usize, String> {
        let items = self.list(book)?;
        let count = items.len();
        if count == 0 {
            return Ok(0);
        }
        for item in &items {
            drop(self.stop_conversation(&item.id));
        }
        let lease = self.read_lease()?;
        let lib = lease.resources().workspace.library();
        lib.local_write(|tx| {
            for item in &items {
                tx.set_state(DELETED_SCOPE, item.id.as_str(), "1", Some(book.as_str()))?;
            }
            Ok(())
        })
        .map_err(string)?;
        self.inner.notify();
        clear_deleted(lib);
        Ok(count)
    }

    /// The run of a deleted conversation is over: it can go now.
    fn clear_deleted_after_run(&self) {
        if let Ok(lease) = self.read_lease() {
            clear_deleted(lease.resources().workspace.library());
        }
    }

    pub fn usage_stats(&self, book: &BookId) -> Result<BookAgentUsage, String> {
        use chrono::{Datelike as _, Local, TimeZone as _};
        let lease = self.read_lease()?;
        let lib = lease.resources().workspace.library();
        let sessions = lib.agent_sessions(Some(book.as_str())).map_err(string)?;
        let now = Local::now();
        let month_start_ms = Local
            .with_ymd_and_hms(now.year(), now.month(), 1, 0, 0, 0)
            .single()
            .map(|dt| dt.timestamp_millis())
            .unwrap_or(0);
        let mut usage = BookAgentUsage::default();
        let mut all_convs: HashSet<String> = HashSet::new();
        let mut month_convs: HashSet<String> = HashSet::new();
        for session in sessions {
            let in_month = session.created_ms >= month_start_ms;
            all_convs.insert(session.conversation.clone());
            if in_month {
                month_convs.insert(session.conversation.clone());
            }
            let Ok(log) = dr_agent::events(lib, &session.session, 0) else {
                continue;
            };
            let mut anthropic = false;
            let mut session_turns: HashSet<u32> = HashSet::new();
            for row in log {
                match row.event {
                    dr_agent::Event::Configured { config } => {
                        anthropic = config.route.provider == dr_agent::Provider::Anthropic;
                    }
                    dr_agent::Event::AssistantMessage { message } => {
                        session_turns.insert(row.turn);
                        let u = message.usage;
                        let input = u.input_tokens.saturating_add(if anthropic {
                            u.cached_input_tokens.saturating_add(u.cache_write_tokens)
                        } else {
                            0
                        });
                        let total = input.saturating_add(u.output_tokens);
                        let add = |dst: &mut UsageTotals| {
                            dst.input_tokens = dst.input_tokens.saturating_add(input);
                            dst.cached_input_tokens = dst
                                .cached_input_tokens
                                .saturating_add(u.cached_input_tokens);
                            dst.cache_write_tokens =
                                dst.cache_write_tokens.saturating_add(u.cache_write_tokens);
                            dst.output_tokens = dst.output_tokens.saturating_add(u.output_tokens);
                            dst.total_tokens = dst.total_tokens.saturating_add(total);
                        };
                        add(&mut usage.all);
                        if in_month {
                            add(&mut usage.month);
                        }
                    }
                    _ => {}
                }
            }
            let turns = session_turns.len().max(1);
            usage.all.turns += turns;
            if in_month {
                usage.month.turns += turns;
            }
        }
        usage.all.conversations = all_convs.len();
        usage.month.conversations = month_convs.len();
        Ok(usage)
    }

    /// The book is mandatory: a stale pane cannot read another book's chat.
    /// An unstarted new conversation produces an empty snapshot.
    pub fn snapshot(
        &self,
        book: &BookId,
        conversation: &ConversationId,
    ) -> Result<ChatSnapshot, String> {
        let lease = self.read_lease()?;
        read_snapshot(lease.resources(), book, conversation)
    }

    /// A short background read for the panel's starter queries. Return owned
    /// data only: do not retain/clone the Workspace, spawn work from it, or
    /// call this controller inside the closure. The close barrier waits for
    /// the whole closure without keeping the service mutex locked.
    pub fn with_workspace_read<T>(
        &self,
        read: impl FnOnce(&Workspace) -> Result<T, String>,
    ) -> Result<T, String> {
        let lease = self.read_lease()?;
        read(&lease.resources().workspace)
    }

    /// An already-background synchronous operation. Return owned values only;
    /// never retain the Workspace or start detached work from the closure.
    pub fn with_workspace<T>(
        &self,
        job: impl FnOnce(&Workspace) -> Result<T, String>,
    ) -> Result<T, String> {
        self.with_workspace_read(job)
    }

    /// Accept a background operation now, before returning its waiter. The
    /// independent worker retains the close lease even when its view or waiter
    /// disappears. Its Workspace reference is released before acknowledgement.
    /// The closure must return owned data, not another Workspace handle.
    pub fn workspace_job<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Workspace) -> Result<T, String> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, String>> {
        let lease = match self.read_lease() {
            Ok(lease) => lease,
            Err(error) => return async move { Err(error) }.boxed(),
        };
        let (send, receive) = oneshot::channel();
        let spawned = std::thread::Builder::new()
            .name("agent-workspace-job".into())
            .spawn(move || {
                let result = job(&lease.resources().workspace);
                drop(lease);
                let _ = send.send(result);
            });
        async move {
            spawned.map_err(string)?;
            receive
                .await
                .map_err(|_| "Agent workspace operation ended before acknowledgement".to_owned())?
        }
        .boxed()
    }

    fn read_lease(&self) -> Result<ReadLease, String> {
        let state = self.inner.state.lock().expect("Agent service");
        let resources = state.resources.as_ref().ok_or_else(closed)?;
        let tracker = resources.reads.clone();
        tracker.enter();
        Ok(ReadLease {
            resources: Some(resources.clone()),
            tracker,
        })
    }

    /// Freeze synchronously, before the returned future is polled. Abort all
    /// known runs and wait for entered reads, startup reservations and writes.
    /// Repeated callers share one barrier. Completion releases every Workspace/Runtime
    /// strong reference even if views still retain a clone of this controller.
    pub fn close(&self) -> BoxFuture<'static, Result<(), String>> {
        let mut state = self.inner.state.lock().expect("Agent service");
        if let Some(close) = &state.close {
            return close.clone().boxed();
        }
        let resources = state.resources.take();
        for authorization in state.authorizations.values_mut() {
            authorization.enabled = false;
        }
        for job in state.suggestion_jobs.values() {
            job.stop();
        }
        for naming in state.naming.values() {
            naming.cancel();
        }
        let reads = resources
            .as_ref()
            .map(|resources| resources.reads.drained());
        let runs = std::mem::take(&mut state.runs);
        let external = std::mem::take(&mut state.external)
            .into_values()
            .map(|scope| scope.close())
            .collect::<Vec<_>>();
        // Nonblocking delivery freezes and signals every run now. The returned
        // futures only wait for durable acknowledgements; none is polled while
        // the service mutex is held or before close returns to the UI.
        let aborts = runs
            .values()
            .map(|run| run.control.abort())
            .collect::<Vec<_>>();
        let close = async move {
            // An already terminal run may close its control mailbox before
            // its completion arrives; only the completion is the boundary.
            join_all(aborts).await;
            let (completed, reads, external) = futures::join!(
                join_all(runs.into_values().map(|run| run.completion)),
                async move {
                    match reads {
                        Some(reads) => reads.await,
                        None => Ok(()),
                    }
                },
                join_all(external),
            );
            if let Some(resources) = &resources {
                // Run cancellation can drop a read future while its F3 OS
                // worker still owns a cloned context. Starts/read reservations
                // have drained, so no new execution can enter this barrier.
                resources.runtime.drain_tools().await.map_err(string)?;
            }
            drop(resources);
            reads?;
            for result in external {
                result.map_err(string)?;
            }
            for result in completed {
                result?;
            }
            Ok(())
        }
        .boxed()
        .shared();
        state.close = Some(close.clone());
        close.boxed()
    }
}

impl Inner {
    fn notify(&self) {
        let listeners: Vec<_> = self
            .listeners
            .lock()
            .expect("Agent listeners")
            .values()
            .cloned()
            .collect();
        for listener in listeners {
            listener();
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // A missing shell close must not strand a question forever. This is
        // only a cancellation fallback; the shell still has to await close.
        if let Ok(state) = self.state.get_mut() {
            for scope in state.external.values() {
                drop(scope.close());
            }
            for run in state.runs.values() {
                drop(run.control.abort());
            }
        }
    }
}

/// Removes for good the conversations the author deleted. They are out of
/// the history from the moment they are marked; one still in use (its run is
/// ending, a view is reading it) goes when that run is over, with the next
/// one deleted, or at the next start.
pub(super) fn clear_deleted(lib: &dr_store::Library) {
    let marked = match lib.local_entries(DELETED_SCOPE, None) {
        Ok(marked) => marked,
        Err(error) => return log::warn!("deleted conversations: {error}"),
    };
    for entry in marked {
        let Ok(id) = ConversationId::parse(&entry.key) else {
            continue;
        };
        let mut tries = 0;
        let forgotten = loop {
            match dr_agent::images::forget_conversation(lib, &id) {
                Err(dr_store::StoreError::AlreadyOpen(_)) if tries < 10 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                done => break done,
            }
        };
        let gone = DocId::Conversation(id).to_string();
        let done = forgotten.and_then(|()| {
            // One that was never stored keeps its mark: runs may name it.
            if lib.purged(&gone)?.is_none() {
                return Ok(());
            }
            lib.local_write(|tx| {
                for scope in [DELETED_SCOPE, TITLE_SCOPE, titles::MADE_SCOPE] {
                    tx.remove_state(scope, &entry.key)?;
                }
                Ok(())
            })
        });
        match done {
            Ok(()) | Err(dr_store::StoreError::AlreadyOpen(_)) => {}
            Err(error) => log::warn!("a deleted conversation is still stored: {error}"),
        }
    }
}

fn monitor_runs(mut incoming: mpsc::UnboundedReceiver<WatchedRun>, inner: Weak<Inner>) {
    futures::executor::block_on(async move {
        let mut pending = FuturesUnordered::<BoxFuture<'static, ()>>::new();
        loop {
            if pending.is_empty() {
                let Some(run) = incoming.next().await else {
                    break;
                };
                pending.push(watch(run, inner.clone()));
            } else {
                futures::select! {
                    run = incoming.next().fuse() => match run {
                        Some(run) => pending.push(watch(run, inner.clone())),
                        None => { while pending.next().await.is_some() {} break; }
                    },
                    _ = pending.next().fuse() => {},
                }
            }
        }
    });
}

fn watch(run: WatchedRun, inner: Weak<Inner>) -> BoxFuture<'static, ()> {
    async move {
        let session = run.handle.session.clone();
        // Runtime failures are durable terminal states too; finish returning
        // proves its worker released all writes even when the model failed.
        let _ = run.handle.finish().await;
        if let Some(inner) = inner.upgrade() {
            // Follow-up inspection can touch the F3 holder. It must not block
            // unrelated completions on the single monitor executor.
            let (send, receive) = oneshot::channel();
            let controller = AgentController { inner };
            let fallback = controller.clone();
            let failed_session = session.clone();
            let spawned = std::thread::Builder::new()
                .name("agent-continuation".into())
                .spawn(move || {
                    controller.after_run(&session);
                    controller.clear_deleted_after_run();
                    let _ = send.send(());
                });
            if spawned.is_ok() {
                let _ = receive.await;
            } else {
                fallback.retire_run(
                    &failed_session,
                    Some("continuation worker unavailable".into()),
                );
            }
        }
        let _ = run.completed.send(());
    }
    .boxed()
}

fn read_snapshot(
    resources: &Resources,
    book: &BookId,
    id: &ConversationId,
) -> Result<ChatSnapshot, String> {
    let lib = resources.workspace.library();
    let doc = DocId::Conversation(id.clone()).to_string();
    let info = lib.doc_info(&doc).map_err(string)?;
    if info.as_ref().is_some_and(|info| {
        info.kind != "conversation" || info.book_id.as_deref() != Some(book.as_str())
    }) {
        return Err("conversation belongs to another book".into());
    }
    // One of its runs may have ended on a full disk: there may be room now.
    let _ = resources.runtime.settle_failed(None);
    let mut entries = if info.is_some() {
        dr_agent::conversation(lib, id).map_err(string)?
    } else {
        Vec::new()
    };
    let mut runs = Vec::new();
    for session in lib
        .agent_sessions(Some(book.as_str()))
        .map_err(string)?
        .into_iter()
        .filter(|session| session.conversation == doc)
    {
        let mut state = ChatState::new(&session.session);
        for (row, ts) in
            dr_agent::events_with_timestamps(lib, &session.session, 0).map_err(string)?
        {
            state.apply_with_ts(&row, ts)?;
        }
        // Journal commits precede Loro projection. Fill a read racing that
        // projection by immutable source id, preserving the shared list order.
        for entry in state.entries() {
            match entries.iter().find(|stored| stored.id == entry.id) {
                Some(stored) if stored != entry => {
                    return Err("conversation conflicts with its durable source event".into());
                }
                Some(_) => {}
                None => entries.push(entry.clone()),
            }
        }
        let mut run = state.snapshot();
        if !run.state.is_terminal()
            && let Some(error) = resources.runtime.unsettled(&session.session)
        {
            run.state = dr_agent::State::Failed;
            run.error = Some(error);
        }
        runs.push(run);
    }
    let (entries, withdrawn) = without_rewound(entries, &mut runs);
    let context = runs.last().and_then(|run| {
        let store = dr_agent::long_task::Store::new(lib.clone());
        let chain = store.chain_for_session(&run.session).ok()??;
        dr_agent::context::load_checkpoint(lib, &chain).ok()?
    });
    let origin = dr_agent::branch::origin_of(&entries);
    let own = origin
        .as_ref()
        .filter(|(_, origin)| origin.side)
        .map_or(0, |(at, _)| at + 1);
    let messages = entries[own..]
        .iter()
        .filter(|e| {
            !(e.payload["version"] == 1
                && matches!(
                    e.kind.as_str(),
                    dr_agent::long_task::CONTINUATION_ENTRY_KIND
                        | dr_agent::long_task::CHECKPOINT_ENTRY_KIND
                        | dr_agent::branch::ORIGIN_ENTRY_KIND
                ))
        })
        .map(ChatMessage::from)
        .collect();
    Ok(ChatSnapshot {
        conversation: id.clone(),
        entries,
        messages,
        runs,
        origin: origin.map(|(_, origin)| origin),
        withdrawn,
        context,
    })
}

/// The conversation without the turns taken back, and its runs without
/// theirs.
fn without_rewound(
    entries: Vec<ConversationEntry>,
    runs: &mut Vec<RunSnapshot>,
) -> (Vec<ConversationEntry>, Option<Withdrawn>) {
    let turns = |entries: &[ConversationEntry]| -> HashSet<(String, u32)> {
        (entries.iter())
            .map(|entry| (entry.session.clone(), entry.turn))
            .collect()
    };
    let all = turns(&entries);
    let now = dr_agent::rewind::shown(entries);
    let withdrawn = now.rewound.map(|rewound| Withdrawn {
        changed: rewound.turns.iter().any(|(session, turn)| {
            (runs.iter().filter(|run| run.session == *session))
                .any(|run| run.changes.iter().any(|change| change.turn == *turn))
        }),
        turns: rewound.turns.len(),
        id: rewound.id,
    });
    let kept = turns(&now.entries);
    if kept.len() < all.len() {
        runs.retain_mut(|run| {
            let turn = (run.session.clone(), run.turn);
            if kept.contains(&turn) || !all.contains(&turn) {
                return true;
            }
            // Taken back in its middle: it ended with the last turn kept.
            let last = (kept.iter().filter(|(session, _)| *session == run.session))
                .map(|(_, turn)| *turn)
                .max();
            let Some(last) = last else {
                return false;
            };
            run.turn = last;
            run.changes.retain(|change| change.turn <= last);
            run.live_message = None;
            // What it reported is for the whole of it.
            run.usage = Default::default();
            run.finished_ms = None;
            true
        });
    }
    (now.entries, withdrawn)
}

fn conversation_id(doc: &str) -> Result<ConversationId, String> {
    match DocId::parse(doc).map_err(string)? {
        DocId::Conversation(id) => Ok(id),
        _ => Err("session does not refer to a conversation".into()),
    }
}

fn closed() -> String {
    "the Agent library is closing or closed".into()
}
fn string(error: impl std::fmt::Display) -> String {
    error.to_string()
}
