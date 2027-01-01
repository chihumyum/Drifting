//! Deleting the account (account deletion v1, the service's
//! `docs/account-deletion-v1.md`).
//!
//! - `POST /api/account/v1/deletion/code` mails the account a six-digit code;
//! - `POST /api/account/v1/deletion` with that code deletes the account, at once
//!   and whole;
//! - `POST /api/account/v1/deletion/status` says, without a session, whether an
//!   account id is one that was deleted. A 401 alone cannot tell: the session may
//!   simply have run out.
//!
//! A service without these routes answers 404 to the first
//! ([`AccountErrorCode::DeletionUnsupported`]); a status it cannot give is never
//! taken for a deletion.

use std::time::Duration;

use serde::Deserialize;

use crate::client::AccountError;
use crate::profile::AccountErrorCode;

pub const DELETION_CODE_PATH: &str = "/api/account/v1/deletion/code";
pub const DELETION_PATH: &str = "/api/account/v1/deletion";
pub const DELETION_STATUS_PATH: &str = "/api/account/v1/deletion/status";

/// The days until the service's backups no longer hold a deleted account, as the
/// dialog, `PRIVACY.md` and the service's own text say it.
pub const BACKUP_DAYS: u32 = 40;

/// Deleting an account with many books takes the service longer than the usual
/// request; cut off, the answer would be asked for again anyway.
pub(crate) const DELETE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Deserialize)]
struct Deleted {
    deleted: bool,
}

/// `{ "deleted": … }`; anything else is no answer.
pub(crate) fn parse_deleted(body: &str) -> Result<bool, AccountError> {
    serde_json::from_str::<Deleted>(body)
        .map(|answer| answer.deleted)
        .map_err(|_| {
            AccountError::new(
                AccountErrorCode::Unknown,
                "the account deletion answer could not be read",
            )
        })
}

