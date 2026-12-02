//! Model servers reached over OpenAI-compatible Chat Completions (in the
//! app 「自定义服务」): which addresses are accepted, and what a server says
//! about its models. Chat itself goes through the shared transport with
//! [`crate::chat`].
//!
//! This computer (`localhost`, `*.localhost`, `127.0.0.0/8`, `::1`) and the
//! local network (`10/8`, `172.16/12`, `192.168/16`, `*.local`) — the same
//! single rule [`dr_platform::proxy::reach`] uses to bypass the system proxy —
//! are accepted over `http` or `https`. Anywhere else is a service on the
//! internet, accepted over `https` only (作者 2026-11-23,
//! chihumyum/Drifting#3); plain `http` to it is refused before any request. An
//! address written without a scheme is `http` here and `https` on the internet
//! (作者 2026-11-24).

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use reqwest::Url;
use serde_json::{Value, json};

use crate::{HttpClient, ProviderError, Result};

const MAX_LIST_BYTES: usize = 4 * 1024 * 1024;
const MAX_MODELS: usize = 500;
/// `/api/show` is asked about this many models at most.
const MAX_SHOWN: usize = 64;
const LIST_TIMEOUT: Duration = Duration::from_secs(10);
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a local model may stay silent: loading a large model into memory
/// the first time can take minutes before the first byte (the providers'
/// client gives up after 90 s). Used for chat and 「测试连接」 alike.
pub const MODEL_WAIT: Duration = Duration::from_secs(300);
const MIN_CONTEXT: u64 = 256;
const MAX_CONTEXT: u64 = 100_000_000;

/// Where an accepted address is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    ThisComputer,
    LocalNetwork,
    /// Neither: a service on the internet, `https` only.
    Internet,
}

impl Reach {
    /// This computer or the local network.
    pub fn is_local(self) -> bool {
        self != Self::Internet
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AddressError {
    /// Not an http(s) address one can connect to.
    #[error("not an http address")]
    Invalid,
    /// An address on the internet over plain `http`.
    #[error("an address on the internet needs https")]
    NeedsHttps,
}

/// A parsed, accepted server address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalAddress {
    /// `scheme://host[:port][/path]` without a trailing `/` or `/v1`.
    pub base_url: String,
    /// What the settings show: `host[:port]` (a standard port left out),
    /// this computer as `localhost`.
    pub display: String,
    pub reach: Reach,
}

impl LocalAddress {
    /// What the author pasted. A missing scheme means `http://` on this
    /// computer and the local network, `https://` on the internet (作者
    /// 2026-11-24, S2); a written `http://` to the internet is still refused.
    pub fn parse(raw: &str) -> std::result::Result<Self, AddressError> {
        let raw = raw.trim();
        if raw.is_empty() || raw.chars().any(char::is_whitespace) {
            return Err(AddressError::Invalid);
        }
        if !raw.contains("://") {
            return match Self::parse(&format!("http://{raw}")) {
                Err(AddressError::NeedsHttps) => Self::parse(&format!("https://{raw}")),
                local => local,
            };
        }
        let mut url = Url::parse(raw).map_err(|_| AddressError::Invalid)?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(AddressError::Invalid);
        }
        let reach = reach(&url).ok_or(AddressError::Invalid)?;
        if reach == Reach::Internet && url.scheme() != "https" {
            return Err(AddressError::NeedsHttps);
        }
        let mut path = url.path().trim_end_matches('/').to_owned();
        if let Some(stripped) = path.strip_suffix("/v1") {
            path = stripped.trim_end_matches('/').to_owned();
        }
        url.set_path(&path);
        let base_url = url.as_str().trim_end_matches('/').to_owned();
        let host = match reach {
            Reach::ThisComputer => {
                let raw_host = url.host_str().unwrap_or_default().trim_end_matches('.');
                if raw_host.to_ascii_lowercase().ends_with(".localhost") {
                    raw_host.to_owned()
                } else {
                    "localhost".to_owned()
                }
            }
            Reach::LocalNetwork | Reach::Internet => url.host_str().unwrap_or_default().to_owned(),
        };
        let display = match url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host,
        };
        Ok(Self {
            base_url,
            display,
            reach,
        })
    }

    fn at(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }
}

