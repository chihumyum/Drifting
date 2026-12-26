//! The menu over text ([`dr_ui::text_menu`]) is Android's floating toolbar.
//! The system words and places it; it leaves it to the app to put it away
//! when a finger comes down elsewhere.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::OnceLock;

use android_activity::AndroidApp;
use dr_shell::workspace::phone;
use dr_ui::text_menu::{Edit, Item, Menu, System, Take};
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{AnyWindowHandle, App, Window, px};
use jni::objects::{JClass, JIntArray, JValue};
use jni::{EnvUnowned, NativeMethod, jni_sig, jni_str};

use crate::activity::{register, with_activity};
use crate::files::strings;

/// How high the toolbar stands, with the room it keeps over and under itself.
const HEIGHT: f32 = 64.;

/// Where `nativeTextMenu`, on Android's main thread, leaves word for the
/// app's: which menu, and what was taken (-1: nothing).
static ANSWERS: OnceLock<UnboundedSender<(i32, i32)>> = OnceLock::new();

extern "system" fn native_text_menu<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    number: i32,
    item: i32,
) {
    if let Some(answers) = ANSWERS.get() {
        answers.unbounded_send((number, item)).ok();
    }
}

pub fn init(app: AndroidApp, cx: &mut App) {
    let (tx, mut answers) = unbounded();
    if ANSWERS.set(tx).is_err() {
        return;
    }
    // SAFETY: `MainActivity` declares `static native void nativeTextMenu(int, int)`.
    let registered = unsafe {
        register(
            &app,
            &[NativeMethod::from_raw_parts(
                jni_str!("nativeTextMenu"),
                jni_str!("(II)V"),
                native_text_menu as *const () as *mut c_void,
            )],
        )
    };
    if let Err(e) = registered {
        log::warn!("text has no menu of the system's: {e}");
        return;
    }
    let toolbar = Rc::new(Toolbar {
        app,
        up: RefCell::new(None),
        last: Cell::new(0),
        put_away: Cell::new(false),
    });
    dr_ui::text_menu::set_system(toolbar.clone(), cx);
    cx.spawn(async move |cx| {
        while let Some((number, item)) = answers.next().await {
            let Some(up) = toolbar.answered(number) else {
                continue;
            };
            let Ok(item) = usize::try_from(item) else {
                continue;
            };
            let taken = up
                .window
                .update(cx, |_, window, cx| (up.take)(item, window, cx));
            if let Err(gone) = taken {
                log::warn!("nobody to take the menu's item: {gone}");
            }
        }
    })
    .detach();
}

struct Toolbar {
    app: AndroidApp,
    up: RefCell<Option<Up>>,
    /// The number of the last one.
    last: Cell<i32>,
    /// Whether the last finger that came down put it away.
    put_away: Cell<bool>,
}

struct Up {
    number: i32,
    window: AnyWindowHandle,
    take: Take,
}

impl Toolbar {
    /// The menu `number`, which is up no more.
    fn answered(&self, number: i32) -> Option<Up> {
        self.up.borrow_mut().take_if(|up| up.number == number)
    }
}

impl System for Toolbar {
    fn show(&self, menu: Menu, window: &mut Window, cx: &mut App) {
        // Android stands it over the words, under them where there is no
        // room, and on them where there is none either. It knows of the
        // keyboard but not of the row on it: words that come that far go on
        // to the window's foot.
        let foot = window.viewport_size().height;
        let row = foot - px(phone::room(window, cx).writing_row_top());
        let bottom = if menu.over.bottom() + px(HEIGHT) > row {
            foot
        } else {
            menu.over.bottom()
        };
        let number = self.last.get().wrapping_add(1);
        self.last.set(number);
        let shown = with_activity(&self.app, |env, activity| {
            let numbers: Vec<i32> = menu.items.iter().map(number_of).collect();
            let items = JIntArray::new(env, numbers.len())?;
            items.set_region(env, 0, &numbers)?;
            let words: Vec<&str> = menu
                .items
                .iter()
                .map(|item| match item {
                    Item::Edit(_) => "",
                    Item::Own(words) => words,
                })
                .collect();
            let words = strings(env, &words)?;
            let at = |x: gpui::Pixels| JValue::Int((f32::from(x) * window.scale_factor()) as i32);
            env.call_method(
                activity,
                jni_str!("showTextMenu"),
                jni_sig!("(I[I[Ljava/lang/String;IIII)V"),
                &[
                    JValue::Int(number),
                    JValue::Object(&items),
                    JValue::Object(&words),
                    at(menu.over.left()),
                    at(menu.over.top()),
                    at(menu.over.right()),
                    at(bottom),
                ],
            )
            .map(drop)
        });
        match shown {
            Ok(()) => {
                self.up.replace(Some(Up {
                    number,
                    window: window.window_handle(),
                    take: menu.take,
                }));
            }
            Err(e) => log::warn!("the system shows no menu: {e}"),
        }
    }

    fn hide(&self, _: &mut App) {
        if self.up.take().is_none() {
            return;
        }
        let hidden = with_activity(&self.app, |env, activity| {
            env.call_method(activity, jni_str!("hideTextMenu"), jni_sig!("()V"), &[])
                .map(drop)
        });
        if let Err(e) = hidden {
            log::warn!("the system's menu stays: {e}");
        }
    }

    fn up(&self) -> bool {
        self.put_away.get() || self.up.borrow().is_some()
    }

    fn touched(&self, cx: &mut App) {
        self.put_away.set(self.up.borrow().is_some());
        self.hide(cx);
    }
}

/// `TextMenu`'s numbers for the system's items.
fn number_of(item: &Item) -> i32 {
    match item {
        Item::Edit(Edit::Cut) => 0,
        Item::Edit(Edit::Copy) => 1,
        Item::Edit(Edit::Paste) => 2,
        Item::Edit(Edit::SelectAll) => 3,
        Item::Own(_) => -1,
    }
}
