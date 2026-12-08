//! Durable, provider-neutral local objects for SyncEngine.
//!
//! Renderer code receives only `syncobj:` references. Protocol bytes, canonical
//! asset sources, and downloaded provider objects never cross the IPC boundary
//! as absolute paths. The Hosted adapter streams the current plaintext
//! object format after re-validating the opaque reference, exact size, and
//! SHA-256 identity.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::AppHandle;
use zeroize::Zeroizing;

use crate::native_capabilities::{
    app_local_dir, asset_store_path, atomic_copy_capped, ensure_parent_directory, AssetVariant,
};

const OBJECT_ROOT: &str = "sync-objects";
const REF_PREFIX: &str = "syncobj:";
const MAX_STAGED_BYTES: u64 = 512 * 1024 * 1024;
const MAX_PROTOCOL_CHUNK_BYTES: u64 = 2 * 1024 * 1024;
/// A staging file is never removed younger than this, whatever age the caller
/// asks for. A Hosted download writes its staging file for at most its
/// 180-second total request timeout (`hosted_sync.rs`) and removes the file
/// itself when it fails or is cancelled, so only a process that died in the
/// middle of a transfer leaves one behind. An hour keeps a live writer's file
/// out of reach with a wide margin.
const MIN_STAGING_AGE: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LocalObjectResult {
    source_ref: String,
    size_bytes: u64,
    stored_sha256: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProtocolChunkResult {
    offset: u64,
    total_size_bytes: u64,
    bytes: Vec<u8>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncObjectGcResult {
    removed_objects: u64,
    removed_temporary_files: u64,
    /// Entries left in place: the sweep does not manage them, or could not
    /// inspect or remove them. They never stop the sweep.
    skipped_entries: u64,
    /// Why the first of them was left, as a stable content-free code.
    skipped_reason: Option<&'static str>,
}

/// Why the sweep left an entry in place. Nothing it does not recognize is
/// ever deleted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SkipReason {
    /// The name matches no layout this store writes.
    UnrecognizedName,
    /// A symlink, which the sweep never follows.
    Symlink,
    /// A file where a bucket belongs, or anything but a file inside a bucket.
    WrongType,
    /// A recognized name in a bucket other than its token's own.
    OutsideBucket,
    /// Its metadata or bucket listing could not be read.
    Uninspectable,
    /// An orphan whose removal failed, for example while another process
    /// holds it open on Windows. The next sweep tries again.
    NotRemovable,
}

impl SkipReason {
    fn code(self) -> &'static str {
        match self {
            Self::UnrecognizedName => "unrecognized-name",
            Self::Symlink => "symlink",
            Self::WrongType => "wrong-type",
            Self::OutsideBucket => "outside-bucket",
            Self::Uninspectable => "uninspectable",
            Self::NotRemovable => "not-removable",
        }
    }
}

#[derive(Debug, Default, Eq, PartialEq)]
struct SyncObjectGcCounts {
    removed_objects: u64,
    removed_temporary_files: u64,
    skipped_entries: u64,
    first_skip: Option<SkipReason>,
}

impl SyncObjectGcCounts {
    fn skip(&mut self, reason: SkipReason) {
        self.skipped_entries = self.skipped_entries.saturating_add(1);
        self.first_skip.get_or_insert(reason);
    }
}

impl From<SyncObjectGcCounts> for SyncObjectGcResult {
    fn from(counts: SyncObjectGcCounts) -> Self {
        Self {
            removed_objects: counts.removed_objects,
            removed_temporary_files: counts.removed_temporary_files,
            skipped_entries: counts.skipped_entries,
            skipped_reason: counts.first_skip.map(SkipReason::code),
        }
    }
}

