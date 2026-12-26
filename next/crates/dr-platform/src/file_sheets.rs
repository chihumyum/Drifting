//! iOS's own sheets for files: the document picker ([`pick`]) and the share
//! sheet ([`share`]). GPUI has neither; the phone app puts them behind
//! `dr_ui::files` (app/drifting-ios).
//!
//! Both are shown over the app's window by UIKit, one at a time ([`busy`]),
//! and only from the main thread. Each calls back at most once; a sheet that
//! goes away without saying anything drops its callback, which its owner
//! takes for a cancel. Call them outside a GPUI update: UIKit lays the window
//! out while it shows a sheet, and GPUI hears of that.
//!
//! What the author picks belongs to the Files app or another app. It is
//! copied into a folder of ours and let go of at once ([`Picked::copy_into`]);
//! nothing here writes to it. No permission is asked for: the author's choice
//! is the permission.

#[cfg(any(target_os = "ios", test))]
use std::{fs, io, path::Path};

/// Copies the file or folder `from` to `to`, which is not there yet. Of a
/// folder, with `only` not empty: just the files with these extensions, and
/// nothing hidden. Links inside a folder are left out: they could lead
/// anywhere.
#[cfg(any(target_os = "ios", test))]
fn copy_tree(from: &Path, to: &Path, only: &[&str]) -> io::Result<()> {
    if !fs::metadata(from)?.is_dir() {
        return fs::copy(from, to).map(drop);
    }
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (name, path) = (entry.file_name(), entry.path());
        let kind = entry.file_type()?;
        if kind.is_symlink() || !only.is_empty() && name.to_string_lossy().starts_with('.') {
            continue;
        }
        let wanted = only.is_empty()
            || path
                .extension()
                .is_some_and(|e| only.iter().any(|x| e.eq_ignore_ascii_case(x)));
        if kind.is_dir() || wanted {
            copy_tree(&path, &to.join(name), only)?;
        }
    }
    Ok(())
}

#[cfg(target_os = "ios")]
pub(crate) use ios::key_window;
#[cfg(target_os = "ios")]
pub use ios::{Picked, Request, busy, pick, share};

#[cfg(target_os = "ios")]
mod ios {
    use std::{
        cell::Cell,
        ffi::c_void,
        panic::{AssertUnwindSafe, catch_unwind},
        path::{Path, PathBuf},
        ptr::NonNull,
    };

