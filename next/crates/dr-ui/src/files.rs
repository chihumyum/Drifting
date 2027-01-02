//! The system's file panels: [`choose`] files to read, [`choose_new`] where
//! to write one, [`open`] one in another program. Every view asks through
//! here, not through GPUI.
//!
//! On the desktop that is GPUI's own panels, and what they give back are the
//! author's own places. A phone has none to give: there the app puts
//! [`Sheets`] in at start ([`set_sheets`]), and the same calls mean
//!
//! - a chosen file is a copy in a folder of the app's own, which goes when
//!   the last [`Chosen`] that names it does;
//! - a new file is written into such a folder, and once it is whole the view
//!   says so ([`Destination::finish`]) and the author is asked where it goes;
//! - a file to open elsewhere is handed over the same way, as a copy.
//!
//! So a view keeps the [`Chosen`] or the [`Destination`] it was given for as
//! long as it reads or writes, and otherwise goes on with ordinary paths.

use std::io;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use futures::FutureExt as _;
use futures::channel::oneshot;
use gpui::{App, Global, PathPromptOptions, Task};

/// The pictures the asset library takes, by extension.
pub const PICTURES: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif", "avif",
];

/// [`PICTURES`] and PDFs: everything the asset library takes.
pub const PICTURES_AND_PDFS: &[&str] = &[
    "pdf", "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif", "avif",
];

/// What a panel answers: `Ok(Ok(Some(_)))`, or `Ok(Ok(None))` when the
/// author cancelled.
pub type Answer<T> =
    Pin<Box<dyn Future<Output = Result<anyhow::Result<Option<T>>, oneshot::Canceled>>>>;

/// What [`Sheets::choose`] is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    pub files: bool,
    pub folders: bool,
    pub multiple: bool,
    /// The extensions of what the view reads; empty: anything. Of a folder
    /// asked for alone, only these files are wanted.
    pub reads: &'static [&'static str],
}

/// The system's sheets, where GPUI has no panels (iOS, Android): the app's own
/// ([`set_sheets`]).
pub trait Sheets {
    /// Lets the author choose, and copies what was chosen into `into` (an
    /// empty folder) under its own names. Nothing chosen, or no sheet could
    /// be shown: empty. What could not be read is told to the author here,
    /// and left out.
    fn choose(&self, ask: Ask, into: PathBuf, cx: &mut App) -> oneshot::Receiver<Vec<PathBuf>>;

    /// Hands `file` to the author to put somewhere; answers whether it was
    /// taken. The file stays as it is until then.
    fn share(&self, file: PathBuf, cx: &mut App) -> oneshot::Receiver<bool>;

    /// Hands `file` to the author to read in another app. Where the system
    /// has one sheet for both (iOS), that is [`Self::share`].
    fn open(&self, file: PathBuf, cx: &mut App) -> oneshot::Receiver<bool> {
        self.share(file, cx)
    }
}

#[derive(Clone)]
struct Installed {
    sheets: Rc<dyn Sheets>,
    folder: PathBuf,
    /// One clone for each sheet asked for and not answered.
    up: Rc<()>,
}

impl Global for Installed {}

/// Files are chosen and handed out through `sheets` from now on, by way of
/// `folder`, which is this app's alone: what an earlier run left in it goes
/// now.
pub fn set_sheets(sheets: Rc<dyn Sheets>, folder: PathBuf, cx: &mut App) {
    remove(&folder);
    let up = Rc::new(());
    cx.set_global(Installed { sheets, folder, up });
}

/// Whether one of a phone's sheets is over the window, or about to be: it
/// has taken the keyboard, which comes back once it is answered.
pub fn sheet_up(cx: &App) -> bool {
    cx.try_global::<Installed>()
        .is_some_and(|installed| Rc::strong_count(&installed.up) > 1)
}

fn installed(cx: &App) -> Option<Installed> {
    cx.try_global::<Installed>().cloned()
}

fn remove(folder: &Path) {
    match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            log::warn!("a temporary folder could not be removed: {e}");
        }
        _ => {}
    }
}

/// A folder in [`Installed::folder`], removed with what is in it.
#[derive(Debug, PartialEq, Eq)]
struct Passing(PathBuf);

