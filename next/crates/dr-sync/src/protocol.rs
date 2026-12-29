//! The `loro-v2` wire contract: errors, items, batch framing, compression and
//! verified writes. The transport is [`crate::client`].
//!
//! The service stores opaque bytes and one version vector per document
//! (`docs/rust-rewrite/modules/m36-sync-v2.md`). It never parses Loro
//! content, so everything it needs to fold, check and repair a document is in
//! the metadata of an item.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use loro::VersionVector;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use url::Url;

use crate::client::CancelToken;

/// Namespace of the account's Loro log (`/api/sync/v1/loro-v2/...`).
pub const SYNC_NAMESPACE_LORO_V2: &str = "loro-v2";
/// Drifting 0.1's, which this client never reads or writes: `GET /usage` says
/// how much is in it.
pub(crate) const OLD_NAMESPACE: &str = "project-v1";

/// Protocol number sent on every request; the service answers another one
/// with `426`.
pub const SYNC_PROTOCOL_HEADER: &str = "X-Drifting-Sync-Protocol";
pub const SYNC_PROTOCOL: u32 = 1;

/// Names the stream this device's memory belongs to, on every request but
/// the first.
pub const SYNC_STREAM_HEADER: &str = "X-Drifting-Sync-Stream";

/// Content digest of `GET /objects/<id>` (`sha256:<hex>`).
pub const CONTENT_SHA256_HEADER: &str = "X-Content-Sha256";

/// Media type of `/commit` requests and `/fetch` responses.
pub const BATCH_CONTENT_TYPE: &str = "application/vnd.drifting.sync-batch";

/// Largest single object, as transferred (64 MiB).
pub const MAX_OBJECT_BYTES: u64 = 64 * 1024 * 1024;

/// Largest object before compression (256 MiB).
pub const MAX_RAW_BYTES: u64 = 256 * 1024 * 1024;

/// Most items in one batch, up and down.
pub const MAX_BATCH_ITEMS: usize = 256;

/// Most body bytes in a batch of several items, up and down (8 MiB).
pub const MAX_BATCH_BYTES: u64 = 8 * 1024 * 1024;

/// Objects above this size are never in a `/fetch` answer (4 MiB).
pub const MAX_FETCH_OBJECT_BYTES: u64 = 4 * 1024 * 1024;

/// Largest batch header (4 MiB).
pub const MAX_BATCH_HEADER_BYTES: usize = 4 * 1024 * 1024;

/// Most records of a `/changes` page.
pub const MAX_CHANGES_PAGE: usize = 1000;

/// Most documents or attachments of an `/inventory` page.
pub const MAX_INVENTORY_PAGE: usize = 2000;

/// Longest a `/changes` request may be held open, in seconds.
pub const MAX_WAIT_SECONDS: u32 = 25;

/// Default Hosted Sync soft quota (500 MiB).
pub const DEFAULT_QUOTA_BYTES: u64 = 500 * 1024 * 1024;

/// Default Hosted Sync hard limit (1 GiB).
pub const DEFAULT_HARD_LIMIT_BYTES: u64 = 1024 * 1024 * 1024;

/// `comp` of an update compressed with zstd.
pub const COMP_ZSTD: &str = "zstd";
const ZSTD_LEVEL: i32 = 3;

static PART_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Errors produced by the Hosted Sync protocol and engine.
#[derive(Debug, Error)]
pub enum SyncError {
    #[error("invalid sync origin: {0}")]
    InvalidOrigin(String),

    #[error("invalid sync path: {0}")]
    InvalidPath(String),

    #[error("integrity mismatch (expected {expected}, got {actual})")]
    IntegrityMismatch { expected: String, actual: String },

    #[error("sync object size {size} exceeds limit {limit}")]
    ObjectTooLarge { size: u64, limit: u64 },

    #[error("sync transfer cancelled")]
    Cancelled,

    #[error("sync session unauthorized or expired")]
    Unauthorized,

