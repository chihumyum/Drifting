//! A durable, explicitly separate import destination. No active Workspace
//! enters the worker; import_with opens one store without a deriver, closes it,
//! and only then the normal index is rebuilt in a separate open/close cycle.
//!
//! The destination becomes the library of whoever owns the one open now: a new
//! local library, or, while signed in, the account's own library
//! ([`dr_account::LibraryRegistry::adopt_for_account`]). An account is imported
//! into only while it has nothing in the new format, on this device or on the
//! server ([`AccountCheck`]): one device imports for an account, every other
//! device syncs (`m10-import.md`, "登录状态下导入"). Of two that import at the
//! same time the server takes the first batch of one and refuses the other's.
//!
//! A local library's own books come into the new one: what of the 0.1 library
//! is in it already is not imported again
//! ([`dr_import_v1::receipt::books_here`]), and once the new library is taken up
//! the app brings the earlier one's books over as it does after an account was
//! deleted ([`dr_account::Settling::move_in`]).
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use dr_account::{LIBRARIES_FILE, LibraryEntry, LibraryOwner, LibraryRegistry, MoveIn};
use dr_store::asset::Variant;
use dr_store::{Library, Origin};

use dr_import_v1::{
    ImportError,
    gate::Accept,
    locate::Picked,
    progress::Progress,
    run::{self, Cancel, Options, Outcome},
    v3::MappingChoices,
};
use serde::{Deserialize, Serialize};

/// A development reimport writes book format 5 (`kernel-v5.md`). A target or
/// a pending record of an earlier format (`reimport-v3-…`, `reimport-v4-…`) is
/// left as it is and never resumed.
pub(crate) const PREFIX: &str = "reimport-v5-";
/// The local library's unfinished import. An account library's is
/// `reimport-v5-pending-<its entry id>.json`, so each library carries on its
/// own ([`pending_pointer`]).
const PENDING: &str = "reimport-v5-pending.json";

/// The copy of the 0.1 library that is checked before an import writes
/// anything, beside the libraries.
const STAGING: &str = ".reimport-v5-staging-";

/// The copies of a 0.1 library that imports were reading as the App was
/// killed, in the data folder of the library open at `original`. Listed as the
/// App starts, so none of them is an import's of this run; [`Self::remove`]
/// may take a while.
pub(crate) struct Interrupted {
    targets: Vec<PathBuf>,
    copies: Vec<PathBuf>,
}

