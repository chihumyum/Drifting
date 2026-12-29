//! Where an import is, and the thread it runs on.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::reimport::{self, AccountCheck, Destination, Refusal, ResultOfImport};
use dr_account::{LibraryOwner, SessionStatus};
use dr_i18n::keys;
use dr_import_v1::gate::{Accept, BodyRef, Gate, Reason};
use dr_import_v1::locate::{self, Owner, Picked};
use dr_import_v1::progress::Progress;
use dr_import_v1::receipt::{Difference, Receipt, Unfinished};
use dr_import_v1::run::Cancel;
use dr_import_v1::{
    ImportError,
    v3::{MappingChoices, Pending},
};
use dr_shell::notifications::{NoticeAction, Notifications, Source};
use dr_shell::strings::tf;
use dr_shell::{Services, Settings, ShellInfo, t};
use dr_store::StoreError;
use dr_ui::files::Chosen;
use futures::StreamExt as _;
use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, FocusHandle, PathPromptOptions,
    SharedString, Task, Window,
};

/// Where the 0.1 client keeps its libraries on this device, by its own rule
/// (`src-tauri/src/data_paths.rs`, `base_local_root`): `DRIFTING_APP_DATA_DIR`
/// when set (0.1's development override; tests and the debug bridge point it
/// at synthetic libraries), else the release app's local data folder. A
/// development build has no 0.1 counterpart and never looks into the release
/// app's folder: without the variable it finds nothing and shows the folder
/// panel.
pub const V1_DATA_DIR_ENV: &str = "DRIFTING_APP_DATA_DIR";

/// The device value: the import's dialog was shown on this device (by itself
/// or from the bookshelf), so it does not show by itself again. `true`, or
/// [`OFFERED_SIGNED_OUT`].
pub const OFFERED: &str = "import.v1_offered";
/// [`OFFERED`] when an account's 0.1 library is here and nobody was signed in:
/// signed in, it shows by itself once more.
pub const OFFERED_SIGNED_OUT: &str = "signed-out";

/// While the session is still being checked at launch, how often
/// [`LegacyImport::offer`] looks again, and how many times before it leaves
/// the offer to the next launch (20 s).
const OFFER_SESSION_EVERY: Duration = Duration::from_millis(250);
const OFFER_SESSION_TRIES: usize = 80;

/// After asking the import to finish its book, how long quitting waits;
/// then it asks it to stop at once and waits [`QUIT_WAIT_NOW`] more. One
/// second each (F7, f7-platform.md): the window stands frozen meanwhile, and
/// a book stopped at once is carried on byte for byte by the next import.
pub const QUIT_WAIT_BOOK: Duration = Duration::from_secs(1);

/// Where the import is.
#[derive(Clone, Debug, Default)]
pub enum State {
    /// Nothing open.
    #[default]
    Idle,
    /// The system's folder panel is open.
    Picking,
    /// The 0.1 libraries found on this device, to pick one from.
    Found(Found),
    Ready(Ready),
    Running(Running),
    Switching(Done),
    /// The gate stopped it; nothing was written.
    Blocked(Box<Blocked>),
    /// Some bodies cannot be read; nothing was written.
    Unreadable(Unreadable),
    Done(Done),
    Failed(Failed),
}

#[derive(Clone, Debug)]
pub struct Found {
    pub libraries: Vec<FoundLibrary>,
    /// Nobody is signed in, and an account's library is here.
    pub sign_in: bool,
}

/// A 0.1 library on this device: a local one, or an account's (signed in,
/// only that account's own).
#[derive(Clone, Debug)]
pub struct FoundLibrary {
    /// What the dialogs call it: the last part of its folder.
    pub folder: String,
    /// An account's 0.1 library (else a local one).
    pub account: bool,
    pub picked: Picked,
    /// When its database last changed, ms since the epoch.
    pub modified_ms: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct Ready {
    pub folder: String,
    pub target: PathBuf,
    pub pending: Vec<Pending>,
    pub explicit_choices: bool,
}

#[derive(Clone, Debug)]
pub struct Running {
    /// The chosen folder's name (the dialogs show no full paths).
    pub folder: String,
    pub accept: Accept,
    /// The latest report; `None` until the first.
    pub progress: Option<Progress>,
    /// 「取消」 was pressed: the book being written is finished, then it stops.
    pub cancelling: bool,
}

#[derive(Clone, Debug)]
pub struct Blocked {
    pub folder: String,
    pub picked: Picked,
    pub gate: Gate,
}

#[derive(Clone, Debug)]
pub struct Unreadable {
    pub folder: String,
    pub bodies: Vec<BodyRef>,
}

#[derive(Clone, Debug)]
pub struct Done {
    pub folder: String,
    pub books: Vec<DoneBook>,
    /// Bodies of the imported books that came from caches the gate could not
    /// prove the latest (accepted with 「仍然导入」).
    pub from_caches: usize,
    /// Libraries in the chosen folder this import left alone (account
    /// libraries, M35).
    pub left: Vec<String>,
    /// Stopped with 「取消」 before the last book.
    pub cancelled: bool,
    /// Not every book is in: what was written waits in a library of its own,
    /// which is taken up, and its books show, once the rest are too.
    pub unfinished: bool,
    /// The device took over the 0.1 library's installation id.
    pub identity_adopted: bool,
    /// The 0.1 settings that are not as they were ([`crate::carry`]).
    pub settings: Vec<SharedString>,
    pub total_ms: f64,
}

#[derive(Clone, Debug)]
pub struct DoneBook {
    pub id: String,
    pub name: String,
    /// `imported`, `already-imported`, `already-in-library`, `cancelled`,
    /// `importing` (stopped while written; the next import carries it on),
    /// or why not.
    pub status: String,
    /// The live chapters' words, as the bookshelf counts them; `None` for a
    /// book that is in Recently Deleted (or was not read).
    pub words: Option<u64>,
    /// What is not quite the same as in 0.1, as its summary.md says it
    /// (`receipt::differences`, the lines that read the same merged), read
    /// from the book's receipt record; empty for a book not imported.
    pub differences: Vec<Difference>,
}

impl Done {
    /// How many places differ from 0.1 in all the books: the done dialog's
    /// 「有 N 处和旧版不完全一样」, the sum of what its list shows.
    pub fn differences(&self) -> usize {
        self.books
            .iter()
            .map(|b| dr_import_v1::receipt::total(&b.differences))
            .sum()
    }
}

#[derive(Clone, Debug)]
pub struct Failed {
    pub folder: Option<String>,
    /// What went wrong, and what the author can do about it.
    pub message: String,
    /// What the import itself says, when `message` cannot say what it was.
    pub detail: Option<String>,
    /// Signing in gets past it.
    pub sign_in: bool,
}

impl Failed {
    /// `message` is a sentence of the App's already.
    fn said(folder: Option<String>, message: impl Into<String>) -> Failed {
        Failed {
            folder,
            message: message.into(),
            detail: None,
            sign_in: false,
        }
    }

