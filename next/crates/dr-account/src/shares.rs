//! What 0.1 shared as links (share link v1, `docs/share-links.md`): this
//! client lists them and stops them, and shares nothing new.
//!
//! - `GET /api/share/v1/shares` — the account's links;
//! - `DELETE /api/share/v1/shares/{id}` — one of them no longer opens.

use serde::Deserialize;

use crate::client::AccountError;
use crate::endpoint::HostedOrigin;
use crate::profile::AccountErrorCode;

pub const SHARES_PATH: &str = "/api/share/v1/shares";

/// One link of the account's, still open to whoever has it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub id: String,
    /// The link's own part of its address.
    pub token: String,
    /// The project it was shared from (0.1's id, which an import keeps).
    pub project_id: String,
    pub title: String,
}

impl Share {
    /// Its page, which the service itself serves.
    #[must_use]
    pub fn url(&self, origin: &HostedOrigin) -> String {
        let token: String = url::form_urlencoded::byte_serialize(self.token.as_bytes()).collect();
        origin.endpoint(&format!("/s/{token}"))
    }
}

/// Where `id` is stopped; `None` for an id that would name another route.
pub(crate) fn share_path(id: &str) -> Option<String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    (!id.is_empty() && id.chars().all(plain)).then(|| format!("{SHARES_PATH}/{id}"))
}

pub(crate) fn parse_shares(body: &str) -> Result<Vec<Share>, AccountError> {
    #[derive(Deserialize)]
    struct Shares {
        shares: Vec<Share>,
    }
    serde_json::from_str::<Shares>(body)
        .map(|answer| answer.shares)
        .map_err(|_| unread())
}

/// Only the service's own word is a stopped link.
pub(crate) fn parse_stopped(body: &str) -> Result<(), AccountError> {
    #[derive(Deserialize)]
    struct Stopped {
        status: String,
    }
    match serde_json::from_str::<Stopped>(body) {
        Ok(answer) if answer.status == "deleted" => Ok(()),
        _ => Err(unread()),
    }
}

fn unread() -> AccountError {
    AccountError::new(
        AccountErrorCode::Unknown,
        "the answer about shared links could not be read",
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dr_platform::SecretStore;
    use tempfile::TempDir;

    use super::*;
    use crate::AccountService;
    use crate::fake_server::FakeAuthServer;

    /// SFP-035: the account's links are listed, and one that is stopped opens
    /// for nobody; a stop the service did not confirm is an error.
    #[test]
    fn links_are_listed_and_stopped() {
        let server = FakeAuthServer::start();
        server.set_require_signup_verification(false);
        let data = TempDir::new().unwrap();
        let service = AccountService::new(
            server.config(),
            data.path(),
            "cc.drifting.next.dev",
            Arc::new(SecretStore::in_memory()),
        )
        .unwrap();
        assert!(service.shares().is_err(), "signed out");
        service
            .sign_up_email("林昭", "lin@example.test", "correct-horse-battery")
            .unwrap();
        assert_eq!(service.shares().unwrap(), []);
        server.add_share("lin@example.test", "synthetic-project", "第一章");
        server.add_share("lin@example.test", "synthetic-project", "第二章");
        server.add_share("other@example.test", "synthetic-other", "别人的");
        let shares = service.shares().unwrap();
        let titles: Vec<_> = shares.iter().map(|share| share.title.as_str()).collect();
        assert_eq!(titles, ["第一章", "第二章"]);
        let origin = server.config();
        let page = shares[0].url(origin.origin().unwrap());
        assert!(page.ends_with(&format!("/s/{}", shares[0].token)), "{page}");

        let path = format!("{SHARES_PATH}/{}", shares[0].id);
        server.fail_route(&path, Some((500, "INTERNAL_SERVER_ERROR", "fault")));
        assert!(service.stop_share(&shares[0].id).is_err());
        assert!(server.share_opens(&shares[0].token));
        server.fail_route(&path, None);
        service.stop_share(&shares[0].id).unwrap();
        assert!(!server.share_opens(&shares[0].token));
        assert!(server.share_opens(&shares[1].token));
        assert_eq!(service.shares().unwrap().len(), 1);
        // Stopped on another device meanwhile: it is stopped all the same.
        service.stop_share(&shares[0].id).unwrap();
        assert!(service.stop_share("../inbox").is_err());

        // A service that shares nothing has nothing to list.
        server.fail_route(SHARES_PATH, Some((404, "NOT_FOUND", "")));
        assert_eq!(service.shares().unwrap(), []);
    }
}
