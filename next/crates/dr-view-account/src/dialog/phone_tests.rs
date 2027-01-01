//! The sign-in on a phone: its pages, the way back from each, what stays
//! typed, and that nothing is wider than the window nor under the keyboard.

use std::cell::Cell;
use std::rc::Rc;

use dr_account::fake_server::FakeAuthServer;
use dr_ui::input::Takes;
use dr_ui::touch;
use gpui::{
    Bounds, EntityInputHandler as _, Modifiers, Pixels, TestAppContext, VisualTestContext,
    WindowHandle, size,
};
use tempfile::TempDir;

use super::phone::PhonePage;
use super::tests::{service, settle, start};
use super::*;

const W: f32 = 393.0;
const H: f32 = 852.0;
/// A keyboard's room, with the row over it.
const KEYBOARD: f32 = 336.0;

/// What a page may show, by its selector.
const SHOWN: [&str; 19] = [
    "auth-email",
    "auth-password",
    "auth-confirm-password",
    "auth-pen-name",
    "auth-code",
    "auth-submit",
    "auth-resend",
    "auth-use-otp",
    "auth-forgot",
    "auth-to-signup",
    "auth-to-signin",
    "auth-google",
    "auth-apple",
    "auth-error",
    "auth-signup-terms",
    "auth-signup-privacy",
    "auth-waiting",
    "auth-browser-cancel",
    "auth-pages",
];

fn open(cx: &mut TestAppContext) -> (WindowHandle<AuthDialog>, VisualTestContext, Rc<Cell<bool>>) {
    cx.update(|cx| {
        touch::set_phone(true, cx);
        touch::set_room(47.0, 34.0, 34.0, cx);
        dr_shell::Settings::update(cx, |f| {
            f.set(
                dr_shell::settings::registry::REDUCE_MOTION,
                true.into(),
                None,
            )
        })
        .unwrap();
    });
    let closed = Rc::new(Cell::new(false));
    let close: Close = Rc::new({
        let closed = Rc::clone(&closed);
        move |_, _| closed.set(true)
    });
    let window = cx.add_window(|window, cx| AuthDialog::new(close, window, cx));
    let mut vcx = VisualTestContext::from_window(*window, cx);
    vcx.simulate_resize(size(px(W), px(H)));
    draw(&mut vcx);
    (window, vcx, closed)
}

fn draw(cx: &mut VisualTestContext) {
    // A page that leaves runs its way back after the next frame.
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
    cx.run_until_parked();
}

fn at(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not shown"))
}

fn press(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = at(cx, selector);
    cx.simulate_click(bounds.center(), Modifiers::none());
    draw(cx);
}

fn pages(window: WindowHandle<AuthDialog>, cx: &mut VisualTestContext) -> Vec<PhonePage> {
    window
        .update(cx, |d, _, _| d.phone_pages())
        .expect("dialog")
}

fn write(
    window: WindowHandle<AuthDialog>,
    cx: &mut VisualTestContext,
    field: fn(&AuthDialog) -> &Entity<TextField>,
    text: &str,
) {
    window
        .update(cx, |d, _, cx| {
            field(d).clone().update(cx, |f, cx| f.set_text(text, cx))
        })
        .expect("dialog");
    draw(cx);
}

fn read(
    window: WindowHandle<AuthDialog>,
    cx: &mut VisualTestContext,
    field: fn(&AuthDialog) -> &Entity<TextField>,
) -> String {
    window
        .update(cx, |d, _, cx| field(d).read(cx).text().to_string())
        .expect("dialog")
}

/// Nothing leaves the window's width, and the button stands clear of the
/// room at the foot.
fn fits(cx: &mut VisualTestContext, step: &str) {
    for selector in SHOWN {
        if let Some(b) = cx.debug_bounds(selector) {
            assert!(
                b.left() >= px(0.0) && b.right() <= px(W),
                "{step}: {selector} is at {b:?}"
            );
        }
    }
    let edge = cx.update(|_, cx| touch::edge(cx));
    let button = at(cx, "auth-submit");
    assert!(
        button.bottom() <= px(H - edge),
        "{step}: the button is at {button:?}, the foot takes {edge}"
    );
    assert!(button.size.height >= px(44.0), "{step}: {button:?}");
}