/// Whether what was typed names a place on the internet, `http` or `https`:
/// the form shows the key field for it at once (作者 2026-11-24).
pub fn on_the_internet(raw: &str) -> bool {
    match LocalAddress::parse(raw) {
        Ok(address) => address.reach == Reach::Internet,
        Err(error) => error == AddressError::NeedsHttps,
    }
}

/// Where a URL's host is. `None` only without a host. Delegates to
/// [`dr_platform::proxy::reach`] so custom-service validation and proxy
/// direct-connect use one single definition of this computer and the local
/// network (`localhost`, `*.localhost`, `127.0.0.0/8`, `::1`, `10/8`,
/// `172.16/12`, `192.168/16`, `*.local`).
fn reach(url: &Url) -> Option<Reach> {
    let host = url.host_str()?;
    Some(match dr_platform::proxy::reach(host) {
        Some(dr_platform::proxy::Reach::ThisComputer) => Reach::ThisComputer,
        Some(dr_platform::proxy::Reach::LocalNetwork) => Reach::LocalNetwork,
        None => Reach::Internet,
    })
}

/// The transport's check for a frozen route: the same rule as the settings
/// form, so a hand-edited setting cannot widen it.
pub(crate) fn validate_endpoint(endpoint: &str) -> Result<()> {
    let url = Url::parse(endpoint).map_err(ProviderError::network)?;
    let refused = !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || match reach(&url) {
            None => true,
            Some(Reach::Internet) => url.scheme() != "https",
            Some(Reach::ThisComputer | Reach::LocalNetwork) => false,
        };
    if refused {
        return Err(ProviderError::new(
            dr_agent::ModelErrorCategory::Unsupported,
            false,
        ));
    }
    Ok(())
}

/// The software a server was recognized as, by an endpoint only it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Software {
    Ollama,
    LmStudio,
    LlamaCpp,
}

impl Software {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ollama => "Ollama",
            Self::LmStudio => "LM Studio",
            Self::LlamaCpp => "llama.cpp",
        }
    }
}

