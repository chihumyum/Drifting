//! G1 view-owned saves participate in the shell's existing release gate.
//! Registrations are weak and carry no library handles. The asynchronous
//! phase runs after the shell has blurred inputs, and waits for durable jobs
//! and their foreground acknowledgements without blocking the UI executor.
//! Leaving a project template's working copy settles the same way without
//! pausing anything (`dr_shell::release::settle`, PT3).
use futures::FutureExt as _;
use gpui::{prelude::*, *};
use std::{
    collections::HashMap,
    future::Future,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Scope(usize);
impl Scope {
    fn of(lib: &dr_workspace::Workspace) -> Self {
        // Workspace clones share this immutable Library slot. Unlike paths,
        // this also distinguishes reopening/restoring the same directory.
        Self(std::ptr::from_ref(lib.library()) as usize)
    }
}

pub enum Drain {
    Ready,
    Pending,
    Failed(String),
}
pub trait Drafts: Sized + 'static {
    /// Flush accepted drafts, without retrying a refused write or replacing
    /// its original observation. Called only after the shared input blur.
    fn drain(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Drain;
    /// Store what is typed so far with the keyboard still in the field: the
    /// author paused ([`typed`]). Only what can be stored as it stands (no
    /// composition, no half of a number), and the field keeps what it
    /// shows; what is wrong with the rest is said when the field is left.
    fn rest(&mut self, _: &mut Context<Self>) {}
    /// The page is going away without the field being left first: also what
    /// a pause does not store because the author may go on with it.
    fn leave(&mut self, cx: &mut Context<Self>) {
        self.rest(cx);
    }
}

/// How long the author's hands are off the keys before what is typed in a
/// field is stored ([`Drafts::rest`]).
pub const REST: Duration = Duration::from_millis(1200);

/// What is typed in an entry and cannot be stored as it is, said with where
/// it is: the page it is on may be closed, or another one shown.
pub fn refused(
    book: &dr_shell::book::Book,
    entry: &str,
    field: &str,
    why: Option<dr_i18n::Key>,
    cx: &App,
) -> Drain {
    let title = book.v3().and_then(|v| v.entry(entry)).map(|e| &*e.title);
    let place: Vec<&str> = [title.unwrap_or_default(), field]
        .into_iter()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let place = place.join(" · ");
    Drain::Failed(match why {
        Some(why) => dr_shell::strings::tf(
            cx,
            dr_i18n::keys::k4_pages::NOT_STORED,
            &[("where", &place), ("why", &dr_shell::t(cx, why))],
        )
        .into(),
        None => dr_shell::workspace::toast::offer_text(
            dr_shell::t(cx, dr_i18n::keys::k4_pages::SAVE_FAILED),
            &place,
        )
        .into(),
    })
}

type Poll = Rc<dyn Fn(&mut App) -> Drain>;
type Rest = Rc<dyn Fn(&mut App)>;
#[derive(Clone)]
struct Registration {
    scope: Scope,
    poll: Poll,
    rest: Rest,
}
struct JobState {
    result: Option<Result<(), String>>,
    acknowledged: bool,
}
#[derive(Clone)]
struct Job {
    scope: Scope,
    state: Arc<Mutex<JobState>>,
}
#[derive(Default)]
struct Saves {
    installed: bool,
    paused: bool,
    draining: bool,
    views: Vec<Registration>,
    jobs: Vec<Job>,
    /// The views typed in, each waiting for the hands to rest.
    resting: HashMap<EntityId, Task<()>>,
    #[cfg(feature = "test-support")]
    delays: Vec<(
        Scope,
        futures::channel::oneshot::Receiver<()>,
        Arc<std::sync::atomic::AtomicBool>,
    )>,
}
impl Global for Saves {}

/// Public mutation entry points use this too: the curtain alone is not an
/// admission gate for callbacks already queued in the previous frame.
pub fn accepts(cx: &App) -> bool {
    cx.try_global::<Saves>()
        .is_none_or(|s| s.draining || !s.paused)
        && (!dr_shell::release::is_releasing(cx)
            || cx.try_global::<Saves>().is_some_and(|s| s.draining))
}

pub fn register<T: Drafts>(
    lib: &dr_workspace::Workspace,
    window: AnyWindowHandle,
    cx: &mut Context<T>,
) {
    init(cx);
    let scope = Scope::of(lib);
    let weak = cx.weak_entity();
    let resting = weak.clone();
    let id = cx.entity_id();
    cx.on_release(move |_, cx| {
        cx.global_mut::<Saves>().resting.remove(&id);
    })
    .detach();
    cx.global_mut::<Saves>().views.push(Registration {
        scope,
        rest: Rc::new(move |cx| {
            let _ = resting.update(cx, |view, cx| view.leave(cx));
        }),
        poll: Rc::new(move |cx| {
            if weak.upgrade().is_none() {
                return Drain::Ready;
            }
            window
                .update(cx, |_, window, cx| {
                    weak.update(cx, |view, cx| view.drain(window, cx))
                        .unwrap_or(Drain::Ready)
                })
                .unwrap_or_else(|e| Drain::Failed(e.to_string()))
        }),
    });
}

/// Whether `entry`'s name is linked wherever it stands in the book as soon
/// as it is stored (「自动链接」). A pause does not store such a title: half a
/// name (「林」 of 「林晚」) is in many other words. Leaving the field does.
pub fn links_its_name(book: &dr_shell::book::Book, entry: &str) -> bool {
    let entry = book.v3().and_then(|v| v.entry(entry));
    entry.is_some_and(|e| e.auto_link)
}

/// Something was typed in one of `T`'s fields: what is there is stored once
/// the hands have been off the keys for [`REST`], so a crash or a forced quit
/// takes no more than the last words.
pub fn typed<T: Drafts>(cx: &mut Context<T>) {
    let task = cx.spawn(async move |this, cx| {
        cx.background_executor().timer(REST).await;
        let _ = this.update(cx, |view, cx| view.rest(cx));
    });
    let id = cx.entity_id();
    cx.default_global::<Saves>().resting.insert(id, task);
}

/// Stores what is typed in the fields of the library in use ([`Drafts::leave`]).
fn rest_all(cx: &mut App) {
    let scope = cx
        .try_global::<dr_shell::Services>()
        .and_then(|s| s.library.as_ref())
        .map(Scope::of);
    let saves = cx.default_global::<Saves>();
    let views: Vec<Rest> = saves
        .views
        .iter()
        .filter(|v| Some(v.scope) == scope)
        .map(|v| v.rest.clone())
        .collect();
    for rest in views {
        rest(cx);
    }
}

/// The app may be gone in a moment and nothing can be asked of it then: what
/// the fields hold is sent, and the future waits for the writes alone.
fn store_when_going(cx: &mut App) -> futures::future::BoxFuture<'static, ()> {
    rest_all(cx);
    let jobs: Vec<_> = cx
        .default_global::<Saves>()
        .jobs
        .iter()
        .map(|job| job.state.clone())
        .collect();
    let executor = cx.background_executor().clone();
    async move {
        while jobs.iter().any(|job| {
            job.lock()
                .unwrap_or_else(|e| e.into_inner())
                .result
                .is_none()
        }) {
            executor.timer(Duration::from_millis(2)).await;
        }
    }
    .boxed()
}