impl Passing {
    fn new(within: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(within)?;
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = within.join(format!("{}-{n}", std::process::id()));
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Passing {
    fn drop(&mut self) {
        remove(&self.0);
    }
}

/// Files or folders the author chose. On a phone they are copies: keep this,
/// or a clone, until they have been read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chosen {
    paths: Vec<PathBuf>,
    copies: Option<Arc<Passing>>,
}

impl Chosen {
    /// Other paths that stand on the same copies: what a chosen folder holds.
    pub fn with(&self, paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            copies: self.copies.clone(),
        }
    }
}

impl Deref for Chosen {
    type Target = [PathBuf];

    fn deref(&self) -> &[PathBuf] {
        &self.paths
    }
}

/// The author's own places: dropped on the window, or named by a test.
impl From<Vec<PathBuf>> for Chosen {
    fn from(paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            copies: None,
        }
    }
}

impl From<PathBuf> for Chosen {
    fn from(path: PathBuf) -> Self {
        vec![path].into()
    }
}

/// Where a view writes a file for the author. Dropped without
/// [`Self::finish`], a phone's is gone.
#[derive(Debug)]
pub struct Destination {
    path: PathBuf,
    out: Option<Passing>,
}

impl From<PathBuf> for Destination {
    fn from(path: PathBuf) -> Self {
        Self { path, out: None }
    }
}

impl Destination {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The file's name, as the author sees it.
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// With `extension` when the author left it out.
    pub fn or_extension(mut self, extension: &str) -> Self {
        if self.path.extension().is_none() {
            self.path.set_extension(extension);
        }
        self
    }

    /// The file is written, whole. On the desktop it is where the author
    /// wanted it and this answers `true` at once; a phone hands it over now,
    /// and answers whether the author took it (`false` is a cancel). It is
    /// handed over whether or not the answer is waited for.
    pub fn finish(self, cx: &mut App) -> Task<bool> {
        let Some((folder, installed)) = self.out.zip(installed(cx)) else {
            return Task::ready(true);
        };
        let taken = installed.sheets.share(self.path, cx);
        hand_over(&installed, folder, taken, cx)
    }
}

/// Waits until the author has `taken` a file that is in `folder`, or not; the
/// folder goes afterwards.
fn hand_over(
    installed: &Installed,
    folder: Passing,
    taken: oneshot::Receiver<bool>,
    cx: &mut App,
) -> Task<bool> {
    let up = installed.up.clone();
    let (tx, rx) = oneshot::channel();
    // On its own: a view that goes away does not take the file from under
    // the sheet.
    cx.spawn(async move |_| {
        let taken = taken.await.unwrap_or(false);
        drop((folder, up));
        tx.send(taken).ok();
    })
    .detach();
    cx.spawn(async move |_| rx.await.unwrap_or(false))
}

fn ready<T: 'static>(answer: anyhow::Result<Option<T>>) -> Answer<T> {
    futures::future::ready(Ok(answer)).boxed_local()
}

/// [`App::prompt_for_paths`], or a phone's document picker. `reads` are the
/// extensions of what the view can read (empty: anything); a phone shows
/// only those.
pub fn choose(
    options: PathPromptOptions,
    reads: &'static [&'static str],
    cx: &mut App,
) -> Answer<Chosen> {
    let Some(installed) = installed(cx) else {
        let asked = cx.prompt_for_paths(one_kind(options, cx.can_select_mixed_files_and_dirs()));
        return asked
            .map(|answer| answer.map(|answer| Ok(answer?.map(Chosen::from))))
            .boxed_local();
    };
    let copies = match Passing::new(&installed.folder) {
        Ok(folder) => Arc::new(folder),
        Err(e) => return ready(Err(e.into())),
    };
    let ask = Ask {
        files: options.files,
        folders: options.directories,
        multiple: options.multiple,
        reads,
    };
    let chosen = installed.sheets.choose(ask, copies.0.clone(), cx);
    let up = installed.up;
    async move {
        let paths = chosen.await.unwrap_or_default();
        drop(up);
        Ok(Ok((!paths.is_empty()).then_some(Chosen {
            paths,
            copies: Some(copies),
        })))
    }
    .boxed_local()
}