/// A model the Agent can use: neither an embedding model nor one the
/// server says cannot call tools.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalModel {
    pub id: String,
    /// What the server reported, when it did. It is often the model's
    /// maximum, not what the server actually runs with.
    pub context_window: Option<u64>,
    /// Whether the model takes images, as the server says (CM4a): Ollama's
    /// `vision` capability, LM Studio's `vlm` type, the `image` input
    /// modality llama.cpp (and servers like it) list for a model, or
    /// llama.cpp's `/props` `modalities.vision`. `None`: it does not say,
    /// which counts as no.
    pub image_input: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovery {
    pub software: Option<Software>,
    pub models: Vec<LocalModel>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DiscoverError {
    /// Nothing answered.
    #[error("the server could not be reached")]
    Unreachable,
    /// The server wants a (different) key.
    #[error("the server refused the key")]
    Unauthorized,
    /// The server answered, but gave no model list.
    #[error("the server gave no model list")]
    NoList,
    /// The server gave its list, but every model on it is an embedding model
    /// or one the server says cannot use tools (or the list is empty).
    #[error("the server has no model that can use tools")]
    NoToolModels,
}

/// A model id as a server gives it or the author types it: trimmed, no
/// control characters, at most 256 bytes. `qwen3:14b`, `qwen/qwen3-30b`.
pub fn valid_model_id(id: &str) -> bool {
    let id = id.trim();
    !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
}

fn get(http: &HttpClient, url: String, key: Option<&str>) -> reqwest::RequestBuilder {
    let request = http
        .raw()
        .get(http.destination(url))
        .header("accept", "application/json");
    match key {
        Some(key) => request.bearer_auth(key),
        None => request,
    }
}

async fn json_body(response: reqwest::Response) -> Option<Value> {
    if !response.status().is_success() {
        return None;
    }
    crate::oauth::bounded_json(response, MAX_LIST_BYTES)
        .await
        .ok()
}

/// Is anything answering at this address with this key? Any reply but an
/// authentication refusal counts: a server without a model list is still up.
pub async fn check(
    http: &HttpClient,
    address: &LocalAddress,
    key: Option<&str>,
) -> std::result::Result<(), DiscoverError> {
    let response = get(http, address.at("/v1/models"), key)
        .timeout(LIST_TIMEOUT)
        .send()
        .await
        .map_err(|_| DiscoverError::Unreachable)?;
    match response.status().as_u16() {
        401 | 403 => Err(DiscoverError::Unauthorized),
        _ => Ok(()),
    }
}

/// Asks the server for its models (`/v1/models`), recognizes the software,
/// and reads what it says about each model's context and tools.
pub async fn discover(
    http: &HttpClient,
    address: &LocalAddress,
    key: Option<&str>,
) -> std::result::Result<Discovery, DiscoverError> {
    let response = get(http, address.at("/v1/models"), key)
        .timeout(LIST_TIMEOUT)
        .send()
        .await
        .map_err(|_| DiscoverError::Unreachable)?;
    match response.status().as_u16() {
        401 | 403 => return Err(DiscoverError::Unauthorized),
        200..=299 => {}
        _ => return Err(DiscoverError::NoList),
    }
    let list = json_body(response).await.ok_or(DiscoverError::NoList)?;
    let rows: Vec<&Value> = list
        .get("data")
        .and_then(Value::as_array)
        .ok_or(DiscoverError::NoList)?
        .iter()
        .take(MAX_MODELS)
        .collect();
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for row in &rows {
        let Some(id) = row.get("id").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if !valid_model_id(id) || !seen.insert(id.to_owned()) {
            continue;
        }
        found.push(Found {
            id: id.to_owned(),
            context: row_context(row),
            embedding: None,
            tools: None,
            image_input: row_image_input(row),
        });
    }
    let software = if rows
        .iter()
        .any(|row| row.get("owned_by").and_then(Value::as_str) == Some("llamacpp"))
    {
        Some(Software::LlamaCpp)
    } else if ollama(http, address, key).await {
        Some(Software::Ollama)
    } else if let Some(models) = lm_studio(http, address, key).await {
        for model in &mut found {
            if let Some(row) = models.get(&model.id) {
                let kind = row.get("type").and_then(Value::as_str);
                model.embedding = kind.map(|kind| kind == "embeddings");
                // `vlm` is a model that takes images, `llm` one that does not.
                if let Some(kind @ ("llm" | "vlm")) = kind {
                    model.image_input = Some(kind == "vlm");
                }
                if let Some(context) = number(row.get("max_context_length")) {
                    model.context = Some(context);
                }
            }
        }
        Some(Software::LmStudio)
    } else {
        None
    };
    match software {
        Some(Software::Ollama) => {
            for model in found.iter_mut().take(MAX_SHOWN) {
                show(http, address, key, model).await;
            }
        }
        Some(Software::LlamaCpp) => {
            let props = llama_props(http, address, key).await;
            if let Some(context) = props.as_ref().and_then(llama_context) {
                for model in &mut found {
                    model.context = Some(context);
                }
            }
            // Older servers list no modalities: `/props` says whether the
            // loaded model reads images.
            if let Some(vision) = props.as_ref().and_then(llama_vision) {
                for model in found.iter_mut().filter(|m| m.image_input.is_none()) {
                    model.image_input = Some(vision);
                }
            }
        }
        _ => {}
    }
    let models: Vec<LocalModel> = found
        .into_iter()
        .filter(|model| {
            !model
                .embedding
                .unwrap_or_else(|| model.id.to_ascii_lowercase().contains("embed"))
                && model.tools != Some(false)
        })
        .map(|model| LocalModel {
            id: model.id,
            context_window: model.context,
            image_input: model.image_input,
        })
        .collect();
    if models.is_empty() {
        return Err(DiscoverError::NoToolModels);
    }
    Ok(Discovery { software, models })
}

struct Found {
    id: String,
    context: Option<u64>,
    /// `None`: the server did not say; the name decides.
    embedding: Option<bool>,
    /// `Some(false)` only when the server says the model has no tools.
    tools: Option<bool>,
    /// `None`: the server did not say whether it takes images.
    image_input: Option<bool>,
}

/// The `architecture.input_modalities` llama.cpp (and servers following
/// OpenRouter's model shape) give a `/v1/models` row: `image` among them is
/// a model that reads images.
fn row_image_input(row: &Value) -> Option<bool> {
    row.get("architecture")?
        .get("input_modalities")?
        .as_array()
        .map(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("image")))
}