impl Interrupted {
    pub(crate) fn list(original: &Path) -> Interrupted {
        let mut found = Interrupted {
            targets: Vec::new(),
            copies: Vec::new(),
        };
        let folders = locate(original)
            .ok()
            .and_then(|(data, _)| std::fs::read_dir(data).ok());
        for entry in folders.into_iter().flatten().flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(STAGING) {
                found.copies.push(entry.path());
            } else if name.starts_with(PREFIX) {
                found.targets.push(entry.path());
            }
        }
        found
    }

    pub(crate) fn remove(self) {
        for target in self.targets {
            run::clear_staging(&target);
        }
        for copy in self.copies {
            match std::fs::remove_dir_all(&copy) {
                Ok(()) => log::info!("removed the 0.1 library's copy an import left"),
                Err(e) => log::warn!("the 0.1 library's copy an import left stays: {e}"),
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Destination {
    pub data: PathBuf,
    pub id: String,
    pub original: PathBuf,
    pub database: PathBuf,
    pub source_root: PathBuf,
    pub left: Vec<String>,
    pub choices: MappingChoices,
    #[serde(default)]
    pub source_sha256: Option<String>,
    pub completed: bool,
}
impl Destination {
    pub fn target(&self) -> PathBuf {
        self.data.join(&self.id)
    }
    fn manifest(&self) -> PathBuf {
        self.data.join(format!("{}.json", self.id))
    }
    fn validate(&self) -> Result<(), String> {
        if !self.id.starts_with(PREFIX)
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err("invalid import destination identity".into());
        }
        let data = self.data.canonicalize().map_err(|e| e.to_string())?;
        let original = self.original.canonicalize().map_err(|e| e.to_string())?;
        let source = self.source_root.canonicalize().map_err(|e| e.to_string())?;
        let target = data.join(&self.id);
        if self.target().is_symlink() {
            return Err("import target must not be a symlink".into());
        }
        if target.starts_with(&source)
            || source.starts_with(&target)
            || target.starts_with(&original)
            || original.starts_with(&target)
        {
            return Err("reimport requires a new destination".into());
        }
        Ok(())
    }
    pub fn prepare(original: &Path, picked: &Picked) -> Result<Self, String> {
        let (data, registry) = locate(original)?;
        let pointer = pending_pointer(&data, registry.active_entry())?;
        if pointer.is_file() {
            let id: String =
                serde_json::from_slice(&std::fs::read(&pointer).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            if !id.starts_with(PREFIX)
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            {
                return Err("invalid pending import identity".into());
            }
            let job: Self = serde_json::from_slice(
                &std::fs::read(data.join(format!("{id}.json"))).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            if job.data != data {
                return Err("pending import belongs to another data directory".into());
            }
            let registered = is_registered(&registry, &job.id);
            if !registered {
                job.validate()?;
            }
            if !registered && job.database == picked.database && job.source_root == picked.root {
                if job.original != original {
                    return Err("pending import was started from a different library".into());
                }
                return Ok(job);
            }
        }
        let job = Self {
            data,
            id: format!("{PREFIX}{}", dr_model::id::new_uuid_v7()),
            original: original.to_path_buf(),
            database: picked.database.clone(),
            source_root: picked.root.clone(),
            left: picked.left.clone(),
            choices: MappingChoices::default(),
            source_sha256: None,
            completed: false,
        };
        job.validate()?;
        if job.target().exists() || job.manifest().exists() {
            return Err("import destination already exists".into());
        }
        Ok(job)
    }
    /// Read only the local resume record at startup. The source may have
    /// moved; choosing a source again still performs full path validation.
    pub fn unfinished(original: &Path) -> Result<Option<Self>, String> {
        // Not the active library of a data folder: nothing of ours to resume.
        let Ok((data, registry)) = locate(original) else {
            return Ok(None);
        };
        let pointer = pending_pointer(&data, registry.active_entry())?;
        if !pointer.is_file() {
            return Ok(None);
        }
        let id: String =
            serde_json::from_slice(&std::fs::read(pointer).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        if !id.starts_with(PREFIX)
            || !id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err("invalid pending import identity".into());
        }
        let job: Self = serde_json::from_slice(
            &std::fs::read(data.join(format!("{id}.json"))).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        if job.data != data || job.id != id {
            return Err("pending import belongs to another library".into());
        }
        if job.original != original {
            return Ok(None);
        }
        Ok((!is_registered(&registry, &job.id)).then_some(job))
    }

    /// Who the library the import began from belongs to, and so who the
    /// imported library will belong to. Whether it is still the active one is
    /// checked when the import is set up and when it is taken up.
    pub fn owner(&self) -> Result<LibraryOwner, String> {
        Ok(entry_of(&self.data, &self.original)?.owner)
    }
    pub fn picked(&self) -> Picked {
        Picked {
            database: self.database.clone(),
            root: self.source_root.clone(),
            id: None,
            left: self.left.clone(),
        }
    }
    pub fn set_choices(&mut self, choices: MappingChoices) -> Result<(), String> {
        if self.manifest().is_file()
            && serde_json::to_vec(&self.choices).map_err(|e| e.to_string())?
                != serde_json::to_vec(&choices).map_err(|e| e.to_string())?
        {
            return Err(
                "an interrupted import must resume with the same explicit MappingChoices".into(),
            );
        }
        self.choices = choices;
        Ok(())
    }
    fn save(&self) -> Result<(), String> {
        self.validate()?;
        atomic_json(&self.manifest(), self)?;
        if !self.completed {
            let entry = entry_of(&self.data, &self.original)?;
            atomic_json(&pending_pointer(&self.data, &entry)?, &self.id)?;
        }
        Ok(())
    }
    /// The selected target is already closed. Persist the preferred local
    /// directory only after it can open normally. Keep every previous entry.
    pub fn open_target(
        &self,
        old: &Path,
        options: dr_store::LibraryOptions,
    ) -> Result<dr_store::Library, String> {
        self.validate()?;
        if old != self.original {
            return Err("the active library changed during import; target was preserved".into());
        }
        if !self.completed {
            return Err("the target import has not completed".into());
        }
        let target = Library::open(self.target(), options.clone()).map_err(|e| e.to_string())?;
        if matches!(self.owner()?, LibraryOwner::Account { .. })
            && let Err(error) = bring_unsynced(old, options, &target)
        {
            let _ = target.close();
            return Err(error);
        }
        Ok(target)
    }
    pub fn commit_selection(&self, library: &dr_workspace::Workspace) -> Result<(), String> {
        self.validate()?;
        if library.library().paths().root != self.target() {
            return Err("prepared target does not match the import".into());
        }
        let _held = dr_account::registry_lock();
        let (data, mut registry) = locate(&self.original)
            .map_err(|_| "active library selection changed; target was preserved".to_owned())?;
        if data != self.data {
            return Err("active library selection changed; target was preserved".into());
        }
        if is_registered(&registry, &self.id) {
            return Err("import destination is already registered".into());
        }
        let earlier = registry.active_entry().path.clone();
        match registry.active_entry().owner.clone() {
            LibraryOwner::Local => {
                let coming = &mut registry.settling.move_in;
                if coming.iter().all(|m| m.path != earlier) {
                    coming.push(MoveIn {
                        path: earlier,
                        ..MoveIn::default()
                    });
                }
                registry.entries.insert(
                    0,
                    LibraryEntry {
                        id: self.id.clone(),
                        path: self.id.clone(),
                        owner: LibraryOwner::Local,
                        created_at: dr_store::now_ms() as u64,
                    },
                );
                registry.active_id = self.id.clone();
                registry.save(&self.data)
            }
            // The account's library is now this one; the empty one it had
            // stays on disk, unregistered.
            LibraryOwner::Account { subject } => registry
                .adopt_for_account(&self.data, &subject, &self.original, &self.id)
                .map(|_| ()),
        }
    }
}
/// What the account's library at `old` (closed) holds that the server does not
/// have yet, into `target`, the account's library from now on: what the author
/// wrote while the import ran. The rest of `old` came from the server, which
/// gives it to `target` too, or is a built-in sample nobody touched.
fn bring_unsynced(
    old: &Path,
    options: dr_store::LibraryOptions,
    target: &Library,
) -> Result<(), String> {
    let old = Library::open(old, options).map_err(|e| e.to_string())?;
    // As wherever the App opens a library: a sample that was still being
    // written goes, however much of it is stored.
    dr_samples::clear_interrupted(&old);
    // One the author wrote in just now is theirs, and comes.
    let samples = dr_samples::settle_account_samples(&old, None);
    let brought = (|| -> dr_store::Result<()> {
        let mut books = BTreeSet::new();
        for doc_id in old.docs_with_local_changes()? {
            let Some(doc) = old.doc_info(&doc_id)? else {
                continue;
            };
            let updates = old
                .load_copy(&doc_id)?
                .export(loro::ExportMode::all_updates())?;
            target.receive(&doc, vec![updates], Origin::Import)?;
            books.extend(doc.book_id);
        }
        for book in books {
            bring_assets(&old, &book, target)?;
        }
        Ok(())
    })();
    old.close().map_err(|e| e.to_string())?;
    samples?;
    brought.map_err(|e| e.to_string())
}

/// The files of `book` in `from` that `to` has none of.
fn bring_assets(from: &Library, book: &str, to: &Library) -> dr_store::Result<()> {
    let have: BTreeSet<String> = to
        .assets_of_book(book)?
        .into_iter()
        .map(|a| a.asset_id)
        .collect();
    let mut coming = std::collections::BTreeMap::<String, Vec<_>>::new();
    for asset in from.assets_of_book(book)? {
        if !have.contains(&asset.asset_id) && asset.has_file() {
            coming
                .entry(asset.asset_id.clone())
                .or_default()
                .push(asset);
        }
    }
    for (id, mut variants) in coming {
        // The source first: the others hang on it.
        variants.sort_by_key(|a| a.variant != Variant::Source);
        if variants[0].variant != Variant::Source {
            continue;
        }
        let mut import = to.begin_asset_import_unchecked(book, &id)?;
        for a in &variants {
            import.copy_variant(
                a.variant,
                &a.path,
                &a.mime,
                &a.ext,
                a.width.zip(a.height),
                u64::MAX,
            )?;
        }
        import.commit()?;
    }
    Ok(())
}

/// Who owns `library`, while it is the active library of its data folder.
pub fn library_owner(library: &Path) -> Result<LibraryOwner, String> {
    Ok(locate(library)?.1.active_entry().owner.clone())
}
fn is_registered(registry: &LibraryRegistry, id: &str) -> bool {
    registry.entries.iter().any(|e| e.id == id || e.path == id)
}
/// The data folder whose `libraries.json` has `original` as its active
/// library, with that registry: `<data>/library`, `<data>/reimport-v5-…`, or an
/// account's `<data>/libraries/account-…`. Without a registry only
/// `<data>/library`, the local library a fresh data folder starts with, and the
/// registry it would have. Reads only.
fn locate(original: &Path) -> Result<(PathBuf, LibraryRegistry), String> {
    let parent = original.parent().ok_or("library has no data directory")?;
    let mut candidates = vec![parent];
    if parent.file_name().and_then(|s| s.to_str()) == Some("libraries")
        && let Some(data) = parent.parent()
    {
        candidates.push(data);
    }
    for data in candidates {
        if data.join(LIBRARIES_FILE).is_file() {
            let registry = LibraryRegistry::load_or_init(data)?;
            if registry.active_library_dir(data) == original {
                return Ok((data.to_path_buf(), registry));
            }
        }
    }
    if parent.join(LIBRARIES_FILE).is_file() {
        return Err("reimport requires the active library".into());
    }
    if original.file_name().and_then(|s| s.to_str()) != Some(dr_account::DEFAULT_LOCAL_REL_PATH) {
        return Err(
            "unregistered library ownership; only a registered library can be reimported".into(),
        );
    }
    Ok((parent.to_path_buf(), LibraryRegistry::default_local()))
}
/// The registry entry of `library` in the data folder `data`, active or not
/// (without a registry, `<data>/library` is the local one).
fn entry_of(data: &Path, library: &Path) -> Result<LibraryEntry, String> {
    let dir = |rel: &str| {
        rel.split('/')
            .filter(|p| !p.is_empty() && *p != ".")
            .fold(data.to_path_buf(), |dir, part| dir.join(part))
    };
    if data.join(LIBRARIES_FILE).is_file() {
        return LibraryRegistry::load_or_init(data)?
            .entries
            .into_iter()
            .find(|e| dir(&e.path) == library)
            .ok_or_else(|| "the library the import began from is not registered".into());
    }
    let local = LibraryRegistry::default_local().entries.remove(0);
    if dir(&local.path) == library {
        Ok(local)
    } else {
        Err("unregistered library ownership; only a registered library can be reimported".into())
    }
}
/// Where `entry`'s unfinished import is remembered ([`PENDING`]).
fn pending_pointer(data: &Path, entry: &LibraryEntry) -> Result<PathBuf, String> {
    match entry.owner {
        LibraryOwner::Local => Ok(data.join(PENDING)),
        LibraryOwner::Account { .. } => {
            if entry.id.is_empty()
                || !entry
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            {
                return Err("invalid account library identity".into());
            }
            Ok(data.join(format!("{PREFIX}pending-{}.json", entry.id)))
        }
    }
}
fn atomic_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, bytes)
        .and_then(|_| std::fs::rename(&temp, path))
        .map_err(|e| e.to_string())
}
pub enum ResultOfImport {
    Blocked(dr_import_v1::gate::Gate),
    Cancelled,
    /// An account import that was not allowed: nothing was written, or (a
    /// late refusal) the complete target was kept and not taken up.
    Refused(Refusal),
    /// Every book of the 0.1 library, (id, name), is in the library the import
    /// began from: nothing was written.
    AlreadyHere(Vec<(String, String)>),
    /// Bodies whose text cannot be read: nothing was written.
    Unreadable(Vec<dr_import_v1::gate::BodyRef>),
    Imported {
        job: Box<Destination>,
        receipt: Box<dr_import_v1::receipt::Receipt>,
        timing: run::Timing,
    },
}

/// Why an import into an account's library was not allowed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The account already has something in the new format, on this device
    /// or on the server: it is synced, not imported again.
    AccountHasBooks,
    /// The server could not say whether the account is empty (offline, an
    /// error, no session): nothing is guessed.
    Unasked {
        /// The session was refused (signed in again, it can be asked).
        expired: bool,
        why: String,
    },
}

/// How to ask the server about the account an import writes for.
#[derive(Clone)]
pub struct AccountCheck {
    /// The signed-in account: must own the library the import began from.
    pub subject: String,
    pub base_url: String,
    pub access_token: String,
}

impl std::fmt::Debug for AccountCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountCheck")
            .field("subject", &self.subject)
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

impl AccountCheck {
    /// Asks the server once whether this account has nothing yet.
    pub fn ask(&self) -> Result<(), Refusal> {
        let client = dr_sync::SyncHttpClient::new(&self.base_url).map_err(unasked)?;
        match client.stream_is_empty(&self.access_token) {
            Ok(true) => Ok(()),
            Ok(false) => Err(Refusal::AccountHasBooks),
            Err(e) => Err(unasked(e)),
        }
    }

    /// Whether 0.1 left something of this account's in its own cloud, which
    /// this client never reads. Unanswered is no.
    pub fn old_cloud_has_books(&self) -> bool {
        dr_sync::SyncHttpClient::new(&self.base_url)
            .and_then(|client| client.old_library_bytes(&self.access_token))
            .inspect_err(|e| log::info!("what 0.1 left in the cloud is not known: {e}"))
            .is_ok_and(|bytes| bytes > 0)
    }

    /// Makes the account the complete target's: its first batch goes up,
    /// which the server takes only while the account has nothing. Asking and
    /// taking are one step, so of two devices one wins. What went through is
    /// remembered in the target, and doing it again is harmless.
    fn claim(&self, target: &Path, options: dr_store::LibraryOptions) -> Result<(), Refusal> {
        let failed = |why: String| Refusal::Unasked {
            expired: false,
            why,
        };
        let library = Library::open(target, options).map_err(|e| failed(e.to_string()))?;
        let claimed = dr_sync::SyncEngine::new(&self.base_url, &library)
            .and_then(|mut engine| engine.claim_account(&library, &self.access_token));
        library.close().map_err(|e| failed(e.to_string()))?;
        claimed.map_err(|e| match e {
            dr_sync::SyncError::StreamNotEmpty => Refusal::AccountHasBooks,
            e => unasked(e),
        })
    }
}

fn unasked(e: dr_sync::SyncError) -> Refusal {
    Refusal::Unasked {
        expired: e.is_unauthorized(),
        why: e.to_string(),
    }
}

/// Whether `library` holds nothing at all: an account's library is imported
/// into only then (books in Recently Deleted and books kept only on this
/// device count as something). The samples the App puts there are nothing as
/// long as the author did nothing to them, also while they are still being
/// written (`dr_samples::settle_account_samples`): the account has none of
/// them, and the import leaves them behind.
pub fn library_is_empty(library: &dr_workspace::Workspace) -> Result<bool, String> {
    let library = library.library();
    let mut books = BTreeSet::new();
    for doc in library.docs(None, None).map_err(|e| e.to_string())? {
        match doc.book_id {
            Some(book) => books.insert(book),
            None => return Ok(false),
        };
    }
    // A sample is written first and held then: asked in this order, one that
    // becomes whole in between is known either way.
    for book in books.clone() {
        if dr_samples::is_sample(&book)
            && library
                .is_unfinished_book(&book)
                .map_err(|e| e.to_string())?
        {
            books.remove(&book);
        }
    }
    for held in library.held_books().map_err(|e| e.to_string())? {
        books.remove(&held.book_id);
    }
    Ok(books.is_empty())
}

/// [`import_for`] a local library: an account's import needs its check.
pub fn import(
    job: Destination,
    version: &str,
    accept: Accept,
    cancel: Cancel,
    progress: &mut dyn FnMut(&Progress),
) -> Result<ResultOfImport, ImportError> {
    import_for(job, version, accept, cancel, None, progress)
}

/// Imports `job`. When the library it began from is an account's, `account`
/// must be that account's: the server is asked before anything is written,
/// any answer but "empty" refuses, and once the target is complete the account
/// is claimed for it ([`AccountCheck`]). A target that was complete before may
/// have been claimed then: it is not asked about first.
pub fn import_for(
    mut job: Destination,
    version: &str,
    accept: Accept,
    cancel: Cancel,
    account: Option<&AccountCheck>,
    progress: &mut dyn FnMut(&Progress),
) -> Result<ResultOfImport, ImportError> {
    job.validate().map_err(ImportError::Invalid)?;
    let account = match job.owner().map_err(ImportError::Invalid)? {
        LibraryOwner::Local => None,
        LibraryOwner::Account { subject } => match account {
            Some(check) if check.subject == subject => Some(check),
            _ => {
                return Ok(ResultOfImport::Refused(Refusal::Unasked {
                    expired: false,
                    why: "no session for the account this library belongs to".into(),
                }));
            }
        },
    };
    // The account is empty on the server, or nothing is written (not even
    // the staging copy below).
    let complete = job.completed && job.target().is_dir();
    if !complete
        && let Some(check) = account
        && let Err(refusal) = check.ask()
    {
        return Ok(ResultOfImport::Refused(refusal));
    }
    // Validate before even recording this job or touching a device identity.
    // Actual import stages and validates again: this is not write authorization.
    let staging = tempfile::Builder::new()
        .prefix(STAGING)
        .tempdir_in(&job.data)?;
    let (staged, legacy, owners, gate) = run::analyse(&job.database, staging.path())?;
    let pending = dr_import_v1::v3::pending(&legacy, &job.choices)?;
    let unreadable = run::unreadable(&legacy, &owners, &pending)?;
    if !unreadable.is_empty() {
        return Ok(ResultOfImport::Unreadable(unreadable));
    }
    if !pending.is_empty() {
        return Err(ImportError::V3Pending(pending));
    }
    if cancel.requested() {
        if cancel.leaving() {
            job.save().map_err(ImportError::Invalid)?;
        }
        return Ok(ResultOfImport::Cancelled);
    }
    if !gate.allows(accept) {
        return Ok(ResultOfImport::Blocked(gate));
    }
    // What the author has here already stays as it is here: the 0.1 library
    // knows nothing of what was written since.
    let projects = legacy.projects()?;
    let already = match account {
        Some(_) => BTreeSet::new(),
        None => {
            let ids: Vec<&str> = projects.iter().map(|p| p.id.as_str()).collect();
            dr_import_v1::receipt::books_here(&job.original, &ids)?
        }
    };
    if !projects.is_empty() && already.len() == projects.len() {
        return Ok(ResultOfImport::AlreadyHere(
            projects.into_iter().map(|p| (p.id, p.name)).collect(),
        ));
    }
    // A path can point at a later handoff. Leave the partial target
    // intact and move the pending pointer only after validation succeeds.
    if job.target().exists() && job.source_sha256.as_ref() != Some(&staged.source.sha256) {
        if complete
            && let Some(check) = account
            && let Err(refusal) = check.ask()
        {
            return Ok(ResultOfImport::Refused(refusal));
        }
        job.id = format!("{PREFIX}{}", dr_model::id::new_uuid_v7());
        job.completed = false;
        job.validate().map_err(ImportError::Invalid)?;
        if job.target().exists() || job.manifest().exists() {
            return Err(ImportError::Invalid(
                "import destination already exists".into(),
            ));
        }
    }
    job.source_sha256 = Some(staged.source.sha256);
    drop(legacy);
    drop(staging);
    job.save().map_err(ImportError::Invalid)?;
    let mut options = Options::new(version);
    options.expected_source_sha256 = job.source_sha256.clone();
    options.v3 = job.choices.clone();
    options.old_root = Some(job.source_root.clone());
    options.device_dir = Some(job.data.clone());
    options.accept = accept;
    options.cancel = cancel;
    options.already = already;
    let (outcome, timing) = run::import_with(&job.database, &job.target(), &options, progress)?;
    match outcome {
        Outcome::Blocked(gate) => Ok(ResultOfImport::Blocked(gate)),
        Outcome::Cancelled => Ok(ResultOfImport::Cancelled),
        Outcome::Imported(receipt) => {
            job.completed = !receipt.cancelled
                && receipt
                    .books
                    .iter()
                    .all(|b| matches!(b.status.as_str(), "imported" | "already-imported"));
            job.save().map_err(ImportError::Invalid)?;
            // Another device may have begun meanwhile: then the complete
            // target is kept and not taken up.
            if job.completed
                && let Some(check) = account
            {
                let mut options = dr_store::LibraryOptions::new(version);
                options.configure_doc = Some(std::sync::Arc::new(dr_doc::schema::configure));
                options.device = Some(
                    dr_store::Device::open(&job.data)
                        .map_err(|e| ImportError::Invalid(e.to_string()))?,
                );
                if let Err(refusal) = check.claim(&job.target(), options) {
                    return Ok(ResultOfImport::Refused(refusal));
                }
            }
            Ok(ResultOfImport::Imported {
                job: Box::new(job),
                receipt,
                timing,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use dr_workspace::{Actor, Workspace};
    use serde_json::json;

    use super::*;

    /// Only a sample being written is nothing: another book that is not whole
    /// yet is the author's.
    #[test]
    fn half_a_sample_is_nothing_and_half_a_book_is_something() {
        let dir = tempfile::tempdir().unwrap();
        let (old, target) = (dir.path().join("old"), dir.path().join("target"));
        let ws = Workspace::open_dir(&old, "test").unwrap();
        assert!(library_is_empty(&ws).unwrap());
        // As the App writes one: all of it is stored, and not yet held.
        let sample = dr_samples::v3::a_q(&MappingChoices::default()).unwrap();
        let (lib, book) = (ws.library(), sample.book_id().as_str());
        let claim = serde_json::json!({ "status": "creating", "recipe": dr_samples::RECIPE,
            "books": dr_samples::book_ids(), "attempts": 1, "token": "this-attempt" });
        let (scope, key) = (dr_samples::MARKER_SCOPE, dr_samples::MARKER_KEY);
        lib.local_set(scope, key, &claim.to_string(), None).unwrap();
        lib.local_set(dr_samples::OWNER_SCOPE, book, "this-attempt", Some(book))
            .unwrap();
        lib.begin_book(book).unwrap();
        dr_samples::v3::write_book(lib, &sample).unwrap();
        assert!(library_is_empty(&ws).unwrap());

        let coming = dr_model::id::BookId::new_v7().to_string();
        ws.library().begin_book(&coming).unwrap();
        let doc = format!("book:{coming}");
        ws.library().register(&doc, "book", Some(&coming)).unwrap();
        assert!(!library_is_empty(&ws).unwrap());
        ws.shutdown().unwrap();

        // The App stopped there: neither half comes along.
        let ws = Workspace::open_dir(&target, "test").unwrap();
        let options = dr_workspace::library_options("test");
        bring_unsynced(&old, options, ws.library()).unwrap();
        assert!(ws.library().docs(None, None).unwrap().is_empty());
        ws.close();
    }

    /// The author wrote in a built-in sample while an import ran, and 0.1's
    /// own copy of it came with the import: both are there afterwards, each
    /// as it was. A sample nobody touched stays behind.
    #[test]
    fn a_sample_written_in_during_the_import_comes_along_beside_01s() {
        let choices = MappingChoices::default();
        let options = || dr_workspace::library_options("test");
        let call = |ws: &Workspace, name: &str, input: serde_json::Value| {
            ws.call(&Actor::User, name, input).unwrap()["output"].clone()
        };

        let dir = tempfile::tempdir().unwrap();
        let (old, target) = (dir.path().join("old"), dir.path().join("target"));
        let ws = Workspace::open_dir(&old, "test").unwrap();
        let outcome = dr_samples::ensure_built_in_for_account(&ws, &choices);
        let dr_samples::Outcome::Created { books } = outcome else {
            panic!("{outcome:?}")
        };
        call(
            &ws,
            "book.update",
            json!({"book": books[1], "name": "改了名"}),
        );
        ws.shutdown().unwrap();

        let ws = Workspace::open_dir(&target, "test").unwrap();
        let target = ws.library();
        let of_01 = dr_samples::v3::a_q(&choices).unwrap();
        dr_samples::v3::write_book(target, &of_01).unwrap();
        let of_01 = of_01.book_id().to_string();
        let copy = || target.load_copy(&format!("book:{of_01}")).unwrap();
        let before = copy().get_deep_value();
        bring_unsynced(&old, options(), target).unwrap();

        let here: BTreeSet<String> = target
            .docs(None, Some("book"))
            .unwrap()
            .into_iter()
            .map(|d| d.doc_id["book:".len()..].to_owned())
            .collect();
        assert_eq!(here, BTreeSet::from([of_01.clone(), books[1].clone()]));
        let mine = call(&ws, "book.get", json!({ "book": books[1] }));
        assert!(mine.to_string().contains("改了名"), "{mine}");
        assert!(copy().get_deep_value() == before, "0.1's is as it was");
        ws.close();
    }
}
