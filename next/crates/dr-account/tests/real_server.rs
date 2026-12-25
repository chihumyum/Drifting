//! Signing in and deleting an account against a real service. Ignored: they
//! need one running locally with Google's stand-in (`DRIFTING_OAUTH_MOCK=1`)
//! and Mailpit for its mail.
//!
//! ```sh
//! DR_ACCOUNT_REAL_SERVER=http://localhost:3131 DR_ACCOUNT_REAL_MAIL=http://localhost:8131 \
//! cargo test -p dr-account --test real_server -- --ignored
//! ```
#![cfg(feature = "network")]

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dr_account::{
    AccountErrorCode, AccountService, HostedClient, HostedConfig, HostedOrigin, OtpPurpose,
    SessionStatus,
};
use dr_platform::SecretStore;
use reqwest::blocking::{Client, Response};
use reqwest::header::{COOKIE, LOCATION, SET_COOKIE};
use serde_json::Value;
use tempfile::TempDir;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set (see this file's head)"))
}

fn origin() -> HostedOrigin {
    HostedOrigin::parse(&env("DR_ACCOUNT_REAL_SERVER")).expect("a local origin")
}

fn device(data: &Path) -> AccountService {
    AccountService::new(
        HostedConfig::with_origin(origin()),
        data,
        "cc.drifting.next.dev",
        Arc::new(SecretStore::in_memory()),
    )
    .expect("an account service")
}

fn address(label: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{label}-{}-{now}@example.test", std::process::id())
}

fn http() -> Client {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .unwrap()
}

/// The system browser's part: it follows the redirects with its cookies, and
/// answers the consent page with `decision`. The page it ends on opens the app.
fn browser(start: &str, email: &str, decision: &str) -> String {
    let http = http();
    let mut cookies: Vec<(String, String)> = Vec::new();
    let mut url = url::Url::parse(start).unwrap();
    for _ in 0..6 {
        let jar: Vec<String> = cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let answer = http
            .get(url.clone())
            .header(COOKIE, jar.join("; "))
            .send()
            .expect("the service");
        for set in answer.headers().get_all(SET_COOKIE) {
            let pair = set.to_str().unwrap().split(';').next().unwrap();
            let (key, value) = pair.split_once('=').unwrap();
            cookies.retain(|(k, _)| k != key);
            if !value.is_empty() {
                cookies.push((key.to_owned(), value.to_owned()));
            }
        }
        if let Some(next) = answer.headers().get(LOCATION) {
            url = url.join(next.to_str().unwrap()).unwrap();
            if url.path().ends_with("/mock-oauth/authorize") {
                url.query_pairs_mut()
                    .append_pair("decision", decision)
                    .append_pair("email", email);
            }
            continue;
        }
        assert_eq!(answer.status(), 200);
        let page = answer.text().unwrap();
        let link = page.split("href=\"").nth(1).expect("a link to the app");
        return link.split('"').next().unwrap().replace("&amp;", "&");
    }
    panic!("the browser never came back to the app");
}

