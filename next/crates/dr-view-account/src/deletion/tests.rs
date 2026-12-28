use std::cell::Cell;
use std::time::{Duration, Instant};

use dr_account::fake_server::FakeAuthServer;
use dr_account::{AccountService, AccountState};
use dr_platform::SecretStore;
use dr_shell::{Services, SettingsFile};
use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowHandle, size};
use tempfile::TempDir;

use super::*;
use crate::AccountSettingsView;
use crate::tests::{fake_sync_control, shell_info};

const MAIL: &str = "lin@example.test";

/// A device signed in to the fake service.
struct Device {
    server: FakeAuthServer,
    data: TempDir,
    secrets: Arc<SecretStore>,
    service: Arc<AccountService>,
}

impl Device {
    fn new() -> Self {
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let data = TempDir::new().unwrap();
        let secrets = Arc::new(SecretStore::in_memory());
        let service = Self::service(&server, &data, &secrets);
        service
            .sign_up_email("林昭", MAIL, "correct-horse-battery")
            .unwrap();
        Self {
            server,
            data,
            secrets,
            service,
        }
    }

    fn service(
        server: &FakeAuthServer,
        data: &TempDir,
        secrets: &Arc<SecretStore>,
    ) -> Arc<AccountService> {
        let scheme = "drifting-next-dev";
        let (config, secrets) = (server.config(), Arc::clone(secrets));
        Arc::new(AccountService::new(config, data.path(), scheme, secrets).unwrap())
    }