    /// The service no longer speaks this App's protocol (`426`). Never
    /// retried: only an update of the App helps.
    #[error(
        "this version of the App is too old for the sync service (protocol {SYNC_PROTOCOL}, needs {minimum})"
    )]
    UpgradeRequired { minimum: u32, current: u32 },

    /// An operator emptied the account's stream on purpose. This device keeps
    /// its library and uploads nothing.
    #[error("the account's cloud copy was reset; this library no longer syncs")]
    StreamReset,

    /// The service lost writes it had confirmed (a backup was restored).
    /// The engine repairs this itself; it reaches callers only when the
    /// repair keeps failing.
    #[error("the sync service was restored from a backup")]
    StreamRestored { stream: String },

    /// The first import found something in the account's stream.
    #[error("the account already has content")]
    StreamNotEmpty,

    #[error("cloud storage quota exceeded ({used_bytes} / {quota_bytes} bytes)")]
    QuotaExceeded {
        used_bytes: u64,
        quota_bytes: u64,
        hard_limit_bytes: u64,
    },

    /// The service will not have these documents as they are: what is written
    /// in them stays on this device only, which the author has to know.
    #[error("the service refused {documents} documents")]
    Refused { documents: usize },

    /// The service could not be reached at all.
    #[error("sync network offline or unreachable: {0}")]
    Offline(String),

    /// A transfer that had started broke off or stopped moving.
    #[error("sync transfer interrupted: {0}")]
    Interrupted(String),

    #[error("sync server error ({status}): {message}")]
    Server {
        status: u16,
        code: Option<String>,
        message: String,
        /// `Retry-After`, when the service named a time.
        retry_after: Option<Duration>,
    },

    #[error("store error: {0}")]
    Store(#[from] dr_store::StoreError),

    #[error("loro error: {0}")]
    Loro(#[from] loro::LoroError),

    #[error("loro encode error: {0}")]
    LoroEncode(#[from] loro::LoroEncodeError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

impl SyncError {
    /// Whether this error indicates an expired or invalid session token (HTTP 401).
    pub fn is_unauthorized(&self) -> bool {
        matches!(self, Self::Unauthorized)
    }

    /// Whether this error indicates the account's cloud storage quota is full.
    pub fn is_quota_exceeded(&self) -> bool {
        matches!(self, Self::QuotaExceeded { .. })
    }

    /// Whether the service could not be reached.
    pub fn is_offline(&self) -> bool {
        matches!(self, Self::Offline(_))
    }

    /// Whether retrying is pointless until the App or the account changes.
    pub fn stops_sync(&self) -> bool {
        matches!(self, Self::UpgradeRequired { .. } | Self::StreamReset)
    }

    /// Whether nothing else of a cycle can succeed after this error. Any
    /// other failure stays with the step it happened in.
    pub(crate) fn ends_cycle(&self) -> bool {
        matches!(
            self,
            Self::Cancelled
                | Self::Unauthorized
                | Self::Offline(_)
                | Self::StreamRestored { .. }
                | Self::StreamNotEmpty
        ) || self.stops_sync()
    }

    /// How long the service asked to be left alone.
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::Server { retry_after, .. } => *retry_after,
            _ => None,
        }
    }

    /// The kind of failure as a stable identifier (`sync.http-503`,
    /// `sync.offline`, …) for the diagnostic summary: never the error's
    /// text, a path, a document id or anything else from the library.
    pub fn code(&self) -> String {
        let code = match self {
            Self::InvalidOrigin(_) => "sync.invalid-origin",
            Self::InvalidPath(_) => "sync.invalid-path",
            Self::IntegrityMismatch { .. } => "sync.integrity-mismatch",
            Self::ObjectTooLarge { .. } => "sync.object-too-large",
            Self::Cancelled => "sync.cancelled",
            Self::Unauthorized => "sync.reauth-required",
            Self::UpgradeRequired { .. } => "sync.upgrade-required",
            Self::StreamReset => "sync.stream-reset",
            Self::StreamRestored { .. } => "sync.stream-restored",
            Self::StreamNotEmpty => "sync.stream-not-empty",
            Self::QuotaExceeded { .. } => "sync.quota-exceeded",
            Self::Refused { .. } => "sync.refused",
            Self::Offline(_) => "sync.offline",
            Self::Interrupted(_) => "sync.interrupted",
            Self::Server { status, .. } => return format!("sync.http-{status}"),
            Self::Store(dr_store::StoreError::AlreadyOpen(_)) => "sync.store-already-open",
            Self::Store(dr_store::StoreError::Sqlite(_)) => "sync.store-sqlite",
            Self::Store(dr_store::StoreError::Io(_)) => "sync.store-io",
            Self::Store(_) => "sync.store",
            Self::Loro(_) => "sync.loro",
            Self::LoroEncode(_) => "sync.loro-encode",
            Self::Io(_) => "sync.io",
            Self::Json(_) => "sync.json",
        };
        code.to_owned()
    }
}

/// Hosted account storage usage and limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostedUsage {
    pub used_bytes: u64,
    #[serde(default = "default_quota_bytes")]
    pub quota_bytes: u64,
    #[serde(default = "default_hard_limit_bytes")]
    pub hard_limit_bytes: u64,
}

