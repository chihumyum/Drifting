use dr_agent::{ModelErrorCategory, ModelFailure};
use std::time::Duration;

pub type Result<T> = std::result::Result<T, ProviderError>;

/// Provider bodies may contain secrets or author text. They are only inspected
/// for classification and never retained, logged or sent to the local journal.
#[derive(Clone, Debug, thiserror::Error)]
#[error("{message}")]
pub struct ProviderError {
    pub category: ModelErrorCategory,
    pub message: String,
    pub retryable: bool,
    pub retry_after: Option<Duration>,
}

impl ProviderError {
    pub fn new(category: ModelErrorCategory, retryable: bool) -> Self {
        let message = match category {
            ModelErrorCategory::Authentication => "Connect this model provider again.",
            ModelErrorCategory::Quota => "The model provider's quota or request limit was reached.",
            ModelErrorCategory::Balance => "The model provider's balance is used up.",
            ModelErrorCategory::Network => "The model provider could not be reached. Try again.",
            ModelErrorCategory::Service => "The model provider had an error of its own. Try again.",
            ModelErrorCategory::Unsupported => {
                "This model does not support the requested operation."
            }
            ModelErrorCategory::InvalidResponse => {
                "The model returned an incomplete or invalid response."
            }
            ModelErrorCategory::Length => {
                "The answer reached the most the model writes at once, and stops there."
            }
            ModelErrorCategory::Cancelled => "The model request was cancelled.",
            ModelErrorCategory::Consent => {
                "The author has not agreed to send content to this provider."
            }
        };
        Self {
            category,
            message: message.into(),
            retryable,
            retry_after: None,
        }
    }

    pub fn protocol(_detail: impl Into<String>) -> Self {
        Self::new(ModelErrorCategory::InvalidResponse, true)
    }

    pub fn network(_detail: impl std::fmt::Display) -> Self {
        Self::new(ModelErrorCategory::Network, true)
    }

    /// The answer reached the most the model writes at once. Asked again,
    /// it stops at the same place: that is not tried.
    pub fn cut() -> Self {
        Self::new(ModelErrorCategory::Length, false)
    }

    pub fn cancelled() -> Self {
        Self::new(ModelErrorCategory::Cancelled, false)
    }

    pub fn from_status(status: u16, body: &str) -> Self {
        use ModelErrorCategory::*;
        let lower = body.to_ascii_lowercase();
        let unpaid = ["insufficient_quota", "billing", "credit balance"]
            .iter()
            .any(|s| lower.contains(s));
        match status {
            401 | 403 => Self::new(Authentication, false),
            402 => Self::new(Balance, false),
            429 if unpaid => Self::new(Balance, false),
            429 => Self::new(Quota, true),
            408 | 409 | 425 => Self::new(Network, true),
            500..=599 => Self::new(Service, true),
            _ if unpaid => Self::new(Balance, false),
            _ if lower.contains("quota") => Self::new(Quota, false),
            _ => Self::new(Unsupported, false),
        }
    }
}

impl From<ProviderError> for dr_agent::Error {
    fn from(error: ProviderError) -> Self {
        ModelFailure {
            category: error.category,
            message: error.message,
        }
        .into()
    }
}

impl From<reqwest::Error> for ProviderError {
    fn from(error: reqwest::Error) -> Self {
        Self::network(error)
    }
}

impl From<serde_json::Error> for ProviderError {
    fn from(_: serde_json::Error) -> Self {
        Self::protocol("invalid JSON")
    }
}

impl From<dr_platform::secrets::SecretError> for ProviderError {
    fn from(_: dr_platform::secrets::SecretError) -> Self {
        Self::new(ModelErrorCategory::Authentication, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_used_up_balance_is_told_from_too_many_requests() {
        use ModelErrorCategory::*;
        for (status, body, category, retryable) in [
            (402, "{}", Balance, false),
            (429, r#"{"code":"insufficient_quota"}"#, Balance, false),
            (429, r#"{"code":"rate_limit_exceeded"}"#, Quota, true),
            (
                400,
                r#"{"message":"Your credit balance is too low"}"#,
                Balance,
                false,
            ),
            (401, "{}", Authentication, false),
            // It answered: the author's network has nothing to do with it.
            (500, "{}", Service, true),
            (503, "{}", Service, true),
            (408, "{}", Network, true),
        ] {
            let error = ProviderError::from_status(status, body);
            assert_eq!(
                (error.category, error.retryable),
                (category, retryable),
                "{status} {body}"
            );
        }
    }
}
