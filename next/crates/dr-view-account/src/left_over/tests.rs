use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dr_account::AccountService;
use dr_account::fake_server::FakeAuthServer;
use dr_platform::SecretStore;
use dr_shell::{Services, SettingsFile};
use futures::FutureExt as _;
use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowHandle};
use tempfile::TempDir;

use super::*;
use crate::tests::shell_info;

const KEY: &str = "model-key";

/// A device with a fake service, its model key (`KEY`) and its folder.
struct Device {
    server: FakeAuthServer,
    data: TempDir,
    service: Arc<AccountService>,
    folder: Rc<Cell<bool>>,
    /// Taking the key away fails.
    stuck: Rc<Cell<bool>>,
    /// The App was started before: what it registered is still there.
    started: Cell<bool>,
}

fn device(cx: &mut TestAppContext, settings: SettingsFile) -> Device {
    cx.executor().allow_parking();
    let server = FakeAuthServer::start();
    server.set_require_signup_verification(false);
    let data = TempDir::new().unwrap();
    let device = Device {
        service: service(&server, &data),
        server,
        data,
        folder: Rc::default(),
        stuck: Rc::default(),
        started: Cell::new(false),
    };
    device.start(settings, cx);
    device
}

fn service(server: &FakeAuthServer, data: &TempDir) -> Arc<AccountService> {
    let secrets = Arc::new(SecretStore::in_memory());
    Arc::new(
        AccountService::new(server.config(), data.path(), "drifting-next-dev", secrets).unwrap(),
    )
}

impl Device {
    /// Starts the App over it, as `dr_app::views` does: the Agent's things
    /// are registered before the account module, the folder's after it.
    fn start(&self, settings: SettingsFile, cx: &mut TestAppContext) {
        cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(shell_info(), Services::default(), settings, cx);
            if self.started.replace(true) {
                return crate::init(Service::with_service(self.service.clone()), cx);
            }
            let stuck = self.stuck.clone();
            left_over::register(
                cx,
                keys::left_over::KEYS,
                |cx| {
                    let there = Settings::device_memory(cx, KEY).is_some();
                    async move { there }.boxed_local()
                },
                move |cx| {
                    let gone = !stuck.get();
                    if gone {
                        Settings::set_device_memory(cx, KEY, None);
                    }
                    async move { gone }.boxed_local()
                },
            );
            crate::init(Service::with_service(self.service.clone()), cx);
            let (there, gone) = (self.folder.clone(), self.folder.clone());
            left_over::register(
                cx,
                keys::left_over::FOLDER,
                move |_| {
                    let there = there.get();
                    async move { there }.boxed_local()
                },
                move |_| {
                    gone.set(false);
                    async { true }.boxed_local()
                },
            );
        });
        cx.run_until_parked();
    }

    fn sign_in(&self, name: &str, cx: &mut TestAppContext) {
        let (mail, password) = (format!("{name}@example.test"), "correct-horse-battery");
        let state = match self.service.sign_in_email(&mail, password) {
            Ok(state) => state,
            Err(_) => match self.service.sign_up_email(name, &mail, password).unwrap() {
                dr_account::SignUpOutcome::SignedIn(state) => state,
                other => panic!("{other:?}"),
            },
        };
        cx.update(|cx| {
            crate::apply_account_state(state, cx);
            assert!(
                left_over::held(cx) || !owner_is_another(cx),
                "held before anything of the account's is open"
            );
        });
        cx.run_until_parked();
    }

    fn sign_out(&self, cx: &mut TestAppContext) {
        let state = self.service.sign_out().unwrap();
        cx.update(|cx| crate::apply_account_state(state, cx));
        cx.run_until_parked();
    }
}

fn owner_is_another(cx: &App) -> bool {
    let owner = Settings::device_memory(cx, OWNER_KEY);
    let now = cx
        .global::<Service>()
        .state
        .user
        .as_ref()
        .map(|u| u.id.clone());
    owner.is_some_and(|owner| owner.as_str() != now.as_deref())
}

fn put_key(cx: &mut TestAppContext) {
    cx.update(|cx| Settings::set_device_memory(cx, KEY, Some(true.into())));
}

fn has_key(cx: &mut TestAppContext) -> bool {
    cx.read(|cx| Settings::device_memory(cx, KEY).is_some())
}

fn held(cx: &mut TestAppContext) -> bool {
    cx.read(left_over::held)
}

fn draw(vcx: &mut VisualTestContext) {
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
    vcx.run_until_parked();
}

/// The question, once it is over the window.
fn question(
    window: WindowHandle<Workspace>,
    vcx: &mut VisualTestContext,
) -> Option<Vec<SharedString>> {
    draw(vcx);
    let dialog = window.read_with(vcx, |ws, _| ws.dialog.clone()).unwrap()?;
    let dialog = dialog.downcast::<LeftOverDialog>().ok()?;
    Some(dialog.read_with(vcx, |d, _| d.things.clone()))
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    draw(vcx);
    let at = vcx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
    vcx.simulate_click(at.center(), Modifiers::none());
    draw(vcx);
}