/// An entry name inside a bucket, by the layouts this store writes.
#[derive(Debug, Eq, PartialEq)]
enum ObjectEntry<'a> {
    /// `<token>.object`, a committed object.
    Object(&'a str),
    /// A staging sibling of `<token>.object`, written before an atomic rename.
    Staging(&'a str),
}

/// Where a Hosted download stages its destination `<token>.object` until the
/// bytes verify: `<token>.<transfer id>.part` beside it. The orphan sweep
/// recognizes exactly this name, so a download interrupted by a quit or crash
/// leaves nothing the sweep cannot collect.
pub(crate) fn download_staging_path(destination: &Path, transfer_id: &str) -> PathBuf {
    destination.with_extension(format!("{transfer_id}.part"))
}

/// Hosted transfer ids as `hosted_sync_request` accepts them.
fn is_transfer_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn classify_object_entry(name: &str) -> Option<ObjectEntry<'_>> {
    if let Some(token) = name.strip_suffix(".object") {
        return validate_token(token)
            .is_ok()
            .then_some(ObjectEntry::Object(token));
    }
    let staged = name.strip_suffix(".part")?;
    // `.<token>.object.<unique>.part` from `drifting_core::file_io::
    // temporary_sibling`: asset staging and restores (`atomic_copy_capped`).
    if let Some((token, unique)) = staged
        .strip_prefix('.')
        .and_then(|value| value.rsplit_once('.'))
        .and_then(|(destination, unique)| Some((destination.strip_suffix(".object")?, unique)))
    {
        if !unique.is_empty()
            && unique
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
            && validate_token(token).is_ok()
        {
            return Some(ObjectEntry::Staging(token));
        }
    }
    // `<token>.<transfer id>.part` from a Hosted download
    // (`download_staging_path`).
    let (token, transfer_id) = staged.rsplit_once('.')?;
    (is_transfer_id(transfer_id) && validate_token(token).is_ok())
        .then_some(ObjectEntry::Staging(token))
}

fn sha256_id(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn sha256_digest_id(digest: &[u8; 32]) -> String {
    format!(
        "sha256:{}",
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn validate_sha256_id(value: &str) -> Result<(), String> {
    if value.len() != 71
        || !value.starts_with("sha256:")
        || !value[7..]
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err("sync object SHA-256 identity is invalid".into());
    }
    Ok(())
}

fn validate_token(token: &str) -> Result<(), String> {
    if !(2..=128).contains(&token.len())
        || !token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'-'))
    {
        return Err("local sync object reference is invalid".into());
    }
    Ok(())
}

fn token_from_ref(source_ref: &str) -> Result<&str, String> {
    let token = source_ref
        .strip_prefix(REF_PREFIX)
        .ok_or_else(|| "local sync object reference is invalid".to_string())?;
    validate_token(token)?;
    Ok(token)
}

fn root(app: &AppHandle) -> Result<PathBuf, String> {
    app_local_dir(app, OBJECT_ROOT)
}

fn path_for_token(root: &Path, token: &str) -> Result<PathBuf, String> {
    validate_token(token)?;
    let bucket = token
        .get(..2)
        .ok_or_else(|| "local sync object reference is invalid".to_string())?;
    Ok(root.join(bucket).join(format!("{token}.object")))
}

fn reject_symlink_chain(root: &Path, path: &Path) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "local sync object path has no parent".to_string())?;
    for candidate in [root, parent, path] {
        match fs::symlink_metadata(candidate) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err("refusing to access a symlinked sync object path".into());
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err("could not validate local sync object path".into()),
        }
    }
    Ok(())
}

fn resolve_ref(app: &AppHandle, source_ref: &str, require_file: bool) -> Result<PathBuf, String> {
    let token = token_from_ref(source_ref)?;
    let object_root = root(app)?;
    let path = path_for_token(&object_root, token)?;
    reject_symlink_chain(&object_root, &path)?;
    if require_file {
        let metadata =
            fs::metadata(&path).map_err(|_| "local sync object is unavailable".to_string())?;
        if !metadata.is_file() || metadata.len() > MAX_STAGED_BYTES {
            return Err("local sync object is invalid or too large".into());
        }
    }
    Ok(path)
}