/// Each way on opens its page over the sign-in, and the way back returns one
/// page with what was typed; off the first the sign-in is over.
#[gpui::test]
fn every_step_is_a_page_and_the_way_back_is_one_step(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = FakeAuthServer::start();
    let tmp = TempDir::new().expect("tempdir");
    start(service(&server, &tmp), cx);
    let (window, mut vcx, closed) = open(cx);
    let cx = &mut vcx;

    assert_eq!(pages(window, cx), [PhonePage::SignIn]);
    fits(cx, "sign in");
    write(window, cx, |d| &d.email, "lin@example.test");

    // Registration, and back.
    press(cx, "auth-to-signup");
    assert_eq!(pages(window, cx), [PhonePage::SignIn, PhonePage::SignUp]);
    fits(cx, "sign up");
    write(window, cx, |d| &d.pen_name, "林昭");
    press(cx, "auth-page-signup-back");
    assert_eq!(pages(window, cx), [PhonePage::SignIn]);
    assert_eq!(read(window, cx, |d| &d.email), "lin@example.test");

    // A code by mail: the address's page, then the code's.
    press(cx, "auth-use-otp");
    assert_eq!(pages(window, cx), [PhonePage::SignIn, PhonePage::OtpMail]);
    fits(cx, "otp mail");
    press(cx, "auth-submit");
    settle(window, cx);
    draw(cx);
    assert_eq!(
        pages(window, cx),
        [PhonePage::SignIn, PhonePage::OtpMail, PhonePage::OtpCode]
    );
    fits(cx, "otp code");
    write(window, cx, |d| &d.otp, "12");
    press(cx, "auth-page-otp-code-back");
    assert_eq!(pages(window, cx), [PhonePage::SignIn, PhonePage::OtpMail]);
    assert_eq!(read(window, cx, |d| &d.email), "lin@example.test");
    assert_eq!(
        read(window, cx, |d| &d.otp),
        "",
        "a code goes with its page"
    );
    press(cx, "auth-page-otp-back");
    assert_eq!(pages(window, cx), [PhonePage::SignIn]);

    // A forgotten password.
    press(cx, "auth-forgot");
    fits(cx, "forgot mail");
    press(cx, "auth-submit");
    settle(window, cx);
    draw(cx);
    assert_eq!(
        pages(window, cx),
        [
            PhonePage::SignIn,
            PhonePage::ForgotMail,
            PhonePage::ForgotCode
        ]
    );
    fits(cx, "forgot code");
    press(cx, "auth-page-forgot-code-back");
    press(cx, "auth-page-forgot-back");
    assert_eq!(pages(window, cx), [PhonePage::SignIn]);

    // Waiting for the browser.
    window
        .update(cx, |d, _, cx| {
            d.waiting_oauth = Some(OAuthProvider::Apple);
            cx.notify();
        })
        .expect("dialog");
    draw(cx);
    assert!(cx.debug_bounds("auth-waiting").is_some());
    press(cx, "auth-browser-cancel");
    assert_eq!(pages(window, cx), [PhonePage::SignIn]);

    assert!(!closed.get());
    press(cx, "auth-page-signin-back");
    assert!(closed.get());
}

/// With the keyboard up every page keeps its button and its ways on over it,
/// at a small phone's height too.
#[gpui::test]
fn the_button_stands_over_the_keyboard(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = FakeAuthServer::start();
    let tmp = TempDir::new().expect("tempdir");
    start(service(&server, &tmp), cx);
    let (window, mut vcx, _) = open(cx);
    let cx = &mut vcx;
    cx.update(|_, cx| touch::set_room(47.0, 34.0, KEYBOARD, cx));
    for (height, step, mode, sent) in [
        (H, "sign in", AuthMode::SignIn, false),
        (H, "sign up", AuthMode::SignUp, false),
        (H, "verify", AuthMode::VerifyEmail, false),
        (H, "otp mail", AuthMode::EmailOtp, false),
        (H, "otp code", AuthMode::EmailOtp, true),
        (H, "forgot mail", AuthMode::ForgotPassword, false),
        (H, "forgot code", AuthMode::ForgotPassword, true),
        (667.0, "sign up, small", AuthMode::SignUp, false),
        (667.0, "forgot code, small", AuthMode::ForgotPassword, true),
    ] {
        cx.simulate_resize(size(px(W), px(height)));
        window
            .update(cx, |d, _, cx| {
                d.set_mode(mode, cx);
                d.otp_sent = sent;
                d.error = Some("邮箱或密码不对。".into());
                cx.notify();
            })
            .expect("dialog");
        draw(cx);
        let button = at(cx, "auth-submit");
        assert!(
            button.bottom() <= px(height - KEYBOARD),
            "{step}: {button:?} is under the keyboard"
        );
        let error = at(cx, "auth-error");
        assert!(error.bottom() <= button.top(), "{step}: {error:?}");
        assert!(error.right() <= px(W), "{step}: {error:?}");
    }
}

/// What a field tells the system it takes while it has the keyboard.
fn takes(
    window: WindowHandle<AuthDialog>,
    cx: &mut VisualTestContext,
    field: fn(&AuthDialog) -> &Entity<TextField>,
) -> Takes {
    window
        .update(cx, |d, window, cx| {
            let field = field(d).clone();
            let focus = field.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            field.update(cx, |f, cx| {
                Takes::of(&f.text_input_configuration(window, cx))
            })
        })
        .expect("dialog")
}

