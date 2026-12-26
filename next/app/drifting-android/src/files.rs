//! Files on the phone: `dr_ui::files` over Android's document picker and
//! share sheet (`MainActivity`, `Documents`, `HandedOut`, `SaveActivity`).
//!
//! The system's screens are other apps' activities laid over this one. What
//! the author picks is copied on the Java side, which is the only one that
//! can read it; a file handed out is moved to where other apps may read it
//! and stays until the next start, because none of them says when it is done.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, PoisonError};

use android_activity::AndroidApp;
use dr_i18n::keys;
use dr_ui::files::{Ask, PICTURES_AND_PDFS, Sheets};
use futures::channel::oneshot;
use gpui::{AnyWindowHandle, App, AsyncApp, px};
use jni::objects::{JClass, JObject, JObjectArray, JString, JValue};
use jni::{Env, EnvUnowned, NativeMethod, jni_sig, jni_str};

use crate::activity::{register, with_activity};

/// What became of a file handed out, as `MainActivity` has it.
const TAKEN: i32 = 1;
const FAILED: i32 = 2;

/// What the author picked, and the names of what could not be read.
type Picked = (Vec<PathBuf>, Vec<String>);

enum Waiting {
    Picked(oneshot::Sender<Picked>),
    HandedOut(oneshot::Sender<i32>),
}

/// Whoever waits for one of the system's screens, by the number it was asked
/// for with.
static WAITING: Mutex<BTreeMap<i32, Waiting>> = Mutex::new(BTreeMap::new());

fn wait_for(waiting: Waiting) -> i32 {
    // Any that Android takes for a request will do.
    static NEXT: AtomicI32 = AtomicI32::new(1);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    WAITING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(number, waiting);
    number
}

fn answered(number: i32) -> Option<Waiting> {
    WAITING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&number)
}

/// Every view's file panels are Android's own screens from now on.
pub fn init(app: AndroidApp, cx: &mut App) {
    // SAFETY: `MainActivity` declares both, static, with these parameters.
    let registered = unsafe {
        register(
            &app,
            &[
                NativeMethod::from_raw_parts(
                    jni_str!("nativePicked"),
                    jni_str!("(I[Ljava/lang/String;[Ljava/lang/String;)V"),
                    native_picked as *const () as *mut c_void,
                ),
                NativeMethod::from_raw_parts(
                    jni_str!("nativeHandedOut"),
                    jni_str!("(II)V"),
                    native_handed_out as *const () as *mut c_void,
                ),
            ],
        )
    };
    if let Err(e) = registered {
        log::error!("no file can be chosen or handed out: {e}");
        return;
    }
    let cache = std::env::temp_dir();
    // The Java side has the same name (`HandedOut`).
    let out = cache.join("handed-out");
    std::fs::remove_dir_all(&out).ok();
    let sheets = AndroidSheets { app, out };
    dr_ui::files::set_sheets(Rc::new(sheets), cache.join("drifting-files"), cx);
}

struct AndroidSheets {
    app: AndroidApp,
    /// Where a file lies that other apps may read.
    out: PathBuf,
}

impl Sheets for AndroidSheets {
    fn choose(&self, ask: Ask, into: PathBuf, cx: &mut App) -> oneshot::Receiver<Vec<PathBuf>> {
        let (tx, rx) = oneshot::channel();
        let app = self.app.clone();
        cx.spawn(async move |cx| {
            let picked = over_the_keyboard(cx, |_| {
                let (tx, rx) = oneshot::channel();
                let number = wait_for(Waiting::Picked(tx));
                let shown = with_activity(&app, |env, activity| {
                    pick(env, activity, number, ask, &into)
                });
                if let Err(e) = shown {
                    log::warn!("the document picker could not be shown: {e}");
                    answered(number);
                }
                rx
            })
            .await;
            let (copies, left_out) = picked.unwrap_or_default();
            if !left_out.is_empty() {
                cx.update(|cx| tell_of(&left_out, cx));
            }
            tx.send(copies).ok();
        })
        .detach();
        rx
    }

    fn share(&self, file: PathBuf, cx: &mut App) -> oneshot::Receiver<bool> {
        self.hand_out(file, true, cx)
    }

    fn open(&self, file: PathBuf, cx: &mut App) -> oneshot::Receiver<bool> {
        self.hand_out(file, false, cx)
    }
}

impl AndroidSheets {
    fn hand_out(&self, file: PathBuf, to_send: bool, cx: &mut App) -> oneshot::Receiver<bool> {
        let (tx, rx) = oneshot::channel();
        let (app, out) = (self.app.clone(), self.out.clone());
        cx.spawn(async move |cx| {
            let how = match lay_out(&file, &out) {
                Ok(file) => over_the_keyboard(cx, |cx| {
                    let save = to_send
                        .then(|| cx.update(|cx| dr_shell::strings::t(cx, keys::file_sheet::SAVE)));
                    let (tx, rx) = oneshot::channel();
                    let number = wait_for(Waiting::HandedOut(tx));
                    let shown = with_activity(&app, |env, activity| {
                        hand_out(env, activity, number, &file, save.as_deref())
                    });
                    if let Err(e) = shown {
                        log::warn!("the share sheet could not be shown: {e}");
                        answered(number);
                    }
                    rx
                })
                .await
                .unwrap_or(FAILED),
                Err(e) => {
                    log::warn!("a file could not be made ready for other apps: {e}");
                    FAILED
                }
            };
            if how == FAILED {
                cx.update(|cx| {
                    let text = dr_shell::strings::t(
                        cx,
                        keys::project_picker::book_transfer::EXPORT_FAILED_TITLE,
                    );
                    dr_shell::workspace::with_workspace(cx, move |ws, _, cx| {
                        ws.toast_error(text, cx)
                    });
                });
            }
            tx.send(how == TAKEN).ok();
        })
        .detach();
        rx
    }
}