pub fn init(cx: &mut App) {
    if cx.default_global::<Saves>().installed {
        return;
    }
    cx.global_mut::<Saves>().installed = true;
    dr_shell::release::set_store_drafts(cx, rest_all);
    dr_shell::release::store_when_going(cx, store_when_going);
    dr_shell::release::before_release(cx, |cx| {
        cx.global_mut::<Saves>().paused = true;
        cx.global_mut::<Saves>().draining = false;
        settle(cx)
    });
    // Leaving a template's working copy settles the same way, without
    // pausing anything (`dr_shell::release::settle`).
    dr_shell::release::set_settle(cx, settle);
    dr_shell::release::after_release(cx, |cx| {
        cx.global_mut::<Saves>().paused = false;
        cx.global_mut::<Saves>().draining = false;
    });
}

/// The views registered for the library in use store what they accepted, and
/// the accepted writes finish: polled until none is pending.
fn settle(cx: &mut App) -> futures::future::LocalBoxFuture<'static, Result<(), String>> {
    let scope = cx
        .try_global::<dr_shell::Services>()
        .and_then(|s| s.library.as_ref())
        .map(Scope::of);
    let views = cx.global::<Saves>().views.clone();
    let app = cx.to_async();
    Box::pin(async move {
        loop {
            let result = app.update(|cx| {
                let mut pending = false;
                // Each thing that could not be stored, said once.
                let mut errors: Vec<String> = Vec::new();
                let mut failed = |error: String| {
                    if !errors.contains(&error) {
                        errors.push(error);
                    }
                };
                cx.global_mut::<Saves>().draining = true;
                for view in views.iter().filter(|v| Some(v.scope) == scope) {
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (view.poll)(cx)))
                        .unwrap_or_else(|_| Drain::Failed("G1 save preparation panicked".into()))
                    {
                        Drain::Ready => {}
                        Drain::Pending => pending = true,
                        Drain::Failed(e) => failed(e),
                    }
                }
                cx.global_mut::<Saves>().draining = false;
                let saves = cx.global_mut::<Saves>();
                saves.jobs.retain(|j| {
                    let state = j.state.lock().unwrap_or_else(|e| e.into_inner());
                    !state.acknowledged && state.result != Some(Ok(()))
                });
                for job in saves.jobs.iter().filter(|j| Some(j.scope) == scope) {
                    let state = job.state.lock().unwrap_or_else(|e| e.into_inner());
                    match &state.result {
                        None => pending = true,
                        Some(Err(e)) => failed(e.clone()),
                        Some(Ok(())) => {}
                    }
                }
                match errors.is_empty() {
                    _ if pending => None,
                    true => Some(Ok(())),
                    false => Some(Err(errors.join("\n"))),
                }
            });
            if let Some(result) = result {
                return result;
            }
            app.background_executor()
                .timer(Duration::from_millis(5))
                .await;
        }
    })
}