/// An address brings the keyboard with `@`, a code the one with figures, and
/// every other field the plain one.
#[gpui::test]
fn an_address_and_a_code_ask_for_their_own_keyboards(cx: &mut TestAppContext) {
    let server = FakeAuthServer::start();
    let tmp = TempDir::new().expect("tempdir");
    start(service(&server, &tmp), cx);
    let (window, mut vcx, _) = open(cx);
    let cx = &mut vcx;
    assert_eq!(takes(window, cx, |d| &d.email), Takes::Email);
    assert_eq!(takes(window, cx, |d| &d.otp), Takes::Code);
    for words in [
        (|d| &d.pen_name) as fn(&AuthDialog) -> &Entity<TextField>,
        |d| &d.password,
        |d| &d.confirm_password,
    ] {
        assert_eq!(takes(window, cx, words), Takes::Words);
    }
}

/// The keyboard up, another page comes to the front: what is typed goes into
/// that page, never into a field of the one underneath.
#[gpui::test]
fn the_caret_comes_along_to_the_page_in_front(cx: &mut TestAppContext) {
    let server = FakeAuthServer::start();
    let tmp = TempDir::new().expect("tempdir");
    start(service(&server, &tmp), cx);
    let (window, mut vcx, _) = open(cx);
    let cx = &mut vcx;
    takes(window, cx, |d| &d.password);
    draw(cx);
    press(cx, "auth-use-otp");
    assert_eq!(pages(window, cx), [PhonePage::SignIn, PhonePage::OtpMail]);
    cx.simulate_input("zhao@example.test");
    draw(cx);
    assert_eq!(read(window, cx, |d| &d.password), "");
    assert_eq!(read(window, cx, |d| &d.email), "zhao@example.test");

    // Nobody was writing: no keyboard comes up by itself.
    press(cx, "auth-page-otp-back");
    cx.update(|window, cx| window.blur(cx));
    draw(cx);
    press(cx, "auth-to-signup");
    cx.simulate_input("x");
    draw(cx);
    assert_eq!(read(window, cx, |d| &d.pen_name), "");
}

/// The code's boxes take figures only, six of them, and the return key sends
/// them; the account is signed in with what came by mail.
#[gpui::test]
fn a_code_is_six_figures(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = FakeAuthServer::start();
    let tmp = TempDir::new().expect("tempdir");
    start(service(&server, &tmp), cx);
    let (window, mut vcx, _) = open(cx);
    let cx = &mut vcx;
    press(cx, "auth-to-signup");
    write(window, cx, |d| &d.pen_name, "林昭");
    write(window, cx, |d| &d.email, "zhao@example.test");
    write(window, cx, |d| &d.password, "correct-horse-battery");
    press(cx, "auth-submit");
    settle(window, cx);
    draw(cx);
    assert_eq!(
        pages(window, cx),
        [PhonePage::SignIn, PhonePage::SignUp, PhonePage::Verify]
    );
    fits(cx, "verify");

    // The page took the keys as it came: pasted with its spaces, more than
    // six, a letter.
    let code = server.last_otp_for("zhao@example.test").expect("a code");
    let (a, b) = code.split_at(3);
    cx.simulate_input(&format!("{a} x{b}99"));
    draw(cx);
    assert_eq!(read(window, cx, |d| &d.otp), code);

    // The way back leads to what was filled in.
    press(cx, "auth-page-verify-back");
    assert_eq!(pages(window, cx), [PhonePage::SignIn, PhonePage::SignUp]);
    assert_eq!(read(window, cx, |d| &d.pen_name), "林昭");
    assert_eq!(read(window, cx, |d| &d.password), "correct-horse-battery");
}

/// 「正在同步书库」 fills the window over the sea; it can be left for later.
#[gpui::test]
fn the_first_sync_can_be_left_for_later(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = FakeAuthServer::start();
    let tmp = TempDir::new().expect("tempdir");
    start(service(&server, &tmp), cx);
    let (window, mut vcx, closed) = open(cx);
    let cx = &mut vcx;
    window
        .update(cx, |d, _, cx| {
            d.syncing = Some(SyncingStep {
                since_ms: 0,
                failed: true,
            });
            cx.notify();
        })
        .expect("dialog");
    draw(cx);
    let column = at(cx, "auth-syncing");
    assert!(column.left() >= px(0.0) && column.right() <= px(W));
    assert!(column.bottom() <= px(H - 34.0));
    assert!(cx.debug_bounds("auth-page-signin").is_none());
    assert!(cx.debug_bounds("auth-sync-retry").is_some());
    press(cx, "auth-sync-later");
    assert!(closed.get());
}