    /// Starts the App over it.
    fn start(&self, cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let service = Self::service(&self.server, &self.data, &self.secrets);
        cx.update(|cx| {
            let _ = dr_ui::fonts::register(cx);
            dr_shell::init(
                shell_info(),
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
            crate::init(Service::with_service(service), cx);
        });
        until(cx, "the session is known", |cx| {
            state(cx).status != SessionStatus::Checking
        });
    }

    fn registry(&self) -> LibraryRegistry {
        LibraryRegistry::load_or_init(self.data.path()).unwrap()
    }

    /// The account's library, open now.
    fn library(&self) -> std::path::PathBuf {
        self.service.state().active_library_dir
    }
}

fn state(cx: &App) -> AccountState {
    cx.global::<Service>().state.clone()
}

fn until(cx: &mut TestAppContext, what: &str, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if cx.read(|cx| done(cx)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out until {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn draw(vcx: &mut VisualTestContext) {
    // A phone's page comes in over two frames.
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
    vcx.run_until_parked();
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    draw(vcx);
    let at = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} is drawn"));
    vcx.simulate_click(at.center(), Modifiers::none());
    draw(vcx);
}

type Open = (
    WindowHandle<DeletionDialog>,
    VisualTestContext,
    Rc<Cell<bool>>,
);

fn open(cx: &mut TestAppContext) -> Open {
    let closed = Rc::new(Cell::new(false));
    let close: Close = Rc::new({
        let closed = Rc::clone(&closed);
        move |_, _| closed.set(true)
    });
    let window = cx.add_window(|window, cx| DeletionDialog::new(MAIL.into(), close, window, cx));
    let vcx = VisualTestContext::from_window(*window, cx);
    (window, vcx, closed)
}

/// Runs until the service has answered the dialog.
fn answered(window: WindowHandle<DeletionDialog>, vcx: &mut VisualTestContext) {
    until(vcx, "the service answers", |cx| {
        window.read(cx).unwrap().waiting == Waiting::No
    });
}

/// The author's own keys, in the field the dialog put them in.
fn type_code(vcx: &mut VisualTestContext, code: &str) {
    vcx.simulate_keystrokes("secondary-a backspace");
    vcx.simulate_input(code);
    vcx.run_until_parked();
}

/// What the dialog says went wrong.
fn error(window: WindowHandle<DeletionDialog>, vcx: &mut VisualTestContext) -> Option<String> {
    draw(vcx);
    let error = window.read_with(vcx, |d, _| d.error.clone()).unwrap();
    let drawn = vcx.debug_bounds("account-deletion-error").is_some();
    assert_eq!(drawn, error.is_some());
    error.map(Into::into)
}

/// Like signing out, but only while the service can be asked: not signed out, not
/// offline, not while a new sign-in is asked for.
#[gpui::test]
fn the_row_is_there_only_while_connected(cx: &mut TestAppContext) {
    let device = Device::new();
    device.start(cx);
    for phone in [false, true] {
        cx.update(|cx| touch::set_phone(phone, cx));
        let window = cx.add_window(AccountSettingsView::new);
        let mut vcx = VisualTestContext::from_window(*window, cx);
        for status in [
            SessionStatus::Connected,
            SessionStatus::Checking,
            SessionStatus::Offline,
            SessionStatus::NeedsReauth,
            SessionStatus::SignedOut,
        ] {
            vcx.update(|_, cx| {
                gpui::BorrowAppContext::update_global::<Service, _>(cx, |s, _| {
                    s.state.status = status
                });
            });
            vcx.run_until_parked();
            assert_eq!(
                vcx.debug_bounds("account-delete").is_some(),
                status == SessionStatus::Connected,
                "{status:?}, phone: {phone}"
            );
        }
        vcx.update(|_, cx| {
            gpui::BorrowAppContext::update_global::<Service, _>(cx, |s, _| {
                s.state.status = SessionStatus::Connected
            });
        });
    }
    // ACC-021: the network went after the session was asked about; sync knows.
    let (sync, _) = cx.update(fake_sync_control);
    for phone in [false, true] {
        cx.update(|cx| touch::set_phone(phone, cx));
        let window = cx.add_window(AccountSettingsView::new);
        let mut vcx = VisualTestContext::from_window(*window, cx);
        for offline in [false, true] {
            sync.borrow_mut().offline = offline;
            vcx.update(|window, _| window.refresh());
            vcx.run_until_parked();
            assert_eq!(
                vcx.debug_bounds("account-delete").is_some(),
                !offline,
                "offline: {offline}, phone: {phone}"
            );
        }
    }
}

fn an_account_is_deleted_with_the_mailed_code(phone: bool, cx: &mut TestAppContext) {
    let device = Device::new();
    device.start(cx);
    cx.update(|cx| {
        touch::set_phone(phone, cx);
        let still = dr_shell::settings::registry::REDUCE_MOTION;
        dr_shell::Settings::update(cx, |f| f.set(still, true.into(), None)).unwrap();
    });
    let library = device.library();
    assert_ne!(
        library,
        device.registry().local_library_dir(device.data.path())
    );
    let (window, mut vcx, closed) = open(cx);
    if phone {
        vcx.simulate_resize(size(px(393.0), px(852.0)));
    }
    draw(&mut vcx);
    for line in ["account-deletion-what", "account-deletion-here"] {
        let at = vcx.debug_bounds(line).unwrap();
        assert!(!phone || at.right() <= px(393.0), "{line}: {at:?}");
    }
    assert_eq!(device.server.last_deletion_code_for(MAIL), None);

    click(&mut vcx, "account-deletion-send");
    answered(window, &mut vcx);
    assert_eq!(error(window, &mut vcx), None);
    assert_eq!(
        window.read_with(&vcx, |d, _| d.step()).unwrap(),
        DeletionStep::Code
    );
    assert!(vcx.debug_bounds("account-deletion-sent").is_some());
    let code = device.server.last_deletion_code_for(MAIL).unwrap();

    if phone {
        // The keyboard comes up for it; the button stays over it.
        cx.update(|cx| touch::set_room(47.0, 34.0, 336.0, cx));
        draw(&mut vcx);
        let at = vcx.debug_bounds("account-deletion-confirm").unwrap();
        assert!(at.bottom() <= px(852.0 - 336.0), "{at:?}");
        assert!(at.size.height >= px(44.0), "{at:?}");
    }

    // Not before there are six figures, and not with others than the mailed ones.
    type_code(&mut vcx, &code[..5]);
    click(&mut vcx, "account-deletion-confirm");
    let path = dr_account::deletion::DELETION_PATH;
    assert_eq!(device.server.requests_to("POST", path), 0);
    type_code(&mut vcx, if code == "000000" { "000001" } else { "000000" });
    click(&mut vcx, "account-deletion-confirm");
    answered(window, &mut vcx);
    let wrong = vcx.update(|_, cx| t(cx, d::WRONG_CODE).to_string());
    assert_eq!(error(window, &mut vcx), Some(wrong));
    assert_eq!(vcx.read(|cx| state(cx).status), SessionStatus::Connected);

    type_code(&mut vcx, &code);
    assert_eq!(
        error(window, &mut vcx),
        None,
        "gone once it is written again"
    );
    click(&mut vcx, "account-deletion-confirm");
    answered(window, &mut vcx);
    draw(&mut vcx);
    assert!(vcx.debug_bounds("account-deletion-done").is_some());
    assert!(!closed.get(), "it says that it is done");
    let after = vcx.read(state);
    assert_eq!(after.status, SessionStatus::SignedOut);
    assert_eq!(
        after.active_library_dir, library,
        "the same books stay open"
    );
    assert!(!after.is_account_library);
    assert_eq!(
        device.registry().local_library_dir(device.data.path()),
        library
    );
    // The dialog said it: no notice.
    assert!(vcx.read(|cx| Notifications::items(cx).is_empty()));
    click(&mut vcx, "account-deletion-close");
    assert!(closed.get());
}

#[gpui::test]
fn an_account_is_deleted_with_the_mailed_code_on_a_computer(cx: &mut TestAppContext) {
    an_account_is_deleted_with_the_mailed_code(false, cx);
}

#[gpui::test]
fn an_account_is_deleted_with_the_mailed_code_on_a_phone(cx: &mut TestAppContext) {
    an_account_is_deleted_with_the_mailed_code(true, cx);
}

/// 暂时不能注销: a service without the endpoint, that cannot mail now, or that fails
/// (ACC-021: that said to check the network). Nothing about the account changes.
#[gpui::test]
fn a_service_that_cannot_delete_says_so(cx: &mut TestAppContext) {
    let device = Device::new();
    device.start(cx);
    let (window, mut vcx, _) = open(cx);
    let unavailable = vcx.update(|_, cx| t(cx, d::UNAVAILABLE).to_string());
    let path = dr_account::deletion::DELETION_CODE_PATH;
    let mail = (503, "MAIL_QUOTA_EXHAUSTED", "quota");
    let fault = (500, "INTERNAL_SERVER_ERROR", "fault");
    for failure in [None, Some(mail), Some(fault)] {
        device.server.set_deletion_supported(failure.is_some());
        device.server.fail_route(path, failure);
        click(&mut vcx, "account-deletion-send");
        answered(window, &mut vcx);
        assert_eq!(error(window, &mut vcx).as_ref(), Some(&unavailable));
    }
    let now = vcx.read(state);
    assert_eq!(now.status, SessionStatus::Connected);
    assert!(now.is_account_library);
    assert!(device.registry().closed_accounts.is_empty());
}

/// 2026-12-25: what is not uploaded stays here too, and what is not downloaded is gone.
#[gpui::test]
fn it_says_what_is_not_uploaded_and_what_is_not_downloaded(cx: &mut TestAppContext) {
    let device = Device::new();
    device.start(cx);
    let (sync, _) = cx.update(fake_sync_control);
    let (_, mut vcx, _) = open(cx);
    let mut says = |pending: usize, change: &dyn Fn(&mut SyncUiStatus)| {
        let mut status = SyncUiStatus {
            pending_count: pending,
            last_sync_ok_ms: Some(1),
            ..Default::default()
        };
        change(&mut status);
        *sync.borrow_mut() = status;
        vcx.update(|window, _| window.refresh());
        vcx.run_until_parked();
        ["account-deletion-pending", "account-deletion-incomplete"]
            .map(|line| vcx.debug_bounds(line).is_some())
    };
    assert_eq!(says(0, &|_| {}), [false, false]);
    assert_eq!(says(3, &|_| {}), [true, false]);
    assert_eq!(
        says(0, &|s| s.restore = Some(Default::default())),
        [false, true]
    );
    assert_eq!(says(0, &|s| s.last_sync_ok_ms = None), [false, true]);
    assert_eq!(says(1, &|s| s.paused = true), [true, true]);
    assert_eq!(says(0, &|s| s.set_aside = 1), [false, true]);
}

/// Once the account is being deleted the dialog cannot be left, and it is deleted here
/// too when the window went away before the service answered.
#[gpui::test]
fn a_deletion_under_way_is_seen_through(cx: &mut TestAppContext) {
    let device = Device::new();
    device.start(cx);
    let (window, mut vcx, closed) = open(cx);
    click(&mut vcx, "account-deletion-send");
    answered(window, &mut vcx);
    let code = device.server.last_deletion_code_for(MAIL).unwrap();
    type_code(&mut vcx, &code);
    window
        .update(&mut vcx, |d, window, cx| {
            d.delete(window, cx);
            assert_eq!(d.waiting, Waiting::Deletion);
            d.leave(window, cx);
        })
        .unwrap();
    assert!(!closed.get());
    window
        .update(&mut vcx, |_, window, _| window.remove_window())
        .unwrap();
    until(cx, "the account is gone", |cx| {
        state(cx).status == SessionStatus::SignedOut
    });
}

/// In the workspace's own window: there for a connected account only, and gone with
/// 取消.
#[gpui::test]
fn it_opens_over_the_workspace_for_a_connected_account(cx: &mut TestAppContext) {
    let device = Device::new();
    device.start(cx);
    let window = cx.add_window(dr_shell::Workspace::new);
    let mut vcx = VisualTestContext::from_window(*window, cx);
    let shown = |vcx: &mut VisualTestContext| {
        draw(vcx);
        window.read_with(vcx, |ws, _| ws.dialog.is_some()).unwrap()
    };
    for (status, opens) in [
        (SessionStatus::Offline, false),
        (SessionStatus::NeedsReauth, false),
        (SessionStatus::Connected, true),
    ] {
        vcx.update(|window, cx| {
            gpui::BorrowAppContext::update_global::<Service, _>(cx, |s, _| s.state.status = status);
            open_deletion(window, cx);
        });
        assert_eq!(shown(&mut vcx), opens, "{status:?}");
    }
    click(&mut vcx, "account-deletion-cancel");
    assert!(!shown(&mut vcx));

    // Escape is the dialog's, before the field has the keys and after it is gone.
    vcx.update(open_deletion);
    assert!(shown(&mut vcx));
    vcx.simulate_keystrokes("escape");
    assert!(!shown(&mut vcx));
    vcx.update(open_deletion);
    click(&mut vcx, "account-deletion-send");
    until(&mut vcx, "a code is mailed", |_| {
        device.server.last_deletion_code_for(MAIL).is_some()
    });
    draw(&mut vcx);
    type_code(
        &mut vcx,
        &device.server.last_deletion_code_for(MAIL).unwrap(),
    );
    vcx.simulate_keystrokes("enter");
    until(&mut vcx, "the account is gone", |cx| {
        state(cx).status == SessionStatus::SignedOut
    });
    assert!(shown(&mut vcx));
    vcx.simulate_keystrokes("escape");
    assert!(!shown(&mut vcx));
}

/// Signed out by another window, or the session refused: there is nothing to delete with.
#[gpui::test]
fn it_closes_when_the_account_goes_another_way(cx: &mut TestAppContext) {
    let device = Device::new();
    device.start(cx);
    let (_, mut vcx, closed) = open(cx);
    vcx.run_until_parked();
    assert!(!closed.get());
    vcx.update(|_, cx| crate::sign_out_immediate(cx));
    until(&mut vcx, "it is closed", |_| closed.get());
}

/// The account is deleted on another device while this one is open: the books stay open
/// as the local library's, and the notification center says so until it was read.
#[gpui::test]
fn an_account_deleted_elsewhere_is_told_of_until_it_was_read(cx: &mut TestAppContext) {
    let device = Device::new();
    device.start(cx);
    let library = device.library();
    device.server.delete_account(MAIL);
    cx.update(session_refused);
    until(cx, "the account is gone", |cx| {
        state(cx).status == SessionStatus::SignedOut
    });
    let told = |cx: &TestAppContext| {
        cx.read(|cx| {
            let done = t(cx, d::DONE);
            let items = Notifications::items(cx).iter();
            items.filter(|n| n.text == done).count()
        })
    };
    assert_eq!(cx.read(state).active_library_dir, library);
    assert_eq!(told(cx), 1);
    assert!(device.registry().tell_closed);

    // Not read: the next start says it again, once.
    cx.update(|cx| {
        cx.remove_global::<Told>();
        cx.remove_global::<Notifications>();
    });
    device.start(cx);
    cx.update(|cx| apply_account_state(state(cx), cx));
    assert_eq!(told(cx), 1);
    assert!(device.registry().tell_closed);

    cx.update(Notifications::mark_read);
    cx.run_until_parked();
    assert!(!device.registry().tell_closed);
    cx.update(Notifications::clear);
    cx.update(|cx| apply_account_state(state(cx), cx));
    assert_eq!(told(cx), 0);
}

/// A session that only ran out is not a deleted account.
#[gpui::test]
fn a_session_that_ran_out_still_asks_for_a_new_sign_in(cx: &mut TestAppContext) {
    let device = Device::new();
    device.start(cx);
    device
        .server
        .expire_token(&device.service.current_token().unwrap());
    cx.update(session_refused);
    let path = dr_account::deletion::DELETION_STATUS_PATH;
    until(cx, "the service was asked", |_| {
        device.server.requests_to("POST", path) > 0
    });
    cx.run_until_parked();
    let now = cx.read(state);
    assert_eq!(now.status, SessionStatus::NeedsReauth);
    assert!(now.is_account_library);
    assert!(!device.registry().tell_closed);
}
