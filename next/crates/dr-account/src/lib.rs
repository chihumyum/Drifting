//! Hosted account authentication, OAuth PKCE state, profile management, and per-account
//! library isolation for Drifting `next/`.
//!
//! Public builds without `DRIFTING_API_BASE_URL` run in local-only mode and make zero
//! network requests.

pub mod client;
pub mod deletion;
pub mod endpoint;
#[cfg(any(test, feature = "test-support"))]
pub mod fake_server;
pub mod library_registry;
pub mod notices;
pub mod oauth;
pub mod preferences;
pub mod profile;
pub mod session;
pub mod shares;

pub use client::{
    AccountError, AccountService, AccountState, AuthProviders, HostedClient, OAuthProvider,
    OtpPurpose, SignUpOutcome,
};
pub use endpoint::{HostedConfig, HostedOrigin};
pub use library_registry::{
    DEFAULT_LOCAL_ID, DEFAULT_LOCAL_REL_PATH, LIBRARIES_COPY, LIBRARIES_FILE, LibraryEntry,
    LibraryOwner, LibraryRegistry, MoveIn, Moving, Settling, account_library_id,
    account_library_rel_path, library_dir, registry_lock,
};
pub use notices::{AccountNotice, AccountNotices, NoticeText, NoticesEndpoint};
pub use oauth::{
    NATIVE_OAUTH_STATE_FILE, OAUTH_STATE_TTL_MS, ParsedOAuthCallback, PendingNativeOAuth,
    build_oauth_redirect_url, clear_pending_oauth, consume_pending_oauth, parse_oauth_callback_url,
    pkce_s256_challenge, read_pending_oauth, save_pending_oauth,
};
pub use preferences::{
    Adopt, PreferenceEndpointStatus, PreferenceLedger, PreferenceLedgerEntry,
    PreferenceSyncOutcome, PreferenceWrite, RemotePreference, UNCHANGED_AT, clamp_to_server_clock,
    compare_iso_timestamps, now_iso8601, sync_preferences_with_client,
    sync_preferences_with_client_adopting,
};
pub use profile::{
    AVATAR_CANVAS_SIZE, AccountErrorCode, HostedUser, MAX_AVATAR_DATA_URL_BYTES,
    MAX_AVATAR_UPLOAD_BYTES, MAX_PASSWORD_LENGTH, MAX_PROFILE_NAME_UTF16_UNITS,
    MIN_NEW_PASSWORD_LENGTH, crop_and_encode_avatar, crop_and_encode_avatar_with_transform,
    decode_avatar_rgba, decode_avatar_source, is_allowed_avatar_data_url, normalize_avatar,
    validate_password_change, validate_profile_name,
};
pub use session::{HOSTED_PROFILE_FILE, ProfileCache, SessionStatus, SessionTokenStore};
pub use shares::Share;

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dr_platform::SecretStore;
    use dr_store::{Library, LibraryOptions};
    use image::{ImageFormat, Rgba, RgbaImage};
    use tempfile::TempDir;

    use super::*;
    use crate::fake_server::FakeAuthServer;

    #[test]
    fn local_only_mode_makes_zero_network_requests() {
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        let secrets = Arc::new(SecretStore::in_memory());

        let svc = AccountService::new(
            HostedConfig::local_only(),
            tmp.path(),
            "cc.drifting.next.dev",
            secrets,
        )
        .expect("new service");

        let state = svc.bootstrap();
        assert!(!state.hosted_configured);
        assert_eq!(state.status, SessionStatus::SignedOut);
        assert!(state.user.is_none());
        assert!(!state.is_account_library);
        assert_eq!(state.active_library_dir, tmp.path().join("library"));
        assert_eq!(server.request_count(), 0);
    }

    #[test]
    fn email_sign_up_verification_and_password_sign_in_round_trip() {
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        let secrets = Arc::new(SecretStore::in_memory());

        let svc = AccountService::new(
            server.config(),
            tmp.path(),
            "cc.drifting.next.dev",
            secrets.clone(),
        )
        .expect("new service");

        let outcome = svc
            .sign_up_email("Lin", "lin@example.test", "correct-horse-battery")
            .expect("sign up");
        assert_eq!(
            outcome,
            SignUpOutcome::VerificationRequired {
                email: "lin@example.test".to_string()
            }
        );
        assert_eq!(server.last_otp_for("lin@example.test"), None);
        svc.send_verification_otp("lin@example.test", OtpPurpose::EmailVerification)
            .expect("a code");

        // Unverified password sign-in returns EmailNotVerified and triggers OTP.
        let unverified_err = svc
            .sign_in_email("lin@example.test", "correct-horse-battery")
            .expect_err("must require email verification");
        assert_eq!(unverified_err.code, AccountErrorCode::EmailNotVerified);

        let otp = server
            .last_otp_for("lin@example.test")
            .expect("otp issued for lin");
        let state = svc
            .verify_email_otp("lin@example.test", &otp, Some("correct-horse-battery"))
            .expect("verify email otp");

        assert_eq!(state.status, SessionStatus::Connected);
        let user = state.user.expect("signed in user");
        assert_eq!(user.email, "lin@example.test");
        assert_eq!(user.name, "Lin");
        assert!(state.is_account_library);
        assert_eq!(
            state.active_library_dir,
            tmp.path().join(account_library_rel_path(&user.id))
        );

        // Verify token is in SecretStore under hosted_session(origin).
        let stored_token = svc.current_token().expect("token stored");
        assert!(!stored_token.is_empty());
    }

    /// ACC-001: the code went through and the sign-in after it did not. The
    /// same code again is that sign-in, not 「验证码不对」.
    #[test]
    fn a_code_that_went_through_is_not_asked_for_again() {
        let server = FakeAuthServer::start();
        server.verify_without_session();
        let tmp = TempDir::new().expect("tempdir");
        let secrets = Arc::new(SecretStore::in_memory());
        let svc = AccountService::new(server.config(), tmp.path(), "cc.drifting.next.dev", secrets)
            .expect("new service");
        let (email, password) = ("lin@example.test", "correct-horse-battery");
        svc.sign_up_email("Lin", email, password).expect("sign up");
        svc.send_verification_otp(email, OtpPurpose::EmailVerification)
            .expect("a code");
        let otp = server.last_otp_for(email).expect("a code");
        let route = "/api/auth/sign-in/email";
        server.fail_route(route, Some((429, "TOO_MANY_REQUESTS", "Slow down")));
        let turned_away = svc
            .verify_email_otp(email, &otp, Some(password))
            .expect_err("turned away");
        assert_eq!(turned_away.status, Some(429));
        server.fail_route(route, None);
        let state = svc
            .verify_email_otp(email, &otp, Some(password))
            .expect("the same code again");
        assert_eq!(state.status, SessionStatus::Connected);
    }

    #[test]
    fn email_otp_sign_in_and_password_reset_round_trip() {
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let secrets = Arc::new(SecretStore::in_memory());

        let svc = AccountService::new(server.config(), tmp.path(), "cc.drifting.next.dev", secrets)
            .expect("new service");

        svc.send_verification_otp("otp-user@example.test", OtpPurpose::SignIn)
            .expect("send sign-in otp");
        let otp = server
            .last_otp_for("otp-user@example.test")
            .expect("otp issued");
        let state = svc
            .sign_in_email_otp("otp-user@example.test", &otp)
            .expect("sign in with otp");
        assert_eq!(state.status, SessionStatus::Connected);
        assert_eq!(
            state.user.as_ref().map(|u| u.email.as_str()),
            Some("otp-user@example.test")
        );
        assert_eq!(
            state.user.as_ref().and_then(|u| u.profile_name()),
            None,
            "passwordless OTP sign-in leaves profile_name unset until the user saves a name"
        );
        assert_eq!(
            state.user.as_ref().map(|u| u.display_name()),
            Some("otp-user"),
            "Account Menu display_name still falls back to the email @ prefix"
        );

        // Sign out, then reset password via OTP and sign in with the new password.
        svc.sign_out().expect("sign out");
        svc.request_password_reset("otp-user@example.test")
            .expect("request reset");
        let reset_otp = server
            .last_otp_for("otp-user@example.test")
            .expect("reset otp");
        svc.reset_password(
            "otp-user@example.test",
            &reset_otp,
            "new-secret-password-99",
        )
        .expect("reset password");

        let state2 = svc
            .sign_in_email("otp-user@example.test", "new-secret-password-99")
            .expect("sign in with new password");
        assert_eq!(state2.status, SessionStatus::Connected);
    }

    #[test]
    fn browser_sign_in_live_and_cold_start_and_replay_protection() {
        for provider in OAuthProvider::ALL {
            browser_sign_in(provider);
        }
    }

    fn browser_sign_in(provider: OAuthProvider) {
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        let secrets = Arc::new(SecretStore::in_memory());

        let svc = AccountService::new(
            server.config(),
            tmp.path(),
            "cc.drifting.next.dev",
            secrets.clone(),
        )
        .expect("new service");

        let start_url = svc.start_oauth(provider).expect("start oauth");
        let page = format!("/api/auth/oauth-redirect/{}?", provider.id());
        assert!(start_url.contains(&page));
        assert!(tmp.path().join(NATIVE_OAUTH_STATE_FILE).is_file());

        // Simulate browser callback arriving after cold restart (new AccountService instance).
        let callback_url =
            server.simulate_oauth_redirect(&start_url, "author@example.test", "Synthetic Author");

        // Wrong state must be rejected without consuming the valid state.
        let tampered_url = format!("{callback_url}00");
        let err = svc
            .complete_oauth_callback_url(&tampered_url)
            .expect_err("tampered state must fail");
        assert_eq!(err.code, AccountErrorCode::OAuthStateMismatch);

        // Cold-start instance reads `<data>/native-oauth-state.json` and completes sign-in.
        let cold_svc =
            AccountService::new(server.config(), tmp.path(), "cc.drifting.next.dev", secrets)
                .expect("cold service");
        let state = cold_svc
            .complete_oauth_callback_url(&callback_url)
            .expect("complete oauth on cold start");
        assert_eq!(state.status, SessionStatus::Connected);
        assert_eq!(
            state.user.as_ref().map(|u| u.email.as_str()),
            Some("author@example.test")
        );
        assert!(!tmp.path().join(NATIVE_OAUTH_STATE_FILE).exists());

        // Replaying the same callback URL a second time must fail because the state was consumed.
        let replay_err = cold_svc
            .complete_oauth_callback_url(&callback_url)
            .expect_err("replayed callback must fail");
        assert_eq!(replay_err.code, AccountErrorCode::OAuthStateMismatch);

        // Cancelled while the browser is open: what still arrives is ignored.
        let start_url = cold_svc.start_oauth(provider).expect("start again");
        let late =
            server.simulate_oauth_redirect(&start_url, "author@example.test", "Synthetic Author");
        cold_svc.cancel_oauth();
        let late_err = cold_svc
            .complete_oauth_callback_url(&late)
            .expect_err("a cancelled sign-in signs nobody in");
        assert_eq!(late_err.code, AccountErrorCode::OAuthStateMismatch);
    }

    /// `GET /api/auth/providers` names what the service offers; the dialog
    /// shows Google and Apple by it, and nothing it does not know.
    #[test]
    fn a_provider_is_offered_when_the_service_names_it() {
        let server = FakeAuthServer::start();
        let config = server.config();
        let origin = config.origin().expect("origin");
        let client = HostedClient::new();
        for named in [
            &["google"][..],
            &["apple"],
            &["google", "apple"],
            &["later", "apple"],
            &["later"],
            &[],
        ] {
            server.set_providers(named);
            let offered = client.providers(origin).expect("providers");
            for provider in OAuthProvider::ALL {
                assert_eq!(
                    offered.offers(provider),
                    named.contains(&provider.id()),
                    "{provider:?} of {named:?}"
                );
            }
        }
    }

    /// What the service says when a request fails reaches the dialog as a
    /// code it can name (2026-12-17): mail it cannot send, requests it turns
    /// away, a browser sign-in turned down; and its own words otherwise.
    #[test]
    fn mail_rate_limit_and_browser_refusals_arrive_as_their_own_codes() {
        let server = FakeAuthServer::start();
        let tmp = TempDir::new().expect("tempdir");
        let svc = AccountService::new(
            server.config(),
            tmp.path(),
            "cc.drifting.next.dev",
            Arc::new(SecretStore::in_memory()),
        )
        .expect("new service");
        let send = "/api/auth/email-otp/send-verification-otp";

        server.fail_route(
            send,
            Some((503, "MAIL_QUOTA_EXHAUSTED", "Daily mail quota reached")),
        );
        let err = svc
            .send_verification_otp("quota@example.test", OtpPurpose::SignIn)
            .expect_err("no mail today");
        assert_eq!(err.code, AccountErrorCode::MailQuotaExhausted);

        server.fail_route(
            send,
            Some((502, "MAIL_DELIVERY_FAILED", "Mail provider rejected")),
        );
        let err = svc
            .send_verification_otp("quota@example.test", OtpPurpose::SignIn)
            .expect_err("mail cannot go out");
        assert_eq!(err.code, AccountErrorCode::MailDeliveryFailed);

        server.fail_route(send, Some((429, "", "Too many requests")));
        let err = svc
            .send_verification_otp("quota@example.test", OtpPurpose::SignIn)
            .expect_err("turned away");
        assert_eq!(err.code, AccountErrorCode::RateLimited);
        assert_eq!(err.server_message.as_deref(), Some("Too many requests"));

        server.fail_route(send, Some((400, "SOMETHING_NEW", "这个邮箱暂时不能注册")));
        let err = svc
            .send_verification_otp("quota@example.test", OtpPurpose::SignIn)
            .expect_err("a reason the client has no sentence for");
        assert_eq!(err.code, AccountErrorCode::Unknown);
        assert_eq!(err.server_message.as_deref(), Some("这个邮箱暂时不能注册"));

        server.fail_route(send, None);
        server.set_offline(true);
        let err = svc
            .send_verification_otp("quota@example.test", OtpPurpose::SignIn)
            .expect_err("offline");
        assert_eq!(err.code, AccountErrorCode::Network);
        assert_eq!(err.server_message, None);
        server.set_offline(false);

        // The browser hands back an error in place of a code.
        svc.start_oauth(OAuthProvider::Google).expect("start oauth");
        for (error, code) in [
            ("access_denied", AccountErrorCode::OAuthCancelled),
            (
                "account_not_linked",
                AccountErrorCode::OAuthAccountNotLinked,
            ),
            ("expired", AccountErrorCode::OAuthStateExpired),
            ("server_error", AccountErrorCode::InvalidOAuthCallback),
        ] {
            let err = svc
                .complete_oauth_callback_url(&format!(
                    "drifting://auth/callback?error={error}&state=whatever"
                ))
                .expect_err("the browser refused");
            assert_eq!(err.code, code, "{error}");
        }
    }

    #[test]
    fn account_library_isolation_preserves_local_and_each_account_separately() {
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let secrets = Arc::new(SecretStore::in_memory());

        let svc = AccountService::new(server.config(), tmp.path(), "cc.drifting.next.dev", secrets)
            .expect("new service");

        // 1. Create a book in the local library.
        let local_dir = svc.state().active_library_dir;
        let local_book = "book-local-1";
        {
            let lib =
                Library::open(&local_dir, LibraryOptions::new("0.2.0-test")).expect("open local");
            lib.register("book:book-local-1", "book", Some(local_book))
                .expect("create local book");
            assert_eq!(lib.docs(None, None).expect("list").len(), 1);
        }

        // 2. Sign up as Account A -> switches to Account A's empty library.
        let SignUpOutcome::SignedIn(state_a) = svc
            .sign_up_email("Alice", "alice@example.test", "alice-password-123")
            .expect("sign up alice")
        else {
            panic!("expected immediate sign in");
        };
        assert!(state_a.is_account_library);
        assert_ne!(state_a.active_library_dir, local_dir);

        let book_a = "book-alice-1";
        {
            let lib_a = Library::open(
                &state_a.active_library_dir,
                LibraryOptions::new("0.2.0-test"),
            )
            .expect("open account A library");
            // Local book is NOT in Account A's library.
            assert!(lib_a.docs(None, None).expect("list A").is_empty());
            lib_a
                .register("book:book-alice-1", "book", Some(book_a))
                .expect("create book A");
            assert_eq!(lib_a.docs(None, None).expect("list A").len(), 1);
        }

        // 3. Sign out -> returns to local library; local book is intact and Account A dir stays on disk.
        let signed_out = svc.sign_out().expect("sign out alice");
        assert!(!signed_out.is_account_library);
        assert_eq!(signed_out.active_library_dir, local_dir);
        assert!(state_a.active_library_dir.is_dir());
        {
            let lib =
                Library::open(&local_dir, LibraryOptions::new("0.2.0-test")).expect("reopen local");
            let docs = lib.docs(None, None).expect("list local");
            assert_eq!(docs.len(), 1);
            assert_eq!(docs[0].book_id.as_deref(), Some(local_book));
        }

        // 4. Sign up as Account B -> switches to Account B's separate empty library.
        let SignUpOutcome::SignedIn(state_b) = svc
            .sign_up_email("Bob", "bob@example.test", "bob-password-123")
            .expect("sign up bob")
        else {
            panic!("expected immediate sign in");
        };
        assert!(state_b.is_account_library);
        assert_ne!(state_b.active_library_dir, local_dir);
        assert_ne!(state_b.active_library_dir, state_a.active_library_dir);
        {
            let lib_b = Library::open(
                &state_b.active_library_dir,
                LibraryOptions::new("0.2.0-test"),
            )
            .expect("open account B library");
            assert!(lib_b.docs(None, None).expect("list B").is_empty());
        }

        // 5. Sign out of B and sign back into A -> Alice's book is still there!
        svc.sign_out().expect("sign out bob");
        let relogin_a = svc
            .sign_in_email("alice@example.test", "alice-password-123")
            .expect("sign in alice again");
        assert_eq!(relogin_a.active_library_dir, state_a.active_library_dir);
        {
            let lib_a = Library::open(
                &relogin_a.active_library_dir,
                LibraryOptions::new("0.2.0-test"),
            )
            .expect("reopen account A library");
            let docs = lib_a.docs(None, None).expect("list A");
            assert_eq!(docs.len(), 1);
            assert_eq!(docs[0].book_id.as_deref(), Some(book_a));
        }
    }

    #[test]
    fn an_account_library_moves_once_to_an_imported_directory_and_keeps_it() {
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let secrets = Arc::new(SecretStore::in_memory());
        let svc = AccountService::new(server.config(), tmp.path(), "cc.drifting.next.dev", secrets)
            .expect("new service");
        let local_dir = svc.state().active_library_dir;
        let SignUpOutcome::SignedIn(alice) = svc
            .sign_up_email("Alice", "alice@example.test", "alice-password-123")
            .expect("sign up alice")
        else {
            panic!("expected immediate sign in");
        };
        let subject = alice.user.as_ref().unwrap().id.clone();
        let first = alice.active_library_dir.clone();
        assert_eq!(first, tmp.path().join(account_library_rel_path(&subject)));
        let imported = tmp.path().join("reimport-v5-synthetic");
        std::fs::create_dir_all(&imported).unwrap();

        // Only the active account, only from the library it has now, only to
        // one existing directory of the data folder.
        let mut reg = LibraryRegistry::load_or_init(tmp.path()).unwrap();
        for (who, from, rel) in [
            ("someone-else", first.as_path(), "reimport-v5-synthetic"),
            (
                subject.as_str(),
                local_dir.as_path(),
                "reimport-v5-synthetic",
            ),
            (
                subject.as_str(),
                first.as_path(),
                "../reimport-v5-synthetic",
            ),
            (subject.as_str(), first.as_path(), "a/b"),
            (subject.as_str(), first.as_path(), "library"),
            (subject.as_str(), first.as_path(), "reimport-v5-missing"),
        ] {
            assert!(
                reg.clone()
                    .adopt_for_account(tmp.path(), who, from, rel)
                    .is_err(),
                "{who} {from:?} {rel}"
            );
        }
        assert_eq!(LibraryRegistry::load_or_init(tmp.path()).unwrap(), reg);

        let moved = reg
            .adopt_for_account(tmp.path(), &subject, &first, "reimport-v5-synthetic")
            .unwrap();
        assert_eq!(moved, imported);
        let reg = LibraryRegistry::load_or_init(tmp.path()).unwrap();
        assert!(reg.is_active_account(&subject));
        assert_eq!(reg.active_entry().id, account_library_id(&subject));
        assert_eq!(reg.active_library_dir(tmp.path()), imported);
        // The service's state follows; the old directory stays on disk.
        assert_eq!(svc.state().active_library_dir, first);
        assert_eq!(svc.reload_active_library().active_library_dir, imported);
        assert!(first.is_dir());

        // Signing out and in again opens the moved library; local stays local.
        assert_eq!(svc.sign_out().unwrap().active_library_dir, local_dir);
        assert_eq!(svc.reload_active_library().active_library_dir, local_dir);
        let again = svc
            .sign_in_email("alice@example.test", "alice-password-123")
            .unwrap();
        assert_eq!(again.active_library_dir, imported);
        let (_, startup) =
            LibraryRegistry::settle_for_startup(tmp.path(), true, Some(&subject)).unwrap();
        assert_eq!(startup, imported);
    }

    /// SAF-030: a damaged registry showed the local shelf instead of the
    /// account's, and a deleted one an empty shelf instead of the import's.
    #[test]
    fn a_registry_that_is_damaged_or_gone_comes_back_from_its_copy() {
        let tmp = TempDir::new().expect("tempdir");
        let data = tmp.path();
        let mut registry = LibraryRegistry::load_or_init(data).unwrap();
        registry.activate_account(data, "alice").unwrap();
        std::fs::create_dir_all(data.join("reimport-v5-synthetic")).unwrap();
        let from = registry.active_library_dir(data);
        registry
            .adopt_for_account(data, "alice", &from, "reimport-v5-synthetic")
            .unwrap();
        let file = data.join(library_registry::LIBRARIES_FILE);
        let unreadable = || {
            std::fs::read_dir(data)
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.to_string_lossy().contains(".unreadable-"))
                .collect::<Vec<_>>()
        };

        std::fs::write(&file, b"{broken").unwrap();
        assert_eq!(LibraryRegistry::load_or_init(data).unwrap(), registry);
        let kept = unreadable();
        assert_eq!(kept.len(), 1);
        assert_eq!(std::fs::read(&kept[0]).unwrap(), b"{broken");
        assert_eq!(
            LibraryRegistry::load_or_init(data).unwrap(),
            registry,
            "and it is whole again on the disk"
        );
        assert_eq!(unreadable().len(), 1);

        std::fs::remove_file(&file).unwrap();
        assert_eq!(LibraryRegistry::load_or_init(data).unwrap(), registry);

        // A registry from before the copy was kept gets one when it is read.
        let copy = data.join(library_registry::LIBRARIES_COPY);
        std::fs::remove_file(&copy).unwrap();
        LibraryRegistry::load_or_init(data).unwrap();
        assert!(copy.is_file());
    }

    #[test]
    fn session_expiry_and_offline_startup_keep_account_library_open() {
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let secrets = Arc::new(SecretStore::in_memory());

        let svc = AccountService::new(
            server.config(),
            tmp.path(),
            "cc.drifting.next.dev",
            secrets.clone(),
        )
        .expect("new service");
        let SignUpOutcome::SignedIn(connected) = svc
            .sign_up_email("Clara", "clara@example.test", "clara-password-123")
            .expect("sign up clara")
        else {
            panic!("expected signed in");
        };
        let account_dir = connected.active_library_dir.clone();
        let token = svc.current_token().expect("token");

        // Simulate offline startup: server drops connections, but cached profile and account library stay active.
        server.set_offline(true);
        let offline_svc = AccountService::new(
            server.config(),
            tmp.path(),
            "cc.drifting.next.dev",
            secrets.clone(),
        )
        .expect("offline service");
        let offline_state = offline_svc.bootstrap();
        assert_eq!(offline_state.status, SessionStatus::Offline);
        assert_eq!(offline_state.active_library_dir, account_dir);
        assert!(offline_state.is_account_library);
        assert_eq!(
            offline_state.user.as_ref().map(|u| u.name.as_str()),
            Some("Clara")
        );

        // Bring server back online, expire the token -> bootstrap transitions to NeedsReauth without switching libraries.
        server.set_offline(false);
        server.expire_token(&token);
        let expired_state = offline_svc.bootstrap();
        assert_eq!(expired_state.status, SessionStatus::NeedsReauth);
        assert_eq!(expired_state.active_library_dir, account_dir);
        assert!(expired_state.is_account_library);
    }

    /// AGT-065: with the session gone from the keychain (a restored computer,
    /// another signature) the account's books left the shelf without a word.
    #[test]
    fn a_session_lost_from_the_keychain_asks_for_it_again_in_the_accounts_library() {
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let start = |secrets: &Arc<SecretStore>| {
            AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                secrets.clone(),
            )
            .expect("new service")
        };
        let secrets = Arc::new(SecretStore::in_memory());
        let svc = start(&secrets);
        svc.sign_up_email("Clara", "clara@example.test", "clara-password-123")
            .expect("sign up clara");
        let account_dir = svc.state().active_library_dir;
        drop(svc);

        // Twice: nothing is settled the other way by the first start.
        let emptied = Arc::new(SecretStore::in_memory());
        for _ in 0..2 {
            let svc = start(&emptied);
            for state in [svc.state(), svc.bootstrap()] {
                assert_eq!(state.status, SessionStatus::NeedsReauth);
                assert!(state.is_account_library);
                assert_eq!(state.active_library_dir, account_dir);
                assert_eq!(state.user.as_ref().map(|u| u.name.as_str()), Some("Clara"));
            }
        }

        // Signed in again it is the same library; signed out it is the local one.
        let svc = start(&emptied);
        let again = svc
            .sign_in_email("clara@example.test", "clara-password-123")
            .expect("sign in again");
        assert_eq!(again.status, SessionStatus::Connected);
        assert_eq!(again.active_library_dir, account_dir);
        svc.sign_out().expect("sign out");
        let state = start(&emptied).bootstrap();
        assert_eq!(state.status, SessionStatus::SignedOut);
        assert!(!state.is_account_library);
        assert!(state.user.is_none());
    }

    #[test]
    fn profile_update_avatar_crop_and_password_change_rotate_token() {
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let tmp = TempDir::new().expect("tempdir");
        let secrets = Arc::new(SecretStore::in_memory());

        let svc = AccountService::new(server.config(), tmp.path(), "cc.drifting.next.dev", secrets)
            .expect("new service");
        svc.sign_up_email("Author", "author@example.test", "initial-password-1")
            .expect("sign up");
        let old_token = svc.current_token().expect("initial token");

        // Create a synthetic 400x200 PNG in memory and crop/encode it as a 256x256 JPEG data URL.
        let img = RgbaImage::from_pixel(400, 200, Rgba([180, 120, 90, 255]));
        let mut png_bytes = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png_bytes), ImageFormat::Png)
            .expect("encode png");
        let data_url = crop_and_encode_avatar(&png_bytes).expect("crop and encode avatar");
        assert!(is_allowed_avatar_data_url(&data_url));
        let (w, h, rgba) = decode_avatar_rgba(&data_url).expect("decode avatar");
        assert_eq!((w, h), (AVATAR_CANVAS_SIZE, AVATAR_CANVAS_SIZE));
        assert_eq!(
            rgba.len(),
            (AVATAR_CANVAS_SIZE * AVATAR_CANVAS_SIZE * 4) as usize
        );

        // Update profile name and avatar.
        let updated = svc
            .update_profile(Some("Updated Author"), Some(Some(&data_url)))
            .expect("update profile");
        let u = updated.user.expect("user");
        assert_eq!(u.name, "Updated Author");
        assert_eq!(u.image.as_deref(), Some(data_url.as_str()));

        // Reject invalid avatar data URL.
        let bad_avatar = svc
            .update_profile(None, Some(Some("data:image/png;base64,iVBORw0KGgo=")))
            .expect_err("png data url must be rejected");
        assert_eq!(bad_avatar.code, AccountErrorCode::InvalidAvatar);

        // Change password -> rotates session token.
        svc.change_password("initial-password-1", "rotated-password-2")
            .expect("change password");
        let new_token = svc.current_token().expect("rotated token");
        assert_ne!(old_token, new_token);

        let rechecked = svc.bootstrap();
        assert_eq!(rechecked.status, SessionStatus::Connected);
    }

    /// Account notices v1 against the fake service: nothing asked without a
    /// service or a session; the account reads what is addressed to it; the
    /// read mark only rises; a malformed, oversized or failing answer is an
    /// error that carries none of the answer's words; a refused session is
    /// `Unauthorized`; a service without the routes is `Unsupported`.
    #[test]
    fn account_notices_are_read_for_the_signed_in_account_and_the_mark_only_rises() {
        use crate::notices::{MAX_RESPONSE_BYTES, NOTICES_PATH, NOTICES_READ_PATH};
        use serde_json::json;

        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let local_dir = TempDir::new().expect("tempdir");
        let local = AccountService::new(
            HostedConfig::local_only(),
            local_dir.path(),
            "cc.drifting.next.dev",
            Arc::new(SecretStore::in_memory()),
        )
        .expect("local service");
        assert_eq!(
            local.read_notices().unwrap_err().code,
            AccountErrorCode::HostedNotConfigured
        );
        assert_eq!(
            local.mark_notices_read(1).unwrap_err().code,
            AccountErrorCode::HostedNotConfigured
        );
        assert_eq!(server.request_count(), 0);

        let service = |dir: &TempDir| {
            AccountService::new(
                server.config(),
                dir.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("hosted service")
        };
        let (dir_a, dir_b) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let (svc, other) = (service(&dir_a), service(&dir_b));
        // Signed out: no session, nothing asked.
        assert_eq!(
            svc.read_notices().unwrap_err().code,
            AccountErrorCode::Unauthorized
        );
        assert_eq!(server.requests_to("GET", NOTICES_PATH), 0);

        svc.sign_up_email("Reader", "reader@example.test", "reader-password-1")
            .expect("sign up");
        other
            .sign_up_email("Other", "other@example.test", "other-password-1")
            .expect("sign up other");
        let to_all = server.publish_notice(
            None,
            json!({ "zh": { "title": "维护", "body": "今晚十点" }, "en": { "title": "Maintenance", "body": "Tonight at ten" } }),
            Some("https://drifting.example/status"),
        );
        let to_reader = server.publish_notice(
            Some("reader@example.test"),
            json!({ "zh": { "title": "回复你的反馈", "body": "" } }),
            None,
        );

        let NoticesEndpoint::Supported(got) = svc.read_notices().expect("read") else {
            panic!("the fake service has notices");
        };
        let ids: Vec<_> = got
            .notices
            .iter()
            .map(|n| (n.id.clone(), n.personal))
            .collect();
        assert_eq!(ids, [(to_all.clone(), false), (to_reader, true)]);
        assert_eq!(got.notices[0].text_for("zh-CN").unwrap().body, "今晚十点");
        assert_eq!(got.notices[0].text_for("en").unwrap().title, "Maintenance");
        assert_eq!(
            got.notices[0].link.as_deref(),
            Some("https://drifting.example/status")
        );
        assert_eq!(got.read_through, 0);
        assert_eq!(got.refresh_after, std::time::Duration::from_secs(60));
        let NoticesEndpoint::Supported(theirs) = other.read_notices().expect("read other") else {
            panic!("the fake service has notices");
        };
        assert_eq!(
            theirs.notices.iter().map(|n| &n.id).collect::<Vec<_>>(),
            [&to_all],
            "a notice to one account is that account's alone"
        );

        // The mark rises, never goes back, never passes the newest notice.
        assert_eq!(
            svc.mark_notices_read(1).unwrap(),
            NoticesEndpoint::Supported(1)
        );
        assert_eq!(
            svc.mark_notices_read(0).unwrap(),
            NoticesEndpoint::Supported(1)
        );
        assert_eq!(
            svc.mark_notices_read(99).unwrap(),
            NoticesEndpoint::Supported(2)
        );
        assert_eq!(server.notice_read_through("reader@example.test"), 2);
        assert_eq!(server.notice_read_through("other@example.test"), 0);
        assert_eq!(server.requests_to("POST", NOTICES_READ_PATH), 3);

        // Malformed and oversized answers are refused whole.
        let secret_words = "operator words that must not reach an error";
        for body in [
            format!("{{\"notices\": \"{secret_words}\"}}"),
            format!("<html>{secret_words}</html>"),
            format!(
                "{{\"notices\": [], \"pad\": \"{}\"}}",
                "x".repeat(MAX_RESPONSE_BYTES as usize)
            ),
        ] {
            server.set_notices_body(Some(body));
            let err = svc.read_notices().expect_err("refused");
            assert_eq!(err.code, AccountErrorCode::Unknown);
            assert!(!err.message.contains(secret_words), "{}", err.message);
        }
        server.set_notices_body(None);

        // A failing service: the status, not its words.
        server.set_notices_failure(Some(500));
        let err = svc.read_notices().expect_err("failing");
        assert_eq!(
            (err.code, err.status),
            (AccountErrorCode::Unknown, Some(500))
        );
        assert!(!err.message.contains("Notices unavailable"));
        server.set_notices_failure(None);

        // A service without the routes.
        server.set_notices_supported(false);
        assert_eq!(svc.read_notices().unwrap(), NoticesEndpoint::Unsupported);
        assert_eq!(
            svc.mark_notices_read(2).unwrap(),
            NoticesEndpoint::Unsupported
        );
        server.set_notices_supported(true);

        // A refused session.
        server.expire_token(&svc.current_token().unwrap());
        let err = svc.read_notices().expect_err("refused session");
        assert_eq!(
            (err.code, err.status),
            (AccountErrorCode::Unauthorized, Some(401))
        );
    }

    #[test]
    fn preference_sync_lww_future_clock_clamping_and_404_unsupported() {
        use serde_json::json;
        use std::collections::BTreeMap;

        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        server.set_server_clock(Some("2026-11-02T12:00:00.000Z"));

        let tmp_a = TempDir::new().expect("tempdir a");
        let tmp_b = TempDir::new().expect("tempdir b");

        let svc_a = AccountService::new(
            server.config(),
            tmp_a.path(),
            "cc.drifting.next.dev",
            Arc::new(SecretStore::in_memory()),
        )
        .expect("svc a");
        let svc_b = AccountService::new(
            server.config(),
            tmp_b.path(),
            "cc.drifting.next.dev",
            Arc::new(SecretStore::in_memory()),
        )
        .expect("svc b");

        svc_a
            .sign_up_email("Writer", "writer@example.test", "writer-password-123")
            .expect("sign up on device a");
        svc_b
            .sign_in_email("writer@example.test", "writer-password-123")
            .expect("sign in on device b");

        let synced_keys = ["appearance.theme", "editor.font_size", "language.ui_locale"];

        // Device A edits `appearance.theme` with a skewed future client clock (2099),
        // and leaves `editor.font_size` at its untouched default (`UNCHANGED_AT`).
        let mut local_a = BTreeMap::from([
            ("appearance.theme".to_string(), json!("dark")),
            ("editor.font_size".to_string(), json!(17.0)),
            ("language.ui_locale".to_string(), json!("zh-CN")),
        ]);
        let mut ledger_a = PreferenceLedger::default();
        ledger_a.entries.insert(
            "appearance.theme".to_string(),
            PreferenceLedgerEntry {
                changed_at: "2099-01-01T00:00:00.000Z".to_string(),
                pending: true,
            },
        );
        ledger_a.entries.insert(
            "language.ui_locale".to_string(),
            PreferenceLedgerEntry {
                changed_at: "2026-11-02T11:50:00.000Z".to_string(),
                pending: true,
            },
        );

        let out_a = svc_a
            .sync_preferences(&synced_keys, &local_a, &ledger_a)
            .expect("sync device a");
        assert!(out_a.supported);
        // Server clamped Device A's 2099 timestamp to server clock 2026-11-02T12:00:00.000Z.
        assert_eq!(
            out_a.ledger.entries["appearance.theme"].changed_at,
            "2026-11-02T12:00:00.000Z"
        );
        assert!(!out_a.ledger.entries["appearance.theme"].pending);
        ledger_a = out_a.ledger;

        // Advance server clock to 12:05. Device B modifies `appearance.theme` to `"light"` at 12:04
        // and `editor.font_size` to `20.0` at 12:04, while leaving `language.ui_locale` untouched.
        server.set_server_clock(Some("2026-11-02T12:05:00.000Z"));
        let local_b = BTreeMap::from([
            ("appearance.theme".to_string(), json!("light")),
            ("editor.font_size".to_string(), json!(20.0)),
            ("language.ui_locale".to_string(), json!(null)),
        ]);
        let mut ledger_b = PreferenceLedger::default();
        ledger_b.entries.insert(
            "appearance.theme".to_string(),
            PreferenceLedgerEntry {
                changed_at: "2026-11-02T12:04:00.000Z".to_string(),
                pending: true,
            },
        );
        ledger_b.entries.insert(
            "editor.font_size".to_string(),
            PreferenceLedgerEntry {
                changed_at: "2026-11-02T12:04:00.000Z".to_string(),
                pending: true,
            },
        );

        let out_b = svc_b
            .sync_preferences(&synced_keys, &local_b, &ledger_b)
            .expect("sync device b");
        assert!(out_b.supported);
        // Device B receives Device A's `language.ui_locale = "zh-CN"`, and pushes its newer `appearance.theme = "light"` and `editor.font_size = 20.0`.
        assert_eq!(
            out_b.applied.get("language.ui_locale"),
            Some(&json!("zh-CN"))
        );
        assert!(out_b.pushed_keys.contains(&"appearance.theme".to_string()));
        assert!(out_b.pushed_keys.contains(&"editor.font_size".to_string()));

        // Device A syncs again and receives Device B's `"light"` theme and `20.0` font size.
        let out_a2 = svc_a
            .sync_preferences(&synced_keys, &local_a, &ledger_a)
            .expect("sync device a second round");
        for (k, v) in &out_a2.applied {
            local_a.insert(k.clone(), v.clone());
        }
        assert_eq!(local_a["appearance.theme"], json!("light"));
        assert_eq!(local_a["editor.font_size"], json!(20.0));
        assert_eq!(local_a["language.ui_locale"], json!("zh-CN"));

        // When the server returns 404 Not Found on `/api/account/v1/preferences`, sync succeeds
        // with `supported == false` and does not error.
        server.set_preferences_supported(false);
        let out_unsupported = svc_a
            .sync_preferences(&synced_keys, &local_a, &out_a2.ledger)
            .expect("404 must not error");
        assert!(!out_unsupported.supported);
        assert!(out_unsupported.applied.is_empty());
    }

    /// ACC-011: the device keeps what one account chose when another signs in
    /// on it, but none of it is written into that account; what is changed
    /// under it is.
    #[test]
    fn what_one_account_chose_is_not_written_into_the_next() {
        use serde_json::json;
        use std::collections::BTreeMap;

        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let device = || {
            let tmp = TempDir::new().expect("tempdir");
            let svc = AccountService::new(
                server.config(),
                tmp.path(),
                "cc.drifting.next.dev",
                Arc::new(SecretStore::in_memory()),
            )
            .expect("svc");
            (svc, tmp)
        };
        let keys = ["theme", "size", "indent"];
        let local = |theme: &str, size: i32| {
            BTreeMap::from([
                ("theme".to_string(), json!(theme)),
                ("size".to_string(), json!(size)),
                ("indent".to_string(), json!(2)),
            ])
        };
        let change = |ledger: &mut PreferenceLedger, key: &str, at: &str| {
            ledger.entries.insert(
                key.into(),
                PreferenceLedgerEntry {
                    changed_at: at.into(),
                    pending: true,
                },
            );
        };
        let (shared, _dir) = device();
        shared
            .sign_up_email("甲", "first@example.test", "first-password-123")
            .expect("sign up");
        let mut ledger = PreferenceLedger::default();
        change(&mut ledger, "theme", "2026-11-01T08:00:00.000Z");
        change(&mut ledger, "size", "2026-11-01T08:00:00.000Z");
        let first = shared
            .sync_preferences(&keys, &local("dark", 23), &ledger)
            .expect("the first account");
        assert_eq!(
            server.preferences_for("first@example.test")["theme"].value,
            json!("dark")
        );
        shared.sign_out().expect("sign out");

        shared
            .sign_up_email("乙", "second@example.test", "second-password-123")
            .expect("sign up");
        let mut ledger = first.ledger;
        for _ in 0..2 {
            let second = shared
                .sync_preferences(&keys, &local("dark", 23), &ledger)
                .expect("the second account");
            assert!(!second.applied.contains_key("theme"), "it keeps its look");
            ledger = second.ledger;
        }
        let bag = server.preferences_for("second@example.test");
        assert_eq!(bag.keys().collect::<Vec<_>>(), ["indent"]);

        change(&mut ledger, "size", "2026-11-02T08:00:00.000Z");
        let own = shared
            .sync_preferences(&keys, &local("dark", 20), &ledger)
            .expect("the second account's own choice");
        assert_eq!(own.pushed_keys, ["size"]);
        let (fresh, _dir) = device();
        fresh
            .sign_in_email("second@example.test", "second-password-123")
            .expect("sign in");
        let elsewhere = fresh
            .sync_preferences(&keys, &local("system", 17), &PreferenceLedger::default())
            .expect("its other device");
        assert_eq!(elsewhere.applied["size"], json!(20));
        assert!(!elsewhere.applied.contains_key("theme"));
        // That one's untouched theme is the account's now, here too.
        let here = shared
            .sync_preferences(&keys, &local("dark", 20), &own.ledger)
            .expect("the shared device again");
        assert_eq!(here.applied["theme"], json!("system"));
        assert!(here.ledger.inherited.is_empty());
    }

    /// M37 with another client's names in the bag (the 0.1 client's,
    /// `m10-import.md` 「0.1 的设置、快捷键和工作记忆」): its value stands in
    /// only for a key that holds no change, the newest change still wins,
    /// and its own entries are never written.
    #[test]
    fn another_clients_value_stands_in_for_a_key_without_a_change_and_is_left_alone() {
        use serde_json::json;
        use std::collections::BTreeMap;

        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        server.set_server_clock(Some("2026-11-21T12:00:00.000Z"));
        let tmp = TempDir::new().expect("tempdir");
        let svc = AccountService::new(
            server.config(),
            tmp.path(),
            "cc.drifting.next.dev",
            Arc::new(SecretStore::in_memory()),
        )
        .expect("svc");
        svc.sign_up_email("Writer", "adopt@example.test", "adopt-password-123")
            .expect("sign up");
        let origin = server.origin();
        let token = svc.current_token().expect("token");
        let write = |key: &str, value: serde_json::Value, at: &str| PreferenceWrite {
            key: key.into(),
            value,
            changed_at: at.into(),
        };
        let october = "2026-10-01T08:00:00.000Z";
        // What the other client wrote under its own names, and a seed and a
        // real change of this client's.
        svc.client()
            .put_preferences(
                &origin,
                &token,
                &[
                    write("old.theme", json!("dark"), october),
                    write("old.size", json!(19), october),
                    write("old.width", json!(840), UNCHANGED_AT),
                    write("old.spacing", json!(2.0), october),
                    write("theme", json!("system"), UNCHANGED_AT),
                    write("spacing", json!(1.2), "2026-11-01T08:00:00.000Z"),
                ],
            )
            .expect("seed the bag");
        let theirs = |bag: &BTreeMap<String, RemotePreference>| -> String {
            serde_json::to_string(
                &bag.iter()
                    .filter(|(k, _)| k.starts_with("old."))
                    .collect::<BTreeMap<_, _>>(),
            )
            .unwrap()
        };
        let before = theirs(&server.preferences_for("adopt@example.test"));
        let adopt = |key: &str, bag: &BTreeMap<String, RemotePreference>| {
            bag.get(&format!("old.{key}")).cloned()
        };
        let keys = ["theme", "size", "width", "spacing"];
        let local = BTreeMap::from([
            ("theme".to_string(), json!("system")),
            ("size".to_string(), json!(22)),
            ("width".to_string(), json!(720)),
            ("spacing".to_string(), json!(1.0)),
        ]);
        let mut ledger = PreferenceLedger::default();
        ledger.entries.insert(
            "size".into(),
            PreferenceLedgerEntry {
                changed_at: "2026-11-20T08:00:00.000Z".into(),
                pending: true,
            },
        );
        let out = svc
            .sync_preferences_adopting(&keys, &local, &ledger, &adopt)
            .expect("sync");
        assert!(out.supported);
        // A seed loses to the other client's change; a newer change here
        // wins; an untouched seed of theirs is no change; a change of ours
        // is never replaced.
        assert_eq!(out.applied.get("theme"), Some(&json!("dark")));
        assert_eq!(out.ledger.entries["theme"].changed_at, october);
        assert!(!out.applied.contains_key("size"));
        assert!(!out.applied.contains_key("width"));
        assert_eq!(out.applied.get("spacing"), Some(&json!(1.2)));
        let bag = server.preferences_for("adopt@example.test");
        assert_eq!(bag["theme"].value, json!("dark"));
        assert_eq!(bag["theme"].changed_at, october);
        assert_eq!(bag["size"].value, json!(22));
        assert_eq!(bag["width"].value, json!(720));
        assert_eq!(
            theirs(&bag),
            before,
            "the other client's entries as they were"
        );

        // Taken once: a later change of theirs is no longer adopted, the key
        // holds a change now.
        svc.client()
            .put_preferences(
                &origin,
                &token,
                &[write(
                    "old.theme",
                    json!("light"),
                    "2026-11-10T08:00:00.000Z",
                )],
            )
            .expect("a later change of theirs");
        let mut local = local;
        local.insert("theme".into(), json!("dark"));
        let again = svc
            .sync_preferences_adopting(&keys, &local, &out.ledger, &adopt)
            .expect("sync again");
        assert_eq!(again.applied.get("theme"), Some(&json!("dark")));
        assert_eq!(
            server.preferences_for("adopt@example.test")["theme"].value,
            json!("dark")
        );
    }
}