    fn of(folder: Option<String>, (why, detail): (Why, String), cx: &App) -> Failed {
        log::warn!("the 0.1 library import failed: {detail}");
        use keys::import::v1::failed as k;
        let key = match why {
            Why::InUse => k::IN_USE,
            Why::Newer => k::NEWER,
            Why::NoSpace => k::NO_SPACE,
            Why::AccountOnly => k::ACCOUNT_ONLY,
            Why::NotALibrary => k::NOT_A_LIBRARY,
            Why::Damaged => k::DAMAGED,
            Why::Other => k::OTHER,
        };
        Failed {
            folder,
            message: t(cx, key).to_string(),
            detail: (why == Why::Other).then_some(detail),
            sign_in: why == Why::AccountOnly && can_sign_in(cx),
        }
    }
}

/// What stopped an import, as far as the author can do something about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    InUse,
    Newer,
    NoSpace,
    AccountOnly,
    NotALibrary,
    Damaged,
    Other,
}

impl From<&ImportError> for Why {
    fn from(error: &ImportError) -> Why {
        match error {
            ImportError::InUse(_) => Why::InUse,
            ImportError::Newer { .. } => Why::Newer,
            ImportError::AccountLibrariesOnly(_) => Why::AccountOnly,
            ImportError::NotALibrary(_) => Why::NotALibrary,
            ImportError::Damaged(_) => Why::Damaged,
            e if e.is_disk_full() => Why::NoSpace,
            _ => Why::Other,
        }
    }
}

impl From<&StoreError> for Why {
    fn from(error: &StoreError) -> Why {
        if error.is_disk_full() {
            Why::NoSpace
        } else {
            Why::Other
        }
    }
}

fn failure<E>(error: &E) -> (Why, String)
where
    E: std::fmt::Display,
    for<'a> Why: From<&'a E>,
{
    (Why::from(error), error.to_string())
}

fn other(detail: impl Into<String>) -> (Why, String) {
    (Why::Other, detail.into())
}

/// From the import's thread.
enum Msg {
    Progress(Progress),
    Blocked(Gate),
    Cancelled,
    Refused(Refusal),
    /// Every book, (id, name), was here already: nothing was written.
    AlreadyHere(Vec<(String, String)>),
    Done(Done, Box<Destination>),
    Pending(Vec<Pending>),
    Unreadable(Vec<BodyRef>),
    Failed((Why, String)),
}

/// The app's import: its state, the dialog's focus, the import's thread and
/// the task listening to it.
pub struct LegacyImport {
    pub(crate) state: State,
    pub(crate) focus: FocusHandle,
    /// Where the focus was before the dialog took it.
    restore: Option<FocusHandle>,
    task: Option<Task<()>>,
    thread: Option<JoinHandle<()>>,
    worker_live: Arc<AtomicBool>,
    cancel: Cancel,
    destination: Option<Destination>,
    draining: bool,
    /// Where to look for the local 0.1 libraries ([`v1_data_dir`]).
    v1_dir: Option<PathBuf>,
    /// The window the author started the import in: its dialogs show there.
    window: Option<AnyWindowHandle>,
    /// The reminders posted for books an import left unfinished: (notice,
    /// book id). Each goes once its book is imported.
    reminders: Vec<(u64, String)>,
    /// [`Self::offer`] asking the server about the account.
    offering: Option<Task<()>>,
    /// The window the last offer was made in, and the folder of the library
    /// it was about (none while the libraries were being swapped): made again
    /// once another library is open ([`Self::offer_again`]).
    offered: Option<(AnyWindowHandle, Option<PathBuf>)>,
    /// What the import says by itself of books that did not come along.
    pub(crate) told: crate::notices::Told,
    /// The done dialog's list of what differs from 0.1 is open (its line
    /// was pressed). Closed again for each import and each dialog.
    differences_open: bool,
    /// The 0.1 backup's copy M41's restore extracted for this import
    /// ([`Self::start_extracted`]): removed once the import is taken up,
    /// kept when it stops short so it can carry on (2026-12-17 作者定). A
    /// folder the author chose is never one.
    extracted: Option<PathBuf>,
    /// The folder the author chose, until the dialog closes: on a phone it
    /// is a copy that goes with this ([`dr_ui::files`]).
    chosen: Chosen,
}

impl LegacyImport {
    pub(crate) fn new(cx: &mut Context<Self>) -> LegacyImport {
        LegacyImport {
            state: State::Idle,
            focus: cx.focus_handle(),
            restore: None,
            task: None,
            thread: None,
            worker_live: Arc::new(AtomicBool::new(false)),
            cancel: Cancel::default(),
            destination: None,
            draining: false,
            v1_dir: v1_data_dir(),
            window: None,
            reminders: Vec::new(),
            offering: None,
            offered: None,
            told: Default::default(),
            differences_open: false,
            extracted: None,
            chosen: Chosen::default(),
        }
    }

    /// Whether the done dialog lists what differs from 0.1 by book.
    pub fn differences_open(&self) -> bool {
        self.differences_open
    }

    /// The done dialog's 「有 N 处和旧版不完全一样」: opens or closes its
    /// list. Only there, and only when something differs.
    pub fn toggle_differences(&mut self, cx: &mut Context<Self>) {
        if let State::Done(done) = &self.state
            && done.differences() > 0
        {
            self.differences_open = !self.differences_open;
            cx.notify();
        }
    }

    /// The window the import was started in (its dialogs show there).
    pub fn window(&self) -> Option<AnyWindowHandle> {
        self.window
    }

    /// The notices posted for unfinished books: (notice id, book id).
    pub fn reminders(&self) -> &[(u64, String)] {
        &self.reminders
    }

    /// Looks for the local 0.1 libraries in `dir` instead (tests and
    /// captures: synthetic libraries, never the process environment).
    #[doc(hidden)]
    pub fn look_in(&mut self, dir: Option<PathBuf>) {
        self.v1_dir = dir;
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// Whether a dialog (or the folder panel) is open.
    pub fn is_open(&self) -> bool {
        !matches!(self.state, State::Idle)
    }

    /// Whether the import's thread is still working.
    pub fn is_running(&self) -> bool {
        self.worker_live.load(Ordering::Acquire)
    }

    /// The bookshelf's entry: the 0.1 libraries on this device to pick from,
    /// or, when there are none, the folder panel. Does nothing while an
    /// import is open.
    pub fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open() || self.draining || dr_shell::release::is_releasing(cx) {
            return;
        }
        self.window = Some(window.window_handle());
        // Signed in: the account's own 0.1 library is offered too, first.
        let subject = open_owner(cx).and_then(|owner| match owner {
            LibraryOwner::Account { subject } => Some(subject),
            LibraryOwner::Local => None,
        });
        let dir = self.v1_dir.as_deref();
        let mut libraries = dir
            .map(|dir| find_libraries(dir, subject.as_deref()))
            .unwrap_or_default();
        // Signed out: the accounts' too, last. Each goes into this library,
        // or into the account's once the author signs in.
        let accounts = match (dir, &subject) {
            (Some(dir), None) => find_account_libraries(dir),
            _ => Vec::new(),
        };
        let sign_in = !accounts.is_empty() && can_sign_in(cx);
        libraries.extend(accounts);
        if libraries.is_empty() {
            self.choose_folder(window, cx);
        } else {
            log::info!("{} 0.1 libraries on this device", libraries.len());
            self.state = State::Found(Found { libraries, sign_in });
            self.take_focus(window, cx);
            cx.notify();
        }
    }