fn random_token() -> Result<String, String> {
    let mut bytes = [0_u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|_| "OS CSPRNG is unavailable".to_string())?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn allocate_ref(app: &AppHandle) -> Result<(String, PathBuf), String> {
    let object_root = root(app)?;
    for _ in 0..16 {
        let token = random_token()?;
        let path = path_for_token(&object_root, &token)?;
        reject_symlink_chain(&object_root, &path)?;
        if !path.exists() {
            return Ok((format!("{REF_PREFIX}{token}"), path));
        }
    }
    Err("could not allocate a unique local sync object".into())
}

fn retained_tokens(source_refs: &[String]) -> Result<HashSet<String>, String> {
    if source_refs.len() > 1_000_000 {
        return Err("local sync object retention set is too large".into());
    }
    source_refs
        .iter()
        .map(|source_ref| token_from_ref(source_ref).map(str::to_owned))
        .collect()
}

fn gc_orphan_objects_at(
    object_root: &Path,
    retained: &HashSet<String>,
    older_than: Duration,
    now: SystemTime,
) -> Result<SyncObjectGcCounts, String> {
    let root_metadata = match fs::symlink_metadata(object_root) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(SyncObjectGcCounts::default())
        }
        Err(_) => return Err("local sync object root could not be inspected".into()),
    };
    if root_metadata.file_type().is_symlink() || !root_metadata.is_dir() {
        return Err("local sync object root is not a real directory".into());
    }

    // Everything below the root is judged entry by entry: an entry the sweep
    // does not manage is left in place and counted, and the sweep goes on.
    let staging_older_than = older_than.max(MIN_STAGING_AGE);
    let mut counts = SyncObjectGcCounts::default();
    for bucket_entry in fs::read_dir(object_root)
        .map_err(|_| "local sync object root could not be enumerated".to_string())?
    {
        let Ok(bucket_entry) = bucket_entry else {
            counts.skip(SkipReason::Uninspectable);
            continue;
        };
        let bucket_path = bucket_entry.path();
        let bucket_metadata = match fs::symlink_metadata(&bucket_path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => {
                counts.skip(SkipReason::Uninspectable);
                continue;
            }
        };
        // A bucket is the first two bytes of any valid token, so prefixed
        // tokens such as `agent-chat.…` live in `ag`, not only hex buckets.
        let bucket_name = bucket_entry.file_name();
        let skip = if bucket_metadata.file_type().is_symlink() {
            Some(SkipReason::Symlink)
        } else if !bucket_name
            .to_str()
            .is_some_and(|name| name.len() == 2 && validate_token(name).is_ok())
        {
            Some(SkipReason::UnrecognizedName)
        } else if !bucket_metadata.is_dir() {
            Some(SkipReason::WrongType)
        } else {
            None
        };
        if let Some(reason) = skip {
            counts.skip(reason);
            continue;
        }
        let Ok(object_entries) = fs::read_dir(&bucket_path) else {
            counts.skip(SkipReason::Uninspectable);
            continue;
        };
        for object_entry in object_entries {
            let Ok(object_entry) = object_entry else {
                counts.skip(SkipReason::Uninspectable);
                continue;
            };
            let object_path = object_entry.path();
            let metadata = match fs::symlink_metadata(&object_path) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => {
                    counts.skip(SkipReason::Uninspectable);
                    continue;
                }
            };
            if metadata.file_type().is_symlink() {
                counts.skip(SkipReason::Symlink);
                continue;
            }
            if !metadata.is_file() {
                counts.skip(SkipReason::WrongType);
                continue;
            }
            let file_name = object_entry.file_name();
            let Some(entry) = file_name.to_str().and_then(classify_object_entry) else {
                counts.skip(SkipReason::UnrecognizedName);
                continue;
            };
            let (token, temporary, min_age) = match entry {
                ObjectEntry::Object(token) => (token, false, older_than),
                ObjectEntry::Staging(token) => (token, true, staging_older_than),
            };
            let Ok(canonical_path) = path_for_token(object_root, token) else {
                counts.skip(SkipReason::UnrecognizedName);
                continue;
            };
            if (!temporary && canonical_path != object_path)
                || (temporary && canonical_path.parent() != object_path.parent())
            {
                counts.skip(SkipReason::OutsideBucket);
                continue;
            }
            if !temporary && retained.contains(token) {
                continue;
            }
            let Ok(modified) = metadata.modified() else {
                counts.skip(SkipReason::Uninspectable);
                continue;
            };
            let Ok(age) = now.duration_since(modified) else {
                continue;
            };
            if age < min_age {
                continue;
            }
            match fs::remove_file(&object_path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => {
                    counts.skip(SkipReason::NotRemovable);
                    continue;
                }
            }
            let count = if temporary {
                &mut counts.removed_temporary_files
            } else {
                &mut counts.removed_objects
            };
            *count = count.saturating_add(1);
        }
    }
    Ok(counts)
}

fn hash_file(path: &Path) -> Result<(u64, [u8; 32]), String> {
    let metadata =
        fs::metadata(path).map_err(|_| "local sync object is unavailable".to_string())?;
    if !metadata.is_file() || metadata.len() > MAX_STAGED_BYTES {
        return Err("local sync object is invalid or too large".into());
    }
    let mut reader = BufReader::new(
        File::open(path).map_err(|_| "local sync object is unavailable".to_string())?,
    );
    let mut digest = Sha256::new();
    let mut total = 0_u64;
    let mut buffer = vec![0_u8; 1024 * 1024];
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|_| "could not read local sync object".to_string())?;
        if read == 0 {
            break;
        }
        total = total
            .checked_add(read as u64)
            .ok_or_else(|| "local sync object size overflow".to_string())?;
        if total > MAX_STAGED_BYTES {
            return Err("local sync object is too large".into());
        }
        digest.update(&buffer[..read]);
    }
    Ok((total, digest.finalize().into()))
}

