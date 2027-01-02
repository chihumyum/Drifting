//! Hosted Auth HTTP client (`Better Auth` + `/api/auth/native-*`) and `AccountService`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dr_platform::SecretStore;
use serde::Deserialize;

use crate::deletion;
use crate::endpoint::{HostedConfig, HostedOrigin};
use crate::library_registry::{LibraryRegistry, registry_lock};
use crate::notices::{AccountNotices, NoticesEndpoint};
use crate::oauth::{
    PendingNativeOAuth, build_oauth_redirect_url, clear_pending_oauth, consume_pending_oauth,
    parse_oauth_callback_url, save_pending_oauth,
};
use crate::preferences::{PreferenceEndpointStatus, PreferenceWrite, RemotePreference};
use crate::profile::{
    AccountErrorCode, HostedUser, is_allowed_avatar_data_url, normalize_avatar,
    validate_password_change, validate_profile_name,
};
use crate::session::{ProfileCache, SessionStatus, SessionTokenStore};
use crate::shares::{self, Share};

const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

/// A browser sign-in this client knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OAuthProvider {
    Google,
    Apple,
}

impl OAuthProvider {
    /// In the order they are shown in.
    pub const ALL: [Self; 2] = [Self::Google, Self::Apple];

    /// The service's name for it.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::Apple => "apple",
        }
    }
}

/// The browser sign-ins the service offers, of the ones this client knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AuthProviders {
    pub google: bool,
    pub apple: bool,
}

impl AuthProviders {
    #[must_use]
    pub const fn offers(self, provider: OAuthProvider) -> bool {
        match provider {
            OAuthProvider::Google => self.google,
            OAuthProvider::Apple => self.apple,
        }
    }
}

/// `GET /api/auth/providers` (native OAuth v1):
/// `{ "providers": [{ "id": "google" }, { "id": "apple" }] }`.
#[derive(Debug, Deserialize)]
struct RawAuthProviders {
    providers: Vec<RawAuthProvider>,
}

#[derive(Debug, Deserialize)]
struct RawAuthProvider {
    id: String,
}

/// Purpose passed to `POST /api/auth/email-otp/send-verification-otp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtpPurpose {
    SignIn,
    EmailVerification,
    ForgetPassword,
}

impl OtpPurpose {
    #[must_use]
    pub const fn as_api_str(self) -> &'static str {
        match self {
            Self::SignIn => "sign-in",
            Self::EmailVerification => "email-verification",
            Self::ForgetPassword => "forget-password",
        }
    }
}

/// Structured error returned by [`HostedClient`] and [`AccountService`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountError {
    pub code: AccountErrorCode,
    pub status: Option<u16>,
    pub message: String,
    /// The service's own words for the failure (its JSON `message` or
    /// `error`), which 0.1 showed when it had no sentence of its own; `None`
    /// when the failure did not come from the service or it said nothing.
    pub server_message: Option<String>,
}

impl AccountError {
    #[must_use]
    pub fn new(code: AccountErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            status: None,
            message: message.into(),
            server_message: None,
        }
    }

    #[must_use]
    pub fn with_status(code: AccountErrorCode, status: u16, message: impl Into<String>) -> Self {
        Self {
            code,
            status: Some(status),
            message: message.into(),
            server_message: None,
        }
    }
}

impl std::fmt::Display for AccountError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for AccountError {}

/// Outcome of `sign_up_email`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignUpOutcome {
    SignedIn(AccountState),
    /// The account is there; its email has to be verified before it signs in.
    /// The service mails no code by itself: ask for one
    /// ([`AccountService::send_verification_otp`]).
    VerificationRequired {
        email: String,
    },
}

/// Snapshot of the current account & active-library state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountState {
    pub hosted_configured: bool,
    pub origin: Option<HostedOrigin>,
    pub status: SessionStatus,
    pub user: Option<HostedUser>,
    pub providers: AuthProviders,
    pub active_library_dir: PathBuf,
    pub is_account_library: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAuthUser {
    id: String,
    email: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    image: Option<String>,
    #[serde(default)]
    email_verified: bool,
}

impl RawAuthUser {
    fn into_hosted_user(self) -> HostedUser {
        HostedUser {
            id: self.id,
            email: self.email,
            name: self.name.unwrap_or_default(),
            image: normalize_avatar(self.image.as_deref()),
            email_verified: self.email_verified,
        }
        .sanitized()
    }
}

#[derive(Debug, Deserialize)]
struct RawGetSessionResponse {
    #[serde(default)]
    user: Option<RawAuthUser>,
}

#[derive(Debug, Deserialize)]
struct RawAuthTokenResponse {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    user: Option<RawAuthUser>,
}

#[derive(Debug, Deserialize)]
struct RawErrorPayload {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawPreferencesResponse {
    #[serde(default)]
    preferences: std::collections::BTreeMap<String, RemotePreference>,
}

/// Blocking HTTP client for Hosted authentication endpoints.
#[derive(Clone)]
pub struct HostedClient {
    #[cfg(feature = "network")]
    http: reqwest::blocking::Client,
}

impl std::fmt::Debug for HostedClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostedClient").finish_non_exhaustive()
    }
}

