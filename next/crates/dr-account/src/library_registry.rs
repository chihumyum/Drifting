//! Per-account library isolation and `<data>/libraries.json` registry.
//!
//! Each Drifting installation maintains:
//! - One local library at `<data>/library` (`id: "local"`, `owner: Local`)
//! - Zero or more account-bound libraries at `<data>/libraries/account-<sha256_16_hex>`
//!   (`id: "account-<sha256_16_hex>"`, `owner: Account { subject }`)
//!
//! Signing into an account activates (and if needed creates) that account's isolated
//! library directory without copying local books into the account library. Signing out
//! activates the local library again while keeping the account library directory on disk
//! so re-signing into the same account immediately restores its local state.
//!
//! An account's library can move once: importing a 0.1 library while signed in
//! writes a separate directory and, when it is complete, the account's entry is
//! pointed at it ([`LibraryRegistry::adopt_for_account`]). The entry keeps its id;
//! the previous (empty) directory stays on disk.
//!
//! When the account whose library is open was deleted
//! ([`LibraryRegistry::close_account`]), that library becomes the local library
//! where it is: the local entry takes the account
//! library's path, in one write of this file, so there is no moment at which the
//! books are nobody's. What is left to do afterwards (clear what the library
//! remembers of the service, bring in the books of the local library there was
//! before) is [`Settling`], kept here until it is done; the directories stay on
//! disk.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const LIBRARIES_FILE: &str = "libraries.json";
/// The registry as it was last written, beside it: which library is whose is
/// written nowhere else, so a registry that is damaged or gone comes back from
/// here.
pub const LIBRARIES_COPY: &str = "libraries.json.bak";
pub const DEFAULT_LOCAL_ID: &str = "local";
pub const DEFAULT_LOCAL_REL_PATH: &str = "library";

/// Ownership of a library directory in `<data>/libraries.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LibraryOwner {
    Local,
    Account { subject: String },
}

/// One registered library entry in `<data>/libraries.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryEntry {
    pub id: String,
    pub path: String,
    pub owner: LibraryOwner,
    pub created_at: u64,
}

/// On-disk registry stored at `<data>/libraries.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRegistry {
    pub version: u32,
    pub active_id: String,
    pub entries: Vec<LibraryEntry>,
    /// What the deletion of an account left to do ([`Self::close_account`]).
    #[serde(default, skip_serializing_if = "Settling::is_done")]
    pub settling: Settling,
    /// Library ids of accounts that were deleted ([`account_library_id`]). A
    /// session of one that is still stored is over.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closed_accounts: Vec<String>,
    /// The author has yet to read that an account was deleted on another
    /// device.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tell_closed: bool,
}

/// What is left to do in the local library after an account was deleted.
/// Paths are entries' paths.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settling {
    /// Libraries that still remember the deleted account's service.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forget: Vec<String>,
    /// Libraries whose books are to come into the local library.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub move_in: Vec<MoveIn>,
}

impl Settling {
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.forget.is_empty() && self.move_in.is_empty()
    }
}

/// A library whose books are coming into the local library, and how far that is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MoveIn {
    pub path: String,
    /// The books of it that are in.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub done: Vec<String>,
    /// The book being brought in, written before its first byte is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doing: Option<Moving>,
}

/// One book on its way: its id there, and the id it gets here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Moving {
    pub book: String,
    pub into: String,
}

static REGISTRY_LOCK: Mutex<()> = Mutex::new(());

/// Held around one read-modify-write of `<data>/libraries.json` (load, change,
/// save), so two writers in this process cannot lose each other's change: a
/// session refresh activating an account while an import points that account
/// at its new library, for one.
pub fn registry_lock() -> MutexGuard<'static, ()> {
    REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Deterministic library id for an account `subject` (`account-<first 16 bytes of SHA-256 hex>`).