fn until(vcx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(vcx) {
        assert!(Instant::now() < deadline, "it did not settle");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The first account on this device, and the same one again, are asked
/// nothing: a key put in before signing in is the author's own.
#[gpui::test]
fn the_same_account_is_asked_nothing(cx: &mut TestAppContext) {
    let device = device(cx, SettingsFile::in_memory());
    put_key(cx);
    device.sign_in("jia", cx);
    assert!(!held(cx));
    device.sign_out(cx);
    device.sign_in("jia", cx);
    assert!(!held(cx));
    let window = cx.add_window(Workspace::new);
    let mut vcx = VisualTestContext::from_window(*window, cx);
    assert_eq!(question(window, &mut vcx), None);
    assert!(has_key(cx));
}

/// Another account with nothing of the first one's left is asked nothing.
#[gpui::test]
fn another_account_on_a_clean_device_is_asked_nothing(cx: &mut TestAppContext) {
    let device = device(cx, SettingsFile::in_memory());
    device.sign_in("jia", cx);
    device.sign_out(cx);
    device.sign_in("yi", cx);
    assert!(!held(cx));
    put_key(cx);
    device.sign_out(cx);
    device.sign_in("yi", cx);
    assert!(!held(cx), "the key is its own");
}

/// ACC-012: another account is asked, what is there named; nothing is used
/// until the answer, signing out or restarting is none, and 「继续使用」
/// makes them this account's.
#[gpui::test]
fn another_account_is_asked_until_it_answers(cx: &mut TestAppContext) {
    let device = device(cx, SettingsFile::in_memory());
    put_key(cx);
    device.sign_in("jia", cx);
    device.sign_out(cx);
    device.sign_in("yi", cx);
    assert!(held(cx));
    // Signed out, the device's own library uses them as before.
    device.sign_out(cx);
    assert!(!held(cx));
    device.sign_in("yi", cx);
    assert!(held(cx));

    // The App closed without an answer: asked at the next start.
    let mut kept = SettingsFile::in_memory();
    for key in [OWNER_KEY, KEY] {
        kept.set_device_memory(key, cx.read(|cx| Settings::device_memory(cx, key)));
    }
    cx.update(|cx| {
        cx.remove_global::<Asking>();
        left_over::hold(false, cx);
    });
    device.start(kept, cx);
    assert!(held(cx));
    let window = cx.add_window(Workspace::new);
    let mut vcx = VisualTestContext::from_window(*window, cx);
    until(&mut vcx, |vcx| question(window, vcx).is_some());
    let keys = vcx.update(|_, cx| t(cx, keys::left_over::KEYS));
    assert_eq!(question(window, &mut vcx), Some(vec![keys]));
    vcx.simulate_keystrokes("escape");
    assert!(question(window, &mut vcx).is_some(), "Esc is no answer");
    click(&mut vcx, "left-over-keep");
    assert_eq!(question(window, &mut vcx), None);
    assert!(!held(cx));
    assert!(has_key(cx));

    device.sign_out(cx);
    device.sign_in("yi", cx);
    assert!(!held(cx), "asked once");
    device.sign_out(cx);
    device.sign_in("jia", cx);
    assert!(held(cx), "and the first account again, of the second's");
}

/// The question waits for the dialog that is over the window, and
/// 「全部移除」 that did not go through leaves it there with what is left.
#[gpui::test]
fn everything_is_removed_or_it_says_so(cx: &mut TestAppContext) {
    let device = device(cx, SettingsFile::in_memory());
    let window = cx.add_window(Workspace::new);
    let mut vcx = VisualTestContext::from_window(*window, cx);
    put_key(cx);
    device.folder.set(true);
    device.sign_in("jia", cx);
    device.sign_out(cx);
    vcx.update(crate::open_auth_dialog);
    draw(&mut vcx);
    device.sign_in("yi", cx);
    draw(&mut vcx);
    let signing_in = |vcx: &mut VisualTestContext| {
        window
            .read_with(vcx, |ws, _| ws.dialog.clone())
            .unwrap()
            .and_then(|d| d.downcast::<crate::AuthDialog>().ok())
    };
    if let Some(dialog) = signing_in(&mut vcx) {
        assert!(held(cx));
        vcx.update(|_, cx| dr_shell::dialogs::hide(cx, dialog.entity_id()));
    }
    until(&mut vcx, |vcx| question(window, vcx).is_some());
    assert_eq!(question(window, &mut vcx).unwrap().len(), 2);

    device.stuck.set(true);
    click(&mut vcx, "left-over-remove");
    until(&mut vcx, |vcx| {
        question(window, vcx).is_some_and(|things| things.len() == 1)
    });
    assert!(held(cx));
    assert!(!device.folder.get());

    device.stuck.set(false);
    click(&mut vcx, "left-over-remove");
    until(&mut vcx, |vcx| question(window, vcx).is_none());
    assert!(!held(cx));
    assert!(!has_key(cx));
    assert!(device.server.request_count() > 0 && device.data.path().is_dir());
}