    use block2::RcBlock;
    use objc2::{
        DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, ffi, msg_send,
        rc::{Retained, autoreleasepool},
        runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject},
    };
    use objc2_foundation::{
        NSArray, NSError, NSFileCoordinator, NSFileCoordinatorReadingOptions, NSString, NSURL,
    };
    use objc2_ui_kit::{
        UIActivityType, UIActivityViewController, UIApplication, UIDocumentPickerDelegate,
        UIDocumentPickerViewController, UIViewController, UIWindow, UIWindowScene,
    };
    use objc2_uniform_type_identifiers::UTType;

    /// What the author is asked to pick.
    #[derive(Clone, Copy, Debug)]
    pub struct Request<'a> {
        pub files: bool,
        pub folders: bool,
        pub multiple: bool,
        /// The extensions of the files offered; empty: every file.
        pub extensions: &'a [&'a str],
    }

    /// Runs `f`, which UIKit called: a panic stays on this side of it. (The
    /// panic hook has written it down by then.)
    fn quietly(f: impl FnOnce()) {
        if catch_unwind(AssertUnwindSafe(f)).is_err() {
            log::error!("a file sheet's callback panicked");
        }
    }

    /// The app's window.
    pub(crate) fn key_window(main: MainThreadMarker) -> Option<Retained<UIWindow>> {
        let app = UIApplication::sharedApplication(main);
        app.connectedScenes()
            .iter()
            .filter_map(|scene| scene.downcast::<UIWindowScene>().ok())
            .find_map(|scene| scene.keyWindow())
    }

    /// Its controller.
    fn window(main: MainThreadMarker) -> Option<Retained<UIViewController>> {
        key_window(main)?.rootViewController()
    }

    /// Whether something is shown over the window, or on its way in or out.
    pub fn busy() -> bool {
        MainThreadMarker::new()
            .and_then(window)
            .is_some_and(|window| window.presentedViewController().is_some())
    }

    /// The window to show a sheet over, when there is one and it is free.
    fn free_window(main: MainThreadMarker) -> Result<Retained<UIViewController>, &'static str> {
        let window = window(main).ok_or("the app has no window")?;
        if window.presentedViewController().is_some() {
            return Err("another sheet is up");
        }
        Ok(window)
    }

    type OnPicked = Box<dyn FnOnce(Vec<Picked>)>;

    define_class!(
        // SAFETY: NSObject asks nothing of its subclasses, and this one has
        // no `Drop`.
        #[unsafe(super = NSObject)]
        #[thread_kind = MainThreadOnly]
        #[name = "DriftingDocumentPickerDelegate"]
        #[ivars = Cell<Option<OnPicked>>]
        struct PickerDelegate;

        unsafe impl NSObjectProtocol for PickerDelegate {}

        unsafe impl UIDocumentPickerDelegate for PickerDelegate {
            #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
            fn picked(&self, _: &UIDocumentPickerViewController, urls: &NSArray<NSURL>) {
                self.answer(|| urls.iter().map(Picked).collect());
            }

            #[unsafe(method(documentPickerWasCancelled:))]
            fn cancelled(&self, _: &UIDocumentPickerViewController) {
                self.answer(Vec::new);
            }
        }
    );

    impl PickerDelegate {
        fn new(main: MainThreadMarker, done: OnPicked) -> Retained<Self> {
            let this = Self::alloc(main).set_ivars(Cell::new(Some(done)));
            // SAFETY: NSObject's plain initializer.
            unsafe { msg_send![super(this), init] }
        }

        fn answer(&self, picked: impl FnOnce() -> Vec<Picked>) {
            quietly(|| {
                if let Some(done) = self.ivars().take() {
                    done(picked());
                }
            });
        }
    }

    /// Has `picker` keep `delegate`, which it only points at itself, until it
    /// goes.
    fn keep(picker: &UIDocumentPickerViewController, delegate: &PickerDelegate) {
        static KEY: u8 = 0;
        // SAFETY: both are live objects on the main thread, the key is an
        // address of ours, and the association retains the delegate. The
        // delegate does not hold the picker, so both can go.
        unsafe {
            ffi::objc_setAssociatedObject(
                std::ptr::from_ref(picker).cast_mut().cast::<AnyObject>(),
                (&raw const KEY).cast::<c_void>(),
                std::ptr::from_ref(delegate).cast_mut().cast::<AnyObject>(),
                ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
            );
        }
    }

    /// Shows the document picker. `done` gets what the author picked, nothing
    /// for a cancel; it is dropped when the picker goes without a word.
    pub fn pick(
        request: Request<'_>,
        done: impl FnOnce(Vec<Picked>) + 'static,
    ) -> Result<(), &'static str> {
        let main = MainThreadMarker::new().ok_or("not on the main thread")?;
        let window = free_window(main)?;
        let mut types: Vec<Retained<UTType>> = Vec::new();
        if request.files {
            if request.extensions.is_empty() {
                types.extend(UTType::typeWithIdentifier(&NSString::from_str(
                    "public.data",
                )));
            }
            types.extend(
                request
                    .extensions
                    .iter()
                    .filter_map(|e| UTType::typeWithFilenameExtension(&NSString::from_str(e))),
            );
        }
        if request.folders {
            types.extend(UTType::typeWithIdentifier(&NSString::from_str(
                "public.folder",
            )));
        }
        // Not as copies: iOS would leave those in its own inbox, and this
        // module makes its own.
        let picker = UIDocumentPickerViewController::initForOpeningContentTypes_asCopy(
            UIDocumentPickerViewController::alloc(main),
            &NSArray::from_retained_slice(&types),
            false,
        );
        picker.setAllowsMultipleSelection(request.multiple);
        let delegate = PickerDelegate::new(main, Box::new(done));
        picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        keep(&picker, &delegate);
        window.presentViewController_animated_completion(&picker, true, None);
        Ok(())
    }

    /// A file or folder of someone else's that the author picked.
    #[derive(Debug)]
    pub struct Picked(Retained<NSURL>);

    /// The leave to read a picked file, given back when this goes.
    struct Access<'a>(&'a NSURL);

    impl Drop for Access<'_> {
        fn drop(&mut self) {
            // SAFETY: made only after the matching start said yes.
            unsafe { self.0.stopAccessingSecurityScopedResource() }
        }
    }

    impl Picked {
        /// Its name, as the Files app shows it.
        pub fn name(&self) -> String {
            self.0
                .lastPathComponent()
                .map(|name| name.to_string())
                .unwrap_or_default()
        }

        /// Copies it into `folder` (made if it is not there) under its own
        /// name. Of a picked folder, with `only` not empty, just the files
        /// with these extensions. Can take long, on any thread: a file that
        /// is only in the cloud is fetched first.
        pub fn copy_into(&self, folder: &Path, only: &[&str]) -> Result<PathBuf, String> {
            autoreleasepool(|_| {
                std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
                let to = folder.join(self.name());
                // SAFETY: given back by `Access`. `false`: it needs no leave,
                // or there is none to have, and reading it says so.
                let _access = unsafe { self.0.startAccessingSecurityScopedResource() }
                    .then(|| Access(&self.0));
                let copied = Cell::new(None);
                let read = RcBlock::new(|url: NonNull<NSURL>| {
                    quietly(|| {
                        // SAFETY: the coordinator's own URL, alive for the call.
                        let from = unsafe { url.as_ref() }.to_file_path();
                        copied.set(Some(match from {
                            Some(from) => {
                                super::copy_tree(&from, &to, only).map_err(|e| e.to_string())
                            }
                            None => Err("it has no path".to_owned()),
                        }));
                    });
                });
                // The provider that has the file (iCloud, another app) brings
                // it here and keeps it as it is until the copy is made.
                let mut failed: Option<Retained<NSError>> = None;
                NSFileCoordinator::new().coordinateReadingItemAtURL_options_error_byAccessor(
                    &self.0,
                    NSFileCoordinatorReadingOptions::empty(),
                    Some(&mut failed),
                    &read,
                );
                match (copied.take(), failed) {
                    (Some(done), _) => done.map(|()| to.clone()),
                    (None, Some(e)) => Err(e.localizedDescription().to_string()),
                    (None, None) => Err("it could not be read".to_owned()),
                }
            })
        }
    }

    /// Shows the share sheet with `file`, which has to stay until `done` is
    /// called or dropped: with `true` once the author has sent or saved it,
    /// with `false` when the sheet is closed.
    pub fn share(file: &Path, done: impl FnOnce(bool) + 'static) -> Result<(), &'static str> {
        let main = MainThreadMarker::new().ok_or("not on the main thread")?;
        let window = free_window(main)?;
        let file = NSURL::from_file_path(file).ok_or("the file's path is not one iOS takes")?;
        let items: Retained<NSArray> = NSArray::from_retained_slice(&[file.into()]);
        // SAFETY: a file URL is an item the sheet takes.
        let sheet = unsafe {
            UIActivityViewController::initWithActivityItems_applicationActivities(
                UIActivityViewController::alloc(main),
                &items,
                None,
            )
        };
        let done = Cell::new(Some(done));
        let handler = RcBlock::new(
            move |activity: *mut UIActivityType,
                  completed: Bool,
                  _: *mut NSArray,
                  error: *mut NSError| {
                quietly(|| {
                    // SAFETY: null, or the sheet's own error for the call.
                    if let Some(error) = unsafe { error.as_ref() } {
                        log::warn!("sharing a file: {}", error.localizedDescription());
                    }
                    // One way of sharing given up: the sheet is still there.
                    if !completed.as_bool() && !activity.is_null() {
                        return;
                    }
                    if let Some(done) = done.take() {
                        done(completed.as_bool());
                    }
                });
            },
        );
        // SAFETY: a block of the handler's own type; the sheet copies it.
        unsafe { sheet.setCompletionWithItemsHandler(RcBlock::as_ptr(&handler)) };
        window.presentViewController_animated_completion(&sheet, true, None);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(dir: &Path) -> Vec<String> {
        let mut found: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        found.sort();
        found
    }

    #[test]
    fn a_file_is_copied_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("夜车.epub"), dir.path().join("copy.epub"));
        fs::write(&from, b"book").unwrap();
        copy_tree(&from, &to, &["md"]).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"book");
        assert!(from.is_file());
    }

    #[test]
    fn a_folder_is_copied_whole_or_only_what_can_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("vault");
        fs::create_dir_all(from.join("第一幕")).unwrap();
        fs::create_dir_all(from.join(".trash")).unwrap();
        for file in ["a.MD", "photo.png", "第一幕/b.txt", ".trash/old.md"] {
            fs::write(from.join(file), file).unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink("/", from.join("everything")).unwrap();

        let whole = dir.path().join("whole");
        copy_tree(&from, &whole, &[]).unwrap();
        assert_eq!(names(&whole), [".trash", "a.MD", "photo.png", "第一幕"]);

        let some = dir.path().join("some");
        copy_tree(&from, &some, &["md", "txt"]).unwrap();
        assert_eq!(names(&some), ["a.MD", "第一幕"]);
        assert_eq!(names(&some.join("第一幕")), ["b.txt"]);
    }
}