fn validate_upload_file(
    path: &Path,
    expected_stored_sha256: &str,
    expected_size_bytes: u64,
) -> Result<(), String> {
    validate_sha256_id(expected_stored_sha256)?;
    if expected_size_bytes == 0 || expected_size_bytes > MAX_STAGED_BYTES {
        return Err("upload size is invalid".into());
    }
    let (size_bytes, digest) = hash_file(path)?;
    if size_bytes != expected_size_bytes {
        return Err("upload size does not match its immutable identity".into());
    }
    if sha256_digest_id(&digest) != expected_stored_sha256 {
        return Err("upload stored hash does not match its immutable identity".into());
    }
    Ok(())
}

/// Resolve and validate a plaintext object immediately before provider upload.
/// The returned path is confined to the native `sync-objects` root and never
/// crosses IPC.
pub(crate) fn validate_upload_ref(
    app: &AppHandle,
    source_ref: &str,
    expected_stored_sha256: &str,
    expected_size_bytes: u64,
) -> Result<PathBuf, String> {
    let path = resolve_ref(app, source_ref, true)?;
    validate_upload_file(&path, expected_stored_sha256, expected_size_bytes)?;
    Ok(path)
}

/// Resolve an opaque destination for a native provider download. The caller
/// must write to a sibling temporary file, fsync, and atomically replace this
/// path only after its expected stored hash has been verified.
pub(crate) fn resolve_download_destination_ref(
    app: &AppHandle,
    destination_ref: &str,
) -> Result<PathBuf, String> {
    resolve_ref(app, destination_ref, false)
}

fn create_protocol_stage(path: &Path) -> Result<(), String> {
    ensure_parent_directory(path)
        .map_err(|_| "could not create local sync object directory".to_string())?;
    let file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|_| "could not allocate local sync protocol object".to_string())?;
    file.sync_all()
        .map_err(|_| "could not durably allocate local sync protocol object".to_string())
}

fn append_protocol_chunk(path: &Path, offset: u64, bytes: &[u8]) -> Result<u64, String> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_PROTOCOL_CHUNK_BYTES {
        return Err("protocol chunk must contain between 1 byte and 2 MiB".into());
    }
    let current_size = fs::metadata(path)
        .map_err(|_| "local sync protocol stage is unavailable".to_string())?
        .len();
    if current_size != offset {
        return Err("local sync protocol chunk offset is not contiguous".into());
    }
    let next_size = current_size
        .checked_add(bytes.len() as u64)
        .ok_or_else(|| "local sync protocol stage size overflow".to_string())?;
    if next_size > MAX_STAGED_BYTES {
        return Err("local sync protocol object exceeds the 512 MiB limit".into());
    }
    let mut file = OpenOptions::new()
        .append(true)
        .open(path)
        .map_err(|_| "local sync protocol stage is unavailable".to_string())?;
    file.write_all(bytes)
        .map_err(|_| "could not append local sync protocol chunk".to_string())?;
    Ok(next_size)
}

fn finalize_protocol_stage(
    path: &Path,
    source_ref: String,
    expected_size_bytes: u64,
) -> Result<LocalObjectResult, String> {
    if expected_size_bytes > MAX_STAGED_BYTES {
        return Err("local sync protocol object exceeds the 512 MiB limit".into());
    }
    let (size_bytes, digest) = hash_file(path)?;
    if size_bytes != expected_size_bytes {
        return Err("local sync protocol stage size does not match its finalization".into());
    }
    drifting_core::file_io::sync_file(path)
        .map_err(|_| "could not durably finalize local sync protocol object".to_string())?;
    Ok(LocalObjectResult {
        source_ref,
        size_bytes,
        stored_sha256: sha256_digest_id(&digest),
    })
}

fn read_protocol_chunk_file(
    path: &Path,
    offset: u64,
    max_bytes: u64,
) -> Result<ProtocolChunkResult, String> {
    if max_bytes == 0 || max_bytes > MAX_PROTOCOL_CHUNK_BYTES {
        return Err("protocol chunk read limit must be between 1 byte and 2 MiB".into());
    }
    let metadata =
        fs::metadata(path).map_err(|_| "local sync object is unavailable".to_string())?;
    let total_size_bytes = metadata.len();
    if !metadata.is_file() || total_size_bytes > MAX_STAGED_BYTES || offset > total_size_bytes {
        return Err("local sync protocol object or read offset is invalid".into());
    }
    let read_size = max_bytes.min(total_size_bytes.saturating_sub(offset));
    let mut bytes = Vec::with_capacity(read_size as usize);
    let mut file = File::open(path).map_err(|_| "local sync object is unavailable".to_string())?;
    file.seek(SeekFrom::Start(offset))
        .map_err(|_| "could not seek local sync protocol object".to_string())?;
    file.take(read_size)
        .read_to_end(&mut bytes)
        .map_err(|_| "could not read local sync protocol object".to_string())?;
    if bytes.len() as u64 != read_size
        || fs::metadata(path)
            .map_err(|_| "local sync object is unavailable".to_string())?
            .len()
            != total_size_bytes
    {
        return Err("local sync protocol object changed while it was read".into());
    }
    Ok(ProtocolChunkResult {
        offset,
        total_size_bytes,
        bytes,
    })
}