fn default_quota_bytes() -> u64 {
    DEFAULT_QUOTA_BYTES
}

fn default_hard_limit_bytes() -> u64 {
    DEFAULT_HARD_LIMIT_BYTES
}

impl Default for HostedUsage {
    fn default() -> Self {
        Self {
            used_bytes: 0,
            quota_bytes: DEFAULT_QUOTA_BYTES,
            hard_limit_bytes: DEFAULT_HARD_LIMIT_BYTES,
        }
    }
}

/// Check whether importing or queueing a new asset of `incoming_asset_bytes`
/// stays within the account's soft quota (`quota_bytes`, 500 MiB by default).
///
/// Prose/Loro document updates are never blocked by this client preflight; the
/// server still enforces `quota_bytes` / `hard_limit_bytes` (1 GiB).
pub fn check_asset_quota(
    usage: &HostedUsage,
    pending_upload_bytes: u64,
    incoming_asset_bytes: u64,
) -> Result<(), SyncError> {
    let projected = usage
        .used_bytes
        .saturating_add(pending_upload_bytes)
        .saturating_add(incoming_asset_bytes);
    if projected > usage.quota_bytes {
        return Err(SyncError::QuotaExceeded {
            used_bytes: projected,
            quota_bytes: usage.quota_bytes,
            hard_limit_bytes: usage.hard_limit_bytes,
        });
    }
    Ok(())
}

/// One of the two feeds of the account's stream, each with its own cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    /// Updates, document and book tombstones.
    Docs,
    /// Attachments and their tombstones.
    Assets,
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Docs => "docs",
            Self::Assets => "assets",
        }
    }
}

/// An object or tombstone as committed, and as `/changes` returns it.
///
/// Document ids and kinds are opaque strings: books, bodies and Agent
/// conversations all travel as [`SyncItem::Update`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SyncItem {
    /// Loro updates of one document from `start_vv` (exclusive) to `end_vv`.
    /// An empty `start_vv` makes it the document's complete history.
    Update {
        doc_id: String,
        kind: String,
        /// Absent for a document outside every book.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        book_id: Option<String>,
        /// Content format of the document ([`dr_workspace::sync::content_format`]).
        format: u32,
        start_vv: String,
        end_vv: String,
        size: u64,
        sha256: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        comp: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        raw_size: Option<u64>,
        /// Reserved for end-to-end encryption; this version writes none and
        /// reads none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enc: Option<serde_json::Value>,
    },
    /// One immutable file of an attachment.
    Asset {
        asset_id: String,
        variant: String,
        book_id: String,
        mime: String,
        ext: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
        size: u64,
        sha256: String,
    },
    DocPurge {
        doc_id: String,
        kind: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        book_id: Option<String>,
        purged_ms: i64,
    },
    /// Every document and attachment of the book, for good.
    BookPurge { book_id: String, purged_ms: i64 },
    AssetPurge {
        asset_id: String,
        book_id: String,
        purged_ms: i64,
    },
}

impl SyncItem {
    /// Bytes of the body that travels with the item; tombstones have none.
    pub fn size(&self) -> Option<u64> {
        match self {
            Self::Update { size, .. } | Self::Asset { size, .. } => Some(*size),
            _ => None,
        }
    }

    pub fn sha256(&self) -> Option<&str> {
        match self {
            Self::Update { sha256, .. } | Self::Asset { sha256, .. } => Some(sha256),
            _ => None,
        }
    }

    pub fn channel(&self) -> Channel {
        match self {
            Self::Update { .. } | Self::DocPurge { .. } | Self::BookPurge { .. } => Channel::Docs,
            Self::Asset { .. } | Self::AssetPurge { .. } => Channel::Assets,
        }
    }
}