impl Default for HostedClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HostedClient {
    #[must_use]
    pub fn new() -> Self {
        #[cfg(feature = "network")]
        {
            let _ = rustls::crypto::ring::default_provider().install_default();
            let http = reqwest::blocking::Client::builder()
                .timeout(HTTP_TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                // The system's proxy; a development origin on this computer
                // directly (`dr_platform::proxy`).
                .proxy(dr_platform::proxy::system())
                .build()
                .expect("build reqwest blocking client");
            Self { http }
        }
        #[cfg(not(feature = "network"))]
        {
            Self {}
        }
    }

    pub fn providers(&self, origin: &HostedOrigin) -> Result<AuthProviders, AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = origin;
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .get(origin.endpoint("/api/auth/providers"))
                .send()
                .map_err(map_network_err)?;
            if !resp.status().is_success() {
                return Ok(AuthProviders::default());
            }
            let offered: RawAuthProviders = resp
                .json()
                .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?;
            let named = |provider: OAuthProvider| {
                let id = provider.id();
                offered.providers.iter().any(|p| p.id == id)
            };
            Ok(AuthProviders {
                google: named(OAuthProvider::Google),
                apple: named(OAuthProvider::Apple),
            })
        }
    }

    /// Fetch the active session for `token`.
    ///
    /// Returns `Ok(Some((user, replacement_token)))` when authenticated, `Ok(None)` when the
    /// server returns an empty session (`null`) or `401`/`403`.
    pub fn get_session(
        &self,
        origin: &HostedOrigin,
        token: &str,
    ) -> Result<Option<(HostedUser, Option<String>)>, AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, token);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .get(origin.endpoint("/api/auth/get-session"))
                .bearer_auth(token)
                .send()
                .map_err(map_network_err)?;
            let status = resp.status().as_u16();
            if status == 401 || status == 403 {
                return Ok(None);
            }
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            let header_token = extract_auth_header(&resp);
            let text = resp.text().map_err(map_network_err)?;
            let trimmed = text.trim();
            if trimmed.is_empty() || trimmed == "null" {
                return Ok(None);
            }
            let parsed: Option<RawGetSessionResponse> = serde_json::from_str(trimmed)
                .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?;
            let Some(user) = parsed.and_then(|p| p.user) else {
                return Ok(None);
            };
            Ok(Some((user.into_hosted_user(), header_token)))
        }
    }

    pub fn sign_in_email(
        &self,
        origin: &HostedOrigin,
        email: &str,
        password: &str,
    ) -> Result<(HostedUser, String), AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, email, password);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .post(origin.endpoint("/api/auth/sign-in/email"))
                .json(&serde_json::json!({
                    "email": email.trim(),
                    "password": password,
                }))
                .send()
                .map_err(map_network_err)?;
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            parse_token_and_user(resp)
        }
    }

    pub fn sign_up_email(
        &self,
        origin: &HostedOrigin,
        name: &str,
        email: &str,
        password: &str,
    ) -> Result<(Option<HostedUser>, Option<String>), AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, name, email, password);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let validated_name = validate_profile_name(name).map_err(|code| {
                AccountError::new(code, "Profile name must be 1..=80 UTF-16 code units")
            })?;
            let resp = self
                .http
                .post(origin.endpoint("/api/auth/sign-up/email"))
                .json(&serde_json::json!({
                    "name": validated_name,
                    "email": email.trim(),
                    "password": password,
                }))
                .send()
                .map_err(map_network_err)?;
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            let header_token = extract_auth_header(&resp);
            let payload: RawAuthTokenResponse = resp
                .json()
                .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?;
            let token = header_token
                .or(payload.token)
                .filter(|t| !t.trim().is_empty());
            let user = payload.user.map(RawAuthUser::into_hosted_user);
            Ok((user, token))
        }
    }

    pub fn send_verification_otp(
        &self,
        origin: &HostedOrigin,
        email: &str,
        purpose: OtpPurpose,
    ) -> Result<(), AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, email, purpose);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .post(origin.endpoint("/api/auth/email-otp/send-verification-otp"))
                .json(&serde_json::json!({
                    "email": email.trim(),
                    "type": purpose.as_api_str(),
                }))
                .send()
                .map_err(map_network_err)?;
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            Ok(())
        }
    }

    pub fn verify_email_otp(
        &self,
        origin: &HostedOrigin,
        email: &str,
        otp: &str,
    ) -> Result<(Option<HostedUser>, Option<String>), AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, email, otp);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .post(origin.endpoint("/api/auth/email-otp/verify-email"))
                .json(&serde_json::json!({
                    "email": email.trim(),
                    "otp": otp.trim(),
                }))
                .send()
                .map_err(map_network_err)?;
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            let header_token = extract_auth_header(&resp);
            let payload: RawAuthTokenResponse = resp
                .json()
                .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?;
            let token = header_token
                .or(payload.token)
                .filter(|t| !t.trim().is_empty());
            let user = payload.user.map(RawAuthUser::into_hosted_user);
            Ok((user, token))
        }
    }

    pub fn sign_in_email_otp(
        &self,
        origin: &HostedOrigin,
        email: &str,
        otp: &str,
    ) -> Result<(HostedUser, String), AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, email, otp);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .post(origin.endpoint("/api/auth/sign-in/email-otp"))
                .json(&serde_json::json!({
                    "email": email.trim(),
                    "otp": otp.trim(),
                }))
                .send()
                .map_err(map_network_err)?;
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            parse_token_and_user(resp)
        }
    }

    pub fn request_password_reset(
        &self,
        origin: &HostedOrigin,
        email: &str,
    ) -> Result<(), AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, email);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .post(origin.endpoint("/api/auth/email-otp/request-password-reset"))
                .json(&serde_json::json!({
                    "email": email.trim(),
                }))
                .send()
                .map_err(map_network_err)?;
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            Ok(())
        }
    }

    pub fn reset_password(
        &self,
        origin: &HostedOrigin,
        email: &str,
        otp: &str,
        new_password: &str,
    ) -> Result<(), AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, email, otp, new_password);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .post(origin.endpoint("/api/auth/email-otp/reset-password"))
                .json(&serde_json::json!({
                    "email": email.trim(),
                    "otp": otp.trim(),
                    "password": new_password,
                }))
                .send()
                .map_err(map_network_err)?;
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            Ok(())
        }
    }

    /// Trades the browser's single-use `code` for a session. The answer holds
    /// the token alone, so the account is asked for with it.
    pub fn exchange_native_oauth(
        &self,
        origin: &HostedOrigin,
        code: &str,
        pending: &PendingNativeOAuth,
    ) -> Result<(HostedUser, String), AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, code, pending);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .post(origin.endpoint("/api/auth/native-exchange"))
                .json(&serde_json::json!({
                    "code": code.trim(),
                    "codeVerifier": pending.code_verifier,
                    "redirectUri": pending.redirect_uri,
                }))
                .send()
                .map_err(map_network_err)?;
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            let token = resp
                .json::<RawAuthTokenResponse>()
                .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?
                .token
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
                .ok_or_else(|| {
                    AccountError::new(AccountErrorCode::Unknown, "Missing session token")
                })?;
            let (user, replacement) = self.get_session(origin, &token)?.ok_or_else(|| {
                AccountError::new(
                    AccountErrorCode::Unauthorized,
                    "The new session is not known",
                )
            })?;
            Ok((user, replacement.unwrap_or(token)))
        }
    }

    pub fn update_user(
        &self,
        origin: &HostedOrigin,
        token: &str,
        name: Option<&str>,
        image: Option<Option<&str>>,
    ) -> Result<Option<HostedUser>, AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, token, name, image);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let mut body = serde_json::Map::new();
            if let Some(n) = name {
                let validated = validate_profile_name(n).map_err(|code| {
                    AccountError::new(code, "Profile name must be 1..=80 UTF-16 code units")
                })?;
                body.insert("name".into(), serde_json::Value::String(validated));
            }
            if let Some(img_opt) = image {
                match img_opt {
                    Some(data_url) => {
                        if !is_allowed_avatar_data_url(data_url) {
                            return Err(AccountError::new(
                                AccountErrorCode::InvalidAvatar,
                                "Avatar must be a JPEG data URL <= 128 KiB",
                            ));
                        }
                        body.insert(
                            "image".into(),
                            serde_json::Value::String(data_url.to_string()),
                        );
                    }
                    None => {
                        body.insert("image".into(), serde_json::Value::Null);
                    }
                }
            }
            let resp = self
                .http
                .post(origin.endpoint("/api/auth/update-user"))
                .bearer_auth(token)
                .json(&body)
                .send()
                .map_err(map_network_err)?;
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            let text = resp.text().map_err(map_network_err)?;
            if let Ok(parsed) = serde_json::from_str::<RawAuthTokenResponse>(&text)
                && let Some(u) = parsed.user
            {
                return Ok(Some(u.into_hosted_user()));
            }
            if let Ok(u) = serde_json::from_str::<RawAuthUser>(&text) {
                return Ok(Some(u.into_hosted_user()));
            }
            Ok(None)
        }
    }

    pub fn change_password(
        &self,
        origin: &HostedOrigin,
        token: &str,
        current_password: &str,
        new_password: &str,
    ) -> Result<Option<String>, AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, token, current_password, new_password);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            validate_password_change(current_password, new_password)
                .map_err(|code| AccountError::new(code, "Password change validation failed"))?;
            let resp = self
                .http
                .post(origin.endpoint("/api/auth/change-password"))
                .bearer_auth(token)
                .json(&serde_json::json!({
                    "currentPassword": current_password,
                    "newPassword": new_password,
                    "revokeOtherSessions": true,
                }))
                .send()
                .map_err(map_network_err)?;
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            let header_token = extract_auth_header(&resp);
            let body_token = resp
                .json::<RawAuthTokenResponse>()
                .ok()
                .and_then(|p| p.token)
                .filter(|t| !t.trim().is_empty());
            Ok(header_token.or(body_token))
        }
    }

    pub fn sign_out(&self, origin: &HostedOrigin, token: &str) -> Result<(), AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, token);
            return Ok(());
        }
        #[cfg(feature = "network")]
        {
            let _ = self
                .http
                .post(origin.endpoint("/api/auth/sign-out"))
                .bearer_auth(token)
                .json(&serde_json::json!({}))
                .send();
            Ok(())
        }
    }

    /// Fetch account preferences (`GET /api/account/v1/preferences`).
    ///
    /// Returns [`PreferenceEndpointStatus::Unsupported`] without error if the server
    /// responds with `404 Not Found`.
    pub fn get_preferences(
        &self,
        origin: &HostedOrigin,
        token: &str,
    ) -> Result<PreferenceEndpointStatus, AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, token);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .get(origin.endpoint("/api/account/v1/preferences"))
                .bearer_auth(token)
                .send()
                .map_err(map_network_err)?;
            if resp.status().as_u16() == 404 {
                return Ok(PreferenceEndpointStatus::Unsupported);
            }
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            let payload: RawPreferencesResponse = resp
                .json()
                .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?;
            Ok(PreferenceEndpointStatus::Supported(payload.preferences))
        }
    }

    /// Upload modified account preferences (`PUT /api/account/v1/preferences`).
    ///
    /// Returns [`PreferenceEndpointStatus::Unsupported`] without error if the server
    /// responds with `404 Not Found`.
    pub fn put_preferences(
        &self,
        origin: &HostedOrigin,
        token: &str,
        entries: &[PreferenceWrite],
    ) -> Result<PreferenceEndpointStatus, AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, token, entries);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .put(origin.endpoint("/api/account/v1/preferences"))
                .bearer_auth(token)
                .json(&serde_json::json!({ "entries": entries }))
                .send()
                .map_err(map_network_err)?;
            if resp.status().as_u16() == 404 {
                return Ok(PreferenceEndpointStatus::Unsupported);
            }
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            let payload: RawPreferencesResponse = resp
                .json()
                .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?;
            Ok(PreferenceEndpointStatus::Supported(payload.preferences))
        }
    }

    /// Reads the account's notices (`GET /api/account/v1/notices`, account
    /// notices v1, [`crate::notices`]). A 404 is a service without them.
    pub fn get_notices(
        &self,
        origin: &HostedOrigin,
        token: &str,
    ) -> Result<NoticesEndpoint<AccountNotices>, AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, token);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .get(origin.endpoint(crate::notices::NOTICES_PATH))
                .bearer_auth(token)
                .send()
                .map_err(map_network_err)?;
            let Some(body) = notices_body(resp)? else {
                return Ok(NoticesEndpoint::Unsupported);
            };
            crate::notices::parse_account_notices(&body).map(NoticesEndpoint::Supported)
        }
    }

    /// Raises the account's read mark (`POST /api/account/v1/notices/read`
    /// with `{ "through": <seq> }`); answers the mark the service keeps.
    pub fn mark_notices_read(
        &self,
        origin: &HostedOrigin,
        token: &str,
        through: u64,
    ) -> Result<NoticesEndpoint<u64>, AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, token, through);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .post(origin.endpoint(crate::notices::NOTICES_READ_PATH))
                .bearer_auth(token)
                .json(&serde_json::json!({ "through": through }))
                .send()
                .map_err(map_network_err)?;
            let Some(body) = notices_body(resp)? else {
                return Ok(NoticesEndpoint::Unsupported);
            };
            crate::notices::parse_read_mark(&body).map(NoticesEndpoint::Supported)
        }
    }

    /// Mails the account the code that deletes it ([`crate::deletion`]).
    pub fn send_deletion_code(
        &self,
        origin: &HostedOrigin,
        token: &str,
    ) -> Result<(), AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, token);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .post(origin.endpoint(deletion::DELETION_CODE_PATH))
                .bearer_auth(token)
                .send()
                .map_err(map_network_err)?;
            if !resp.status().is_success() {
                return Err(deletion::unsupported(parse_error_response(resp)));
            }
            Ok(())
        }
    }

    /// Deletes the account with the mailed `code`. `Ok` is the service's word that
    /// it is gone; an error may still be a deletion whose answer was lost
    /// ([`Self::is_account_deleted`]).
    pub fn delete_account(
        &self,
        origin: &HostedOrigin,
        token: &str,
        code: &str,
    ) -> Result<(), AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, token, code);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .post(origin.endpoint(deletion::DELETION_PATH))
                .timeout(deletion::DELETE_TIMEOUT)
                .bearer_auth(token)
                .json(&serde_json::json!({ "code": code.trim() }))
                .send()
                .map_err(map_network_err)?;
            if !resp.status().is_success() {
                return Err(deletion::unsupported(parse_error_response(resp)));
            }
            let body = resp.text().map_err(map_network_err)?;
            if deletion::parse_deleted(&body)? {
                Ok(())
            } else {
                Err(AccountError::new(
                    AccountErrorCode::Unknown,
                    "the service did not delete the account",
                ))
            }
        }
    }

    /// The links the account shares ([`crate::shares`]); none from a service
    /// without them.
    pub fn shares(&self, origin: &HostedOrigin, token: &str) -> Result<Vec<Share>, AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, token);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .get(origin.endpoint(shares::SHARES_PATH))
                .bearer_auth(token)
                .send()
                .map_err(map_network_err)?;
            if resp.status().as_u16() == 404 {
                return Ok(Vec::new());
            }
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            shares::parse_shares(&resp.text().map_err(map_network_err)?)
        }
    }

    /// Stops the link `id`. `Ok` is the service's word that it no longer
    /// opens; one it does not know was stopped before.
    pub fn stop_share(
        &self,
        origin: &HostedOrigin,
        token: &str,
        id: &str,
    ) -> Result<(), AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, token, id);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let path = shares::share_path(id)
                .ok_or_else(|| AccountError::new(AccountErrorCode::Unknown, "not a link's id"))?;
            let resp = self
                .http
                .delete(origin.endpoint(&path))
                .bearer_auth(token)
                .send()
                .map_err(map_network_err)?;
            if resp.status().as_u16() == 404 {
                return Ok(());
            }
            if !resp.status().is_success() {
                return Err(parse_error_response(resp));
            }
            shares::parse_stopped(&resp.text().map_err(map_network_err)?)
        }
    }

    /// Whether the account with this id was deleted. Needs no session.
    pub fn is_account_deleted(
        &self,
        origin: &HostedOrigin,
        user_id: &str,
    ) -> Result<bool, AccountError> {
        #[cfg(not(feature = "network"))]
        {
            let _ = (origin, user_id);
            return Err(AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "network feature disabled",
            ));
        }
        #[cfg(feature = "network")]
        {
            let resp = self
                .http
                .post(origin.endpoint(deletion::DELETION_STATUS_PATH))
                .json(&serde_json::json!({ "userId": user_id }))
                .send()
                .map_err(map_network_err)?;
            if !resp.status().is_success() {
                return Err(deletion::unsupported(parse_error_response(resp)));
            }
            deletion::parse_deleted(&resp.text().map_err(map_network_err)?)
        }
    }
}