fn number(value: Option<&Value>) -> Option<u64> {
    value
        .and_then(Value::as_u64)
        .filter(|n| (MIN_CONTEXT..=MAX_CONTEXT).contains(n))
}

/// Context fields some OpenAI-compatible servers put on `/v1/models` rows
/// (vLLM's `max_model_len`, llama.cpp's training size).
fn row_context(row: &Value) -> Option<u64> {
    number(row.get("max_model_len"))
        .or_else(|| number(row.get("context_length")))
        .or_else(|| number(row.get("max_context_length")))
        .or_else(|| number(row.get("meta").and_then(|meta| meta.get("n_ctx_train"))))
}

/// Ollama answers `GET /api/version` with `{"version": "…"}`.
async fn ollama(http: &HttpClient, address: &LocalAddress, key: Option<&str>) -> bool {
    let Ok(response) = get(http, address.at("/api/version"), key)
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
    else {
        return false;
    };
    json_body(response)
        .await
        .is_some_and(|value| value.get("version").and_then(Value::as_str).is_some())
}

/// LM Studio's own `GET /api/v0/models` gives each model a `type` (`llm`,
/// `vlm`, `embeddings`) and its `max_context_length`.
async fn lm_studio(
    http: &HttpClient,
    address: &LocalAddress,
    key: Option<&str>,
) -> Option<HashMap<String, Value>> {
    let response = get(http, address.at("/api/v0/models"), key)
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .ok()?;
    let value = json_body(response).await?;
    let rows = value.get("data")?.as_array()?;
    let typed = rows.iter().any(|row| {
        matches!(
            row.get("type").and_then(Value::as_str),
            Some("llm" | "vlm" | "embeddings")
        )
    });
    typed.then(|| {
        rows.iter()
            .filter_map(|row| Some((row.get("id")?.as_str()?.to_owned(), row.clone())))
            .collect()
    })
}

/// Ollama's `POST /api/show`: `capabilities` (`completion`, `tools`,
/// `embedding` …) and `model_info["<architecture>.context_length"]`.
async fn show(http: &HttpClient, address: &LocalAddress, key: Option<&str>, model: &mut Found) {
    let mut request = http
        .raw()
        .post(http.destination(address.at("/api/show")))
        .header("accept", "application/json")
        .json(&json!({"model": model.id}))
        .timeout(PROBE_TIMEOUT);
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }
    let Ok(response) = request.send().await else {
        return;
    };
    let Some(value) = json_body(response).await else {
        return;
    };
    if let Some(capabilities) = value.get("capabilities").and_then(Value::as_array) {
        let has = |name: &str| capabilities.iter().any(|c| c.as_str() == Some(name));
        model.embedding = Some(has("embedding") && !has("completion"));
        model.tools = Some(has("tools"));
        model.image_input = Some(has("vision"));
    }
    if let Some(info) = value.get("model_info").and_then(Value::as_object) {
        let architecture = info.get("general.architecture").and_then(Value::as_str);
        let context = architecture
            .and_then(|arch| number(info.get(&format!("{arch}.context_length"))))
            .or_else(|| {
                info.iter()
                    .filter(|(name, _)| name.ends_with(".context_length"))
                    .find_map(|(_, value)| number(Some(value)))
            });
        if context.is_some() {
            model.context = context;
        }
    }
}