#[must_use]
pub fn account_library_id(subject: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(subject.trim().as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for b in &digest[..16] {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    format!("account-{hex}")
}

/// Deterministic relative path under `<data>` for an account's isolated library.
#[must_use]
pub fn account_library_rel_path(subject: &str) -> String {
    format!("libraries/{}", account_library_id(subject))
}

impl LibraryRegistry {
    /// Load `<data>/libraries.json` or initialize a default registry pointing to `<data>/library`.
    ///
    /// A registry that is damaged or gone is put back from [`LIBRARIES_COPY`]; a damaged one is
    /// kept under another name first. Starting over with the local library alone would show the
    /// author somebody else's shelf, or an empty one, with their books still on the disk.
    pub fn load_or_init(data_dir: &Path) -> Result<Self, String> {
        let file = data_dir.join(LIBRARIES_FILE);
        let copy = data_dir.join(LIBRARIES_COPY);
        match read(&file) {
            Ok(Some(registry)) => {
                if !copy.is_file()
                    && let Err(e) = write_whole(&copy, &registry)
                {
                    log::warn!("{e}");
                }
                return Ok(registry);
            }
            Ok(None) => {}
            Err(why) => {
                log::error!("the registry of libraries cannot be used: {why}");
                let aside = data_dir.join(format!("{LIBRARIES_FILE}.unreadable-{}", now_ms()));
                fs::rename(&file, &aside).map_err(|e| format!("{why}; keep it aside: {e}"))?;
            }
        }
        if let Some(registry) = read(&copy).unwrap_or_else(|why| {
            log::error!("nor can its copy: {why}");
            None
        }) {
            log::warn!("the registry of libraries was put back from its copy");
            registry.save(data_dir)?;
            return Ok(registry);
        }

        let reg = Self::default_local();
        reg.save(data_dir)?;
        Ok(reg)
    }

    /// Create a fresh in-memory registry with only the local library entry.
    #[must_use]
    pub fn default_local() -> Self {
        Self {
            version: 1,
            active_id: DEFAULT_LOCAL_ID.to_string(),
            entries: vec![LibraryEntry {
                id: DEFAULT_LOCAL_ID.to_string(),
                path: DEFAULT_LOCAL_REL_PATH.to_string(),
                owner: LibraryOwner::Local,
                created_at: now_ms(),
            }],
            settling: Settling::default(),
            closed_accounts: Vec::new(),
            tell_closed: false,
        }
    }

    /// One read-modify-write of `<data>/libraries.json` under [`registry_lock`].
    /// Nothing is written when `change` leaves it as it is.
    pub fn update<R>(data_dir: &Path, change: impl FnOnce(&mut Self) -> R) -> Result<R, String> {
        let _held = registry_lock();
        let mut registry = Self::load_or_init(data_dir)?;
        let before = registry.clone();
        let result = change(&mut registry);
        if registry != before {
            registry.save(data_dir)?;
        }
        Ok(result)
    }

    fn ensure_local_entry(&mut self) {
        let has_local = self
            .entries
            .iter()
            .any(|e| matches!(e.owner, LibraryOwner::Local));
        if !has_local {
            self.entries.insert(
                0,
                LibraryEntry {
                    id: DEFAULT_LOCAL_ID.to_string(),
                    path: DEFAULT_LOCAL_REL_PATH.to_string(),
                    owner: LibraryOwner::Local,
                    created_at: now_ms(),
                },
            );
        }
        if !self.entries.iter().any(|e| e.id == self.active_id)
            && let Some(local) = self
                .entries
                .iter()
                .find(|e| matches!(e.owner, LibraryOwner::Local))
        {
            self.active_id = local.id.clone();
        }
    }

    /// Persist `<data>/libraries.json` atomically: the new file is on disk
    /// before it takes the old one's name. Then its copy ([`LIBRARIES_COPY`]).
    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        fs::create_dir_all(data_dir).map_err(|e| format!("create {}: {e}", data_dir.display()))?;
        write_whole(&data_dir.join(LIBRARIES_FILE), self)?;
        if let Err(e) = write_whole(&data_dir.join(LIBRARIES_COPY), self) {
            log::warn!("{e}");
        }
        Ok(())
    }

    /// Currently active `LibraryEntry`.
    #[must_use]
    pub fn active_entry(&self) -> &LibraryEntry {
        self.entries
            .iter()
            .find(|e| e.id == self.active_id)
            .or_else(|| {
                self.entries
                    .iter()
                    .find(|e| matches!(e.owner, LibraryOwner::Local))
            })
            .expect("LibraryRegistry always contains at least one local entry")
    }

    /// Absolute path of the currently active library directory.
    #[must_use]
    pub fn active_library_dir(&self, data_dir: &Path) -> PathBuf {
        library_dir(data_dir, &self.active_entry().path)
    }

    /// Absolute path of the local library directory.
    #[must_use]
    pub fn local_library_dir(&self, data_dir: &Path) -> PathBuf {
        let rel = self
            .entries
            .iter()
            .find(|e| matches!(e.owner, LibraryOwner::Local))
            .map(|e| e.path.as_str())
            .unwrap_or(DEFAULT_LOCAL_REL_PATH);
        library_dir(data_dir, rel)
    }

    /// Whether the currently active entry is the local library.
    #[must_use]
    pub fn is_active_local(&self) -> bool {
        matches!(self.active_entry().owner, LibraryOwner::Local)
    }

    /// Whether the currently active entry belongs to `subject`.
    #[must_use]
    pub fn is_active_account(&self, subject: &str) -> bool {
        let trimmed = subject.trim();
        matches!(
            &self.active_entry().owner,
            LibraryOwner::Account { subject: active } if active == trimmed
        )
    }

    /// Currently active account subject, if the active library is an account library.
    #[must_use]
    pub fn active_account_subject(&self) -> Option<&str> {
        match &self.active_entry().owner {
            LibraryOwner::Account { subject } => Some(subject.as_str()),
            LibraryOwner::Local => None,
        }
    }

    /// Whether the account of `subject` was deleted ([`Self::close_account`]).
    #[must_use]
    pub fn is_closed(&self, subject: &str) -> bool {
        self.closed_accounts.contains(&account_library_id(subject))
    }

    /// The account of `subject` is gone from the service: its library, the open one,
    /// stays here as the local library.
    ///
    /// The local entry takes its path, and the library there was before is noted to be
    /// moved in ([`Settling::move_in`]). One write of `<data>/libraries.json`: before it
    /// everything is as it was, after it the books are in the local library. Calling it
    /// again changes nothing.
    ///
    /// An account whose library is not the open one was signed out of here: it is only
    /// remembered as deleted. Its library stays where it is and out of sight, as signing
    /// out left it, because whoever uses the device now may be somebody else.
    ///
    /// `tell`: the author did not do this here and has to be told.
    pub fn close_account(
        &mut self,
        data_dir: &Path,
        subject: &str,
        tell: bool,
    ) -> Result<PathBuf, String> {
        let subject = subject.trim();
        if subject.is_empty() {
            return Err("account subject cannot be empty".into());
        }
        self.ensure_local_entry();
        let id = account_library_id(subject);
        if self.active_id == id
            && let Some(at) = self.entries.iter().position(|e| e.id == id)
        {
            let account = self.entries.remove(at);
            let local = self
                .entries
                .iter_mut()
                .find(|e| matches!(e.owner, LibraryOwner::Local))
                .expect("LibraryRegistry always contains at least one local entry");
            self.active_id = local.id.clone();
            self.settling.forget.push(account.path.clone());
            self.settling.move_in.push(MoveIn {
                path: std::mem::replace(&mut local.path, account.path),
                ..MoveIn::default()
            });
            self.tell_closed |= tell;
        }
        if !self.closed_accounts.contains(&id) {
            self.closed_accounts.push(id);
        }
        self.save(data_dir)?;
        Ok(self.active_library_dir(data_dir))
    }

    /// A directory for an account's library that is no library of anyone's yet:
    /// an account that was deleted here and is there after all (its service was
    /// put back) starts beside its old library, which is the local one now.
    fn unused_account_path(&self, data_dir: &Path, subject: &str) -> String {
        let first = account_library_rel_path(subject);
        if !self.is_closed(subject) {
            return first;
        }
        (2..)
            .map(|n| format!("{first}-{n}"))
            .find(|path| {
                !library_dir(data_dir, path).exists()
                    && !self.entries.iter().any(|e| &e.path == path)
            })
            .expect("a free name")
    }

    /// Activate the isolated library for `subject`, creating its directory if needed,
    /// and persist `<data>/libraries.json`.
    pub fn activate_account(&mut self, data_dir: &Path, subject: &str) -> Result<PathBuf, String> {
        let subject = subject.trim();
        if subject.is_empty() {
            return Err("account subject cannot be empty".into());
        }
        let id = account_library_id(subject);
        if !self.entries.iter().any(|e| e.id == id) {
            let rel_path = self.unused_account_path(data_dir, subject);
            self.entries.push(LibraryEntry {
                id: id.clone(),
                path: rel_path,
                owner: LibraryOwner::Account {
                    subject: subject.to_string(),
                },
                created_at: now_ms(),
            });
        }
        self.closed_accounts.retain(|closed| closed != &id);
        self.active_id = id;
        let dir = self.active_library_dir(data_dir);
        fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        self.save(data_dir)?;
        Ok(dir)
    }

    /// Points the active account library at `rel_path` (one directory name
    /// under `data_dir`): the import of a 0.1 library while signed in, once the
    /// new library is complete. Only while `subject`'s library is the active one
    /// and is still `from`; the entry keeps its id and owner, and `from` stays on
    /// disk. Persists `<data>/libraries.json` and returns the new directory.
    pub fn adopt_for_account(
        &mut self,
        data_dir: &Path,
        subject: &str,
        from: &Path,
        rel_path: &str,
    ) -> Result<PathBuf, String> {
        let subject = subject.trim();
        if subject.is_empty() || !self.is_active_account(subject) {
            return Err("the account's library is no longer the active one".into());
        }
        if self.active_library_dir(data_dir) != from {
            return Err("the account's library changed".into());
        }
        if rel_path.is_empty()
            || rel_path == "."
            || rel_path == ".."
            || rel_path.contains(['/', '\\'])
            || rel_path.chars().any(char::is_control)
        {
            return Err("invalid library directory".into());
        }
        if self
            .entries
            .iter()
            .any(|e| e.path == rel_path || e.id == rel_path)
        {
            return Err("library directory is already registered".into());
        }
        let dir = library_dir(data_dir, rel_path);
        if !dir.is_dir() {
            return Err(format!("{} is not a library directory", dir.display()));
        }
        let active = self.active_id.clone();
        let entry = self
            .entries
            .iter_mut()
            .find(|e| e.id == active)
            .ok_or("the account's library is not registered")?;
        entry.path = rel_path.to_owned();
        self.save(data_dir)?;
        Ok(dir)
    }

    /// Switch the active library back to the local library without deleting any
    /// account library directories on disk.
    pub fn activate_local(&mut self, data_dir: &Path) -> Result<PathBuf, String> {
        self.ensure_local_entry();
        if let Some(local) = self
            .entries
            .iter()
            .find(|e| matches!(e.owner, LibraryOwner::Local))
        {
            self.active_id = local.id.clone();
        }
        let dir = self.active_library_dir(data_dir);
        fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        self.save(data_dir)?;
        Ok(dir)
    }

    /// Resolve which library directory to open at application startup.
    ///
    /// - If it is a session of an account that was deleted ([`Self::is_closed`]), switch back to
    ///   the local library.
    /// - If `has_session_token` is false and the active entry is `known_subject`'s, the session
    ///   was lost, not signed out of (signing out forgets the profile `known_subject` comes from
    ///   and makes the local library active): the account's library stays active.
    /// - If `has_session_token` is false otherwise, the user is signed out: switch back to the
    ///   local library.
    /// - If `has_session_token` is true and `known_subject` is `Some(sub)`, ensure that account's
    ///   library is active.
    /// - If `has_session_token` is true and `known_subject` is `None`, preserve whatever entry is
    ///   currently active in `libraries.json`.
    pub fn settle_for_startup(
        data_dir: &Path,
        has_session_token: bool,
        known_subject: Option<&str>,
    ) -> Result<(Self, PathBuf), String> {
        let _held = registry_lock();
        let mut reg = Self::load_or_init(data_dir)?;
        let closed = known_subject.is_some_and(|subject| reg.is_closed(subject));
        let lost = !has_session_token
            && known_subject.is_some_and(|subject| reg.is_active_account(subject));
        let dir = if closed || !(has_session_token || lost) {
            reg.activate_local(data_dir)?
        } else if let Some(subject) = known_subject.filter(|s| !s.trim().is_empty()) {
            reg.activate_account(data_dir, subject)?
        } else {
            let d = reg.active_library_dir(data_dir);
            fs::create_dir_all(&d).map_err(|e| format!("create {}: {e}", d.display()))?;
            d
        };
        Ok((reg, dir))
    }
}

/// The registry in `file`; `None` when there is no such file.
fn read(file: &Path) -> Result<Option<LibraryRegistry>, String> {
    let raw = match fs::read_to_string(file) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("read {}: {e}", file.display())),
    };
    let mut registry: LibraryRegistry =
        serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", file.display()))?;
    registry.ensure_local_entry();
    Ok(Some(registry))
}

fn write_whole(file: &Path, registry: &LibraryRegistry) -> Result<(), String> {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let tmp = file.with_file_name(name);
    let json =
        serde_json::to_string_pretty(registry).map_err(|e| format!("serialize registry: {e}"))?;
    fs::File::create(&tmp)
        .and_then(|mut f| f.write_all(json.as_bytes()).and_then(|()| f.sync_all()))
        .map_err(|e| format!("write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, file).map_err(|e| format!("rename {}: {e}", file.display()))
}

/// The directory of the library at `rel`, an entry's or a [`MoveIn`]'s path.
#[must_use]
pub fn library_dir(data_dir: &Path, rel: &str) -> PathBuf {
    let mut out = data_dir.to_path_buf();
    for part in rel.split('/').filter(|p| !p.is_empty() && *p != ".") {
        out.push(part);
    }
    out
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
