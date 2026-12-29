use std::sync::Arc;
use std::time::{Duration, Instant};

use dr_account::AccountService;
use dr_account::fake_server::FakeAuthServer;
use dr_account::shares::SHARES_PATH;
use dr_platform::SecretStore;
use dr_shell::{SettingsFile, Workspace};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, WindowHandle};
use tempfile::TempDir;

use super::*;
use crate::AccountSettingsView;
use crate::tests::shell_info;

const MAIL: &str = "lin@example.test";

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

fn has(vcx: &mut VisualTestContext, id: &str) -> bool {
    draw(vcx);
    vcx.debug_bounds(leak(id)).is_some()
}

fn leak(id: &str) -> &'static str {
    id.to_owned().leak()
}

fn click(vcx: &mut VisualTestContext, id: &str) {
    draw(vcx);
    let at = vcx
        .debug_bounds(leak(id))
        .unwrap_or_else(|| panic!("no {id}"));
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

/// Signed in, with Settings › Account in one window and the page in another.
fn signed_in(
    phone: bool,
    server: &FakeAuthServer,
    data: &TempDir,
    cx: &mut TestAppContext,
) -> (WindowHandle<Workspace>, WindowHandle<AccountSettingsView>) {
    cx.executor().allow_parking();
    let service = Arc::new(
        AccountService::new(
            server.config(),
            data.path(),
            "drifting-next-dev",
            Arc::new(SecretStore::in_memory()),
        )
        .unwrap(),
    );
    service
        .sign_up_email("林昭", MAIL, "correct-horse-battery")
        .unwrap();
    cx.update(|cx| {
        let _ = dr_ui::init(cx);
        dr_shell::init(
            shell_info(),
            Services::default(),
            SettingsFile::in_memory(),
            cx,
        );
        crate::init(Service::with_service(service), cx);
        dr_ui::touch::set_phone(phone, cx);
        dr_ui::theme::set_reduce_motion(Some(true), cx);
    });
    cx.run_until_parked();
    let page = cx.add_window(Workspace::new);
    let settings = cx.add_window(AccountSettingsView::new);
    (page, settings)
}

fn dialog(
    page: WindowHandle<Workspace>,
    vcx: &mut VisualTestContext,
) -> Option<Entity<SharesDialog>> {
    draw(vcx);
    page.read_with(vcx, |ws, _| ws.dialog.clone())
        .unwrap()?
        .downcast()
        .ok()
}

fn links_are_listed_and_stopped(phone: bool, cx: &mut TestAppContext) {
    let server = FakeAuthServer::start();
    server.set_require_signup_verification(false);
    let data = TempDir::new().unwrap();
    server.add_share(MAIL, "synthetic-project", "第一章");
    server.add_share(MAIL, "synthetic-project", "第二章");
    let (page, settings) = signed_in(phone, &server, &data, cx);
    let vcx = &mut VisualTestContext::from_window(*page, cx);
    let account = &mut VisualTestContext::from_window(*settings, cx);
    until(account, |account| has(account, "account-shares"));
    click(account, "account-shares");
    let shown = dialog(page, vcx).expect("the list");
    let shares = shown.read_with(vcx, |d, _| d.shares.clone());
    assert_eq!(shares.len(), 2);
    let (first, second) = (&shares[0], &shares[1]);
    click(vcx, &format!("share-open-{}", first.id));
    let opened = vcx.opened_url().expect("its page");
    assert!(opened.ends_with(&format!("/s/{}", first.token)), "{opened}");

    // Asked first; no is no.
    click(vcx, &format!("share-stop-{}", first.id));
    assert!(has(vcx, "shares-stop-yes"));
    vcx.simulate_keystrokes("escape");
    assert!(!has(vcx, "shares-stop-yes"));
    assert!(server.share_opens(&first.token));

    // Not stopped: it says so, and the link stays in the list.
    let path = format!("{SHARES_PATH}/{}", first.id);
    server.fail_route(&path, Some((500, "INTERNAL_SERVER_ERROR", "fault")));
    click(vcx, &format!("share-stop-{}", first.id));
    click(vcx, "shares-stop-yes");
    until(vcx, |vcx| has(vcx, "shares-error"));
    click(vcx, "shares-stop-cancel");
    assert!(has(vcx, &format!("share-{}", first.id)));
    server.fail_route(&path, None);

    for (share, left) in [(first, 1), (second, 0)] {
        click(vcx, &format!("share-stop-{}", share.id));
        click(vcx, "shares-stop-yes");
        until(vcx, |vcx| !has(vcx, &format!("share-{}", share.id)));
        assert!(!server.share_opens(&share.token));
        assert_eq!(shown.read_with(vcx, |d, _| d.shares.len()), left);
    }
    // Nothing is shared any more: no line, and the way out closes the list.
    assert!(!has(account, "account-shares"));
    vcx.simulate_keystrokes("escape");
    assert!(dialog(page, vcx).is_none());
}

/// SFP-035: the chapters 0.1 shared are listed in Settings › Account and can
/// be stopped, on the service's word only.
#[gpui::test]
fn what_0_1_shared_can_be_stopped(cx: &mut TestAppContext) {
    links_are_listed_and_stopped(false, cx);
}

#[gpui::test]
fn what_0_1_shared_can_be_stopped_on_a_phone(cx: &mut TestAppContext) {
    links_are_listed_and_stopped(true, cx);
}

/// Nothing shared, or a service that does not say: no line about it.
#[gpui::test]
fn without_links_there_is_no_line(cx: &mut TestAppContext) {
    let server = FakeAuthServer::start();
    server.set_require_signup_verification(false);
    let data = TempDir::new().unwrap();
    let (_, settings) = signed_in(false, &server, &data, cx);
    let account = &mut VisualTestContext::from_window(*settings, cx);
    until(account, |account| {
        draw(account);
        server.requests_to("GET", SHARES_PATH) > 0
    });
    assert!(!has(account, "account-shares"));
}