/// Windows' panel takes files or folders, never both, and asked for both it
/// takes folders (X-w1-4: no `.zip` could be chosen). It is asked for files
/// then, so a view that reads a folder too reads it from a file chosen in it.
fn one_kind(mut options: PathPromptOptions, mixed: bool) -> PathPromptOptions {
    options.directories &= mixed || !options.files;
    options
}

/// [`App::prompt_for_new_path`]; a phone asks nothing yet, and hands the
/// file over once it is written ([`Destination::finish`]).
pub fn choose_new(
    directory: &Path,
    suggested_name: Option<&str>,
    cx: &mut App,
) -> Answer<Destination> {
    let Some(installed) = installed(cx) else {
        let asked = cx.prompt_for_new_path(directory, suggested_name);
        return asked
            .map(|answer| answer.map(|answer| Ok(answer?.map(Destination::from))))
            .boxed_local();
    };
    ready(
        Passing::new(&installed.folder)
            .map(|folder| {
                Some(Destination {
                    path: folder.0.join(plain_name(suggested_name.unwrap_or(""))),
                    out: Some(folder),
                })
            })
            .map_err(Into::into),
    )
}

/// Opens `file` in the program the system has for it. A phone lets the
/// author choose the app instead, and gives it a copy called `name` (with
/// the file's own extension), never the file itself.
pub fn open(file: &Path, name: &str, cx: &mut App) {
    let Some(installed) = installed(cx) else {
        cx.open_with_system(file);
        return;
    };
    let extension = file.extension().and_then(|e| e.to_str()).unwrap_or("");
    let mut name = plain_name(name);
    if !extension.is_empty()
        && !Path::new(&name)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(extension))
    {
        name = format!("{name}.{extension}");
    }
    let file = file.to_owned();
    let within = installed.folder.clone();
    let copied = cx.background_executor().spawn(async move {
        let folder = Passing::new(&within)?;
        let copy = folder.0.join(name);
        std::fs::copy(&file, &copy)?;
        io::Result::Ok((folder, copy))
    });
    cx.spawn(async move |cx| match copied.await {
        Ok((folder, copy)) => {
            cx.update(|cx| {
                let taken = installed.sheets.open(copy, cx);
                hand_over(&installed, folder, taken, cx).detach();
            });
        }
        Err(e) => log::warn!("a file could not be handed over: {e}"),
    })
    .detach();
}

