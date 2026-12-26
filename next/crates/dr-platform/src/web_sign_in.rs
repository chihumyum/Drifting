//! iOS's own window for signing in on a web page ([`start`]). GPUI has none;
//! the phone app puts it behind `dr_view_account::set_browser`
//! (app/drifting-ios).
//!
//! The system shows the page over the app's window, in Safari's engine and
//! with Safari's sign-ins, and hands the page's way back to this app alone:
//! the callback's scheme is in no property list, so two builds of Drifting on
//! one phone never take each other's sign-in, and no other app can.
//!
//! One at a time, only from the main thread, and outside a GPUI update: UIKit
//! lays the window out while it shows the page, and GPUI hears of that.

/// How the page went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// It led back to the app, with this address.
    Came(String),
    /// The author closed it.
    Closed,
    /// It could not be shown.
    Failed,
}

#[cfg(target_os = "ios")]
pub use ios::start;

#[cfg(target_os = "ios")]
mod ios {
    use std::{
        cell::{Cell, RefCell},
        panic::{AssertUnwindSafe, catch_unwind},
    };

    use block2::RcBlock;
    use objc2::{
        AnyThread as _, DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class,
        msg_send,
        rc::Retained,
        runtime::{NSObject, NSObjectProtocol, ProtocolObject},
    };
    use objc2_authentication_services::{
        ASWebAuthenticationPresentationContextProviding, ASWebAuthenticationSession,
        ASWebAuthenticationSessionErrorCode,
    };
    use objc2_foundation::{NSError, NSString, NSURL};
    use objc2_ui_kit::UIWindow;

    use super::Answer;

    define_class!(
        // SAFETY: NSObject asks nothing of its subclasses, and this one has
        // no `Drop`.
        #[unsafe(super = NSObject)]
        #[thread_kind = MainThreadOnly]
        #[name = "DriftingWebSignInWindow"]
        #[ivars = Retained<UIWindow>]
        struct Anchor;

        unsafe impl NSObjectProtocol for Anchor {}

        // The bindings leave the protocol's one method out on iOS, so nothing
        // but the runtime holds it to its place here.
        unsafe impl ASWebAuthenticationPresentationContextProviding for Anchor {
            #[unsafe(method_id(presentationAnchorForWebAuthenticationSession:))]
            fn window(&self, _: &ASWebAuthenticationSession) -> Retained<UIWindow> {
                self.ivars().clone()
            }
        }
    );

    impl Anchor {
        fn new(main: MainThreadMarker, window: Retained<UIWindow>) -> Retained<Self> {
            let this = Self::alloc(main).set_ivars(window);
            // SAFETY: NSObject's plain initializer.
            unsafe { msg_send![super(this), init] }
        }
    }

    thread_local! {
        /// The page that is up, and the window it is over: the session does
        /// not keep the second, and nothing keeps the session.
        static UP: RefCell<Option<(Retained<ASWebAuthenticationSession>, Retained<Anchor>)>> =
            const { RefCell::new(None) };
    }

    fn answer(url: *mut NSURL, error: *mut NSError) -> Answer {
        // SAFETY: null, or the session's own objects for the call.
        let (url, error) = unsafe { (url.as_ref(), error.as_ref()) };
        if let Some(address) = url.and_then(NSURL::absoluteString) {
            return Answer::Came(address.to_string());
        }
        match error {
            Some(e) if e.code() == ASWebAuthenticationSessionErrorCode::CanceledLogin.0 => {
                Answer::Closed
            }
            Some(e) => {
                log::warn!("the sign-in page: error {}", e.code());
                Answer::Failed
            }
            None => Answer::Failed,
        }
    }

    /// Shows `page` over the app's window until it leads to an address of
    /// `scheme`, or is closed; `done` is told which, once.
    pub fn start(
        page: &str,
        scheme: &str,
        done: impl FnOnce(Answer) + 'static,
    ) -> Result<(), &'static str> {
        let main = MainThreadMarker::new().ok_or("not on the main thread")?;
        if UP.with(|up| up.borrow().is_some()) {
            return Err("another sign-in page is up");
        }
        let window = crate::file_sheets::key_window(main).ok_or("the app has no window")?;
        let page = NSURL::URLWithString(&NSString::from_str(page)).ok_or("not an address")?;
        let done = Cell::new(Some(done));
        let handler = RcBlock::new(move |url: *mut NSURL, error: *mut NSError| {
            // A panic stays on this side of UIKit. (The panic hook has
            // written it down by then.)
            let said = catch_unwind(AssertUnwindSafe(|| {
                let answer = answer(url, error);
                if let Some(done) = done.take() {
                    done(answer);
                }
            }));
            if said.is_err() {
                log::error!("the sign-in page's callback panicked");
            }
            // Not here and now: this block is the session's own.
            let up = UP.with(|up| up.borrow_mut().take());
            drop_later(up);
        });
        // `initWithURL:callback:…` came with iOS 17.4; this one is on every
        // iOS the app runs on, and does the same for a scheme of one's own.
        #[allow(deprecated)]
        // SAFETY: a block of the handler's own type; the session copies it.
        let session = unsafe {
            ASWebAuthenticationSession::initWithURL_callbackURLScheme_completionHandler(
                ASWebAuthenticationSession::alloc(),
                &page,
                Some(&NSString::from_str(scheme)),
                RcBlock::as_ptr(&handler),
            )
        };
        let anchor = Anchor::new(main, window);
        // SAFETY: the anchor lives in `UP` as long as the session does.
        let started = unsafe {
            session.setPresentationContextProvider(Some(ProtocolObject::from_ref(&*anchor)));
            session.start()
        };
        if !started {
            return Err("iOS did not show the sign-in page");
        }
        UP.with(|up| *up.borrow_mut() = Some((session, anchor)));
        Ok(())
    }

    /// Lets go of `up` in the main queue's next turn.
    fn drop_later<T: 'static>(up: T) {
        let up = Cell::new(Some(up));
        let block = RcBlock::new(move || drop(up.take()));
        // SAFETY: runs on the main thread, where `up` was made.
        unsafe { objc2_foundation::NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
    }
}
