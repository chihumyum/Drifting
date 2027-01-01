//! Signing in, preferences, notices and deleting an account against a real
//! service. Ignored: they need one running locally with Google's and Apple's
//! stand-ins (`DRIFTING_OAUTH_MOCK=1`), Mailpit for its mail, and its database (a notice
//! is written there, as the operator console would).
//!
//! ```sh
//! DR_ACCOUNT_REAL_SERVER=http://localhost:3131 DR_ACCOUNT_REAL_MAIL=http://localhost:8131 \
//! DR_ACCOUNT_REAL_SQL="docker exec -i <postgres> psql -U drifting -d drifting_hosted -XAtq -v ON_ERROR_STOP=1" \
//! cargo test -p dr-account --test real_server -- --ignored
//! ```
#![cfg(feature = "network")]

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dr_account::notices::{AccountNotices, NoticesEndpoint};
use dr_account::preferences::{PreferenceLedger, PreferenceLedgerEntry, now_iso8601};
use dr_account::{
    AccountError, AccountErrorCode, AccountService, HostedClient, HostedConfig, HostedOrigin,
    OAuthProvider, OtpPurpose, SessionStatus,
};
use dr_platform::SecretStore;
use reqwest::blocking::{Client, Response};
use reqwest::header::{CONTENT_TYPE, COOKIE, LOCATION, SET_COOKIE};
use serde_json::{Value, json};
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
/// answers the consent page with `answers`. The page it ends on opens the app.
/// Apple's page sends its answer back as a form from another site, which goes
/// without the cookies.
fn browser(start: &str, answers: &[(&str, &str)]) -> String {
    let http = http();
    let mut cookies: Vec<(String, String)> = Vec::new();
    let mut url = url::Url::parse(start).unwrap();
    let mut form: Option<String> = None;
    for _ in 0..7 {
        let jar: Vec<String> = cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let request = match form.take() {
            Some(form) => http
                .post(url.clone())
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(form),
            None => http.get(url.clone()).header(COOKIE, jar.join("; ")),
        };
        let answer = request.send().expect("the service");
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
            let page = url.path();
            if page.ends_with("/mock-oauth/authorize") || page.ends_with("/mock-apple/authorize") {
                url.query_pairs_mut().extend_pairs(answers);
            }
            continue;
        }
        assert_eq!(answer.status(), 200);
        let page = answer.text().unwrap();
        if let Some((_, rest)) = page.split_once("<form method=\"post\" action=\"") {
            let (action, fields) = rest.split_once('"').unwrap();
            url = url::Url::parse(action).unwrap();
            let mut body = url::form_urlencoded::Serializer::new(String::new());
            for field in fields.split(" name=\"").skip(1) {
                let (name, rest) = field.split_once("\" value=\"").unwrap();
                let value = rest.split('"').next().unwrap();
                body.append_pair(name, &value.replace("&quot;", "\"").replace("&#34;", "\""));
            }
            form = Some(body.finish());
            continue;
        }
        let link = page.split("href=\"").nth(1).expect("a link to the app");
        return link.split('"').next().unwrap().replace("&#38;", "&");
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

const PASSWORD: &str = "correct-horse-battery";

/// `ask`, again a little later while the service has had too many of its kind
/// from this address (the tests all share one).
fn patiently<T>(ask: impl Fn() -> Result<T, AccountError>) -> T {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match ask() {
            Ok(answer) => return answer,
            Err(err) if err.code == AccountErrorCode::RateLimited && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_secs(2));
            }
            Err(err) => panic!("{err:?}"),
        }
    }
}

/// Signs `email` up on `svc`; the code it was mailed.
fn sign_up(svc: &AccountService, email: &str) -> String {
    patiently(|| svc.sign_up_email("合成作者", email, PASSWORD));
    patiently(|| svc.send_verification_otp(email, OtpPurpose::EmailVerification));
    let code = mailed_code(email, &[]);
    let state = patiently(|| svc.verify_email_otp(email, &code, Some(PASSWORD)));
    assert_eq!(state.status, SessionStatus::Connected);
    code
}

