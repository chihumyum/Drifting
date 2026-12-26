//! Android implementation details: the entry point and main loop, the platform,
//! its JNI access, system fonts, task dispatch, displays and the window.

mod application;
mod dispatcher;
mod display;
mod events;
mod fonts;
mod insets;
mod jni;
mod keymap;
mod mailbox;
mod platform;
mod text_input;
mod window;

pub use application::init;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui::Platform;
use platform::AndroidPlatform;

/// Holds one callback so that it can be replaced or removed while it runs.
///
/// The callback is taken out while it runs and put back afterwards. If the
/// callback replaced or removed it, the new state stays.
pub(super) struct CallbackSlot<T> {
    value: RefCell<Option<T>>,
    generation: Cell<u64>,
}

impl<T> Default for CallbackSlot<T> {
    fn default() -> Self {
        Self {
            value: RefCell::new(None),
            generation: Cell::new(0),
        }
    }
}

impl<T> CallbackSlot<T> {
    pub(super) fn set(&self, value: T) {
        self.generation.set(self.generation.get().wrapping_add(1));
        drop(self.value.replace(Some(value)));
    }

    pub(super) fn take(&self) -> Option<T> {
        // An empty take still counts: it can withdraw a callback that is running.
        self.generation.set(self.generation.get().wrapping_add(1));
        self.value.borrow_mut().take()
    }

    /// Whether a callback is stored. A callback that is running is not stored.
    pub(super) fn is_set(&self) -> bool {
        self.value.borrow().is_some()
    }

    pub(super) fn with<R>(&self, callback: impl FnOnce(&mut T) -> R) -> Option<R> {
        let mut value = self.value.borrow_mut().take()?;
        let generation = self.generation.get();
        let result = callback(&mut value);
        // Do not resurrect a callback that the app replaced or removed.
        if self.generation.get() == generation {
            drop(self.value.replace(Some(value)));
        }
        Some(result)
    }
}

/// Returns the Android platform.
///
/// `headless` has no effect: the Android backend has no headless mode yet.
///
/// # Panics
///
/// Panics if [`init`] has not been called. Call it from `android_main` before
/// creating the platform.
pub fn current_platform(_headless: bool) -> Rc<dyn Platform> {
    let app = application::app().expect(
        "gpui_platform_android: call gpui_platform_android::init(app) from android_main before creating the platform",
    );
    Rc::new(AndroidPlatform::new(app))
}