/// `name` as one file's name: nothing in it leads out of its folder, hides
/// it, or is longer than a name may be.
fn plain_name(name: &str) -> String {
    const LONGEST: usize = 200;
    let mut plain: String = name
        .chars()
        .map(|c| match c {
            '/' | ':' | '\\' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    plain = plain.trim().trim_start_matches('.').trim_start().to_owned();
    if plain.len() > LONGEST {
        let extension = Path::new(&plain)
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| e.len() < 32)
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let mut end = LONGEST - extension.len();
        while !plain.is_char_boundary(end) {
            end -= 1;
        }
        plain.truncate(end);
        plain.push_str(&extension);
    }
    if plain.is_empty() {
        "Drifting".to_owned()
    } else {
        plain
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::TestAppContext;

    use super::*;

    const ONE_FILE: PathPromptOptions = PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    };

    /// X-w1-4: where the panel takes one kind, asked for both it is asked for
    /// files; a folder alone stays a folder.
    #[test]
    fn a_panel_of_one_kind_is_asked_for_files() {
        let asked = |files, directories, mixed| {
            let options = one_kind(
                PathPromptOptions {
                    files,
                    directories,
                    ..ONE_FILE
                },
                mixed,
            );
            (options.files, options.directories)
        };
        assert_eq!(asked(true, true, true), (true, true));
        assert_eq!(asked(true, true, false), (true, false));
        for mixed in [false, true] {
            assert_eq!(asked(false, true, mixed), (false, true));
            assert_eq!(asked(true, false, mixed), (true, false));
        }
    }

    /// Stands in for a phone's sheets: chooses `picks` (name, contents),
    /// and keeps what it was asked and handed.
    #[derive(Default)]
    struct FakeSheets {
        picks: Vec<(&'static str, &'static str)>,
        asked: RefCell<Vec<Ask>>,
        shown: RefCell<Vec<(PathBuf, oneshot::Sender<bool>)>>,
    }

    impl Sheets for FakeSheets {
        fn choose(&self, ask: Ask, into: PathBuf, _: &mut App) -> oneshot::Receiver<Vec<PathBuf>> {
            self.asked.borrow_mut().push(ask);
            let (tx, rx) = oneshot::channel();
            tx.send(
                self.picks
                    .iter()
                    .map(|(name, text)| {
                        std::fs::write(into.join(name), text).unwrap();
                        into.join(name)
                    })
                    .collect(),
            )
            .ok();
            rx
        }

        fn share(&self, file: PathBuf, _: &mut App) -> oneshot::Receiver<bool> {
            let (tx, rx) = oneshot::channel();
            self.shown.borrow_mut().push((file, tx));
            rx
        }
    }

    /// A folder for the sheets, and one more file beside it.
    fn phone(cx: &mut TestAppContext, sheets: FakeSheets) -> (tempfile::TempDir, Rc<FakeSheets>) {
        let dir = tempfile::tempdir().unwrap();
        let sheets = Rc::new(sheets);
        let folder = dir.path().join("passing");
        cx.update(|cx| set_sheets(sheets.clone(), folder, cx));
        (dir, sheets)
    }

    fn left(dir: &tempfile::TempDir) -> usize {
        std::fs::read_dir(dir.path().join("passing")).map_or(0, |found| found.count())
    }

    #[gpui::test]
    async fn with_panels_the_system_is_asked(cx: &mut TestAppContext) {
        let new = cx.update(|cx| choose_new(Path::new("/"), Some("a.epub"), cx));
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|dir| Some(dir.join("a.epub")));
        let new = new.await.unwrap().unwrap().unwrap();
        assert_eq!(new.path(), Path::new("/a.epub"));
        assert!(cx.update(|cx| new.finish(cx)).await, "it is where it goes");

        let chosen = cx.update(|cx| choose(ONE_FILE, &["epub"], cx));
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec!["/b.epub".into()]));
        let chosen = chosen.await.unwrap().unwrap().unwrap();
        assert_eq!(&*chosen, [PathBuf::from("/b.epub")]);
    }

    #[gpui::test]
    async fn a_phones_copies_stay_until_the_last_one_who_reads_them_is_done(
        cx: &mut TestAppContext,
    ) {
        let (dir, sheets) = phone(
            cx,
            FakeSheets {
                picks: vec![("第一章.md", "雨"), ("b.txt", "雪")],
                ..Default::default()
            },
        );
        let options = PathPromptOptions {
            multiple: true,
            ..ONE_FILE
        };
        let chosen = cx.update(|cx| choose(options, &["md", "txt"], cx));
        assert!(!cx.did_prompt_for_paths());
        assert!(cx.update(|cx| sheet_up(cx)));
        let chosen = chosen.await.unwrap().unwrap().unwrap();
        assert!(!cx.update(|cx| sheet_up(cx)));
        assert_eq!(
            *sheets.asked.borrow(),
            [Ask {
                files: true,
                folders: false,
                multiple: true,
                reads: &["md", "txt"],
            }]
        );
        assert_eq!(chosen.len(), 2);
        assert_eq!(chosen[0].file_name().unwrap(), "第一章.md");

        let one = chosen.with(vec![chosen[1].clone()]);
        drop(chosen);
        assert_eq!(std::fs::read_to_string(&one[0]).unwrap(), "雪");
        drop(one);
        assert_eq!(left(&dir), 0);
    }

    #[gpui::test]
    async fn choosing_nothing_is_a_cancel_and_leaves_nothing(cx: &mut TestAppContext) {
        let (dir, _sheets) = phone(cx, FakeSheets::default());
        let chosen = cx.update(|cx| choose(ONE_FILE, &[], cx)).await;
        assert!(chosen.unwrap().unwrap().is_none());
        assert_eq!(left(&dir), 0);
    }

    #[gpui::test]
    async fn a_written_file_is_handed_over_under_its_name_and_goes_when_taken(
        cx: &mut TestAppContext,
    ) {
        let (dir, sheets) = phone(cx, FakeSheets::default());
        for taken in [true, false] {
            let to = cx.update(|cx| choose_new(Path::new("/"), Some("夜车: 上/下.epub"), cx));
            let to = to.await.unwrap().unwrap().unwrap();
            assert_eq!(to.name(), "夜车- 上-下.epub");
            std::fs::write(to.path(), "whole").unwrap();
            assert!(
                sheets.shown.borrow().is_empty(),
                "nothing before it is whole"
            );

            let finished = cx.update(|cx| to.finish(cx));
            cx.run_until_parked();
            let (file, answer) = sheets.shown.borrow_mut().pop().unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "whole");
            assert!(cx.update(|cx| sheet_up(cx)));
            answer.send(taken).unwrap();
            assert_eq!(finished.await, taken);
            assert!(!cx.update(|cx| sheet_up(cx)));
            assert_eq!(left(&dir), 0);
        }
    }

    #[gpui::test]
    async fn a_view_that_goes_away_does_not_take_the_file_from_the_sheet(cx: &mut TestAppContext) {
        let (dir, sheets) = phone(cx, FakeSheets::default());
        let to = cx.update(|cx| choose_new(Path::new("/"), Some("a.zip"), cx));
        let to = to.await.unwrap().unwrap().unwrap();
        std::fs::write(to.path(), "whole").unwrap();
        drop(cx.update(|cx| to.finish(cx)));
        cx.run_until_parked();
        let (file, answer) = sheets.shown.borrow_mut().pop().unwrap();
        assert!(file.is_file());
        answer.send(true).unwrap();
        cx.run_until_parked();
        assert_eq!(left(&dir), 0);
    }

    #[gpui::test]
    async fn a_file_that_was_not_finished_is_gone(cx: &mut TestAppContext) {
        let (dir, sheets) = phone(cx, FakeSheets::default());
        let to = cx.update(|cx| choose_new(Path::new("/"), Some("a.zip"), cx));
        let to = to.await.unwrap().unwrap().unwrap();
        std::fs::write(to.path(), "half").unwrap();
        drop(to);
        cx.run_until_parked();
        assert_eq!(left(&dir), 0);
        assert!(sheets.shown.borrow().is_empty());
    }

    #[gpui::test]
    async fn to_open_elsewhere_a_phone_hands_over_a_copy(cx: &mut TestAppContext) {
        let (dir, sheets) = phone(cx, FakeSheets::default());
        let own = dir.path().join("source.png");
        std::fs::write(&own, "picture").unwrap();
        cx.update(|cx| open(&own, "站台 v1.2", cx));
        cx.run_until_parked();
        let (file, answer) = sheets.shown.borrow_mut().pop().unwrap();
        assert_eq!(file.file_name().unwrap(), "站台 v1.2.png");
        assert_ne!(file, own);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "picture");
        answer.send(false).unwrap();
        cx.run_until_parked();
        assert_eq!(left(&dir), 0);
        assert!(own.is_file());
    }

    #[gpui::test]
    fn what_an_earlier_run_left_goes_at_start(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("passing");
        std::fs::create_dir_all(folder.join("77-0")).unwrap();
        std::fs::write(folder.join("77-0/left.zip"), "old").unwrap();
        cx.update(|cx| set_sheets(Rc::new(FakeSheets::default()), folder, cx));
        assert_eq!(left(&dir), 0);
    }

    #[test]
    fn a_name_is_one_files_name() {
        assert_eq!(plain_name("夜车.epub"), "夜车.epub");
        assert_eq!(plain_name("../../a.zip"), "-..-a.zip");
        assert_eq!(plain_name(" .hidden\n"), "hidden");
        assert_eq!(plain_name("..."), "Drifting");
        let long = plain_name(&format!("{}.epub", "车".repeat(300)));
        assert!(long.len() <= 200 && long.ends_with("车.epub"), "{long}");
    }
}