    /// The bookshelf showing without a first run over it, with 0.1 libraries
    /// on this device: the list [`Self::choose`] opens, by itself, once per
    /// device ([`OFFERED`]); never the folder panel. An account's library is
    /// offered the import only while it would be let in: nothing in it here
    /// and, asked first, nothing on the server. Unanswered, nothing shows and
    /// the next launch asks again.
    ///
    /// What does not come along by itself is told in the notification centre
    /// ([`crate::notices`]).
    pub fn offer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let swapping = dr_shell::release::is_releasing(cx);
        let about = if swapping { None } else { open_folder(cx) };
        self.offered = Some((window.window_handle(), about));
        if swapping || self.offering.is_some() || self.is_open() || self.draining {
            return;
        }
        let Some(owner) = open_owner(cx) else {
            return;
        };
        self.told.now_open(&owner, cx);
        let dir = self.v1_dir.clone().filter(|dir| dir.is_dir());
        let found = |subject: Option<&str>| {
            dir.as_deref()
                .map(|dir| find_libraries(dir, subject))
                .unwrap_or_default()
        };
        let subject = match owner {
            LibraryOwner::Account { subject } => subject,
            LibraryOwner::Local => {
                if found(None).is_empty() {
                    let theirs = dir
                        .as_deref()
                        .is_some_and(|d| !find_account_libraries(d).is_empty());
                    if theirs && can_sign_in(cx) && !crate::notices::has_own_books(cx) {
                        self.told.sign_in(cx);
                    }
                } else if !was_offered(false, cx) {
                    log::info!("0.1 libraries on this device: the import offers itself, once");
                    self.choose(window, cx);
                }
                return;
            }
        };
        let libraries = found(Some(&subject));
        let mine = libraries.iter().any(|l| l.account);
        let left_behind = mine && crate::notices::may_be_left_behind(cx);
        if !open_library_is_empty(cx) {
            if left_behind {
                self.told.left_behind(cx);
            }
            return;
        }
        let offers = !libraries.is_empty() && !was_offered(true, cx);
        if mine && !offers && !left_behind {
            return;
        }
        self.offering = Some(cx.spawn_in(window, async move |this, cx| {
            let mut check = None;
            for _ in 0..OFFER_SESSION_TRIES {
                match this.update(cx, |_, cx| offer_session(&subject, cx)) {
                    Ok(OfferSession::Checking) => {
                        cx.background_executor().timer(OFFER_SESSION_EVERY).await;
                    }
                    Ok(OfferSession::Known(known)) => {
                        check = known;
                        break;
                    }
                    Err(_) => return,
                }
            }
            let asked = match check {
                Some(check) => {
                    let asked = cx.background_spawn(async move {
                        check.ask()?;
                        Ok(!mine && check.old_cloud_has_books())
                    });
                    Some(asked.await)
                }
                None => None,
            };
            cx.update(|window, cx| {
                this.update(cx, |import, cx| {
                    import.offering = None;
                    match asked {
                        Some(Ok(in_old_cloud)) => {
                            if in_old_cloud && still_open(&subject, cx) {
                                import.told.in_old_cloud(cx);
                            }
                            if offers {
                                import.offer_to(&subject, window, cx);
                            }
                        }
                        Some(Err(Refusal::AccountHasBooks)) => {
                            log::info!("the account has books already: the import is not offered");
                            if left_behind && still_open(&subject, cx) {
                                import.told.left_behind(cx);
                            }
                        }
                        Some(Err(Refusal::Unasked { why, .. })) => log::info!(
                            "the server could not be asked about the account ({why}): the import is not offered now"
                        ),
                        None => log::info!(
                            "no session for the account's library: the import is not offered now"
                        ),
                    }
                })
            })
            .ok();
        }));
    }

    /// The server says the account `subject` has nothing: the list shows,
    /// when the account's library is still the open one and still empty.
    fn offer_to(&mut self, subject: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !still_open(subject, cx) || !open_library_is_empty(cx) || was_offered(true, cx) {
            return;
        }
        log::info!("the account's 0.1 library on this device: the import offers itself, once");
        self.choose(window, cx);
    }

    /// A library swap may be over: the window to offer the import in again,
    /// when another library is open than the one it was last offered for.
    pub(crate) fn offer_again(&mut self, cx: &App) -> Option<AnyWindowHandle> {
        let (window, about) = self.offered.as_ref()?;
        let open = open_folder(cx)?;
        if about.as_ref() == Some(&open) {
            return None;
        }
        self.offering = None;
        Some(*window)
    }

    /// The system's folder panel (from the list too: 「选择文件夹」).
    pub fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.draining
            || dr_shell::release::is_releasing(cx)
            || matches!(
                self.state,
                State::Running(_) | State::Switching(_) | State::Picking
            )
        {
            return;
        }
        self.window = Some(window.window_handle());
        self.state = State::Picking;
        let paths = dr_ui::files::choose(
            PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some(t(cx, keys::import_dialog::CHOOSE_FOLDER)),
            },
            &[],
            cx,
        );
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = paths.await;
            // In the window it was started in: the dialog is not drawn while
            // the folder panel is up, so the entity has no window of its own.
            cx.update(|window, cx| {
                this.update(cx, |import, cx| match answer {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        import.start(paths, window, cx);
                    }
                    Ok(Err(error)) => {
                        let failed = Failed::of(None, other(error.to_string()), cx);
                        import.fail(failed, window, cx)
                    }
                    // Cancelled.
                    _ => import.close_now(window, cx),
                })
            })
            .ok();
        }));
        cx.notify();
    }

    /// Imports the library at `index` of the list.
    pub fn pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let State::Found(found) = &self.state else {
            return;
        };
        let Some(library) = found.libraries.get(index).cloned() else {
            return;
        };
        self.configure(library.folder, library.picked, window, cx);
    }

    /// Imports the 0.1 library `folder` stands for: what the folder panel
    /// gave (tests and captures call it directly).
    pub fn start(
        &mut self,
        folder: impl Into<Chosen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_from(folder.into(), None, window, cx);
    }

    /// [`Self::start`] on the copy of a 0.1 backup extracted for this import
    /// alone: the copy goes once the import is taken up.
    pub fn start_extracted(
        &mut self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_from(folder.clone().into(), Some(folder), window, cx);
    }

    fn start_from(
        &mut self,
        chosen: Chosen,
        extracted: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_running()
            || self.draining
            || matches!(self.state, State::Switching(_))
            || dr_shell::release::is_releasing(cx)
        {
            return;
        }
        self.extracted = extracted;
        let folder = chosen.first().cloned().unwrap_or_default();
        self.chosen = chosen;
        let name = folder_name(&folder);
        match locate::resolve(&folder) {
            Ok(picked) => self.configure(name, picked, window, cx),
            Err(error) => {
                let failed = Failed::of(Some(name), failure(&error), cx);
                self.fail(failed, window, cx)
            }
        }
    }

    fn configure(
        &mut self,
        folder: String,
        picked: Picked,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.window = Some(window.window_handle());
        // Another account's words do not go into this one's library, which
        // would send them to its service.
        if let Some(LibraryOwner::Account { subject: here }) = open_owner(cx)
            && let Some(Owner::Account { subject }) = locate::owner_of(&picked.root)
            && subject.trim() != here.trim()
        {
            let message = t(cx, keys::import::v1::refused::OTHER_ACCOUNT);
            self.fail(Failed::said(Some(folder), message), window, cx);
            return;
        }
        let library = cx.try_global::<Services>().and_then(|s| s.library.as_ref());
        let original = library.map(|ws| ws.library().paths().root.clone());
        // The author's 「自动要素链接」 decides whether names in the imported
        // comments become links (`kernel-v5.md` §19).
        let auto_entity_links = library.is_none_or(|ws| ws.auto_links());
        match original
            .ok_or_else(|| "no library is open".to_owned())
            .and_then(|old| Destination::prepare(&old, &picked))
        {
            Ok(mut job) => {
                // An account that already has books here is synced, not
                // imported into: refused before anything is written.
                if let Some(ws) = library
                    && matches!(job.owner(), Ok(LibraryOwner::Account { .. }))
                    && !reimport::library_is_empty(ws).unwrap_or(false)
                {
                    let message = refusal_text(&Refusal::AccountHasBooks, cx);
                    self.fail(Failed::said(Some(folder), message), window, cx);
                    return;
                }
                let explicit_choices = serde_json::to_value(&job.choices).ok()
                    != serde_json::to_value(MappingChoices::default()).ok();
                // An interrupted import refuses the change and carries on
                // with the value it began with.
                let choices = MappingChoices {
                    auto_entity_links,
                    ..job.choices.clone()
                };
                let _ = job.set_choices(choices);
                self.state = State::Ready(Ready {
                    folder,
                    target: job.target(),
                    pending: Vec::new(),
                    explicit_choices,
                });
                self.destination = Some(job);
                self.take_focus(window, cx);
                cx.notify();
            }
            Err(error) => {
                let failed = Failed::of(Some(folder), other(error), cx);
                self.fail(failed, window, cx)
            }
        }
    }

    pub fn destination(&self) -> Option<&Destination> {
        self.destination.as_ref()
    }

    /// The same serialized MappingChoices consumed by the v3 importer. No
    /// fixture policy or guessed product default is substituted here.
    pub fn set_mapping_choices(&mut self, choices: MappingChoices) -> Result<(), String> {
        if !matches!(self.state, State::Ready(_)) {
            return Err("import is not awaiting mapping choices".into());
        }
        self.destination
            .as_mut()
            .ok_or("no import destination")?
            .set_choices(choices)?;
        if let State::Ready(ready) = &mut self.state {
            ready.explicit_choices = true;
            ready.pending.clear();
        }
        Ok(())
    }

    pub fn choose_mapping(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Ready(_)) {
            return;
        }
        let paths = dr_ui::files::choose(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: None,
            },
            &["json"],
            cx,
        );
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = paths.await;
            cx.update(|_, cx| {
                let _ = this.update(cx, |import, cx| {
                    if let Ok(Ok(Some(paths))) = answer {
                        let result = paths
                            .first()
                            .ok_or_else(|| "no mapping file selected".to_owned())
                            .and_then(|path| std::fs::read(path).map_err(|e| e.to_string()))
                            .and_then(|bytes| {
                                serde_json::from_slice(&bytes).map_err(|e| e.to_string())
                            })
                            .and_then(|choices| import.set_mapping_choices(choices));
                        if let Err(message) = result {
                            dr_shell::notifications::Notifications::post(
                                Source::Import,
                                message,
                                cx,
                            );
                        }
                        cx.notify();
                    }
                });
            })
            .ok();
        }));
    }

    pub fn start_configured(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let State::Ready(ready) = &self.state else {
            return;
        };
        let Some(job) = self.destination.clone() else {
            return;
        };
        self.run(
            ready.folder.clone(),
            job.picked(),
            Accept::NOTHING,
            window,
            cx,
        );
    }

    /// 「仍然导入」: the import the gate stopped, again, accepting what it
    /// stopped for.
    pub fn import_anyway(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let State::Blocked(blocked) = &self.state else {
            return;
        };
        let reasons = &blocked.gate.reasons;
        let accept = Accept {
            unproven_bodies: reasons.iter().any(|r| *r != Reason::Sync),
            sync_blockers: reasons.contains(&Reason::Sync),
        };
        let (folder, picked) = (blocked.folder.clone(), blocked.picked.clone());
        self.run(folder, picked, accept, window, cx);
    }

    /// A reminder's 「接着导入」: imports again the 0.1 library `book` came
    /// from, which carries the book on (and any other book that import left
    /// unfinished). When that library is no longer where it was, the
    /// bookshelf entry's choice instead. The gate decides again: what was
    /// accepted before is not taken as accepted now.
    pub fn carry_on(&mut self, book: &Unfinished, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open() || self.draining || dr_shell::release::is_releasing(cx) {
            return;
        }
        match book.database.as_ref().filter(|d| d.is_file()) {
            Some(database) => {
                let root = book.root.clone().unwrap_or_else(|| {
                    database
                        .parent()
                        .and_then(Path::parent)
                        .unwrap_or(database)
                        .to_path_buf()
                });
                log::info!("carrying on the 0.1 library import of {:?}", book.book_id);
                let picked = Picked {
                    database: database.clone(),
                    root: root.clone(),
                    id: None,
                    left: Vec::new(),
                };
                self.configure(folder_name(&root), picked, window, cx);
            }
            None => {
                log::info!("the 0.1 library of an unfinished book is gone; choosing again");
                self.choose(window, cx);
            }
        }
    }

    /// Posts a reminder for each book an import left unfinished (read off
    /// the main thread at launch, [`check_unfinished`]).
    pub(crate) fn remind(&mut self, books: Vec<Unfinished>, cx: &mut Context<Self>) {
        let this = cx.entity();
        for book in books {
            if self.reminders.iter().any(|(_, id)| *id == book.book_id) {
                continue;
            }
            let name = if book.name.trim().is_empty() {
                t(cx, keys::common::UNTITLED)
            } else {
                book.name.clone().into()
            };
            let text = if book.book_id.starts_with(reimport::PREFIX) {
                t(cx, k_notice::UNFINISHED_LIBRARY)
            } else {
                tf(cx, k_notice::UNFINISHED, &[("name", &name)])
            };
            let id = book.book_id.clone();
            let import = this.clone();
            let action = NoticeAction {
                label: t(cx, k_notice::CARRY_ON),
                run: std::rc::Rc::new(move |_, window, cx| {
                    import.update(cx, |import, cx| import.carry_on(&book, window, cx));
                }),
            };
            let notice = Notifications::post_with(Source::Import, text, action, cx);
            self.reminders.push((notice, id));
        }
    }

    /// 「取消」 while it runs: the book being written is finished (no book is
    /// left half-written), the rest are left out; before any book is written,
    /// nothing is.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        let State::Running(running) = &mut self.state else {
            return;
        };
        if !running.cancelling {
            log::info!("the 0.1 library import is asked to stop after this book");
            running.cancelling = true;
            self.cancel.after_book();
            cx.notify();
        }
    }

    pub(crate) fn begin_drain(&mut self) -> Option<(JoinHandle<()>, Cancel)> {
        self.draining = true;
        if let State::Running(running) = &self.state
            && !running.cancelling
        {
            self.cancel.leave();
        }
        self.cancel.after_book();
        self.thread
            .take()
            .map(|thread| (thread, self.cancel.clone()))
    }
    pub(crate) fn end_drain(&mut self) {
        self.draining = false;
    }

    /// Closes the dialog: the list, a stopped import, the summary or the
    /// failure. Not while the import runs.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.state,
            State::Running(_) | State::Switching(_) | State::Picking | State::Idle
        ) {
            return;
        }
        // The bell has the way on from here, as after a start.
        if matches!(&self.state, State::Done(done) if done.unfinished)
            && let Some(job) = &self.destination
        {
            self.remind(vec![unfinished(job)], cx);
        }
        self.close_now(window, cx);
    }

    /// The summary's 「接着导入」: the rest of the books, into the same new
    /// library, as the import the author stopped was set up.
    pub fn resume(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (State::Done(done), Some(job)) = (&self.state, &self.destination) else {
            return;
        };
        if done.unfinished {
            let (folder, picked) = (done.folder.clone(), job.picked());
            self.run(folder, picked, Accept::NOTHING, window, cx);
        }
    }

    fn close_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state = State::Idle;
        self.differences_open = false;
        self.task = None;
        self.chosen = Chosen::default();
        if let Some(back) = self.restore.take() {
            window.focus(&back, cx);
        }
        cx.notify();
    }

    /// Shows `state` as it is (screenshots: a progress report recorded from
    /// a real import, held still).
    #[doc(hidden)]
    pub fn show(&mut self, state: State, window: &mut Window, cx: &mut Context<Self>) {
        self.task = None;
        self.state = state;
        self.differences_open = false;
        self.take_focus(window, cx);
        cx.notify();
    }

    fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) {
            self.restore = window.focused(cx);
            window.focus(&self.focus, cx);
        }
    }

    fn fail(&mut self, failed: Failed, window: &mut Window, cx: &mut Context<Self>) {
        self.state = State::Failed(failed);
        self.task = None;
        self.take_focus(window, cx);
        cx.notify();
    }

    fn run(
        &mut self,
        folder: String,
        picked: Picked,
        accept: Accept,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_running() || self.draining || dr_shell::release::is_releasing(cx) {
            return;
        }
        self.window = Some(window.window_handle());
        let Some(job) = self.destination.clone() else {
            let failed = Failed::of(Some(folder), other("no explicit import destination"), cx);
            self.fail(failed, window, cx);
            return;
        };
        let Some(options) = cx
            .try_global::<Services>()
            .and_then(|s| s.library.as_ref())
            .map(|ws| ws.library().options().clone())
        else {
            let failed = Failed::of(Some(folder), other("no library is open"), cx);
            self.fail(failed, window, cx);
            return;
        };
        let version = cx
            .try_global::<ShellInfo>()
            .map_or(env!("CARGO_PKG_VERSION"), |i| i.version)
            .to_owned();
        // Into an account's library: the server is asked with its session.
        let account = match job.owner() {
            Ok(LibraryOwner::Account { subject }) => match account_check(&subject, cx) {
                Some(check) => Some(check),
                None => {
                    let refusal = Refusal::Unasked {
                        expired: false,
                        why: "no session for the account this library belongs to".into(),
                    };
                    log::warn!("the 0.1 library import was refused: {refusal:?}");
                    let message = refusal_text(&refusal, cx);
                    self.fail(Failed::said(Some(folder), message), window, cx);
                    return;
                }
            },
            Ok(LibraryOwner::Local) => None,
            Err(error) => {
                let failed = Failed::of(Some(folder), other(error), cx);
                self.fail(failed, window, cx);
                return;
            }
        };
        self.cancel = Cancel::default();
        self.differences_open = false;
        let cancel = self.cancel.clone();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Msg>();
        self.worker_live.store(true, Ordering::Release);
        let live = WorkerLive(self.worker_live.clone());
        let spawned = {
            let (picked, folder) = (picked.clone(), folder.clone());
            std::thread::Builder::new()
                .name("legacy-import".into())
                .spawn(move || {
                    let _live = live;
                    let reports = tx.clone();
                    let outcome = reimport::import_for(
                        job,
                        &version,
                        accept,
                        cancel,
                        account.as_ref(),
                        &mut |p| {
                            let _ = reports.unbounded_send(Msg::Progress(p.clone()));
                        },
                    );
                    let msg = match outcome {
                        Ok(ResultOfImport::Blocked(gate)) => Msg::Blocked(gate),
                        Ok(ResultOfImport::Cancelled) => Msg::Cancelled,
                        Ok(ResultOfImport::Refused(refusal)) => Msg::Refused(refusal),
                        Ok(ResultOfImport::AlreadyHere(books)) => Msg::AlreadyHere(books),
                        Ok(ResultOfImport::Unreadable(bodies)) => Msg::Unreadable(bodies),
                        Ok(ResultOfImport::Imported {
                            job,
                            receipt,
                            timing,
                        }) => {
                            // Import's unindexed store is closed already. Rebuild canonical
                            // indexes using an ordinary workspace, then close that too.
                            match dr_store::Library::open(job.target(), options)
                                .map_err(|e| failure(&e))
                                .and_then(|lib| {
                                    dr_workspace::Workspace::open(
                                        lib,
                                        dr_workspace::WorkspaceOptions::default(),
                                    )
                                    .map_err(|e| match &e {
                                        dr_workspace::WsError::Store(e) => failure(e),
                                        e => other(e.to_string()),
                                    })
                                }) {
                                Ok(ws) => {
                                    // Each book's 0.1 working memory, where the
                                    // book has none here (never over one).
                                    if let Err(error) = dr_import_v1::carry::carry_working_memory(
                                        ws.library(),
                                        &job.target(),
                                    ) {
                                        log::warn!(
                                            "the 0.1 working memories did not come over: {error}"
                                        );
                                    }
                                    let done =
                                        summary(&ws, folder, &picked, &receipt, timing.total_ms);
                                    match ws.try_shutdown() {
                                        Ok(()) => Msg::Done(done, job),
                                        Err(error) => Msg::Failed(other(format!(
                                            "import target could not close: {}",
                                            error.error
                                        ))),
                                    }
                                }
                                Err(error) => Msg::Failed(error),
                            }
                        }
                        Err(ImportError::V3Pending(pending)) => Msg::Pending(pending),
                        Err(error) => Msg::Failed(failure(&error)),
                    };
                    let _ = tx.unbounded_send(msg);
                })
        };
        let thread = match spawned {
            Ok(thread) => thread,
            Err(error) => {
                let failed = Failed::of(Some(folder), other(error.to_string()), cx);
                self.fail(failed, window, cx);
                return;
            }
        };
        self.thread = Some(thread);
        log::info!("importing a 0.1 library (accepting {accept:?})");
        self.state = State::Running(Running {
            folder: folder.clone(),
            accept,
            progress: None,
            cancelling: false,
        });
        self.take_focus(window, cx);
        // Not the window's task: the import goes on, and is taken up, when the
        // author closes the window meanwhile.
        self.task = Some(cx.spawn(async move |this, cx| {
            // Progress comes in bursts; take what is there and paint once.
            while let Some(first) = rx.next().await {
                let mut batch = vec![first];
                while let Ok(more) = rx.try_recv() {
                    batch.push(more);
                }
                let heard = this.update(cx, |import, cx| {
                    let closed = batch
                        .into_iter()
                        .any(|msg| import.receive(&folder, &picked, msg, cx));
                    cx.notify();
                    closed.then_some(import.window).flatten()
                });
                match heard {
                    Ok(None) => {}
                    // Cancelled: the page under the dialog gets the keyboard back.
                    Ok(Some(window)) => {
                        let _ = window.update(cx, |_, window, cx| {
                            this.update(cx, |import, cx| import.close_now(window, cx))
                        });
                    }
                    Err(_) => return,
                }
            }
            // The thread ended without a word (it panicked).
            let _ = this.update(cx, |import, cx| {
                if matches!(import.state, State::Running(_)) {
                    import.state = State::Failed(Failed::of(
                        Some(folder.clone()),
                        other("the import stopped unexpectedly"),
                        cx,
                    ));
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// The window the dialog was in is gone: it shows in `window` from now on.
    /// (The system's folder panel went with its window.)
    pub(crate) fn take_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window = Some(window.window_handle());
        if matches!(self.state, State::Picking) {
            self.close_now(window, cx);
        } else {
            self.take_focus(window, cx);
            cx.notify();
        }
    }

    /// Takes a message from the import's thread; true when the dialog is over.
    fn receive(&mut self, folder: &str, picked: &Picked, msg: Msg, cx: &mut Context<Self>) -> bool {
        match msg {
            Msg::Progress(p) => {
                if let State::Running(running) = &mut self.state {
                    running.progress = Some(p);
                }
            }
            Msg::Blocked(gate) => {
                log::info!(
                    "the 0.1 library import stopped at the gate: {:?}",
                    gate.reasons
                );
                self.state = State::Blocked(Box::new(Blocked {
                    folder: folder.to_owned(),
                    picked: picked.clone(),
                    gate,
                }));
            }
            Msg::Cancelled => {
                log::info!("the 0.1 library import was cancelled before writing anything");
                self.state = State::Idle;
                return true;
            }
            Msg::AlreadyHere(books) => {
                log::info!("every book of the 0.1 library is here already");
                self.state = State::Done(Done {
                    folder: folder.to_owned(),
                    books: books
                        .into_iter()
                        .map(|(id, name)| DoneBook {
                            id,
                            name,
                            status: "already-imported".into(),
                            words: None,
                            differences: Vec::new(),
                        })
                        .collect(),
                    from_caches: 0,
                    left: picked.left.clone(),
                    cancelled: false,
                    unfinished: false,
                    identity_adopted: false,
                    settings: Vec::new(),
                    total_ms: 0.0,
                });
            }
            Msg::Refused(refusal) => {
                log::warn!("the 0.1 library import was refused: {refusal:?}");
                self.state = State::Failed(Failed::said(
                    Some(folder.to_owned()),
                    refusal_text(&refusal, cx),
                ));
            }
            Msg::Done(done, job) => {
                let job = *job;
                self.destination = Some(job.clone());
                let finished: HashSet<&str> = done
                    .books
                    .iter()
                    .filter(|b| matches!(b.status.as_str(), "imported" | "already-imported"))
                    .map(|b| b.id.as_str())
                    .collect();
                let (gone, kept) = std::mem::take(&mut self.reminders)
                    .into_iter()
                    .partition::<Vec<_>, _>(|(_, book)| {
                        finished.contains(book.as_str()) || book == &job.id
                    });
                self.reminders = kept;
                for (notice, _) in gone {
                    Notifications::remove(notice, cx);
                }
                log::info!(
                    "imported the 0.1 library: {} books in {:.0} ms{}",
                    done.books.len(),
                    done.total_ms,
                    if done.cancelled { " (cancelled)" } else { "" }
                );
                if done.cancelled || !job.completed || self.draining {
                    self.state = State::Done(Done {
                        unfinished: !job.completed,
                        ..done
                    });
                } else {
                    // An account is this import's by now: what came into its
                    // library here meanwhile is the import itself, synced back
                    // without its files, or comes along (`open_target`).
                    self.activate(job, done, cx);
                }
            }
            Msg::Pending(pending) => {
                if let Some(job) = &self.destination {
                    self.state = State::Ready(Ready {
                        folder: folder.to_owned(),
                        target: job.target(),
                        pending,
                        explicit_choices: serde_json::to_value(&job.choices).ok()
                            != serde_json::to_value(MappingChoices::default()).ok(),
                    });
                }
            }
            Msg::Unreadable(bodies) => {
                log::warn!(
                    "the 0.1 library import stopped: {} bodies cannot be read",
                    bodies.len()
                );
                self.state = State::Unreadable(Unreadable {
                    folder: folder.to_owned(),
                    bodies,
                });
            }
            Msg::Failed(why) => {
                self.state = State::Failed(Failed::of(Some(folder.to_owned()), why, cx));
            }
        }
        false
    }
    fn activate(&mut self, job: Destination, done: Done, cx: &mut Context<Self>) {
        self.state = State::Switching(done.clone());
        let thread = self.thread.take();
        let this = cx.entity();
        cx.spawn(async move |_, cx| {
            let joined = cx
                .background_executor()
                .spawn(async move {
                    thread.map_or(Ok(()), |thread| {
                        thread
                            .join()
                            .map_err(|_| "import worker panicked".to_owned())
                    })
                })
                .await;
            cx.update(|cx| {
                if let Err(message) = joined {
                    this.update(cx, |import, cx| {
                        import.state =
                            State::Failed(Failed::of(Some(done.folder), other(message), cx));
                        cx.notify();
                    });
                    return;
                }
                // Release hooks only settle already finished work; the long
                // cancellable import above ran with ordinary UI admission.
                let commit = job.clone();
                let root = job.target();
                dr_shell::library::replace_with_commit(
                    cx,
                    move |old, options| job.open_target(old, options),
                    move |ws| commit.commit_selection(ws),
                    move |result, cx| {
                        let mut done = done;
                        // Signed in: the account now owns the imported library
                        // and sync connects to it.
                        if result.is_ok() {
                            dr_view_account::follow_library_registry(cx);
                            // The 0.1 settings and shortcuts of this device,
                            // once per device.
                            done.settings = crate::carry::adopt_settings(&root, cx);
                        }
                        this.update(cx, |import, cx| {
                            if result.is_ok()
                                && let Some(copy) = import.extracted.take()
                            {
                                remove_extracted(copy, cx);
                            }
                            import.state = match result {
                                Ok(()) => State::Done(done),
                                Err(message) => {
                                    State::Failed(Failed::of(Some(done.folder), other(message), cx))
                                }
                            };
                            cx.notify();
                        })
                    },
                );
            });
        })
        .detach();
    }
}

use dr_i18n::keys::import::v1::notice as k_notice;

/// At launch: the books this device's imports left unfinished, read from the
/// library's receipt off the main thread, each posted as a reminder in the
/// notification center ([`LegacyImport::remind`]). The copies those imports
/// were reading go.
pub(crate) fn check_unfinished(import: Entity<LegacyImport>, cx: &mut App) {
    let Some(ws) = cx.try_global::<Services>().and_then(|s| s.library.clone()) else {
        return;
    };
    let root = ws.library().paths().root.clone();
    let interrupted = reimport::Interrupted::list(&root);
    let read = cx.background_spawn(async move {
        interrupted.remove();
        let mut books = ws
            .library()
            .local_read(|c| Ok(dr_import_v1::receipt::unfinished(c)?))
            .map_err(|e| e.to_string())?;
        if let Some(job) = Destination::unfinished(&root)? {
            books.push(unfinished(&job));
        }
        Ok::<_, String>(books)
    });
    cx.spawn(async move |cx| {
        let books = match read.await {
            Ok(books) => books,
            Err(error) => {
                log::warn!("the import receipts could not be read: {error}");
                return;
            }
        };
        if books.is_empty() {
            return;
        }
        log::info!("{} books an import left unfinished", books.len());
        cx.update(|cx| import.update(cx, |import, cx| import.remind(books, cx)));
    })
    .detach();
}

/// The import `job` stopped short, as a reminder has it.
fn unfinished(job: &Destination) -> Unfinished {
    Unfinished {
        book_id: job.id.clone(),
        name: folder_name(&job.source_root),
        database: Some(job.database.clone()),
        root: Some(job.source_root.clone()),
    }
}

struct WorkerLive(Arc<AtomicBool>);
impl Drop for WorkerLive {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub(crate) fn drain_worker(thread: JoinHandle<()>, cancel: Cancel) -> Result<(), String> {
    cancel.after_book();
    if !wait_for(&thread, QUIT_WAIT_BOOK) {
        cancel.now();
    }
    thread
        .join()
        .map_err(|_| "import worker panicked during release".to_owned())
}

fn wait_for(thread: &JoinHandle<()>, at_most: Duration) -> bool {
    let until = Instant::now() + at_most;
    while !thread.is_finished() {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

/// The 0.1 client's data folder on this device ([`V1_DATA_DIR_ENV`]).
pub fn v1_data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(V1_DATA_DIR_ENV).filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let identity = dr_platform::Identity::current();
    if !identity.is_release() {
        return None;
    }
    dr_platform::AppDirs::for_identity(&dr_platform::identity::RELEASE)
        .ok()
        .map(|dirs| dirs.data)
}

/// The local 0.1 libraries in the 0.1 data folder `base` (the registry's
/// `legacy` and `local` ones whose database exists), the active one first.
/// Reads the registry and the files' times only.
pub fn find_local_libraries(base: &Path) -> Vec<FoundLibrary> {
    find_libraries(base, None)
}

/// The 0.1 libraries in `base` an import can be offered for: signed in as
/// `subject`, that account's own 0.1 library first (0.1 finds it the same way,
/// by the owner its registry records), then the local ones; other accounts'
/// libraries are left. Reads the registry and the files' times only.
pub fn find_libraries(base: &Path, subject: Option<&str>) -> Vec<FoundLibrary> {
    let existing = existing_libraries(base);
    let is_mine = |l: &locate::LegacyLibrary| {
        subject.is_some_and(|me| {
            matches!(&l.owner, Some(Owner::Account { subject })
                if subject.trim() == me.trim()
                    // Its registry cannot be read: 0.1 named the folder so.
                    || subject.is_empty() && l.id == dr_account::account_library_id(me))
        })
    };
    let offered = |l: &&locate::LegacyLibrary| is_mine(l) || is_local(l);
    let mut out: Vec<FoundLibrary> = existing
        .iter()
        .filter(offered)
        .map(|l| FoundLibrary {
            folder: folder_name(&l.root),
            account: is_mine(l),
            picked: Picked {
                database: l.database.clone(),
                root: l.root.clone(),
                id: Some(l.id.clone()),
                left: existing
                    .iter()
                    .filter(|o| o.id != l.id && !is_local(o))
                    .map(|o| o.id.clone())
                    .collect(),
            },
            modified_ms: modified_ms(&l.database),
        })
        .collect();
    // Stable: the active one stays first among its kind.
    out.sort_by_key(|l| !l.account);
    out
}

/// The accounts' 0.1 libraries in `base`, whoever's they are.
fn find_account_libraries(base: &Path) -> Vec<FoundLibrary> {
    existing_libraries(base)
        .iter()
        .filter(|l| !is_local(l))
        .map(|l| FoundLibrary {
            folder: folder_name(&l.root),
            account: true,
            picked: Picked {
                database: l.database.clone(),
                root: l.root.clone(),
                id: Some(l.id.clone()),
                left: Vec::new(),
            },
            modified_ms: modified_ms(&l.database),
        })
        .collect()
}

fn existing_libraries(base: &Path) -> Vec<locate::LegacyLibrary> {
    match locate::discover_or_known(base) {
        Ok(all) => all.into_iter().filter(|l| l.exists).collect(),
        Err(error) => {
            log::warn!("the 0.1 libraries on this device could not be listed: {error}");
            Vec::new()
        }
    }
}

fn is_local(l: &locate::LegacyLibrary) -> bool {
    matches!(l.owner, None | Some(Owner::Local))
}

/// Who owns the library open now ([`Destination::owner`]'s rule).
fn open_folder(cx: &App) -> Option<PathBuf> {
    let ws = cx.try_global::<Services>()?.library.as_ref()?;
    Some(ws.library().paths().root.clone())
}

fn open_owner(cx: &App) -> Option<LibraryOwner> {
    reimport::library_owner(&open_folder(cx)?).ok()
}

fn open_library_is_empty(cx: &App) -> bool {
    cx.try_global::<Services>()
        .and_then(|s| s.library.as_ref())
        .is_some_and(|ws| reimport::library_is_empty(ws).unwrap_or(false))
}

/// Whether the import's dialog was shown on this device ([`OFFERED`]).
fn was_offered(signed_in: bool, cx: &App) -> bool {
    Settings::device_memory(cx, OFFERED).is_some_and(|v| {
        v.as_bool().unwrap_or(false) || !signed_in && v.as_str() == Some(OFFERED_SIGNED_OUT)
    })
}

fn still_open(subject: &str, cx: &App) -> bool {
    matches!(
        open_owner(cx),
        Some(LibraryOwner::Account { subject: open }) if open.trim() == subject.trim()
    )
}

/// Nobody is signed in, and there is a service to sign in to.
fn can_sign_in(cx: &App) -> bool {
    cx.try_global::<dr_view_account::Service>()
        .is_some_and(|svc| svc.state.status == SessionStatus::SignedOut)
}

/// The account's session, for [`LegacyImport::offer`].
enum OfferSession {
    /// Still being checked at launch.
    Checking,
    /// What there is to ask the server with, if anything.
    Known(Option<AccountCheck>),
}

fn offer_session(subject: &str, cx: &App) -> OfferSession {
    let checking = cx
        .try_global::<dr_view_account::Service>()
        .is_some_and(|svc| svc.state.status == SessionStatus::Checking);
    if checking {
        OfferSession::Checking
    } else {
        OfferSession::Known(account_check(subject, cx))
    }
}

/// The server check for an import into `subject`'s library: the signed-in
/// session, when it is that account's.
fn account_check(subject: &str, cx: &App) -> Option<AccountCheck> {
    let svc = cx.try_global::<dr_view_account::Service>()?;
    let user = svc.state.user.as_ref()?;
    if user.id.trim() != subject.trim() {
        return None;
    }
    let base_url = svc.state.origin.as_ref()?.as_str().to_owned();
    let access_token = svc.inner.current_token()?;
    Some(AccountCheck {
        subject: subject.to_owned(),
        base_url,
        access_token,
    })
}

/// What the failure dialog says for `refusal`.
fn refusal_text(refusal: &Refusal, cx: &App) -> String {
    match refusal {
        Refusal::AccountHasBooks => t(cx, keys::import::v1::refused::ACCOUNT_HAS_BOOKS),
        Refusal::Unasked { expired: true, .. } => {
            t(cx, keys::settings::hosted::account_errors::UNAUTHORIZED)
        }
        Refusal::Unasked { .. } => t(cx, keys::settings::hosted::account_errors::GENERIC),
    }
    .to_string()
}

fn modified_ms(path: &Path) -> Option<i64> {
    let at = std::fs::metadata(path).ok()?.modified().ok()?;
    let since = at.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}

/// Now, ms since the epoch (the list's 「多久以前」).
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The last component of the chosen folder (the dialogs show no full paths).
fn folder_name(folder: &Path) -> String {
    folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| folder.display().to_string())
}

/// The summary, read on the import's thread: each book of the receipt with
/// its words as the bookshelf counts them (the indexes are built by now).
fn summary(
    ws: &dr_workspace::Workspace,
    folder: String,
    picked: &Picked,
    receipt: &Receipt,
    total_ms: f64,
) -> Done {
    let shelf = match dr_view_shelf::data::ShelfData::load(ws) {
        Ok(data) => Some(data),
        Err(error) => {
            log::warn!("the bookshelf could not be read for the import summary: {error}");
            None
        }
    };
    let words = |id: &str| {
        shelf
            .as_ref()?
            .books
            .iter()
            .find(|b| b.id == id)
            .and_then(|b| b.words)
    };
    let books: Vec<DoneBook> = receipt
        .books
        .iter()
        .map(|b| DoneBook {
            id: b.book_id.clone(),
            name: b.name.clone(),
            status: b.status.clone(),
            words: words(&b.book_id),
            differences: dr_import_v1::receipt::merged(dr_import_v1::receipt::differences(b)),
        })
        .collect();
    let imported: HashSet<&str> = receipt
        .books
        .iter()
        .filter(|b| b.status == "imported")
        .map(|b| b.book_id.as_str())
        .collect();
    let from_caches = receipt
        .docs
        .iter()
        .filter(|d| imported.contains(d.book_id.as_str()) && !d.freshness.proven_fresh())
        .count();
    Done {
        folder,
        books,
        from_caches,
        left: picked.left.clone(),
        cancelled: receipt.cancelled,
        unfinished: false,
        identity_adopted: receipt.installation_id_adopted,
        settings: Vec::new(),
        total_ms,
    }
}

/// Removes the extracted copy of a 0.1 backup off the main thread; a copy
/// that will not go is left for the next 「选择备份…」, which clears it.
fn remove_extracted(copy: PathBuf, cx: &App) {
    cx.background_executor()
        .spawn(async move {
            match std::fs::remove_dir_all(&copy) {
                Ok(()) => log::info!("removed the extracted 0.1 backup after its import"),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => log::warn!("could not remove the extracted 0.1 backup: {e}"),
            }
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// X-imp-4: what the author can do something about is said in their own
    /// language; only what nobody can name keeps the import's own words.
    #[gpui::test]
    fn a_failure_says_what_to_do(cx: &mut gpui::TestAppContext) {
        let full = || std::io::Error::from(std::io::ErrorKind::StorageFull);
        let errors = [
            (ImportError::InUse("held by process 1".into()), "退出旧版"),
            (
                ImportError::Newer {
                    found: 20,
                    known: 19,
                },
                "请先更新 Drifting",
            ),
            (full().into(), "磁盘空间不够"),
            (StoreError::from(full()).into(), "磁盘空间不够"),
            (
                ImportError::AccountLibrariesOnly("account-1".into()),
                "登录那个账号",
            ),
            (
                ImportError::NotALibrary("no database".into()),
                "没有 Drifting 0.1 的资料库",
            ),
            (ImportError::Damaged("malformed".into()), "文件坏了"),
        ];
        cx.update(|cx| {
            dr_shell::Strings::install(dr_i18n::Locale::ZhCn, cx);
            for (error, says) in errors {
                let failed = Failed::of(None, failure(&error), cx);
                assert!(failed.message.contains(says), "{error}: {}", failed.message);
                assert_eq!(failed.detail, None, "{error}");
            }
            let odd = ImportError::Invalid("odd".into());
            let failed = Failed::of(None, failure(&odd), cx);
            assert_eq!(failed.detail.as_deref(), Some("odd"));
        });
    }
}