/// Moves `file` to a folder of its own in `out`, under its own name.
fn lay_out(file: &Path, out: &Path) -> std::io::Result<PathBuf> {
    let name = file
        .file_name()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let folder = out.join(n.to_string());
    std::fs::create_dir_all(&folder)?;
    let to = folder.join(name);
    std::fs::rename(file, &to)?;
    Ok(to)
}

pub fn strings<'local>(
    env: &mut Env<'local>,
    strings: &[&str],
) -> jni::errors::Result<JObjectArray<'local, JString<'local>>> {
    let array = JObjectArray::<JString>::new(env, strings.len(), JString::null())?;
    for (i, text) in strings.iter().enumerate() {
        let text = env.new_string(text)?;
        array.set_element(env, i, &text)?;
    }
    Ok(array)
}

fn pick(
    env: &mut Env<'_>,
    activity: &JObject<'_>,
    number: i32,
    ask: Ask,
    into: &Path,
) -> jni::errors::Result<()> {
    // Only what every app that keeps files calls by the same name is asked
    // for by kind: one that calls a chapter's `.md` a stream of bytes would
    // show it greyed out. The view says so when it cannot read what it gets.
    let pictures = !ask.reads.is_empty()
        && ask.reads.iter().all(|e| {
            PICTURES_AND_PDFS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(e))
        });
    let kinds: &[&str] = match (pictures, ask.reads.contains(&"pdf")) {
        (true, true) => &["image/*", "application/pdf"],
        (true, false) => &["image/*"],
        (false, _) => &[],
    };
    // Android has one screen for files and another for folders. A view that
    // takes either (a Skill) is asked for as a file: its `.zip`.
    let folder = ask.folders && !ask.files;
    let kinds = strings(env, kinds)?;
    let only = strings(env, if folder { ask.reads } else { &[] })?;
    let into = env.new_string(into.to_string_lossy())?;
    env.call_method(
        activity,
        jni_str!("pick"),
        jni_sig!("(IZZ[Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)V"),
        &[
            JValue::Int(number),
            JValue::Bool(folder),
            JValue::Bool(ask.multiple),
            JValue::Object(&kinds),
            JValue::Object(&only),
            JValue::Object(&into),
        ],
    )
    .map(drop)
}

fn hand_out(
    env: &mut Env<'_>,
    activity: &JObject<'_>,
    number: i32,
    file: &Path,
    save: Option<&str>,
) -> jni::errors::Result<()> {
    let file = env.new_string(file.to_string_lossy())?;
    let save: JObject<'_> = match save {
        Some(save) => env.new_string(save)?.into(),
        None => JObject::null(),
    };
    env.call_method(
        activity,
        jni_str!("handOut"),
        jni_sig!("(ILjava/lang/String;Ljava/lang/String;)V"),
        &[
            JValue::Int(number),
            JValue::Object(&file),
            JValue::Object(&save),
        ],
    )
    .map(drop)
}

extern "system" fn native_picked<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    number: i32,
    copies: JObjectArray<'local, JString<'local>>,
    left_out: JObjectArray<'local, JString<'local>>,
) {
    let Some(Waiting::Picked(tx)) = answered(number) else {
        return;
    };
    env.with_env(|env| -> jni::errors::Result<()> {
        let mut read = |array: &JObjectArray<'local, JString<'local>>| {
            let mut texts = Vec::new();
            for i in 0..array.len(env)? {
                let text = array.get_element(env, i)?;
                texts.push(String::from(text.mutf8_chars(env)?));
            }
            jni::errors::Result::Ok(texts)
        };
        let copies = read(&copies)?.into_iter().map(PathBuf::from).collect();
        tx.send((copies, read(&left_out)?)).ok();
        Ok(())
    })
    .resolve::<jni::errors::LogErrorAndDefault>()
}

extern "system" fn native_handed_out<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    number: i32,
    how: i32,
) {
    if let Some(Waiting::HandedOut(tx)) = answered(number) {
        tx.send(how).ok();
    }
}

fn tell_of(left_out: &[String], cx: &mut App) {
    let text = dr_shell::strings::tf(
        cx,
        keys::memo_material::error::PICK_FAILED,
        &[("error", &left_out.join("、"))],
    );
    dr_shell::workspace::with_workspace(cx, move |ws, _, cx| ws.toast_error(text, cx));
}

/// Shows one of the system's screens and waits for its answer; `None` when it
/// went without one. Whoever was writing gets the keyboard back afterwards:
/// Android puts it away for the other app and leaves it there.
async fn over_the_keyboard<T>(
    cx: &mut AsyncApp,
    show: impl FnOnce(&mut AsyncApp) -> oneshot::Receiver<T>,
) -> Option<T> {
    let writing = cx.update(|cx| {
        let window = cx.windows().into_iter().next()?;
        let up = window
            .update(cx, |_, window, _| {
                let up = window.insets().ime.bottom > px(0.0);
                if up {
                    window.dismiss_virtual_keyboard();
                }
                up
            })
            .unwrap_or(false);
        up.then_some::<AnyWindowHandle>(window)
    });
    let answer = show(cx).await.ok();
    if let Some(window) = writing {
        window
            .update(cx, |_, window, _| window.request_virtual_keyboard())
            .ok();
    }
    answer
}