/// Runs `query` in the service's database.
fn sql(query: &str) -> String {
    let command = env("DR_ACCOUNT_REAL_SQL");
    let mut words = command.split_whitespace();
    let mut psql = Command::new(words.next().expect("a command"))
        .args(words)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the database");
    let mut stdin = psql.stdin.take().unwrap();
    stdin.write_all(query.as_bytes()).unwrap();
    drop(stdin);
    let out = psql.wait_with_output().unwrap();
    assert!(out.status.success(), "{query}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
#[ignore = "needs a real service"]
fn google_signs_in_through_the_browser() {
    signs_in_through_the_browser(OAuthProvider::Google, "deny");
}

#[test]
#[ignore = "needs a real service"]
fn apple_signs_in_through_the_browser() {
    signs_in_through_the_browser(OAuthProvider::Apple, "cancel");
}

fn signs_in_through_the_browser(provider: OAuthProvider, turned_down: &str) {
    let client = HostedClient::new();
    let offered = client.providers(&origin()).expect("providers");
    assert!(offered.offers(provider));

    let (data, email) = (TempDir::new().unwrap(), address(provider.id()));
    let svc = device(data.path());
    let answer = |svc: &AccountService, decision: &str| {
        browser(
            &svc.start_oauth(provider).unwrap(),
            &[("decision", decision), ("email", &email)],
        )
    };

    // Turned down on its page.
    let back = answer(&svc, turned_down);
    let err = svc.complete_oauth_callback_url(&back).unwrap_err();
    assert_eq!(err.code, AccountErrorCode::OAuthCancelled);

    // Allowed, after which the callback is worth nothing.
    let back = answer(&svc, "allow");
    let state = svc.complete_oauth_callback_url(&back).expect("signed in");
    assert_eq!(state.status, SessionStatus::Connected);
    assert!(state.is_account_library);
    let user = state.user.expect("the account");
    assert_eq!((user.email.as_str(), user.email_verified), (&*email, true));
    assert!(svc.complete_oauth_callback_url(&back).is_err());

    // The session is good for the account, and the same person on another
    // device is the same account.
    let token = svc.current_token().expect("a token");
    let asked = client.get_session(&origin(), &token).unwrap().unwrap().0;
    assert_eq!(asked.id, user.id);
    let other = TempDir::new().unwrap();
    let there = device(other.path());
    let back = answer(&there, "allow");
    let state = there.complete_oauth_callback_url(&back).unwrap();
    assert_eq!(state.user.unwrap().id, user.id);
}

/// 「隐藏邮件地址」: the account has Apple's address, which takes the codes the
/// service mails; the phone and the computer reach the same account.
#[test]
#[ignore = "needs a real service"]
fn a_hidden_address_is_one_account_on_every_device() {
    let email = address("hidden");
    let sign_in = |data: &TempDir| {
        let svc = device(data.path());
        let back = browser(
            &svc.start_oauth(OAuthProvider::Apple).unwrap(),
            &[("decision", "allow"), ("email", &email), ("hidden", "1")],
        );
        let user = svc.complete_oauth_callback_url(&back).unwrap().user;
        (svc, user.expect("the account"))
    };
    let (phone, computer, third) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let (_, on_phone) = sign_in(&phone);
    assert!(on_phone.email.ends_with("@privaterelay.appleid.com"));
    assert!(on_phone.email_verified);
    let (_, on_computer) = sign_in(&computer);
    assert_eq!(on_computer.id, on_phone.id);

    // A code mailed to Apple's address signs in to it as well.
    let svc = device(third.path());
    patiently(|| svc.send_verification_otp(&on_phone.email, OtpPurpose::SignIn));
    let code = mailed_code(&on_phone.email, &[]);
    let state = patiently(|| svc.sign_in_email_otp(&on_phone.email, &code));
    assert_eq!(state.user.unwrap().id, on_phone.id);
}

#[test]
#[ignore = "needs a real service"]
fn a_code_from_another_sign_in_is_refused() {
    let email = address("mixed");
    let (a, b) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (first, second) = (device(a.path()), device(b.path()));
    let back = browser(
        &first.start_oauth(OAuthProvider::Google).unwrap(),
        &[("decision", "allow"), ("email", &email)],
    );
    let start = second.start_oauth(OAuthProvider::Google).unwrap();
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
    let seen = vec![sign_up(&svc, &email)];
    let user = svc.state().user.expect("the account");
    let other = device(there.path());
    patiently(|| other.sign_in_email(&email, PASSWORD));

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
    patiently(|| match svc.sign_in_email(&email, PASSWORD) {
        Err(err) if err.code == AccountErrorCode::InvalidCredentials => Ok(()),
        Err(err) => Err(err),
        Ok(_) => panic!("signed in to an account that is gone"),
    });

    let state = other.session_refused();
    assert_eq!((state.user, state.is_account_library), (None, false));
}

#[test]
#[ignore = "needs a real service"]
fn a_preference_changed_on_one_device_is_the_others_too() {
    let (here, there, email) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        address("preferences"),
    );
    let (first, second) = (device(here.path()), device(there.path()));
    sign_up(&first, &email);
    patiently(|| second.sign_in_email(&email, PASSWORD));
    let keys = ["appearance.theme", "editor.line_height"];
    let local = |theme: &str, height: f64| -> BTreeMap<String, Value> {
        [(keys[0], json!(theme)), (keys[1], json!(height))]
            .map(|(key, value)| (key.to_owned(), value))
            .into()
    };
    let changed = |ledger: &PreferenceLedger, key: &str| {
        let mut ledger = ledger.clone();
        let entry = PreferenceLedgerEntry {
            changed_at: now_iso8601(),
            pending: true,
        };
        ledger.entries.insert(key.to_owned(), entry);
        ledger
    };

    // The author turned the theme on the first; the second has its defaults.
    let ledger = changed(&PreferenceLedger::default(), keys[0]);
    let sent = first
        .sync_preferences(&keys, &local("dark", 1.8), &ledger)
        .unwrap();
    assert!(sent.supported);
    assert!(sent.pushed_keys.iter().any(|key| key == keys[0]));
    assert!(sent.applied.is_empty(), "{:?}", sent.applied);
    let got = second
        .sync_preferences(&keys, &local("light", 1.8), &PreferenceLedger::default())
        .unwrap();
    assert_eq!(got.applied.get(keys[0]), Some(&json!("dark")));

    // Later the other way round. The service is written in JavaScript: a whole
    // number comes back without its point.
    let ledger = changed(&got.ledger, keys[1]);
    second
        .sync_preferences(&keys, &local("dark", 2.0), &ledger)
        .unwrap();
    let got = first
        .sync_preferences(&keys, &local("dark", 1.8), &sent.ledger)
        .unwrap();
    assert_eq!(got.applied.get(keys[1]).and_then(Value::as_f64), Some(2.0));
    let again = first
        .sync_preferences(&keys, &local("dark", 2.0), &got.ledger)
        .unwrap();
    assert!(again.pushed_keys.is_empty(), "nothing is sent twice");
}

#[test]
#[ignore = "needs a real service"]
fn a_notice_reaches_its_account_and_is_read_on_every_device() {
    let (here, there, other) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let (email, stranger) = (address("notice"), address("stranger"));
    let (first, second, third) = (
        device(here.path()),
        device(there.path()),
        device(other.path()),
    );
    sign_up(&first, &email);
    patiently(|| second.sign_in_email(&email, PASSWORD));
    sign_up(&third, &stranger);
    let id = first.state().user.unwrap().id;
    let notice = format!("notice-{id}");
    sql(&format!(
        "insert into notice (id, user_id, content, published_by, expires_at) values \
         ('{notice}', '{id}', '{{\"zh\":{{\"title\":\"合成公告\",\"body\":\"第一行\\n第二行\"}}}}', \
         'operator@example.test', now() + interval '1 day')"
    ));
    let read = |svc: &AccountService| -> AccountNotices {
        match svc.read_notices().expect("the notices") {
            NoticesEndpoint::Supported(notices) => notices,
            NoticesEndpoint::Unsupported => panic!("the service has no notices"),
        }
    };
    let mine = |svc: &AccountService| {
        let notices = read(svc);
        let found = notices.notices.iter().find(|one| one.id == notice).cloned();
        (found, notices.read_through)
    };

    let (found, read_through) = mine(&second);
    let found = found.expect("the notice");
    let words = found.text_for("en").expect("its only language");
    assert_eq!(
        (&*words.title, &*words.body),
        ("合成公告", "第一行\n第二行")
    );
    assert!(found.personal && read_through < found.seq);
    assert_eq!(mine(&third).0, None, "another account's");

    // Read on one device, it is read on the other; the mark never passes the
    // newest notice nor goes back.
    let marked = first.mark_notices_read(found.seq + 1000).expect("the mark");
    let NoticesEndpoint::Supported(marked) = marked else {
        panic!("the service has no read mark");
    };
    assert!(marked >= found.seq && marked < found.seq + 1000);
    assert_eq!(
        first.mark_notices_read(0).unwrap(),
        NoticesEndpoint::Supported(marked)
    );
    assert_eq!(mine(&second).1, marked);

    sql(&format!(
        "update notice set withdrawn_at = now() where id = '{notice}'"
    ));
    assert_eq!(mine(&first).0, None, "withdrawn");
}
