use dr_agent::{ModelErrorCategory, ModelFailure};
use serde_json::Value;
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
            ModelErrorCategory::TooLong => "The request is longer than the model reads at once.",
            ModelErrorCategory::Refused => {
                "The model provider's safety rules stopped this request."
            }
            ModelErrorCategory::Region => "The model provider does not serve this region.",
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

    /// The provider's safety rules stopped the question or its answer: the
    /// same model stops the same question again.
    pub fn refused() -> Self {
        Self::new(ModelErrorCategory::Refused, false)
    }

    pub fn too_long() -> Self {
        Self::new(ModelErrorCategory::TooLong, false)
    }

    /// The provider's own trouble, said inside an answer that had begun.
    pub fn service() -> Self {
        Self::new(ModelErrorCategory::Service, true)
    }

    pub fn cancelled() -> Self {
        Self::new(ModelErrorCategory::Cancelled, false)
    }

    pub fn from_status(status: u16, body: &str) -> Self {
        use ModelErrorCategory::*;
        if (400..500).contains(&status)
            && let Some(category) = named(status, body)
        {
            return Self::new(category, false);
        }
        match status {
            401 | 403 => Self::new(Authentication, false),
            402 => Self::new(Balance, false),
            413 => Self::new(TooLong, false),
            429 => Self::new(Quota, true),
            408 | 409 | 425 => Self::new(Network, true),
            500..=599 => Self::new(Service, true),
            _ if body.to_ascii_lowercase().contains("quota") => Self::new(Quota, false),
            _ => Self::new(Unsupported, false),
        }
    }

    /// An error said inside a stream that had begun with 200: `error` is its
    /// object. Some name an HTTP status (`status`, or OpenRouter's number in
    /// `code`), others only a word.
    pub fn in_stream(error: &Value) -> Self {
        let status = |value: &Value| {
            value
                .as_u64()
                .or_else(|| value.as_str()?.parse().ok())
                .and_then(|status| u16::try_from(status).ok())
                .filter(|status| (400..600).contains(status))
        };
        let words = |key: &str| error[key].as_str().unwrap_or_default();
        let by_word = |word: &str| match word {
            "invalid_api_key" | "authentication_error" => Some(401),
            "permission_error" => Some(403),
            "model_not_found" | "not_found_error" => Some(404),
            "invalid_request_error" | "invalid_prompt" => Some(400),
            "request_too_large" => Some(413),
            "rate_limit_exceeded" | "rate_limit_error" | "insufficient_quota" => Some(429),
            "overloaded_error" | "server_is_overloaded" => Some(529),
            _ => None,
        };
        let status = status(&error["status"])
            .or_else(|| status(&error["code"]))
            .or_else(|| by_word(words("code")))
            .or_else(|| by_word(words("type")));
        let body = error.to_string();
        // With no status, what it names is all there is to go by.
        match (status, named(400, &body)) {
            (None, Some(category)) => Self::new(category, false),
            (status, _) => Self::from_status(status.unwrap_or(502), &body),
        }
    }
}