/// The newest code mailed to `email`; codes older than `seen` do not count.
fn mailed_code(email: &str, seen: &[String]) -> String {
    let (http, mail) = (http(), env("DR_ACCOUNT_REAL_MAIL"));
    let json = |path: String| -> Value {
        http.get(format!("{mail}{path}"))
            .send()
            .and_then(Response::text)
            .map(|text| serde_json::from_str(&text).unwrap())
            .expect("the mailbox")
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        let list = json("/api/v1/messages?limit=200".to_owned());
        for message in list["messages"].as_array().unwrap() {
            let to = message["To"].as_array().unwrap();
            if !to.iter().any(|to| to["Address"] == email) {
                continue;
            }
            let id = message["ID"].as_str().unwrap();
            let text = json(format!("/api/v1/message/{id}"))["Text"].to_string();
            let code = text
                .split(|c: char| !c.is_ascii_digit())
                .find(|digits| digits.len() == 6);
            if let Some(code) = code.filter(|code| !seen.iter().any(|old| old == code)) {
                return code.to_owned();
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("no code was mailed");
}

#[test]
#[ignore = "needs a real service"]
fn google_signs_in_through_the_browser() {
    let client = HostedClient::new();
    assert!(client.providers(&origin()).expect("providers").google);

    let (data, email) = (TempDir::new().unwrap(), address("google"));
    let svc = device(data.path());

    // Turned down at Google's page.
    let back = browser(&svc.start_google_oauth().unwrap(), &email, "deny");
    let err = svc.complete_oauth_callback_url(&back).unwrap_err();
    assert_eq!(err.code, AccountErrorCode::OAuthCancelled);

    // Allowed, after which the callback is worth nothing.
    let back = browser(&svc.start_google_oauth().unwrap(), &email, "allow");
    let state = svc.complete_oauth_callback_url(&back).expect("signed in");
    assert_eq!(state.status, SessionStatus::Connected);
    assert!(state.is_account_library);
    let user = state.user.expect("the account");
    assert_eq!((user.email.as_str(), user.email_verified), (&*email, true));
    assert!(svc.complete_oauth_callback_url(&back).is_err());

    // The session is good for the account, and the same Google account on
    // another device is the same account.
    let token = svc.current_token().expect("a token");
    let asked = client.get_session(&origin(), &token).unwrap().unwrap().0;
    assert_eq!(asked.id, user.id);
    let other = TempDir::new().unwrap();
    let there = device(other.path());
    let back = browser(&there.start_google_oauth().unwrap(), &email, "allow");
    let state = there.complete_oauth_callback_url(&back).unwrap();
    assert_eq!(state.user.unwrap().id, user.id);
}

#[test]
#[ignore = "needs a real service"]
fn a_code_from_another_sign_in_is_refused() {
    let email = address("mixed");
    let (a, b) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (first, second) = (device(a.path()), device(b.path()));
    let back = browser(&first.start_google_oauth().unwrap(), &email, "allow");
    let start = second.start_google_oauth().unwrap();
    let state = |url: &str| {
        url::Url::parse(url)
            .unwrap()
            .query_pairs()
            .find(|(key, _)| key == "nativeState")
            .unwrap()
            .1
            .into_owned()
    };
    // The first device's code under the second one's state: its verifier is not
    // the one the code was given for.
    let mixed = back.replace(&state(&back), &state(&start));
    let err = second.complete_oauth_callback_url(&mixed).unwrap_err();
    assert_eq!(err.code, AccountErrorCode::OAuthStateExpired);
    assert_eq!(second.state().user, None);
}

#[test]
#[ignore = "needs a real service"]
fn an_account_is_deleted_with_the_mailed_code_and_its_other_device_finds_out() {
    let (here, there, email) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        address("deleted"),
    );
    // Signed up by mail on one device, signed in by mail on another.
    let svc = device(here.path());
    let mut seen = Vec::new();
    svc.sign_up_email("合成作者", &email, "correct-horse-battery")
        .expect("sign up");
    svc.send_verification_otp(&email, OtpPurpose::EmailVerification)
        .expect("a code");
    seen.push(mailed_code(&email, &seen));
    svc.verify_email(&email, &seen[0]).expect("verified");
    let state = svc
        .sign_in_email(&email, "correct-horse-battery")
        .expect("signed in");
    let user = state.user.expect("the account");
    let other = device(there.path());
    other
        .sign_in_email(&email, "correct-horse-battery")
        .expect("signed in there");

    svc.request_deletion_code().expect("a deletion code");
    let code = mailed_code(&email, &seen);
    let wrong = format!("{:06}", (code.parse::<u32>().unwrap() + 1) % 1_000_000);
    let err = svc.delete_account(&wrong).expect_err("a wrong code");
    assert_eq!(err.code, AccountErrorCode::InvalidOtp);
    assert_eq!(svc.state().status, SessionStatus::Connected);

    let state = svc.delete_account(&code).expect("deleted");
    assert_eq!((state.user, state.is_account_library), (None, false));
    let client = HostedClient::new();
    assert!(client.is_account_deleted(&origin(), &user.id).unwrap());
    let err = svc.sign_in_email(&email, "correct-horse-battery");
    assert_eq!(err.unwrap_err().code, AccountErrorCode::InvalidCredentials);

    let state = other.refresh_session().expect("asked the service");
    assert_eq!((state.user, state.is_account_library), (None, false));
}