/// A record of `/changes`. The item stays as JSON until it is applied: one
/// this version cannot read must not cost the rest of its page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedRecord {
    pub seq: u64,
    pub id: String,
    #[serde(flatten)]
    pub item: serde_json::Map<String, serde_json::Value>,
}

impl FeedRecord {
    pub fn parse(&self) -> Result<SyncItem, serde_json::Error> {
        serde_json::from_value(serde_json::Value::Object(self.item.clone()))
    }

    /// A string field of the item, whether or not the rest can be read.
    pub fn text(&self, field: &str) -> Option<&str> {
        self.item.get(field).and_then(serde_json::Value::as_str)
    }
}

/// `GET /changes`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangesPage {
    pub stream: String,
    pub records: Vec<FeedRecord>,
    pub cursor: String,
    pub has_more: bool,
    /// Documents whose complete history the service asks for.
    #[serde(default)]
    pub wanted: Vec<WantedDoc>,
}

/// A document the service needs in full, from a device that has all of `vv`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WantedDoc {
    pub doc_id: String,
    pub vv: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommitStatus {
    Stored,
    Present,
    MissingBase,
    Purged,
    Quota,
    Invalid,
}

/// What the service holds of a document after a commit, for folding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocTally {
    pub tail_count: u64,
    pub tail_bytes: u64,
    pub full_bytes: u64,
}

impl DocTally {
    /// Whether the tail is long enough to fold into one complete history.
    pub fn wants_folding(&self) -> bool {
        self.tail_count >= 512
            || (self.tail_count >= 64 && self.tail_bytes.saturating_mul(4) >= self.full_bytes)
    }
}

/// One item's answer in a commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitResult {
    pub status: CommitStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    /// With `missingBase`: the version vector the service has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub have: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<DocTally>,
}

/// `POST /commit`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitReply {
    pub stream: String,
    pub results: Vec<CommitResult>,
    pub usage: HostedUsage,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CommitHeader<'a> {
    pub expect_empty: bool,
    pub items: Vec<&'a SyncItem>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FetchHeader {
    pub stream: String,
    pub objects: Vec<FetchedObject>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FetchStatus {
    Ok,
    Gone,
    Deferred,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FetchedObject {
    pub id: String,
    pub status: FetchStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// One document of `GET /inventory?channel=docs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryDoc {
    pub doc_id: String,
    pub kind: String,
    #[serde(default)]
    pub book_id: Option<String>,
    pub vv: String,
    #[serde(default)]
    pub purged: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryBook {
    pub book_id: String,
}

/// One attachment file of `GET /inventory?channel=assets`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryAsset {
    pub asset_id: String,
    /// Absent on the tombstone of a whole attachment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    pub book_id: String,
    #[serde(default)]
    pub purged: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InventoryPage {
    pub stream: String,
    #[serde(default)]
    pub docs: Vec<InventoryDoc>,
    #[serde(default)]
    pub books: Vec<InventoryBook>,
    #[serde(default)]
    pub assets: Vec<InventoryAsset>,
    #[serde(default)]
    pub after: Option<String>,
    pub has_more: bool,
}

/// Why an object cannot be used (`POST /damaged`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DamageReason {
    /// The bytes do not match their digest or length.
    Hash,
    /// The bytes do not decompress to `rawSize`.
    Decompress,
    /// Loro cannot read the bytes.
    Import,
}

/// `vv` as it travels: canonical bytes, base64url.
pub fn encode_vv(vv: &VersionVector) -> String {
    URL_SAFE_NO_PAD.encode(dr_store::vv::encode(vv))
}

/// Read a version vector; anything but the canonical spelling is refused.
pub fn decode_vv(text: &str) -> Result<VersionVector, SyncError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|e| SyncError::IntegrityMismatch {
            expected: "a base64url version vector".into(),
            actual: e.to_string(),
        })?;
    Ok(dr_store::vv::decode(&bytes)?)
}

/// `u32 LE` header length, the header, then the bodies in item order.
pub(crate) fn frame_header(header: &impl Serialize) -> Result<Vec<u8>, SyncError> {
    let json = serde_json::to_vec(header)?;
    let mut out = Vec::with_capacity(4 + json.len());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    Ok(out)
}

/// Splits a framed batch into its JSON header and its concatenated bodies.
pub(crate) fn split_frame(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = bytes.split_first_chunk::<4>()?;
    let length = u32::from_le_bytes(*length) as usize;
    (length <= MAX_BATCH_HEADER_BYTES && length <= rest.len()).then(|| rest.split_at(length))
}

