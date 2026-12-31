//! News of a newer version for an app that does not install one itself: the
//! Android package, which no store updates either.
//!
//! The app learns that there is a newer version and opens the page it is
//! given out on; the author installs it. Android takes it over the old one
//! only when both are signed with the same key, so nothing is verified here,
//! but the page has to be one of ours ([`is_ours`]).
//!
//! It reads [`ANDROID_ENDPOINT`], a file of its own beside `update.json`,
//! which may name the desktop's three platforms only (the 0.1 updater stops
//! at a manifest that lacks its own; docs/rust-rewrite/release-handover.md):
//!
//! ```json
//! { "version": "0.2.1", "url": "https://github.com/chihumyum/Drifting/releases/…" }
//! ```
//!
//! `script/bundle-android --release-identity` writes it with the package. A
//! release without an Android package has none, which is no error: there is
//! nothing newer for a phone then.

use semver::Version;
use serde::Deserialize;

use super::fetch::{self, Fetch, FetchError};
use super::manifest::{self, ManifestError, UrlPolicy};
use super::{DEV_MANIFEST_ENV, UpdateError, UpdateFetch};
use crate::identity::Identity;

/// Published with the first Android package: never rename.
pub const ANDROID_ENDPOINT: &str =
    "https://github.com/chihumyum/Drifting/releases/latest/download/android.json";

/// Where a new version may be given out: the repository's own pages and
/// files, and the product's site.
const OURS: [&str; 2] = [
    "https://github.com/chihumyum/Drifting/releases/",
    "https://drifting.cc/",
];

/// A newer version, and the page to get it from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub version: Version,
    pub url: String,
}

#[derive(Deserialize)]
struct News {
    version: String,
    url: String,
}

pub struct Pages<F> {
    endpoint: String,
    current: Version,
    policy: UrlPolicy,
    fetch: F,
}

impl Pages<UpdateFetch> {
    /// What this build asks. A development build asks only where
    /// [`DEV_MANIFEST_ENV`] points, on this machine too.
    pub fn for_build(identity: &Identity, current: &str) -> Result<Self, UpdateError> {
        let current = Version::parse(current)
            .map_err(|_| UpdateError::Unavailable("this build's version is not SemVer"))?;
        let (endpoint, policy) = if identity.is_release() {
            (ANDROID_ENDPOINT.to_owned(), UrlPolicy::Https)
        } else {
            let named = std::env::var(DEV_MANIFEST_ENV).ok();
            let named = named
                .filter(|v| !v.is_empty())
                .ok_or(UpdateError::Unavailable(
                    "development builds look for updates only in a local test manifest",
                ))?;
            (named, UrlPolicy::AllowLocal)
        };
        let agent = format!("Drifting/{current}");
        let fetch = UpdateFetch::new(policy, &agent, fetch::STALL_TIMEOUT)?;
        Ok(Self::new(endpoint, current, policy, fetch))
    }
}

impl<F: Fetch> Pages<F> {
    pub fn new(endpoint: String, current: Version, policy: UrlPolicy, fetch: F) -> Self {
        Self {
            endpoint,
            current,
            policy,
            fetch,
        }
    }

    /// The newer version there is, if any.
    pub fn check(&self) -> Result<Option<Page>, UpdateError> {
        let bytes = match self.fetch.get(&self.endpoint, manifest::MAX_MANIFEST_BYTES) {
            Err(FetchError::Status(404)) => return Ok(None),
            read => read?,
        };
        let news: News = serde_json::from_slice(&bytes)
            .map_err(|error| ManifestError::Json(error.to_string()))?;
        let version = Version::parse(news.version.trim())
            .map_err(|_| ManifestError::Version(news.version.clone()))?;
        if version <= self.current {
            return Ok(None);
        }
        if !is_ours(&news.url) && self.policy == UrlPolicy::Https {
            return Err(ManifestError::Url(news.url).into());
        }
        Ok(Some(Page {
            version,
            url: news.url,
        }))
    }
}

/// Whether the browser may be sent there.
fn is_ours(url: &str) -> bool {
    OURS.iter().any(|ours| url.starts_with(ours)) && url.chars().all(|c| c.is_ascii_graphic())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::super::Problem;
    use super::super::fetch::Progress;
    use super::*;

    /// Answers every request with one thing.
    struct Says(Result<&'static str, u16>);

    impl Fetch for Says {
        fn download(
            &self,
            url: &str,
            sink: &mut dyn Write,
            _limit: u64,
            _progress: &mut dyn FnMut(Progress),
        ) -> Result<u64, FetchError> {
            assert_eq!(url, ANDROID_ENDPOINT);
            let text = self.0.map_err(FetchError::Status)?;
            sink.write_all(text.as_bytes())?;
            Ok(text.len() as u64)
        }
    }

    fn check(answer: Result<&'static str, u16>) -> Result<Option<Page>, UpdateError> {
        let current = Version::parse("0.2.1").unwrap();
        Pages::new(
            ANDROID_ENDPOINT.into(),
            current,
            UrlPolicy::Https,
            Says(answer),
        )
        .check()
    }

    #[test]
    fn only_a_newer_version_is_news() {
        let page = "https://github.com/chihumyum/Drifting/releases/tag/v0.3.0";
        let newer = check(Ok(
            r#"{"version":"0.3.0","url":"https://github.com/chihumyum/Drifting/releases/tag/v0.3.0"}"#,
        ));
        assert_eq!(
            newer.unwrap(),
            Some(Page {
                version: Version::parse("0.3.0").unwrap(),
                url: page.into()
            })
        );
        for same_or_older in [
            r#"{"version":"0.2.1","url":"https://drifting.cc/"}"#,
            r#"{"version":"0.2.0","url":"https://drifting.cc/"}"#,
        ] {
            assert_eq!(check(Ok(same_or_older)).unwrap(), None);
        }
    }

    #[test]
    fn a_release_without_an_android_package_is_no_news() {
        assert_eq!(check(Err(404)).unwrap(), None);
        assert_eq!(check(Err(503)).unwrap_err().problem(), Problem::Server);
        assert_eq!(check(Ok("<html>")).unwrap_err().problem(), Problem::Server);
    }

    #[test]
    fn nobody_is_sent_to_a_page_that_is_not_ours() {
        for (elsewhere, ours) in [
            ("https://example.com/Drifting.apk", false),
            ("http://drifting.cc/", false),
            ("https://drifting.cc.example.com/", false),
            ("https://github.com/someone/Drifting/releases/", false),
            ("https://drifting.cc/ \n", false),
            ("https://drifting.cc/#download", true),
        ] {
            assert_eq!(is_ours(elsewhere), ours, "{elsewhere:?}");
        }
        let elsewhere = check(Ok(
            r#"{"version":"0.3.0","url":"https://example.com/Drifting.apk"}"#,
        ));
        assert_eq!(elsewhere.unwrap_err().problem(), Problem::Server);
    }

    #[test]
    fn it_is_not_the_desktops_manifest() {
        assert_ne!(ANDROID_ENDPOINT, super::super::RELEASE_ENDPOINT);
        assert_ne!(ANDROID_ENDPOINT, super::super::LEGACY_ENDPOINT);
        if std::env::var_os(DEV_MANIFEST_ENV).is_none() {
            assert!(Pages::for_build(&crate::identity::DEVELOPMENT, "0.2.0").is_err());
        }
        assert!(Pages::for_build(&crate::identity::RELEASE, "0.2.0").is_ok());
    }
}
