//! Which country's App Store this iPhone's account is in.
//!
//! In mainland China's the app has no Agent: Apple asks who offers generative
//! AI there for papers Drifting does not have, and the answer given in App
//! Store Connect is that the feature is not offered there. That answer is
//! about the store, so the account's store decides, not where the phone is
//! or what region its settings name; those only stand in until the store has
//! ever answered. An account once seen elsewhere settles it: the Agent stays
//! when the account goes back (docs/rust-rewrite/phone-ios.md).
//!
//! Every other platform has the Agent: nothing but the App Store asks.

/// Mainland China in the App Store's codes (ISO 3166-1 alpha-3).
const MAINLAND: &str = "CHN";
/// The same in a region setting's (ISO 3166-1 alpha-2).
const MAINLAND_REGION: &str = "CN";

/// Whether the app has the Agent: `store` is the country the App Store named
/// last (now, or kept from an earlier run), `region` the one in the phone's
/// settings.
pub fn has_agent(store: Option<&str>, region: Option<&str>) -> bool {
    match store {
        Some(store) => !store.eq_ignore_ascii_case(MAINLAND),
        None => !region.is_some_and(|region| region.eq_ignore_ascii_case(MAINLAND_REGION)),
    }
}

/// Whether `kept`, the country the store named last, settles it: the app was
/// in another country's store on this phone, and keeps the Agent from then
/// on, whatever store the account is in later.
pub fn settled(kept: Option<&str>) -> bool {
    kept.is_some_and(|kept| has_agent(Some(kept), None))
}

/// What decides in this build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// The App Store: every build that came from it.
    Store,
    /// This country, whatever the store says.
    Country(String),
    /// Nobody: the Agent is there.
    Nobody,
}

/// A development build's own choice: `store` asks the App Store as a release
/// does, a country's code (`CHN`) stands for its answer. Without it the Agent
/// is there wherever the phone's account is, so it can be worked on.
pub const STORE_ENV: &str = "DRIFTING_STOREFRONT";

/// Who is asked: a release build takes no word from the environment.
pub fn asked() -> Asked {
    asked_with(
        crate::identity::RELEASE_BUILD,
        std::env::var(STORE_ENV).ok().as_deref(),
    )
}

fn asked_with(release: bool, env: Option<&str>) -> Asked {
    match env.map(str::trim).filter(|env| !env.is_empty()) {
        _ if release => Asked::Store,
        Some(env) if env.eq_ignore_ascii_case("store") => Asked::Store,
        Some(country) => Asked::Country(country.to_ascii_uppercase()),
        None => Asked::Nobody,
    }
}

#[cfg(target_os = "ios")]
pub use ios::{region, store};

#[cfg(target_os = "ios")]
mod ios {
    use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
    use objc2_foundation::{NSLocale, NSString};

    // The classes below are looked up by name; this puts the framework that
    // has them in the app.
    #[link(name = "StoreKit", kind = "framework")]
    unsafe extern "C" {}

    /// The country of the App Store this phone's account is in, in three
    /// letters. `None` while nobody is signed in there or the store has not
    /// been heard of yet. Waits for the store: never on the main thread.
    ///
    /// StoreKit's newer name for it (`Storefront.current`) is Swift's alone.
    pub fn store() -> Option<String> {
        objc2::rc::autoreleasepool(|_| {
            // SAFETY: both are class and instance getters that take nothing,
            // in StoreKit since iOS 13 and callable from any thread.
            let front: Option<Retained<AnyObject>> = unsafe {
                let queue: Retained<AnyObject> = msg_send![class!(SKPaymentQueue), defaultQueue];
                msg_send![&*queue, storefront]
            };
            // SAFETY: `SKStorefront.countryCode`, a string that is never nil.
            let code: Retained<NSString> = unsafe { msg_send![&*front?, countryCode] };
            Some(code.to_string()).filter(|code| !code.is_empty())
        })
    }

    /// The region in the phone's settings, in two letters.
    #[allow(deprecated)] // `regionCode`, its new name, is iOS 17's.
    pub fn region() -> Option<String> {
        let code = NSLocale::currentLocale().countryCode()?;
        Some(code.to_string()).filter(|code| !code.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_mainland_chinas_store_is_without_the_agent() {
        assert!(!has_agent(Some("CHN"), None));
        for store in ["USA", "HKG", "MAC", "TWN", "SGP", "JPN"] {
            assert!(has_agent(Some(store), None), "{store}");
        }
    }

    #[test]
    fn the_store_outweighs_the_phones_region() {
        assert!(has_agent(Some("USA"), Some("CN")));
        assert!(!has_agent(Some("CHN"), Some("US")));
    }

    #[test]
    fn another_countrys_store_settles_it_and_mainland_chinas_does_not() {
        assert!(settled(Some("USA")) && settled(Some("HKG")));
        assert!(!settled(Some("CHN")));
        assert!(!settled(None), "nothing heard yet");
    }

    #[test]
    fn the_region_stands_in_until_the_store_has_answered() {
        assert!(!has_agent(None, Some("CN")));
        assert!(has_agent(None, Some("US")));
        assert!(has_agent(None, Some("HK")));
        assert!(has_agent(None, None));
    }

    #[test]
    fn a_release_asks_the_store_whatever_the_environment_says() {
        assert_eq!(asked_with(true, None), Asked::Store);
        assert_eq!(asked_with(true, Some("USA")), Asked::Store);
        assert_eq!(asked_with(false, None), Asked::Nobody);
        assert_eq!(asked_with(false, Some(" ")), Asked::Nobody);
        assert_eq!(asked_with(false, Some("store")), Asked::Store);
        assert_eq!(asked_with(false, Some("chn")), Asked::Country("CHN".into()));
    }
}