struct Completion(Arc<Mutex<JobState>>);
impl Drop for Completion {
    fn drop(&mut self) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if state.result.is_none() {
            state.result = Some(Err("accepted G1 save did not complete".into()));
        }
    }
}

pub struct Ticket(Arc<Mutex<JobState>>);
impl Ticket {
    /// A failed view keeps its draft/error; only an actual foreground result
    /// delivery may clear the independent accepted-job record.
    pub fn acknowledge(self) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .acknowledged = true;
    }
}

pub fn write<T: 'static, R: Send + 'static, E: ToString + Send + 'static>(
    lib: &dr_workspace::Workspace,
    cx: &mut Context<T>,
    future: impl Future<Output = Result<R, E>> + Send + 'static,
) -> (Task<Result<R, String>>, Ticket) {
    init(cx);
    let state = Arc::new(Mutex::new(JobState {
        result: None,
        acknowledged: false,
    }));
    cx.global_mut::<Saves>().jobs.retain(|j| {
        !j.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .acknowledged
    });
    cx.global_mut::<Saves>().jobs.push(Job {
        scope: Scope::of(lib),
        state: state.clone(),
    });
    let completion = Completion(state.clone());
    #[cfg(feature = "test-support")]
    let delay = {
        let saves = cx.global_mut::<Saves>();
        saves
            .delays
            .iter()
            .position(|d| d.0 == Scope::of(lib))
            .map(|i| saves.delays.remove(i))
    };
    let task = cx.background_spawn(async move {
        #[cfg(feature = "test-support")]
        if let Some((_, wait, entered)) = delay {
            entered.store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = wait.await;
        }
        let completion = completion;
        let result = std::panic::AssertUnwindSafe(future)
            .catch_unwind()
            .await
            .map_err(|_| "accepted G1 save panicked".to_owned())
            .and_then(|result| result.map_err(|e| e.to_string()));
        completion
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .result = Some(result.as_ref().map(|_| ()).map_err(ToString::to_string));
        result
    });
    (task, Ticket(state))
}

/// A single field is still a read/modify/write when a draft can outlive its
/// displayed value. The write says the value the draft was made from; the
/// workspace compares it in the write itself, so a value someone else set
/// meanwhile is not overwritten, a field stored in a form this view does not
/// edit is not replaced, and nothing else in the book matters.
pub fn field(
    lib: &dr_workspace::Workspace,
    target: dr_workspace::commands::v3::module::In,
    field: String,
    base: dr_workspace::commands::v3::types::FieldValue,
    value: dr_workspace::commands::v3::types::FieldValue,
    retry: bool,
) -> Result<(), dr_workspace::WsError> {
    use dr_workspace::{Actor, RecordKey, WsError};
    use serde_json::json;
    let json_of = |value| serde_json::to_value(value).map_err(|e| WsError::Internal(e.to_string()));
    let edited = json_of(value)?;
    let key =
        RecordKey::entry(&target.entry).at(["fields", target.module.as_str(), field.as_str()]);
    let guard = held_to(
        lib,
        &target.book,
        key,
        json_of(base)?,
        edited.clone(),
        retry,
    )?;
    lib.call_guarded(
        &Actor::User,
        "module.set_field",
        json!({"book":target.book,"entry":target.entry,"module":target.module,"field":field,"value":edited}),
        guard,
    )?;
    Ok(())
}

/// The guard of a one-value edit from `shown` to `edited`. An explicit retry
/// overwrites the value stored now, whatever it is, and still only that one.
pub fn held_to(
    lib: &dr_workspace::Workspace,
    book: &str,
    key: dr_workspace::RecordKey,
    shown: serde_json::Value,
    edited: serde_json::Value,
    retry: bool,
) -> Result<dr_workspace::WritePreconditions, dr_workspace::WsError> {
    let doc = format!("book:{book}");
    let from = if retry {
        lib.observe_records(&doc, std::slice::from_ref(&key))?
            .remove(0)
            .value
    } else {
        shown
    };
    Ok(dr_workspace::WritePreconditions::default().with_value(doc, key, [from, edited]))
}

/// Delay a real accepted write before storage starts. A deterministic GPUI
/// test dispatcher polls background futures on its own thread, so a blocking
/// storage barrier there would also block the test's foreground executor.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub fn delay_next(
    lib: &dr_workspace::Workspace,
    cx: &mut App,
) -> (
    futures::channel::oneshot::Sender<()>,
    Arc<std::sync::atomic::AtomicBool>,
) {
    init(cx);
    let (send, wait) = futures::channel::oneshot::channel();
    let entered = Arc::new(std::sync::atomic::AtomicBool::new(false));
    cx.global_mut::<Saves>()
        .delays
        .push((Scope::of(lib), wait, entered.clone()));
    (send, entered)
}