/// The bytes to send for `raw`, and whether they are compressed. Compression
/// is used only where it makes the object smaller.
pub fn compress(raw: Vec<u8>) -> (Vec<u8>, bool) {
    match zstd::bulk::compress(&raw, ZSTD_LEVEL) {
        Ok(packed) if packed.len() < raw.len() => (packed, true),
        _ => (raw, false),
    }
}

/// Undo [`compress`]: exactly `raw_size` bytes, and never more in memory,
/// whatever the stream claims.
pub fn decompress(packed: &[u8], raw_size: u64) -> Result<Vec<u8>, SyncError> {
    if raw_size > MAX_RAW_BYTES {
        return Err(SyncError::ObjectTooLarge {
            size: raw_size,
            limit: MAX_RAW_BYTES,
        });
    }
    let mut raw = Vec::new();
    zstd::stream::read::Decoder::with_buffer(packed)?
        .take(raw_size + 1)
        .read_to_end(&mut raw)?;
    if raw.len() as u64 != raw_size {
        return Err(SyncError::IntegrityMismatch {
            expected: format!("{raw_size} bytes"),
            actual: format!("{} bytes or more", raw.len()),
        });
    }
    Ok(raw)
}

/// Compute the canonical `sha256:<lowercase-hex>` digest of `bytes`.
pub fn sha256_digest(bytes: &[u8]) -> String {
    format_digest(&Sha256::digest(bytes))
}

pub(crate) fn format_digest(digest: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(7 + 64);
    out.push_str("sha256:");
    for b in digest {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Verify that `bytes` stay within [`MAX_OBJECT_BYTES`] and are the object
/// its metadata names.
pub fn verify_payload_integrity(
    bytes: &[u8],
    expected_sha256: &str,
    expected_byte_length: u64,
) -> Result<(), SyncError> {
    let actual_len = bytes.len() as u64;
    if actual_len > MAX_OBJECT_BYTES {
        return Err(SyncError::ObjectTooLarge {
            size: actual_len,
            limit: MAX_OBJECT_BYTES,
        });
    }
    if actual_len != expected_byte_length {
        return Err(SyncError::IntegrityMismatch {
            expected: format!("{expected_byte_length} bytes"),
            actual: format!("{actual_len} bytes"),
        });
    }
    let actual_sha256 = sha256_digest(bytes);
    if actual_sha256 != expected_sha256 {
        return Err(SyncError::IntegrityMismatch {
            expected: expected_sha256.to_owned(),
            actual: actual_sha256,
        });
    }
    Ok(())
}

/// Validate `base_url` and `request_url` against the Hosted Sync origin & path
/// rules:
/// - Scheme must be `http` or `https`.
/// - No username, password or fragment.
/// - `base_url` must have no query string.
/// - `request_url` must share the exact scheme, host and port of `base_url`.
/// - Path must start with `/api/sync/v1/` and contain no `..` traversal.
pub fn validate_sync_url(base_url: &str, request_url: &str) -> Result<Url, SyncError> {
    let base = Url::parse(base_url.trim())
        .map_err(|e| SyncError::InvalidOrigin(format!("invalid base URL {base_url}: {e}")))?;
    if !matches!(base.scheme(), "http" | "https") {
        return Err(SyncError::InvalidOrigin(format!(
            "unsupported scheme {}",
            base.scheme()
        )));
    }
    if !base.username().is_empty() || base.password().is_some() {
        return Err(SyncError::InvalidOrigin(
            "credentials are not allowed in sync base URL".into(),
        ));
    }
    if base.query().is_some() || base.fragment().is_some() {
        return Err(SyncError::InvalidOrigin(
            "query or fragment not allowed in sync base URL".into(),
        ));
    }

    let raw_req = request_url.trim();
    let raw_before_query = raw_req.split('?').next().unwrap_or(raw_req);
    let raw_lower = raw_before_query.to_ascii_lowercase();
    if raw_before_query
        .split('/')
        .any(|seg| seg == ".." || seg == ".")
        || raw_lower.contains("%2e%2e")
    {
        return Err(SyncError::InvalidPath(format!(
            "path traversal segment in sync URL: {raw_req}"
        )));
    }

    let req = Url::parse(raw_req)
        .map_err(|e| SyncError::InvalidOrigin(format!("invalid request URL {request_url}: {e}")))?;
    if req.scheme() != base.scheme()
        || req.host_str() != base.host_str()
        || req.port_or_known_default() != base.port_or_known_default()
    {
        return Err(SyncError::InvalidOrigin(format!(
            "request origin {} does not match base origin {}",
            req.as_str(),
            base.as_str()
        )));
    }
    if !req.username().is_empty() || req.password().is_some() || req.fragment().is_some() {
        return Err(SyncError::InvalidOrigin(
            "credentials or fragment not allowed in sync request URL".into(),
        ));
    }

    let path = req.path();
    if !path.starts_with("/api/sync/v1/") {
        return Err(SyncError::InvalidPath(format!(
            "sync request path must start with /api/sync/v1/, got {path}"
        )));
    }
    if path
        .split('/')
        .any(|segment| segment == ".." || segment == ".")
    {
        return Err(SyncError::InvalidPath(format!(
            "path traversal segment in sync URL: {path}"
        )));
    }
    Ok(req)
}

/// Validate a local staging destination path (must be absolute and contain no
/// `..` parent traversal components).
pub fn validate_staging_path(dest: &Path) -> Result<(), SyncError> {
    if !dest.is_absolute() {
        return Err(SyncError::InvalidPath(format!(
            "staging path must be absolute: {}",
            dest.display()
        )));
    }
    for comp in dest.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(SyncError::InvalidPath(format!(
                "staging path must not contain '..': {}",
                dest.display()
            )));
        }
    }
    Ok(())
}