/// A 404 on the way to a deletion is a service that does not offer it.
pub(crate) fn unsupported(error: AccountError) -> AccountError {
    if error.status == Some(404) {
        AccountError {
            code: AccountErrorCode::DeletionUnsupported,
            ..error
        }
    } else {
        error
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use dr_platform::SecretStore;
    use dr_store::{Library, LibraryOptions};
    use tempfile::TempDir;

    use super::*;
    use crate::fake_server::FakeAuthServer;
    use crate::{
        AccountService, AccountState, HOSTED_PROFILE_FILE, LIBRARIES_FILE, LibraryRegistry, MoveIn,
        SessionStatus, account_library_rel_path,
    };

    const LIN: &str = "lin@example.test";
    const PASSWORD: &str = "correct-horse-battery";

    /// A device: its data folder and its keychain, which outlive the app.
    struct Device {
        data: TempDir,
        secrets: Arc<SecretStore>,
    }

    impl Device {
        fn new() -> Self {
            Self {
                data: TempDir::new().unwrap(),
                secrets: Arc::new(SecretStore::in_memory()),
            }
        }

        fn start(&self, server: &FakeAuthServer) -> AccountService {
            AccountService::new(
                server.config(),
                self.data.path(),
                "cc.drifting.next.dev",
                self.secrets.clone(),
            )
            .unwrap()
        }

        fn registry(&self) -> LibraryRegistry {
            LibraryRegistry::load_or_init(self.data.path()).unwrap()
        }

        fn local_dir(&self) -> PathBuf {
            self.data.path().join("library")
        }
    }

    fn server() -> FakeAuthServer {
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        server
    }

    fn write_book(dir: &Path, book: &str) {
        let lib = Library::open(dir, LibraryOptions::new("0.2.0-test")).unwrap();
        lib.register(&format!("book:{book}"), "book", Some(book))
            .unwrap();
    }

    fn books(dir: &Path) -> Vec<String> {
        let lib = Library::open(dir, LibraryOptions::new("0.2.0-test")).unwrap();
        lib.docs(None, Some("book"))
            .unwrap()
            .into_iter()
            .filter_map(|d| d.book_id)
            .collect()
    }

    /// `device` with a book in its local library, signed up as `email` with a book in
    /// the account's.
    fn signed_up(
        device: &Device,
        server: &FakeAuthServer,
        email: &str,
        book: &str,
    ) -> (AccountService, AccountState) {
        let service = device.start(server);
        if !device.local_dir().join("library.sqlite").exists() {
            write_book(&device.local_dir(), "before");
        }
        service.sign_up_email("Lin", email, PASSWORD).unwrap();
        let state = service.state();
        assert_eq!(state.status, SessionStatus::Connected);
        write_book(&state.active_library_dir, book);
        (service, state)
    }

    fn id(state: &AccountState) -> String {
        state.user.as_ref().unwrap().id.clone()
    }

    /// Signed out, and the account's library is the local one with its book; the one
    /// there was before waits to be moved in.
    fn assert_books_kept(device: &Device, state: &AccountState, before: &AccountState) {
        assert_eq!(state.status, SessionStatus::SignedOut);
        assert_eq!(state.user, None);
        assert!(!state.is_account_library);
        assert_eq!(state.active_library_dir, before.active_library_dir);
        let registry = device.registry();
        let path = account_library_rel_path(&id(before));
        assert!(registry.is_active_local());
        assert_eq!(
            registry.local_library_dir(device.data.path()),
            before.active_library_dir
        );
        assert_eq!(registry.entries.len(), 1);
        assert!(registry.is_closed(&id(before)));
        assert_eq!(registry.settling.forget, [path]);
        assert_eq!(
            registry.settling.move_in,
            [MoveIn {
                path: "library".into(),
                ..MoveIn::default()
            }]
        );
        assert_eq!(books(&state.active_library_dir), ["mine"]);
        assert_eq!(books(&device.local_dir()), ["before"]);
    }

    #[test]
    fn the_mailed_code_deletes_the_account_and_its_library_becomes_the_local_one() {
        let server = server();
        let device = Device::new();
        let (service, before) = signed_up(&device, &server, LIN, "mine");

        service.request_deletion_code().unwrap();
        let code = server.last_deletion_code_for(LIN).unwrap();
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for _ in 0..4 {
            let err = service.delete_account(wrong).unwrap_err();
            assert_eq!(err.code, AccountErrorCode::InvalidOtp);
        }
        assert_eq!(service.state(), before, "a wrong code changes nothing");
        let state = service.delete_account(&format!(" {code} ")).unwrap();
        assert_books_kept(&device, &state, &before);
        assert_eq!(service.current_token(), None);
        assert!(!device.data.path().join(HOSTED_PROFILE_FILE).exists());
        assert!(
            !device.registry().tell_closed,
            "the author did it here and saw it"
        );
        // A sync under way hears only now that its session is no more: there
        // is no account to sign in to again (X-w1-7).
        assert_eq!(service.session_refused(), state);
        assert_eq!(service.state(), state);

        // Nothing is left to sign in to, and the next start opens the same library.
        assert_eq!(
            service.sign_in_email(LIN, PASSWORD).unwrap_err().code,
            AccountErrorCode::InvalidCredentials
        );
        let again = device.start(&server);
        assert_eq!(again.bootstrap(), again.state());
        assert_books_kept(&device, &again.state(), &before);
    }

    #[test]
    fn five_guesses_or_ten_minutes_later_the_code_is_over() {
        let server = server();
        let device = Device::new();
        let (service, before) = signed_up(&device, &server, LIN, "mine");
        assert_eq!(
            service.delete_account("123456").unwrap_err().code,
            AccountErrorCode::OtpExpired,
            "no code was asked for"
        );
        service.request_deletion_code().unwrap();
        let code = server.last_deletion_code_for(LIN).unwrap();
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for _ in 0..5 {
            service.delete_account(wrong).unwrap_err();
        }
        assert_eq!(
            service.delete_account(&code).unwrap_err().code,
            AccountErrorCode::OtpExpired
        );
        service.request_deletion_code().unwrap();
        let code = server.last_deletion_code_for(LIN).unwrap();
        server.expire_deletion_codes();
        assert_eq!(
            service.delete_account(&code).unwrap_err().code,
            AccountErrorCode::OtpExpired
        );
        assert_eq!(service.state(), before);
        assert!(device.registry().settling.is_done());
    }

    /// The deletion happened; the connection broke before the answer.
    #[test]
    fn a_deletion_whose_answer_was_lost_is_still_a_deletion() {
        let server = server();
        let device = Device::new();
        let (service, before) = signed_up(&device, &server, LIN, "mine");
        service.request_deletion_code().unwrap();
        let code = server.last_deletion_code_for(LIN).unwrap();
        server.lose_deletion_answer();
        let state = service.delete_account(&code).unwrap();
        assert_books_kept(&device, &state, &before);
    }

    #[test]
    fn a_service_without_deletion_is_not_taken_for_a_deletion() {
        let server = server();
        server.set_deletion_supported(false);
        let device = Device::new();
        let (service, before) = signed_up(&device, &server, LIN, "mine");
        assert_eq!(
            service.request_deletion_code().unwrap_err().code,
            AccountErrorCode::DeletionUnsupported
        );
        assert_eq!(
            service.delete_account("123456").unwrap_err().code,
            AccountErrorCode::DeletionUnsupported
        );
        assert_eq!(service.state(), before);
        // A session that ran out on such a service is one to sign in again for.
        server.expire_token(&service.current_token().unwrap());
        assert_eq!(service.bootstrap().status, SessionStatus::NeedsReauth);
        assert_eq!(
            service.state().active_library_dir,
            before.active_library_dir
        );
        assert!(service.state().is_account_library);
        assert!(device.registry().settling.is_done());
    }

    #[test]
    fn refusals_of_the_service_leave_the_account_as_it_is() {
        let server = server();
        let device = Device::new();
        let (service, before) = signed_up(&device, &server, LIN, "mine");
        for (status, code, expected) in [
            (503, "SERVICE_BUSY", AccountErrorCode::ServiceBusy),
            (429, "RATE_LIMITED", AccountErrorCode::RateLimited),
            (500, "INTERNAL", AccountErrorCode::Unknown),
        ] {
            server.fail_route(DELETION_PATH, Some((status, code, "")));
            assert_eq!(service.delete_account("123456").unwrap_err().code, expected);
        }
        for (status, code, expected) in [
            (
                503,
                "MAIL_QUOTA_EXHAUSTED",
                AccountErrorCode::MailQuotaExhausted,
            ),
            (429, "RATE_LIMITED", AccountErrorCode::RateLimited),
        ] {
            server.fail_route(DELETION_CODE_PATH, Some((status, code, "")));
            assert_eq!(service.request_deletion_code().unwrap_err().code, expected);
        }
        assert_eq!(service.state(), before);
    }

    /// 401 alone is a session that ran out, whatever the status question answers but a
    /// plain yes.
    #[test]
    fn an_expired_session_is_not_a_deleted_account() {
        let server = server();
        let device = Device::new();
        let (service, before) = signed_up(&device, &server, LIN, "mine");
        server.expire_token(&service.current_token().unwrap());
        for failure in [None, Some((500, "INTERNAL", "")), Some((200, "", ""))] {
            server.fail_route(DELETION_STATUS_PATH, failure);
            for state in [service.session_refused(), device.start(&server).bootstrap()] {
                assert_eq!(state.status, SessionStatus::NeedsReauth, "{failure:?}");
                assert_eq!(state.active_library_dir, before.active_library_dir);
                assert!(state.is_account_library);
            }
        }
        assert!(device.registry().settling.is_done());
    }

    #[test]
    fn a_session_refused_after_signing_out_asks_nobody_to_sign_in() {
        let server = server();
        let device = Device::new();
        let (service, _) = signed_up(&device, &server, LIN, "mine");
        let state = service.sign_out().unwrap();
        assert_eq!(state.status, SessionStatus::SignedOut);
        assert_eq!(service.session_refused(), state);
        assert_eq!(service.state(), state);
    }

    #[test]
    fn another_device_learns_of_the_deletion_and_keeps_its_books() {
        for running in [true, false] {
            let server = server();
            let device = Device::new();
            let (service, before) = signed_up(&device, &server, LIN, "mine");
            server.delete_account(LIN);
            // Without the network nothing is known, and nothing changes.
            server.set_offline(true);
            assert_eq!(service.bootstrap().status, SessionStatus::Offline);
            assert!(device.registry().settling.is_done());
            server.set_offline(false);
            let state = if running {
                service.session_refused()
            } else {
                drop(service);
                device.start(&server).bootstrap()
            };
            assert_books_kept(&device, &state, &before);
            assert!(device.registry().tell_closed);
            let again = device.start(&server);
            assert_books_kept(&device, &again.bootstrap(), &before);
        }
    }

    /// The app stopped after the library became the local one and before the session
    /// was cleared.
    #[test]
    fn stopped_before_the_session_was_cleared_the_next_start_clears_it() {
        let server = server();
        let device = Device::new();
        let (service, before) = signed_up(&device, &server, LIN, "mine");
        drop(service);
        LibraryRegistry::load_or_init(device.data.path())
            .unwrap()
            .close_account(device.data.path(), &id(&before), false)
            .unwrap();
        let service = device.start(&server);
        assert_books_kept(&device, &service.state(), &before);
        assert_eq!(service.current_token(), None);
        assert!(!device.data.path().join(HOSTED_PROFILE_FILE).exists());
        assert_books_kept(&device, &service.bootstrap(), &before);
    }

    /// The service deleted the account and this device could not write it down (a full
    /// disk): everything here stays as it was, and the next chance finishes it.
    #[test]
    fn a_registry_that_cannot_be_written_loses_nothing_and_is_tried_again() {
        let server = server();
        let device = Device::new();
        let (service, before) = signed_up(&device, &server, LIN, "mine");
        let blocked = device.data.path().join(format!("{LIBRARIES_FILE}.tmp"));
        std::fs::create_dir(&blocked).unwrap();
        service.request_deletion_code().unwrap();
        let code = server.last_deletion_code_for(LIN).unwrap();
        service.delete_account(&code).unwrap_err();
        assert!(service.current_token().is_some());
        assert_eq!(
            device.registry().active_library_dir(device.data.path()),
            before.active_library_dir
        );
        assert_eq!(service.session_refused().status, SessionStatus::NeedsReauth);
        assert_eq!(books(&before.active_library_dir), ["mine"]);

        std::fs::remove_dir(&blocked).unwrap();
        // Pressed once more, the session is gone with the account.
        let state = service.delete_account(&code).unwrap();
        assert_books_kept(&device, &state, &before);
    }

    /// Deleted twice, the second time before the first one's books were all in: what
    /// is in stays noted as in, and nothing is dropped from the way.
    #[test]
    fn a_second_deletion_keeps_what_the_first_left_to_do() {
        let server = server();
        let device = Device::new();
        let (service, first) = signed_up(&device, &server, LIN, "mine");
        service.request_deletion_code().unwrap();
        let code = server.last_deletion_code_for(LIN).unwrap();
        service.delete_account(&code).unwrap();
        LibraryRegistry::update(device.data.path(), |r| {
            r.settling.move_in[0].done.push("before".into());
        })
        .unwrap();

        // The same address signs up again: another account, another library.
        service.sign_up_email("Lin", LIN, PASSWORD).unwrap();
        let second = service.state();
        assert_ne!(second.active_library_dir, first.active_library_dir);
        assert!(books(&second.active_library_dir).is_empty());
        write_book(&second.active_library_dir, "again");
        service.request_deletion_code().unwrap();
        let code = server.last_deletion_code_for(LIN).unwrap();
        let state = service.delete_account(&code).unwrap();

        assert_eq!(state.active_library_dir, second.active_library_dir);
        let settling = device.registry().settling;
        assert_eq!(
            settling.move_in,
            [
                MoveIn {
                    path: "library".into(),
                    done: vec!["before".into()],
                    doing: None,
                },
                MoveIn {
                    path: account_library_rel_path(&id(&first)),
                    ..MoveIn::default()
                },
            ]
        );
        assert_eq!(
            settling.forget,
            [
                account_library_rel_path(&id(&first)),
                account_library_rel_path(&id(&second)),
            ]
        );
    }

    /// Accounts on one device stay apart: somebody else signing in never brings out the
    /// books of an account signed out of here, deleted elsewhere since or not.
    #[test]
    fn a_signed_out_accounts_library_is_left_alone_when_it_was_deleted_elsewhere() {
        let server = server();
        let device = Device::new();
        let (service, lin) = signed_up(&device, &server, LIN, "mine");
        service.sign_out().unwrap();
        let entry = |id: &str| {
            let id = crate::account_library_id(id);
            device.registry().entries.into_iter().find(|e| e.id == id)
        };
        let before = entry(&id(&lin)).unwrap();
        server.delete_account(LIN);

        let (_, zhou) = signed_up(&device, &server, "zhou@example.test", "hers");
        assert_eq!(server.requests_to("POST", DELETION_STATUS_PATH), 0);
        let untouched = || {
            assert_eq!(entry(&id(&lin)).unwrap(), before);
            assert_eq!(books(&lin.active_library_dir), ["mine"]);
            assert_eq!(books(&zhou.active_library_dir), ["hers"]);
            assert_eq!(books(&device.local_dir()), ["before"]);
            assert_eq!(
                device.registry().local_library_dir(device.data.path()),
                device.local_dir()
            );
            assert!(device.registry().settling.is_done());
            assert!(!device.registry().tell_closed);
        };
        untouched();

        // Nor does a leftover session of that account, once its library is not open.
        service.sign_out().unwrap();
        let mut registry = device.registry();
        let dir = registry
            .close_account(device.data.path(), &id(&lin), true)
            .unwrap();
        assert_eq!(dir, device.local_dir());
        untouched();

        // The same address again is another account, with a library of its own.
        service.sign_up_email("Lin", LIN, PASSWORD).unwrap();
        let again = service.state();
        assert_ne!(again.active_library_dir, lin.active_library_dir);
        assert!(books(&again.active_library_dir).is_empty());
        untouched();

        // Only that very account opens it again, should the service still have it.
        let mut registry = device.registry();
        let dir = registry
            .activate_account(device.data.path(), &id(&lin))
            .unwrap();
        assert_eq!(dir, lin.active_library_dir);
        assert!(!registry.is_closed(&id(&lin)));
    }

    /// An id that was said to be deleted and can be signed in to after all never gets
    /// the directory that is the local library now.
    #[test]
    fn an_account_that_is_there_after_all_gets_a_library_of_its_own() {
        let server = server();
        let device = Device::new();
        let (service, before) = signed_up(&device, &server, LIN, "mine");
        service.sign_out().unwrap();
        let mut registry = device.registry();
        registry
            .activate_account(device.data.path(), &id(&before))
            .unwrap();
        registry
            .close_account(device.data.path(), &id(&before), true)
            .unwrap();
        let state = service.sign_in_email(LIN, PASSWORD).unwrap();
        assert_ne!(state.active_library_dir, before.active_library_dir);
        let registry = device.registry();
        assert!(!registry.is_closed(&id(&before)));
        assert_eq!(
            registry.local_library_dir(device.data.path()),
            before.active_library_dir
        );
        let reopened = device.start(&server).bootstrap();
        assert_eq!(reopened.active_library_dir, state.active_library_dir);
    }

    /// A request refused while the author's own deletion waits for its answer is not a
    /// deletion made elsewhere: it waits too.
    #[test]
    fn a_refusal_during_the_authors_own_deletion_waits_for_it() {
        let server = server();
        let device = Device::new();
        let (service, before) = signed_up(&device, &server, LIN, "mine");
        server.delete_account(LIN);
        std::thread::scope(|threads| {
            let deleting = service.deleting.lock().unwrap();
            let refused = threads.spawn(|| service.session_refused());
            std::thread::sleep(Duration::from_millis(200));
            assert!(!refused.is_finished());
            assert_eq!(server.requests_to("POST", DELETION_STATUS_PATH), 0);
            drop(deleting);
            assert_books_kept(&device, &refused.join().unwrap(), &before);
        });
    }

    /// A registry written before there was any deletion reads as before, and one with
    /// nothing to do is written as before.
    #[test]
    fn a_registry_without_a_deletion_is_written_as_it_was() {
        let dir = TempDir::new().unwrap();
        let old = r#"{"version":1,"activeId":"local","entries":[{"id":"local","path":"library","owner":{"kind":"local"},"createdAt":1}]}"#;
        std::fs::write(dir.path().join(LIBRARIES_FILE), old).unwrap();
        let registry = LibraryRegistry::load_or_init(dir.path()).unwrap();
        assert!(registry.settling.is_done() && registry.closed_accounts.is_empty());
        registry.save(dir.path()).unwrap();
        let written: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join(LIBRARIES_FILE)).unwrap())
                .unwrap();
        assert_eq!(
            written,
            serde_json::from_str::<serde_json::Value>(old).unwrap()
        );
    }
}