#[tauri::command]
pub(crate) async fn sync_object_allocate_protocol(
    app: AppHandle,
) -> Result<LocalObjectResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (source_ref, path) = allocate_ref(&app)?;
        create_protocol_stage(&path)?;
        Ok(LocalObjectResult {
            source_ref,
            size_bytes: 0,
            stored_sha256: sha256_id(&[]),
        })
    })
    .await
    .map_err(|_| "local sync protocol allocation worker failed".to_string())?
}

#[tauri::command]
pub(crate) async fn sync_object_append_protocol_chunk(
    app: AppHandle,
    source_ref: String,
    offset: u64,
    bytes: Vec<u8>,
) -> Result<u64, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = Zeroizing::new(bytes);
        let path = resolve_ref(&app, &source_ref, true)?;
        append_protocol_chunk(&path, offset, &bytes)
    })
    .await
    .map_err(|_| "local sync protocol append worker failed".to_string())?
}

#[tauri::command]
pub(crate) async fn sync_object_finalize_protocol(
    app: AppHandle,
    source_ref: String,
    expected_size_bytes: u64,
) -> Result<LocalObjectResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = resolve_ref(&app, &source_ref, true)?;
        finalize_protocol_stage(&path, source_ref, expected_size_bytes)
    })
    .await
    .map_err(|_| "local sync protocol finalization worker failed".to_string())?
}

#[tauri::command]
pub(crate) async fn sync_object_discard_local(
    app: AppHandle,
    source_ref: String,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = resolve_ref(&app, &source_ref, false)?;
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("could not discard local sync object".to_string()),
        }
    })
    .await
    .map_err(|_| "local sync object discard worker failed".to_string())?
}

#[tauri::command]
pub(crate) async fn sync_object_gc_orphans(
    app: AppHandle,
    retained_source_refs: Vec<String>,
    older_than_ms: u64,
) -> Result<SyncObjectGcResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let retained = retained_tokens(&retained_source_refs)?;
        gc_orphan_objects_at(
            &root(&app)?,
            &retained,
            Duration::from_millis(older_than_ms),
            SystemTime::now(),
        )
        .map(SyncObjectGcResult::from)
    })
    .await
    .map_err(|_| "local sync object cleanup worker failed".to_string())?
}

#[tauri::command]
pub(crate) async fn sync_object_stage_asset_source(
    app: AppHandle,
    project_id: String,
    asset_id: String,
    ext: String,
) -> Result<LocalObjectResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let source = asset_store_path(&app, &project_id, &asset_id, AssetVariant::Source, &ext)?;
        let (source_ref, destination) = allocate_ref(&app)?;
        atomic_copy_capped(&source, &destination, MAX_STAGED_BYTES)
            .map_err(|_| "could not stage canonical asset source".to_string())?;
        let (size_bytes, digest) = hash_file(&destination)?;
        Ok(LocalObjectResult {
            source_ref,
            size_bytes,
            stored_sha256: sha256_digest_id(&digest),
        })
    })
    .await
    .map_err(|_| "asset staging worker failed".to_string())?
}