/// A notices route's body, at most [`crate::notices::MAX_RESPONSE_BYTES`]; `None`
/// for a 404. A failure says the status only: the service's words (which
/// may be a notice) are not kept in the error.
#[cfg(feature = "network")]
fn notices_body(resp: reqwest::blocking::Response) -> Result<Option<Vec<u8>>, AccountError> {
    use std::io::Read as _;

    let status = resp.status().as_u16();
    if status == 404 {
        return Ok(None);
    }
    if !resp.status().is_success() {
        let code = match status {
            401 | 403 => AccountErrorCode::Unauthorized,
            429 => AccountErrorCode::RateLimited,
            _ => AccountErrorCode::Unknown,
        };
        return Err(AccountError::with_status(
            code,
            status,
            "account notices request failed",
        ));
    }
    let too_large = || {
        AccountError::with_status(
            AccountErrorCode::Unknown,
            status,
            "account notices response is too large",
        )
    };
    let limit = crate::notices::MAX_RESPONSE_BYTES;
    if resp.content_length().is_some_and(|len| len > limit) {
        return Err(too_large());
    }
    let mut body = Vec::new();
    resp.take(limit + 1).read_to_end(&mut body).map_err(|_| {
        AccountError::new(AccountErrorCode::Network, "account notices read broke off")
    })?;
    if body.len() as u64 > limit {
        return Err(too_large());
    }
    Ok(Some(body))
}