/// What an error body names, whatever its status: the codes and words are the
/// providers' own (their error pages, read 2026-12-31).
fn named(status: u16, body: &str) -> Option<ModelErrorCategory> {
    use ModelErrorCategory::*;
    let lower = body.to_ascii_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    // Zhipu's codes are numbers in text, and its words are Chinese.
    let code = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| {
            let error = value.get("error").unwrap_or(&value);
            match &error["code"] {
                Value::String(code) => code.parse::<u32>().ok(),
                Value::Number(code) => code.as_u64().and_then(|code| code.try_into().ok()),
                _ => None,
            }
        })
        .unwrap_or_default();
    match code {
        1301 => return Some(Refused),
        1261 => return Some(TooLong),
        // In arrears, or the plan has run out.
        1113 | 1309 | 1314 => return Some(Balance),
        // The period's allowance: asking again before it starts over is no use.
        1308 | 1310 | 1316..=1321 => return Some(Quota),
        1311 => return Some(Unsupported),
        1315 => return Some(Authentication),
        _ => {}
    }
    if says(&[
        "content_filter",
        "content filtering",
        "content_policy",
        "policy_violation",
        "usage polic",
        "usage guidelines",
        "moderation",
        "was flagged",
        "\"refusal\"",
        "sensitivecontentdetected",
        "data_inspection_failed",
        "datainspectionfailed",
    ]) {
        return Some(Refused);
    }
    // xAI and Gemini refuse a wrong key with 400.
    if matches!(status, 400 | 403)
        && says(&[
            "incorrect api key",
            "invalid api key",
            "invalid_api_key",
            "api key not valid",
            "api_key_invalid",
        ])
    {
        return Some(Authentication);
    }
    if says(&[
        "unsupported_country_region_territory",
        "country, region, or territory",
        "user location is not supported",
        "not available in your region",
        "not available in your country",
    ]) {
        return Some(Region);
    }
    if says(&[
        "insufficient_quota",
        "billing",
        "credit balance",
        "credit_balance",
        "spend_limit",
        "organization_usage_limit_exceeded",
        "exceeded_current_quota",
        "balance is insufficient",
        "insufficient balance",
        "insufficient_balance",
        "arrearage",
        "accountoverdue",
        "freetieronly",
    ]) {
        return Some(Balance);
    }
    // A ChatGPT plan's allowance for this period.
    if lower.contains("usage_limit_reached") {
        return Some(Quota);
    }
    // A 429 speaks of tokens a minute, not of the model's window.
    (status != 429
        && says(&[
            "context_length",
            "context length",
            "context window",
            "context size",
            "context_size",
            "context limit",
            "prompt is too long",
            "input is too long",
            "too many tokens",
            "input token length",
            "input token count",
            "range of input length",
            "exceed max message tokens",
        ]))
    .then_some(TooLong)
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
    use serde_json::json;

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
            (
                400,
                r#"{"error":"Incorrect API key provided"}"#,
                Authentication,
                false,
            ),
            (
                400,
                r#"[{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}]"#,
                Authentication,
                false,
            ),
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
        // Money, whatever the status: a key that is refused for a bill is
        // still a good key.
        for (status, body) in [
            (429, r#"{"error":{"code":"credit_balance_exhausted"}}"#),
            (
                429,
                r#"{"error":{"code":"organization_spend_limit_exceeded"}}"#,
            ),
            (429, r#"{"error":{"code":"project_spend_limit_exceeded"}}"#),
            (429, r#"{"error":{"code":"api_key_spend_limit_exceeded"}}"#),
            (
                429,
                r#"{"error":{"code":"organization_usage_limit_exceeded"}}"#,
            ),
            (
                429,
                r#"{"error":{"type":"rate_limit_error","details":{"error_code":"enforced_spend_limit_reached"}}}"#,
            ),
            (429, r#"{"error":{"type":"exceeded_current_quota_error"}}"#),
            (429, r#"{"error":{"code":"1113","message":"欠费"}}"#),
            (400, r#"{"error":{"code":"Arrearage"}}"#),
            (403, r#"{"error":{"code":"AccountOverdueError"}}"#),
            (403, r#"{"error":{"code":"AllocationQuota.FreeTierOnly"}}"#),
        ] {
            let error = ProviderError::from_status(status, body);
            assert_eq!(
                (error.category, error.retryable),
                (Balance, false),
                "{body}"
            );
        }
        // An allowance that starts over later is not asked for at once.
        for body in [
            r#"{"error":{"code":"1310","message":"每周"}}"#,
            r#"{"error":{"type":"usage_limit_reached"}}"#,
        ] {
            let error = ProviderError::from_status(429, body);
            assert_eq!((error.category, error.retryable), (Quota, false), "{body}");
        }
        for body in [
            r#"{"error":{"code":"1302","message":"频率"}}"#,
            r#"{"error":{"message":"Rate limit reached: 30000 tokens per min, too many tokens"}}"#,
        ] {
            let error = ProviderError::from_status(429, body);
            assert_eq!((error.category, error.retryable), (Quota, true), "{body}");
        }
    }

    #[test]
    fn a_refusal_a_region_and_a_long_request_are_told_apart() {
        use ModelErrorCategory::*;
        for (status, body, category) in [
            (
                403,
                r#"{"error":{"code":"unsupported_country_region_territory"}}"#,
                Region,
            ),
            (
                400,
                r#"{"error":{"message":"User location is not supported for the API use."}}"#,
                Region,
            ),
            (
                403,
                r#"{"error":{"code":"misalignment_policy_violation"}}"#,
                Refused,
            ),
            (
                403,
                r#"{"error":{"code":403,"message":"Your input was flagged"}}"#,
                Refused,
            ),
            (
                400,
                r#"{"error":{"message":"Output blocked by content filtering policy"}}"#,
                Refused,
            ),
            (400, r#"{"error":{"type":"content_filter"}}"#, Refused),
            (
                400,
                r#"{"error":{"code":"1301","message":"敏感"}}"#,
                Refused,
            ),
            (
                400,
                r#"{"error":{"code":"InputTextSensitiveContentDetected"}}"#,
                Refused,
            ),
            (
                400,
                r#"{"error":{"code":"data_inspection_failed"}}"#,
                Refused,
            ),
            (
                400,
                r#"{"error":{"code":"context_length_exceeded"}}"#,
                TooLong,
            ),
            (
                400,
                r#"{"error":{"message":"prompt is too long: 9 tokens > 8 maximum"}}"#,
                TooLong,
            ),
            (
                400,
                r#"{"error":{"message":"the request exceeds the available context size"}}"#,
                TooLong,
            ),
            (400, r#"{"error":{"code":"1261"}}"#, TooLong),
            (413, "", TooLong),
            // An ordinary refused key and a model that is not there.
            (
                403,
                r#"{"error":{"type":"permission_error"}}"#,
                Authentication,
            ),
            (404, r#"{"error":{"code":"model_not_found"}}"#, Unsupported),
            (400, r#"{"error":{"code":"1211"}}"#, Unsupported),
        ] {
            let error = ProviderError::from_status(status, body);
            assert_eq!(
                (error.category, error.retryable),
                (category, false),
                "{status} {body}"
            );
        }
    }

    #[test]
    fn an_error_inside_a_stream_is_read_by_status_number_or_word() {
        use ModelErrorCategory::*;
        for (error, category, retryable) in [
            (json!({"code":"rate_limit_exceeded"}), Quota, true),
            (json!({"code":429,"message":"slow down"}), Quota, true),
            (json!({"code":502,"message":"upstream"}), Service, true),
            (json!({"type":"overloaded_error"}), Service, true),
            (json!({"code":"insufficient_quota"}), Balance, false),
            (json!({"code":"invalid_api_key"}), Authentication, false),
            (json!({"code":"model_not_found"}), Unsupported, false),
            (json!({"code":"context_length_exceeded"}), TooLong, false),
            (
                json!({"code":403,"metadata":{"error_type":"content_policy_violation"}}),
                Refused,
                false,
            ),
            (
                json!({"code":"invalid_prompt","message":"flagged as violating our usage policy"}),
                Refused,
                false,
            ),
            (json!({"code":"1301"}), Refused, false),
            (json!({"message":"something"}), Service, true),
        ] {
            let read = ProviderError::in_stream(&error);
            assert_eq!(
                (read.category, read.retryable),
                (category, retryable),
                "{error}"
            );
        }
    }
}