#[tauri::command]
pub(crate) async fn sync_object_read_protocol_chunk(
    app: AppHandle,
    source_ref: String,
    offset: u64,
    max_bytes: u64,
) -> Result<ProtocolChunkResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = resolve_ref(&app, &source_ref, true)?;
        read_protocol_chunk_file(&path, offset, max_bytes)
    })
    .await
    .map_err(|_| "sync protocol chunk read worker failed".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_staging_and_reads_are_chunked_contiguous_and_hash_verified() {
        let directory = tempfile::tempdir().unwrap();
        let protocol = directory.path().join("segment.cbor");
        create_protocol_stage(&protocol).unwrap();
        assert_eq!(append_protocol_chunk(&protocol, 0, &[1, 2]).unwrap(), 2);
        assert!(append_protocol_chunk(&protocol, 1, &[3]).is_err());
        assert_eq!(append_protocol_chunk(&protocol, 2, &[3, 4]).unwrap(), 4);
        assert!(append_protocol_chunk(&protocol, 4, &[]).is_err());

        let finalized = finalize_protocol_stage(&protocol, "syncobj:test".into(), 4).unwrap();
        assert_eq!(finalized.size_bytes, 4);
        assert_eq!(finalized.stored_sha256, sha256_id(&[1, 2, 3, 4]));
        assert!(finalize_protocol_stage(&protocol, "syncobj:test".into(), 3).is_err());

        let first = read_protocol_chunk_file(&protocol, 0, 3).unwrap();
        assert_eq!(first.offset, 0);
        assert_eq!(first.total_size_bytes, 4);
        assert_eq!(first.bytes, [1, 2, 3]);
        let second = read_protocol_chunk_file(&protocol, 3, 3).unwrap();
        assert_eq!(second.bytes, [4]);
        assert!(read_protocol_chunk_file(&protocol, 5, 1).is_err());
        assert!(read_protocol_chunk_file(&protocol, 0, 0).is_err());
        assert!(read_protocol_chunk_file(&protocol, 0, MAX_PROTOCOL_CHUNK_BYTES + 1).is_err());
    }

    #[test]
    fn plaintext_upload_validation_requires_exact_hash_and_size() {
        let directory = tempfile::tempdir().unwrap();
        let object = directory.path().join("object");
        fs::write(&object, b"plaintext sync object").unwrap();
        let expected = sha256_id(b"plaintext sync object");
        assert!(validate_upload_file(&object, &expected, 21).is_ok());
        assert!(validate_upload_file(&object, &expected, 20).is_err());
        assert!(validate_upload_file(&object, &format!("sha256:{}", "0".repeat(64)), 21,).is_err());
        assert!(validate_upload_file(&object, "sha512:invalid", 21).is_err());
    }

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    /// Writes `path` with its modification time `age` in the past.
    fn write_aged(path: &Path, age: Duration) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"bytes").unwrap();
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - age)
            .unwrap();
    }

    /// The staging file a Hosted download writes.
    fn hosted_staging(root: &Path, token: &str, transfer_id: &str) -> PathBuf {
        download_staging_path(&path_for_token(root, token).unwrap(), transfer_id)
    }

    /// The staging sibling `atomic_copy_capped` writes.
    fn atomic_staging(root: &Path, token: &str) -> PathBuf {
        drifting_core::file_io::temporary_sibling(&path_for_token(root, token).unwrap()).unwrap()
    }

    fn removed(objects: u64, temporary_files: u64) -> SyncObjectGcCounts {
        SyncObjectGcCounts {
            removed_objects: objects,
            removed_temporary_files: temporary_files,
            ..SyncObjectGcCounts::default()
        }
    }

    #[test]
    fn orphan_gc_preserves_sqlite_references_and_is_restart_idempotent() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let retained_token = "aa-retained-object";
        let orphan_token = "bb-crash-orphan";
        let fresh_token = "cc-fresh-in-flight";
        for token in [retained_token, orphan_token, fresh_token] {
            let path = path_for_token(root, token).unwrap();
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, token.as_bytes()).unwrap();
        }
        let retained = HashSet::from([retained_token.to_string()]);
        assert_eq!(
            gc_orphan_objects_at(
                root,
                &retained,
                Duration::from_secs(60 * 60),
                SystemTime::now(),
            )
            .unwrap(),
            SyncObjectGcCounts::default()
        );
        assert_eq!(
            gc_orphan_objects_at(root, &retained, Duration::ZERO, SystemTime::now()).unwrap(),
            removed(2, 0)
        );
        assert!(path_for_token(root, retained_token).unwrap().exists());
        assert!(!path_for_token(root, orphan_token).unwrap().exists());
        assert!(!path_for_token(root, fresh_token).unwrap().exists());
        assert_eq!(
            gc_orphan_objects_at(root, &retained, Duration::ZERO, SystemTime::now()).unwrap(),
            SyncObjectGcCounts::default()
        );
    }

    #[test]
    fn orphan_gc_accepts_buckets_of_prefixed_tokens() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        // Agent chat transfers stage `syncobj:agent-chat.<uuid>` objects.
        let token = "agent-chat.01a19874-5469-746f-b0cf-f73cbf16e0a9";
        let path = path_for_token(root, token).unwrap();
        assert!(path.starts_with(root.join("ag")));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"chat").unwrap();
        fs::create_dir_all(root.join("ff")).unwrap();

        assert_eq!(
            gc_orphan_objects_at(root, &HashSet::new(), Duration::ZERO, SystemTime::now()).unwrap(),
            removed(1, 0)
        );
        assert!(!path.exists());
        assert!(root.join("ag").is_dir());
    }

    #[test]
    fn entry_names_follow_the_layouts_both_staging_writers_use() {
        let root = Path::new("/Users/example/sync-objects");
        let name = |path: PathBuf| path.file_name().unwrap().to_str().unwrap().to_owned();
        assert_eq!(
            classify_object_entry("aa-token.object"),
            Some(ObjectEntry::Object("aa-token"))
        );
        let atomic = name(atomic_staging(root, "aa-token"));
        assert_eq!(
            classify_object_entry(&atomic),
            Some(ObjectEntry::Staging("aa-token"))
        );
        let hosted = name(hosted_staging(
            root,
            "aa-token",
            "6c1f3b2e-0d4a-4c8e-9a51-2f7d8e9b0c13",
        ));
        assert_eq!(hosted, "aa-token.6c1f3b2e-0d4a-4c8e-9a51-2f7d8e9b0c13.part");
        assert_eq!(
            classify_object_entry(&hosted),
            Some(ObjectEntry::Staging("aa-token"))
        );
        let chat = "agent-chat.01a19874-5469-746f-b0cf-f73cbf16e0a9";
        let hosted_chat = name(hosted_staging(root, chat, "transfer-1"));
        assert_eq!(
            classify_object_entry(&hosted_chat),
            Some(ObjectEntry::Staging(chat))
        );
        for unknown in [
            "notes.txt",
            "desktop.ini",
            ".DS_Store",
            "aa-token.object.bak",
            "aa-token.part",
            "x.object",
            ".aa-token.object.zz~.part",
            "aa-token.a b.part",
            &format!("aa-token.{}.part", "a".repeat(101)),
        ] {
            assert_eq!(classify_object_entry(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn orphan_gc_sweeps_past_unknown_entries_and_removes_only_stale_staging() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let retained_object = path_for_token(root, "aa-retained-object").unwrap();
        let orphan_object = path_for_token(root, "bb-orphan-object").unwrap();
        // An interrupted download of an Agent chat object; dotted tokens
        // keep their dots in the staging name.
        let old_hosted = hosted_staging(
            root,
            "agent-chat.01a19874-5469-746f-b0cf-f73cbf16e0a9",
            "6c1f3b2e-0d4a-4c8e-9a51-2f7d8e9b0c13",
        );
        let fresh_hosted = hosted_staging(
            root,
            "cc-downloading",
            "0e8d4c2a-7b1f-4e3d-9c6a-5f2b8a1d3e70",
        );
        let old_atomic = atomic_staging(root, "dd-interrupted-staging");
        let fresh_atomic = atomic_staging(root, "ee-staging-in-flight");
        let unknown = root.join("ff").join("notes.txt");
        for path in [
            &retained_object,
            &orphan_object,
            &old_hosted,
            &old_atomic,
            &unknown,
        ] {
            write_aged(path, 2 * DAY);
        }
        for path in [&fresh_hosted, &fresh_atomic] {
            write_aged(path, Duration::ZERO);
        }
        let retained = HashSet::from(["aa-retained-object".to_string()]);
        let unknown_left = |removed_objects, removed_temporary_files| SyncObjectGcCounts {
            removed_objects,
            removed_temporary_files,
            skipped_entries: 1,
            first_skip: Some(SkipReason::UnrecognizedName),
        };

        assert_eq!(
            gc_orphan_objects_at(root, &retained, DAY, SystemTime::now()).unwrap(),
            unknown_left(1, 2)
        );
        assert!(retained_object.exists());
        assert!(!orphan_object.exists());
        assert!(!old_hosted.exists());
        assert!(fresh_hosted.exists());
        assert!(!old_atomic.exists());
        assert!(fresh_atomic.exists());
        assert!(unknown.exists());

        // Every later sweep completes too, and reports the entry again.
        assert_eq!(
            gc_orphan_objects_at(root, &retained, DAY, SystemTime::now()).unwrap(),
            unknown_left(0, 0)
        );
        assert!(unknown.exists());
    }

    #[test]
    fn orphan_gc_never_removes_staging_younger_than_the_staging_floor() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let downloading = hosted_staging(
            root,
            "aa-downloading",
            "6c1f3b2e-0d4a-4c8e-9a51-2f7d8e9b0c13",
        );
        let copying = atomic_staging(root, "bb-copying");
        for path in [&downloading, &copying] {
            write_aged(path, Duration::ZERO);
        }

        // A caller asking for no minimum age still leaves live writers alone.
        assert_eq!(
            gc_orphan_objects_at(root, &HashSet::new(), Duration::ZERO, SystemTime::now()).unwrap(),
            SyncObjectGcCounts::default()
        );
        assert!(downloading.exists());
        assert!(copying.exists());

        // Past the floor, they are leftovers of a process that died mid-write.
        let later = SystemTime::now() + MIN_STAGING_AGE + Duration::from_secs(1);
        assert_eq!(
            gc_orphan_objects_at(root, &HashSet::new(), Duration::ZERO, later).unwrap(),
            removed(0, 2)
        );
        assert!(!downloading.exists());
        assert!(!copying.exists());
    }

    #[test]
    fn orphan_gc_leaves_unmanaged_entries_in_place_and_rejects_malformed_refs() {
        assert!(retained_tokens(&["file:///tmp/not-opaque".into()]).is_err());

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let unmanaged = [
            root.join("unexpected-file"),
            root.join("not-a-bucket").join("aa-token.object"),
            // A file where a bucket belongs.
            root.join("ab"),
            // A valid object name in another token's bucket.
            root.join("cc").join("dd-misplaced.object"),
        ];
        for path in &unmanaged {
            write_aged(path, 2 * DAY);
        }
        fs::create_dir_all(root.join("cc").join("ee-directory.object")).unwrap();
        let orphan = path_for_token(root, "ff-orphan").unwrap();
        write_aged(&orphan, 2 * DAY);

        let counts =
            gc_orphan_objects_at(root, &HashSet::new(), Duration::ZERO, SystemTime::now()).unwrap();
        assert_eq!(counts.removed_objects, 1);
        assert_eq!(counts.removed_temporary_files, 0);
        assert_eq!(counts.skipped_entries, 5);
        assert!(counts.first_skip.is_some());
        assert!(!orphan.exists());
        for path in &unmanaged {
            assert!(path.exists(), "{}", path.display());
        }
        assert!(root.join("cc").join("ee-directory.object").is_dir());
    }

    #[test]
    fn gc_result_reports_the_skipped_entries_with_a_stable_code() {
        let result = SyncObjectGcResult::from(SyncObjectGcCounts {
            removed_objects: 1,
            removed_temporary_files: 2,
            skipped_entries: 3,
            first_skip: Some(SkipReason::UnrecognizedName),
        });
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            serde_json::json!({
                "removedObjects": 1,
                "removedTemporaryFiles": 2,
                "skippedEntries": 3,
                "skippedReason": "unrecognized-name",
            })
        );
        assert_eq!(
            serde_json::to_value(SyncObjectGcResult::from(SyncObjectGcCounts::default())).unwrap()
                ["skippedReason"],
            serde_json::Value::Null
        );
    }

    #[cfg(unix)]
    #[test]
    fn orphan_gc_skips_symlinks_without_following_them() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let outside_object = outside.path().join("outside.object");
        write_aged(&outside_object, 2 * DAY);
        symlink(outside.path(), directory.path().join("aa")).unwrap();
        let linked_object = path_for_token(directory.path(), "bb-linked").unwrap();
        fs::create_dir_all(linked_object.parent().unwrap()).unwrap();
        symlink(&outside_object, &linked_object).unwrap();

        assert_eq!(
            gc_orphan_objects_at(
                directory.path(),
                &HashSet::new(),
                Duration::ZERO,
                SystemTime::now(),
            )
            .unwrap(),
            SyncObjectGcCounts {
                skipped_entries: 2,
                first_skip: Some(SkipReason::Symlink),
                ..SyncObjectGcCounts::default()
            }
        );
        assert!(outside_object.exists());
        assert!(fs::symlink_metadata(&linked_object).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn orphan_gc_keeps_going_past_an_orphan_it_cannot_remove() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let stuck = path_for_token(root, "aa-held-open").unwrap();
        let orphan = path_for_token(root, "bb-orphan").unwrap();
        write_aged(&stuck, 2 * DAY);
        write_aged(&orphan, 2 * DAY);
        let bucket = stuck.parent().unwrap();
        fs::set_permissions(bucket, fs::Permissions::from_mode(0o555)).unwrap();
        // A superuser removes files from a read-only directory anyway.
        let enforced = fs::write(bucket.join("probe"), b"").is_err();

        let counts = gc_orphan_objects_at(root, &HashSet::new(), Duration::ZERO, SystemTime::now());
        fs::set_permissions(bucket, fs::Permissions::from_mode(0o755)).unwrap();
        if !enforced {
            return;
        }
        assert_eq!(
            counts.unwrap(),
            SyncObjectGcCounts {
                removed_objects: 1,
                skipped_entries: 1,
                first_skip: Some(SkipReason::NotRemovable),
                ..SyncObjectGcCounts::default()
            }
        );
        assert!(stuck.exists());
        assert!(!orphan.exists());
    }
}
