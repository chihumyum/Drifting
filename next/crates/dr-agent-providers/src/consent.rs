//! Whom the author has agreed to send their writing to.
//!
//! Every request that can carry the author's words leaves through one place,
//! [`crate::ProviderDriver`], and it asks here first: a recipient the author
//! has not agreed to gets nothing. The set is a parameter of every way to
//! make the driver, so none is made without it, and it starts empty. What
//! asks the author, and where the answer is kept, is `dr-view-agent`'s.
//!
//! A model server on this computer or the local network has no recipient:
//! nothing leaves the author's own machines.
//!
//! While it is [held](Consents::hold), nothing leaves at all, for anybody:
//! the keys here are another account's, and whoever signed in has not said
//! whether to go on with them.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use dr_agent::{ModelErrorCategory, ModelRoute, Provider};

use crate::local::{LocalAddress, Reach};
use crate::{ProviderError, Result};

/// The third party a request goes to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Recipient {
    /// One of the four providers. ChatGPT and the OpenAI API are two
    /// connections, so they are agreed to separately.
    Provider(Provider),
    /// A custom service on the internet, by its `host[:port]`: another path
    /// on the same host is the same recipient.
    Service(String),
}

impl Recipient {
    /// Who `route`'s requests go to; `None` when they stay on this computer
    /// or the local network. A route without a usable address has no answer,
    /// and nothing is sent for it.
    pub fn of(route: &ModelRoute) -> Result<Option<Self>> {
        if route.provider != Provider::Local {
            return Ok(Some(Self::Provider(route.provider)));
        }
        route
            .local
            .as_ref()
            .and_then(|local| LocalAddress::parse(&local.base_url).ok())
            .map(|address| Self::of_address(&address))
            .ok_or_else(|| ProviderError::new(ModelErrorCategory::Unsupported, false))
    }

    pub fn of_address(address: &LocalAddress) -> Option<Self> {
        (address.reach == Reach::Internet).then(|| Self::Service(address.display.clone()))
    }

    /// What it is remembered under.
    pub fn id(&self) -> String {
        match self {
            Self::Provider(provider) => provider.as_str().to_owned(),
            Self::Service(host) => format!("service:{host}"),
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        if let Some(host) = id.strip_prefix("service:") {
            return (!host.is_empty()).then(|| Self::Service(host.to_owned()));
        }
        [
            Provider::Chatgpt,
            Provider::Deepseek,
            Provider::Anthropic,
            Provider::Openai,
        ]
        .into_iter()
        .find(|provider| provider.as_str() == id)
        .map(Self::Provider)
    }
}

/// The recipients agreed to, shared by every clone. Taking one back is seen
/// by the requests already under way.
#[derive(Clone, Debug, Default)]
pub struct Consents {
    agreed: Arc<RwLock<HashSet<Recipient>>>,
    held: Arc<AtomicBool>,
    /// Tests only ([`Consents::everyone`]).
    #[cfg(any(test, feature = "test-support"))]
    everyone: bool,
}

impl Consents {
    /// Nobody.
    pub fn new() -> Self {
        Self::default()
    }

    /// Tests that are about something else: everybody. No product build has
    /// it.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn everyone() -> Self {
        Self {
            everyone: true,
            ..Self::default()
        }
    }

    pub fn agree(&self, recipient: Recipient) {
        self.agreed
            .write()
            .unwrap_or_else(|error| error.into_inner())
            .insert(recipient);
    }

    pub fn withdraw(&self, recipient: &Recipient) {
        self.agreed
            .write()
            .unwrap_or_else(|error| error.into_inner())
            .remove(recipient);
    }

    pub fn has(&self, recipient: &Recipient) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        if self.everyone {
            return true;
        }
        self.agreed
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .contains(recipient)
    }

    /// Nothing is sent, not even what carries none of the author's words,
    /// until it is let go of. What is under way ends.
    pub fn hold(&self, on: bool) {
        self.held.store(on, Ordering::Release);
    }

    /// Whether anything may be sent.
    pub fn open(&self) -> Result<()> {
        if self.held.load(Ordering::Acquire) {
            return Err(ProviderError::new(ModelErrorCategory::Consent, false));
        }
        Ok(())
    }

    /// Whether a request over `route` may carry the author's words.
    pub fn allow(&self, route: &ModelRoute) -> Result<()> {
        self.open()?;
        match Recipient::of(route)? {
            Some(recipient) if !self.has(&recipient) => {
                Err(ProviderError::new(ModelErrorCategory::Consent, false))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dr_agent::{LocalRoute, ThinkingLevel};

    fn custom(base_url: &str) -> ModelRoute {
        ModelRoute {
            provider: Provider::Local,
            model: "m".into(),
            thinking: ThinkingLevel::Off,
            local: Some(LocalRoute {
                server: "s".into(),
                base_url: base_url.into(),
                has_key: false,
            }),
        }
    }

    #[test]
    fn only_what_leaves_the_authors_machines_has_a_recipient() {
        for own in [
            "http://localhost:11434",
            "http://192.168.1.4:1234",
            "http://studio.local:1234",
        ] {
            assert_eq!(Recipient::of(&custom(own)).unwrap(), None, "{own}");
            assert!(Consents::new().allow(&custom(own)).is_ok());
        }
        let out = custom("https://api.example.com/v2");
        assert_eq!(
            Recipient::of(&out).unwrap(),
            Some(Recipient::Service("api.example.com".into()))
        );
        assert!(Consents::new().allow(&out).is_err());
        // An address the form would refuse is sent nothing.
        assert!(
            Consents::new()
                .allow(&custom("http://api.example.com"))
                .is_err()
        );
        assert!(
            Consents::everyone()
                .allow(&custom("not an address"))
                .is_err()
        );
    }

    #[test]
    fn every_provider_is_agreed_to_on_its_own() {
        let consents = Consents::new();
        let shared = consents.clone();
        consents.agree(Recipient::Provider(Provider::Openai));
        assert!(shared.has(&Recipient::Provider(Provider::Openai)));
        for other in [Provider::Chatgpt, Provider::Anthropic, Provider::Deepseek] {
            assert!(!shared.has(&Recipient::Provider(other)));
        }
        shared.withdraw(&Recipient::Provider(Provider::Openai));
        assert!(!consents.has(&Recipient::Provider(Provider::Openai)));
    }

    #[test]
    fn while_held_nothing_leaves_for_anybody() {
        let consents = Consents::everyone();
        let own = custom("http://localhost:11434");
        consents.clone().hold(true);
        assert!(consents.allow(&own).is_err());
        assert!(consents.open().is_err());
        consents.hold(false);
        assert!(consents.allow(&own).is_ok());
    }

    #[test]
    fn a_recipient_is_read_back_from_what_it_is_remembered_under() {
        for recipient in [
            Recipient::Provider(Provider::Chatgpt),
            Recipient::Provider(Provider::Deepseek),
            Recipient::Service("api.example.com:8443".into()),
        ] {
            assert_eq!(Recipient::from_id(&recipient.id()), Some(recipient));
        }
        for unknown in ["", "local", "service:", "someone"] {
            assert_eq!(Recipient::from_id(unknown), None);
        }
    }
}