/// Write `bytes` to `dest` via a temporary `.part` sibling, verifying size,
/// SHA-256 and cancellation before syncing to disk and atomically renaming.
pub fn write_verified_file_atomic(
    dest: &Path,
    bytes: &[u8],
    expected_sha256: &str,
    expected_byte_length: u64,
    cancel: &CancelToken,
) -> Result<(), SyncError> {
    validate_staging_path(dest)?;
    cancel.check()?;
    verify_payload_integrity(bytes, expected_sha256, expected_byte_length)?;

    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }

    let part_path = temp_part_path(dest);
    let write_res = (|| -> Result<(), SyncError> {
        let mut file = File::create(&part_path)?;
        for chunk in bytes.chunks(64 * 1024) {
            cancel.check()?;
            file.write_all(chunk)?;
        }
        file.sync_all()?;
        drop(file);
        cancel.check()?;
        fs::rename(&part_path, dest)?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&part_path);
    }
    write_res
}

fn temp_part_path(dest: &Path) -> PathBuf {
    let seq = PART_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = dest
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("sync-object");
    dest.with_file_name(format!(".{file_name}.part.{pid}.{seq}"))
}

#[derive(Deserialize)]
struct ErrorBody {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    stream: Option<String>,
    #[serde(default)]
    minimum: Option<u32>,
    #[serde(default)]
    current: Option<u32>,
}

/// What a refused request means. The status and `code` decide, never the
/// text; `413` is an oversized request, not a full quota.
pub(crate) fn error_for_response(
    status: u16,
    retry_after: Option<Duration>,
    body: &[u8],
) -> SyncError {
    let parsed = serde_json::from_slice::<ErrorBody>(body).ok();
    let code = parsed.as_ref().and_then(|p| p.code.clone());
    match (status, code.as_deref()) {
        (401, _) => return SyncError::Unauthorized,
        (426, _) => {
            return SyncError::UpgradeRequired {
                minimum: parsed.as_ref().and_then(|p| p.minimum).unwrap_or(0),
                current: parsed.as_ref().and_then(|p| p.current).unwrap_or(0),
            };
        }
        (409, Some("STREAM_RESET")) => return SyncError::StreamReset,
        (409, Some("STREAM_RESTORED")) => {
            if let Some(stream) = parsed.as_ref().and_then(|p| p.stream.clone()) {
                return SyncError::StreamRestored { stream };
            }
        }
        (412, Some("STREAM_NOT_EMPTY")) => return SyncError::StreamNotEmpty,
        _ => {}
    }
    let message = parsed
        .and_then(|p| p.message)
        .unwrap_or_else(|| format!("HTTP {status}"));
    SyncError::Server {
        status,
        code,
        message,
        retry_after,
    }
}