#[cfg(feature = "network")]
fn map_network_err(err: reqwest::Error) -> AccountError {
    AccountError::new(AccountErrorCode::Network, err.to_string())
}

#[cfg(feature = "network")]
fn extract_auth_header(resp: &reqwest::blocking::Response) -> Option<String> {
    resp.headers()
        .get("set-auth-token")
        .or_else(|| resp.headers().get("x-auth-token"))
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

#[cfg(feature = "network")]
fn parse_token_and_user(
    resp: reqwest::blocking::Response,
) -> Result<(HostedUser, String), AccountError> {
    let header_token = extract_auth_header(&resp);
    let payload: RawAuthTokenResponse = resp
        .json()
        .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?;
    let token = header_token
        .or(payload.token)
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .ok_or_else(|| AccountError::new(AccountErrorCode::Unknown, "Missing session token"))?;
    let user = payload
        .user
        .ok_or_else(|| AccountError::new(AccountErrorCode::Unknown, "Missing user payload"))?
        .into_hosted_user();
    Ok((user, token))
}

#[cfg(feature = "network")]
fn parse_error_response(resp: reqwest::blocking::Response) -> AccountError {
    let status = resp.status().as_u16();
    let text = resp.text().unwrap_or_default();
    let parsed: Option<RawErrorPayload> = serde_json::from_str(&text).ok();
    let raw_code = parsed
        .as_ref()
        .and_then(|p| p.code.as_deref())
        .unwrap_or("");
    let said = parsed
        .as_ref()
        .and_then(|p| p.message.as_deref().or(p.error.as_deref()))
        .map(str::trim)
        .filter(|m| !m.is_empty());
    let message = said
        .unwrap_or_else(|| {
            if text.is_empty() {
                "Request failed"
            } else {
                &text
            }
        })
        .to_string();
    let code = AccountErrorCode::from_api(Some(status), raw_code, &message);
    AccountError {
        server_message: said.map(str::to_owned),
        ..AccountError::with_status(code, status, message)
    }
}

/// Forgets the session of an account that no longer exists. A keychain that refuses
/// is asked again at the next start: the account stays closed in the registry.
fn end_session(
    origin: &HostedOrigin,
    tokens: &SessionTokenStore,
    profile: &ProfileCache,
    data_dir: &Path,
) {
    if let Err(error) = tokens.clear(origin) {
        log::warn!("the deleted account's session could not be cleared: {error}");
        return;
    }
    clear_pending_oauth(data_dir);
    profile.clear();
}

/// High-level coordinator for Hosted sign-in, token persistence, profile cache,
/// OAuth PKCE state, and per-account library switching.
pub struct AccountService {
    config: HostedConfig,
    data_dir: PathBuf,
    build_scheme: String,
    token_store: Arc<SessionTokenStore>,
    profile_cache: ProfileCache,
    client: HostedClient,
    state: Mutex<AccountState>,
    /// Held while the author's own deletion waits for its answer
    /// ([`Self::delete_account`]): the 401 every other request gets meanwhile is
    /// that deletion, not one made on another device.
    pub(crate) deleting: Mutex<()>,
    /// The address and code verified last. The service takes a code once and
    /// signs nobody in for it: when the sign-in after it failed (turned
    /// away, offline), trying again is only that sign-in.
    verified: Mutex<Option<(String, String)>>,
}

impl AccountService {
    pub fn new(
        config: HostedConfig,
        data_dir: impl Into<PathBuf>,
        build_scheme: impl Into<String>,
        secrets: Arc<SecretStore>,
    ) -> Result<Self, AccountError> {
        let data_dir = data_dir.into();
        let build_scheme = build_scheme.into();
        let token_store = Arc::new(SessionTokenStore::new(secrets));
        let profile_cache = ProfileCache::new(&data_dir);
        let client = HostedClient::new();

        let (mut has_token, mut cached_user) = match config.origin() {
            Some(origin) => {
                let has_token = token_store.read(origin).unwrap_or_else(|error| {
                    log::warn!("the session could not be read: {error}");
                    None
                });
                (has_token.is_some(), profile_cache.read(origin))
            }
            None => (false, None),
        };

        let (reg, active_library_dir) = LibraryRegistry::settle_for_startup(
            &data_dir,
            has_token,
            cached_user.as_ref().map(|u| u.id.as_str()),
        )
        .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?;

        // The account was deleted, and the app stopped before its session here was
        // cleared.
        if let Some(origin) = config.origin()
            && cached_user.as_ref().is_some_and(|u| reg.is_closed(&u.id))
        {
            end_session(origin, &token_store, &profile_cache, &data_dir);
            has_token = false;
            cached_user = None;
        }

        let initial_status = if has_token {
            SessionStatus::Checking
        } else if cached_user
            .as_ref()
            .is_some_and(|u| reg.is_active_account(&u.id))
        {
            // The session is gone from the keychain and the author never
            // signed out: as one that ran out.
            SessionStatus::NeedsReauth
        } else {
            SessionStatus::SignedOut
        };

        let initial_state = AccountState {
            hosted_configured: config.is_configured(),
            origin: config.origin().cloned(),
            status: initial_status,
            user: cached_user.filter(|_| initial_status != SessionStatus::SignedOut),
            providers: AuthProviders::default(),
            is_account_library: !reg.is_active_local(),
            active_library_dir,
        };

        Ok(Self {
            config,
            data_dir,
            build_scheme,
            token_store,
            profile_cache,
            client,
            state: Mutex::new(initial_state),
            deleting: Mutex::new(()),
            verified: Mutex::new(None),
        })
    }

    #[must_use]
    pub fn config(&self) -> &HostedConfig {
        &self.config
    }

    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    #[must_use]
    pub fn client(&self) -> &HostedClient {
        &self.client
    }

    #[must_use]
    pub fn token_store(&self) -> &Arc<SessionTokenStore> {
        &self.token_store
    }

    /// Current bearer token if Hosted is configured and a token is stored.
    pub fn current_token(&self) -> Option<String> {
        let origin = self.config.origin()?;
        self.token_store.read(origin).ok().flatten()
    }

    /// Snapshot of the current [`AccountState`].
    #[must_use]
    pub fn state(&self) -> AccountState {
        self.state.lock().expect("account state lock").clone()
    }

    /// After `<data>/libraries.json` pointed the signed-in account at another
    /// directory (a 0.1 import while signed in): the state names it as the
    /// account's library. Changes nothing unless the active entry is the
    /// signed-in user's account library.
    pub fn reload_active_library(&self) -> AccountState {
        let registry = {
            let _held = registry_lock();
            LibraryRegistry::load_or_init(&self.data_dir)
        };
        let mut guard = self.state.lock().expect("account state lock");
        if let Ok(registry) = registry
            && let Some(user) = guard.user.as_ref()
            && registry.is_active_account(&user.id)
        {
            guard.active_library_dir = registry.active_library_dir(&self.data_dir);
            guard.is_account_library = true;
        }
        guard.clone()
    }

    /// What the service offers to sign in with besides an email, asked when
    /// the sign-in dialog opens and, once on a device, for the welcome
    /// (ACC-002: not at every start, which told the service of everybody who
    /// never signs in). `None` when it did not say.
    pub fn ask_providers(&self) -> Option<AuthProviders> {
        let offered = self.client.providers(self.config.origin()?).ok()?;
        self.state.lock().expect("account state lock").providers = offered;
        Some(offered)
    }

    /// Bootstrap session state against the Hosted origin (or settle immediately in local-only mode).
    /// Without a session nothing is sent, but for one that was lost: whether its account
    /// still exists.
    pub fn bootstrap(&self) -> AccountState {
        let Some(origin) = self.config.origin() else {
            return self.state();
        };

        let rev_before = self.token_store.revision();
        let token = self.token_store.read(origin).ok().flatten();

        let Some(token) = token else {
            if self.state().status == SessionStatus::NeedsReauth {
                return self.refused(rev_before, self.profile_cache.read(origin));
            }
            let held = registry_lock();
            let mut reg = LibraryRegistry::load_or_init(&self.data_dir)
                .unwrap_or_else(|_| LibraryRegistry::default_local());
            let dir = reg
                .activate_local(&self.data_dir)
                .unwrap_or_else(|_| reg.local_library_dir(&self.data_dir));
            drop(held);
            let mut guard = self.state.lock().expect("account state lock");
            guard.status = SessionStatus::SignedOut;
            guard.user = None;
            guard.active_library_dir = dir;
            guard.is_account_library = false;
            return guard.clone();
        };

        let cached_user = self.profile_cache.read(origin);
        match self.client.get_session(origin, &token) {
            Ok(Some((user, replacement_token))) => {
                if self.token_store.revision() != rev_before {
                    return self.state();
                }
                if let Some(new_tok) = replacement_token {
                    let _ = self
                        .token_store
                        .capture_if_revision(origin, rev_before, &new_tok);
                }
                let _ = self.profile_cache.write(origin, &user);
                if let Ok(state) = self.apply_connected_user(user) {
                    return state;
                }
                self.state()
            }
            Ok(None) => self.refused(rev_before, cached_user),
            Err(err) if err.code == AccountErrorCode::Unauthorized => {
                self.refused(rev_before, cached_user)
            }
            Err(_) => {
                if self.token_store.revision() != rev_before {
                    return self.state();
                }
                // Offline startup: preserve active account library and cached user profile.
                let mut guard = self.state.lock().expect("account state lock");
                guard.status = SessionStatus::Offline;
                if guard.user.is_none() {
                    guard.user = cached_user;
                }
                guard.clone()
            }
        }
    }

    pub fn sign_in_email(&self, email: &str, password: &str) -> Result<AccountState, AccountError> {
        let origin = self.require_origin()?;
        let (user, token) = self.client.sign_in_email(origin, email, password)?;
        self.finish_sign_in(origin, user, &token)
    }

    pub fn sign_up_email(
        &self,
        name: &str,
        email: &str,
        password: &str,
    ) -> Result<SignUpOutcome, AccountError> {
        let origin = self.require_origin()?;
        let (user_opt, token_opt) = self.client.sign_up_email(origin, name, email, password)?;
        if let (Some(user), Some(token)) = (user_opt.clone(), token_opt)
            && user.email_verified
        {
            let state = self.finish_sign_in(origin, user, &token)?;
            return Ok(SignUpOutcome::SignedIn(state));
        }
        Ok(SignUpOutcome::VerificationRequired {
            email: email.trim().to_string(),
        })
    }

    pub fn send_verification_otp(
        &self,
        email: &str,
        purpose: OtpPurpose,
    ) -> Result<(), AccountError> {
        let origin = self.require_origin()?;
        self.client.send_verification_otp(origin, email, purpose)
    }

    pub fn verify_email_otp(
        &self,
        email: &str,
        otp: &str,
        password_fallback: Option<&str>,
    ) -> Result<AccountState, AccountError> {
        let origin = self.require_origin()?;
        let this = Some((email.trim().to_owned(), otp.trim().to_owned()));
        let verified = || self.verified.lock().unwrap_or_else(|e| e.into_inner());
        let again = *verified() == this;
        if !again {
            let (user_opt, token_opt) = self.client.verify_email_otp(origin, email, otp)?;
            if let (Some(user), Some(token)) = (user_opt, token_opt) {
                return self.finish_sign_in(origin, user, &token);
            }
            *verified() = this;
        }
        if let Some(pw) = password_fallback.filter(|p| !p.is_empty()) {
            return self.sign_in_email(email, pw);
        }
        Err(AccountError::new(
            AccountErrorCode::Unauthorized,
            "Email verified; please sign in with your password",
        ))
    }

    pub fn sign_in_email_otp(&self, email: &str, otp: &str) -> Result<AccountState, AccountError> {
        let origin = self.require_origin()?;
        let (user, token) = self.client.sign_in_email_otp(origin, email, otp)?;
        self.finish_sign_in(origin, user, &token)
    }

    pub fn request_password_reset(&self, email: &str) -> Result<(), AccountError> {
        let origin = self.require_origin()?;
        self.client.request_password_reset(origin, email)
    }

    pub fn reset_password(
        &self,
        email: &str,
        otp: &str,
        new_password: &str,
    ) -> Result<(), AccountError> {
        let origin = self.require_origin()?;
        self.client.reset_password(origin, email, otp, new_password)
    }

    /// Generate PKCE state, persist it to `<data>/native-oauth-state.json`, and return the
    /// browser redirect URL (`/api/auth/oauth-redirect/:provider?...`).
    pub fn start_oauth(&self, provider: OAuthProvider) -> Result<String, AccountError> {
        let origin = self.require_origin()?;
        let pending = PendingNativeOAuth::generate(provider.id());
        save_pending_oauth(&self.data_dir, &pending)
            .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?;
        Ok(build_oauth_redirect_url(origin, &pending))
    }

    /// Handle a deep-link callback URL (`drifting://auth/callback?...`), verify & consume the
    /// persisted PKCE state (supporting both live and cold-start callbacks), exchange the code
    /// for a bearer token, and switch to the user's isolated account library.
    pub fn complete_oauth_callback_url(
        &self,
        callback_url: &str,
    ) -> Result<AccountState, AccountError> {
        let origin = self.require_origin()?;
        let parsed = parse_oauth_callback_url(callback_url, &self.build_scheme)
            .map_err(|code| AccountError::new(code, "Invalid OAuth callback URL"))?;
        let pending = consume_pending_oauth(&self.data_dir, &parsed.native_state)
            .map_err(|code| AccountError::new(code, "OAuth state verification failed"))?;
        let (user, token) = self
            .client
            .exchange_native_oauth(origin, &parsed.code, &pending)?;
        self.finish_sign_in(origin, user, &token)
    }

    /// Stop waiting for the browser: a callback that still arrives signs
    /// nobody in.
    pub fn cancel_oauth(&self) {
        clear_pending_oauth(&self.data_dir);
    }

    /// Update profile name and/or avatar image.
    pub fn update_profile(
        &self,
        name: Option<&str>,
        image: Option<Option<&str>>,
    ) -> Result<AccountState, AccountError> {
        let origin = self.require_origin()?;
        let token = self.require_token(origin)?;
        let updated_opt = self.client.update_user(origin, &token, name, image)?;

        let mut guard = self.state.lock().expect("account state lock");
        if let Some(updated) = updated_opt {
            let _ = self.profile_cache.write(origin, &updated);
            guard.user = Some(updated);
        } else if let Some(existing) = guard.user.as_mut() {
            if let Some(n) = name
                && let Ok(valid) = validate_profile_name(n)
            {
                existing.name = valid;
            }
            if let Some(img_opt) = image {
                existing.image = img_opt.and_then(|s| normalize_avatar(Some(s)));
            }
            let _ = self.profile_cache.write(origin, existing);
        }
        Ok(guard.clone())
    }

    /// Change the signed-in user's password and rotate the local session token.
    pub fn change_password(
        &self,
        current_password: &str,
        new_password: &str,
    ) -> Result<AccountState, AccountError> {
        let origin = self.require_origin()?;
        let rev_before = self.token_store.revision();
        let token = self.require_token(origin)?;
        let replacement =
            self.client
                .change_password(origin, &token, current_password, new_password)?;
        if let Some(new_token) = replacement {
            let _ = self
                .token_store
                .capture_if_revision(origin, rev_before, &new_token);
        }
        Ok(self.state())
    }

    /// Sign out: clear the stored session token, clear the profile cache and pending OAuth state,
    /// switch `<data>/libraries.json` back to the local library (leaving the account library
    /// directory untouched on disk), and notify the Hosted server best-effort.
    pub fn sign_out(&self) -> Result<AccountState, AccountError> {
        let Some(origin) = self.config.origin() else {
            return Ok(self.state());
        };
        let old_token = self.token_store.read(origin).ok().flatten();
        self.token_store
            .clear(origin)
            .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?;
        self.profile_cache.clear();
        clear_pending_oauth(&self.data_dir);

        if let Some(tok) = old_token {
            let _ = self.client.sign_out(origin, &tok);
        }

        let local_dir = {
            let _held = registry_lock();
            let mut reg = LibraryRegistry::load_or_init(&self.data_dir)
                .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?;
            reg.activate_local(&self.data_dir)
                .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?
        };

        let mut guard = self.state.lock().expect("account state lock");
        guard.status = SessionStatus::SignedOut;
        guard.user = None;
        guard.active_library_dir = local_dir;
        guard.is_account_library = false;
        Ok(guard.clone())
    }

    /// The links the signed-in account shares, and stopping one of them.
    pub fn shares(&self) -> Result<Vec<Share>, AccountError> {
        let origin = self.require_origin()?;
        self.client.shares(origin, &self.require_token(origin)?)
    }

    pub fn stop_share(&self, id: &str) -> Result<(), AccountError> {
        let origin = self.require_origin()?;
        self.client
            .stop_share(origin, &self.require_token(origin)?, id)
    }

    /// Mails the signed-in account the code that deletes it.
    pub fn request_deletion_code(&self) -> Result<(), AccountError> {
        let origin = self.require_origin()?;
        let token = self.require_token(origin)?;
        self.client.send_deletion_code(origin, &token)
    }

    /// Deletes the signed-in account with the mailed `code`; the books on this
    /// device stay ([`LibraryRegistry::close_account`]).
    ///
    /// The answer to a deletion can be lost, and asked again the session is gone
    /// with the account: before either is reported as a failure the service is asked
    /// whether the account still exists.
    pub fn delete_account(&self, code: &str) -> Result<AccountState, AccountError> {
        let origin = self.require_origin()?;
        let token = self.require_token(origin)?;
        let subject = self.subject(origin).ok_or_else(|| {
            AccountError::new(AccountErrorCode::Unauthorized, "Not signed in to Hosted")
        })?;
        let _deleting = self.deleting.lock().unwrap_or_else(|e| e.into_inner());
        match self.client.delete_account(origin, &token, code) {
            Ok(()) => {}
            Err(error) if self.answer_says_nothing(&error) => {
                if !self
                    .client
                    .is_account_deleted(origin, &subject)
                    .unwrap_or(false)
                {
                    return Err(error);
                }
            }
            Err(error) => return Err(error),
        }
        self.close_account(origin, &subject, false)
            .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e))
    }

    /// Whether a failed deletion may have deleted the account all the same.
    fn answer_says_nothing(&self, error: &AccountError) -> bool {
        matches!(
            error.code,
            AccountErrorCode::Network | AccountErrorCode::Unauthorized
        ) || (error.code == AccountErrorCode::Unknown
            && error.status.is_none_or(|status| status >= 500))
    }

    /// The service refused this session (401) while the app was running: the state
    /// after asking whether the account is gone ([`Self::bootstrap`] asks the same
    /// at startup).
    pub fn session_refused(&self) -> AccountState {
        let Some(origin) = self.config.origin() else {
            return self.state();
        };
        let revision = self.token_store.revision();
        let cached = self.profile_cache.read(origin);
        self.refused(revision, cached)
    }

    /// A 401: the session ran out, and the account library stays open for signing in
    /// again; or the account was deleted, on another device or by the operator, and
    /// its library is the local one from now on. Only the service's plain word that it
    /// was deleted counts as that.
    fn refused(&self, revision: u64, cached_user: Option<HostedUser>) -> AccountState {
        // The author's own deletion under way: its answer settles this.
        let _deleting = self.deleting.lock().unwrap_or_else(|e| e.into_inner());
        if self.token_store.revision() != revision {
            return self.state();
        }
        let Some(origin) = self.config.origin() else {
            return self.state();
        };
        let subject = self.subject(origin);
        // The last answer to a session that is over, its account left or deleted
        // here: nobody is signed in to be asked again (X-w1-7).
        if subject.is_none() && !matches!(self.token_store.read(origin), Ok(Some(_))) {
            return self.state();
        }
        if let Some(subject) = subject {
            match self.client.is_account_deleted(origin, &subject) {
                Ok(true) if self.token_store.revision() == revision => {
                    match self.close_account(origin, &subject, true) {
                        Ok(state) => return state,
                        // Asked again at the next start.
                        Err(error) => log::error!(
                            "the deleted account's library could not be kept as the local one: {error}"
                        ),
                    }
                }
                Ok(_) => {}
                Err(error) => log::info!("could not ask whether the account still exists: {error}"),
            }
        }
        if self.token_store.revision() != revision {
            return self.state();
        }
        let mut guard = self.state.lock().expect("account state lock");
        guard.status = SessionStatus::NeedsReauth;
        if guard.user.is_none() {
            guard.user = cached_user;
        }
        guard.clone()
    }

    /// The id of the account this device is signed in to: the session's, the cached
    /// profile's, or the open library's.
    fn subject(&self, origin: &HostedOrigin) -> Option<String> {
        let signed_in = {
            let guard = self.state.lock().expect("account state lock");
            guard.user.as_ref().map(|u| u.id.clone())
        };
        signed_in
            .or_else(|| self.profile_cache.read(origin).map(|u| u.id))
            .or_else(|| self.library_account())
            .filter(|id| !id.trim().is_empty())
    }

    /// The id of the account whose library is the active one.
    #[must_use]
    pub fn library_account(&self) -> Option<String> {
        let _held = registry_lock();
        LibraryRegistry::load_or_init(&self.data_dir)
            .ok()?
            .active_account_subject()
            .map(ToOwned::to_owned)
    }

    /// The account is gone: its library becomes the local one, and only then is the
    /// session here cleared. Stopped in between, the next start finds the account
    /// closed and clears it ([`Self::new`]); stopped before, it asks the service
    /// again.
    fn close_account(
        &self,
        origin: &HostedOrigin,
        subject: &str,
        tell: bool,
    ) -> Result<AccountState, String> {
        let dir = {
            let _held = registry_lock();
            LibraryRegistry::load_or_init(&self.data_dir)?.close_account(
                &self.data_dir,
                subject,
                tell,
            )?
        };
        end_session(
            origin,
            &self.token_store,
            &self.profile_cache,
            &self.data_dir,
        );
        let mut guard = self.state.lock().expect("account state lock");
        guard.status = SessionStatus::SignedOut;
        guard.user = None;
        guard.active_library_dir = dir;
        guard.is_account_library = false;
        Ok(guard.clone())
    }

    fn require_origin(&self) -> Result<&HostedOrigin, AccountError> {
        self.config.origin().ok_or_else(|| {
            AccountError::new(
                AccountErrorCode::HostedNotConfigured,
                "Hosted service is not configured in local-only mode",
            )
        })
    }

    fn require_token(&self, origin: &HostedOrigin) -> Result<String, AccountError> {
        self.token_store
            .read(origin)
            .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?
            .ok_or_else(|| {
                AccountError::new(AccountErrorCode::Unauthorized, "Not signed in to Hosted")
            })
    }

    fn finish_sign_in(
        &self,
        origin: &HostedOrigin,
        user: HostedUser,
        token: &str,
    ) -> Result<AccountState, AccountError> {
        self.token_store
            .write(origin, token)
            .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?;
        self.profile_cache
            .write(origin, &user)
            .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?;
        self.apply_connected_user(user)
    }

    fn apply_connected_user(&self, user: HostedUser) -> Result<AccountState, AccountError> {
        let account_dir = {
            let _held = registry_lock();
            let mut reg = LibraryRegistry::load_or_init(&self.data_dir)
                .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?;
            reg.activate_account(&self.data_dir, &user.id)
                .map_err(|e| AccountError::new(AccountErrorCode::Unknown, e.to_string()))?
        };

        let mut guard = self.state.lock().expect("account state lock");
        guard.status = SessionStatus::Connected;
        guard.user = Some(user);
        guard.active_library_dir = account_dir;
        guard.is_account_library = true;
        Ok(guard.clone())
    }
}