/// llama.cpp's `GET /props`.
async fn llama_props(
    http: &HttpClient,
    address: &LocalAddress,
    key: Option<&str>,
) -> Option<Value> {
    let response = get(http, address.at("/props"), key)
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .ok()?;
    json_body(response).await
}

/// The context llama.cpp actually runs with.
fn llama_context(props: &Value) -> Option<u64> {
    number(
        props
            .get("default_generation_settings")
            .and_then(|settings| settings.get("n_ctx")),
    )
}

/// Whether llama.cpp's loaded model reads images (`modalities.vision`).
fn llama_vision(props: &Value) -> Option<bool> {
    props.get("modalities")?.get("vision")?.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four groups: this computer and the local network over `http` or
    /// `https`; the internet over `https`; the internet over `http` refused.
    #[test]
    fn the_internet_needs_https_and_this_network_takes_either() {
        for (raw, base, display, reach) in [
            (
                "http://localhost:11434",
                "http://localhost:11434",
                "localhost:11434",
                Reach::ThisComputer,
            ),
            (
                "localhost:1234",
                "http://localhost:1234",
                "localhost:1234",
                Reach::ThisComputer,
            ),
            (
                " http://127.0.0.1:8080/v1/ ",
                "http://127.0.0.1:8080",
                "localhost:8080",
                Reach::ThisComputer,
            ),
            (
                "http://[::1]:11434",
                "http://[::1]:11434",
                "localhost:11434",
                Reach::ThisComputer,
            ),
            (
                "http://192.168.1.20:11434",
                "http://192.168.1.20:11434",
                "192.168.1.20:11434",
                Reach::LocalNetwork,
            ),
            (
                "10.0.0.5:8000/proxy/v1",
                "http://10.0.0.5:8000/proxy",
                "10.0.0.5:8000",
                Reach::LocalNetwork,
            ),
            (
                "https://172.16.0.9",
                "https://172.16.0.9",
                "172.16.0.9",
                Reach::LocalNetwork,
            ),
            (
                "http://172.31.255.1:80",
                "http://172.31.255.1",
                "172.31.255.1",
                Reach::LocalNetwork,
            ),
            (
                "http://gpu-box.local:11434",
                "http://gpu-box.local:11434",
                "gpu-box.local:11434",
                Reach::LocalNetwork,
            ),
            (
                "https://api.example.com/v1",
                "https://api.example.com",
                "api.example.com",
                Reach::Internet,
            ),
            (
                "https://api.example.com:8443/proxy/v1/",
                "https://api.example.com:8443/proxy",
                "api.example.com:8443",
                Reach::Internet,
            ),
            (
                "https://API.Example.com:443",
                "https://api.example.com",
                "api.example.com",
                Reach::Internet,
            ),
            (
                "https://203.0.113.7",
                "https://203.0.113.7",
                "203.0.113.7",
                Reach::Internet,
            ),
            (
                "https://[2001:db8::1]",
                "https://[2001:db8::1]",
                "[2001:db8::1]",
                Reach::Internet,
            ),
            // Without a scheme (S2, 作者 2026-11-24): `https` on the
            // internet, `http` here (`localhost:1234`, `10.0.0.5:8000/…`
            // above).
            (
                "api.example.com",
                "https://api.example.com",
                "api.example.com",
                Reach::Internet,
            ),
            (
                " API.Example.com:8443/proxy/v1/ ",
                "https://api.example.com:8443/proxy",
                "api.example.com:8443",
                Reach::Internet,
            ),
            (
                "203.0.113.7/v1",
                "https://203.0.113.7",
                "203.0.113.7",
                Reach::Internet,
            ),
            (
                "[2001:db8::1]:8443",
                "https://[2001:db8::1]:8443",
                "[2001:db8::1]:8443",
                Reach::Internet,
            ),
            (
                "intranet:8080",
                "https://intranet:8080",
                "intranet:8080",
                Reach::Internet,
            ),
            (
                "[::1]:11434",
                "http://[::1]:11434",
                "localhost:11434",
                Reach::ThisComputer,
            ),
            (
                "ollama.localhost:11434/v1",
                "http://ollama.localhost:11434",
                "ollama.localhost:11434",
                Reach::ThisComputer,
            ),
            (
                "http://API.LOCALHOST.:8080",
                "http://api.localhost.:8080",
                "api.localhost:8080",
                Reach::ThisComputer,
            ),
            (
                "gpu-box.local:11434/v1",
                "http://gpu-box.local:11434",
                "gpu-box.local:11434",
                Reach::LocalNetwork,
            ),
            (
                "192.168.1.20:1234",
                "http://192.168.1.20:1234",
                "192.168.1.20:1234",
                Reach::LocalNetwork,
            ),
        ] {
            let address = LocalAddress::parse(raw).unwrap_or_else(|e| panic!("{raw}: {e}"));
            assert_eq!(address.base_url, base, "{raw}");
            assert_eq!(address.display, display, "{raw}");
            assert_eq!(address.reach, reach, "{raw}");
            assert_eq!(address.reach.is_local(), reach != Reach::Internet);
            assert_eq!(on_the_internet(raw), reach == Reach::Internet, "{raw}");
            validate_endpoint(&format!("{}/v1/chat/completions", address.base_url)).unwrap();
        }
        // On the internet over a written plain http: refused, here and in
        // the transport.
        for raw in [
            "http://api.example.com/v1",
            " HTTP://api.example.com ",
            "http://example.com:11434",
            "http://172.32.0.1",
            "http://172.15.0.1",
            "http://192.169.0.1",
            "http://11.0.0.1",
            "http://8.8.8.8",
            "http://[fe80::1]:11434",
            "http://[::ffff:203.0.113.7]",
            // Only `::1` counts as this computer, as for the proxy's rule.
            "http://[::ffff:192.168.1.20]:11434",
            "http://local",
            "http://.local",
            "http://.localhost",
            "http://intranet",
        ] {
            assert_eq!(
                LocalAddress::parse(raw),
                Err(AddressError::NeedsHttps),
                "{raw}"
            );
            assert!(on_the_internet(raw), "{raw}");
            assert!(validate_endpoint(raw).is_err(), "{raw}");
        }
        for raw in [
            "",
            "   ",
            "ftp://localhost:21",
            "http://user:pass@localhost:11434",
            "http://localhost:11434/?q=1",
            "http://localhost:11434/#top",
            "http://local host",
            "http://",
            "https://user:pass@api.example.com/v1",
            "https://api.example.com/v1?key=1",
            "https://api.example.com/v1#models",
            "user:pass@api.example.com/v1",
            "api.example.com/v1?key=1",
            "api.example.com/v1#models",
        ] {
            assert_eq!(
                LocalAddress::parse(raw),
                Err(AddressError::Invalid),
                "{raw}"
            );
            assert!(!on_the_internet(raw), "{raw}");
        }
        assert!(validate_endpoint("http://user@localhost:11434/v1").is_err());
        assert!(validate_endpoint("https://user@api.example.com/v1").is_err());
        assert!(validate_endpoint("ftp://api.example.com/v1").is_err());
    }

    #[test]
    fn model_ids_keep_the_servers_own_spelling() {
        for id in [
            "qwen3:14b",
            "qwen/qwen3-30b-a3b",
            "gpt-oss-20b",
            "Llama 3.1",
        ] {
            assert!(valid_model_id(id), "{id}");
        }
        for id in ["", "  ", "a\nb", &"x".repeat(257)] {
            assert!(!valid_model_id(id), "{id:?}");
        }
    }
}
