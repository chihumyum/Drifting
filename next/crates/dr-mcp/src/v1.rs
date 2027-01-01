//! The 0.1 client's MCP connections of its libraries other than the one at
//! the root of its data folder.
//!
//! 0.1 served MCP from the running library's root (`src-tauri/src/
//! mcp_server.rs`: `Server::start(root.join("mcp"))`, the root from
//! `data_paths::app_local_root`). Its pre-registry library (`legacy`) keeps
//! the data folder itself, so that library's grants are `<0.1 data>/mcp`,
//! which this client under the release identity serves as its own
//! (`GrantPaths::for_app`). Every other library is `<0.1 data>/libraries/<id>`
//! (`local`, `account-<hex>`) with grants, connection files and, on macOS, a
//! socket of its own: `libraries/<id>/mcp/bridge.sock`, or the user's cache
//! folder's `drifting-mcp/<hash>.sock` when that path is too long, as an
//! account library's always is. The authors' Agent configurations name those
//! connection files (`--mcp --connection <root>/mcp/connection-<id>.json`),
//! and each file names that socket or, on Windows, the port of 0.1's last
//! launch.
//!
//! So each such folder is served as it is: a listener at the endpoint 0.1's
//! rules give it (the same socket path; on Windows a new port, which the
//! start-up repair writes into its connection files), its own grant store
//! and server, and its own [`Host`]. A folder's connections see the open
//! book only while the open library is its owner's: the library the import
//! puts that 0.1 library's books into (M10: an account's 0.1 library into
//! that account's library, a local or never-claimed one into the local
//! library). With any other library open they see no book (the base catalog;
//! calls are refused as with no book open), as 0.1 was not listening for
//! them while another library ran; the app's own grants, by contrast, reach
//! whichever library is open (M32). A credential is only known to its own
//! folder's store, so it opens no other folder's endpoint.
//!
//! Nothing is copied or moved. The writes in these folders are the ones the
//! app's own folder gets: the socket, and the connection files following a
//! new port. Outside them the start-up repair brings the client entries
//! this installation owns to the current executable, as for the app's own
//! folder; the folders start one after another, after the app's own, since
//! they repair the same client files.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dr_import_v1::locate;
use dr_model::id::BookId;
use dr_workspace::{Subscription, Workspace};
use futures::{
    FutureExt as _,
    channel::oneshot,
    future::{BoxFuture, Shared, join_all},
};
use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;

use crate::{
    GrantPaths, Result, grants,
    host::{Backend, Host},
    inbound::{self, Network},
    private_files,
};

/// Private marker file written once inside `<0.1 data>/mcp/` on the first
/// release-identity startup to record which grant IDs belonged to 0.1's
/// `legacy` library (and who owned it). Keeps `grants.json` byte-compatible
/// with 0.1 while preventing 0.1 `legacy` grants from reading other accounts'
/// libraries (`m32-mcp.md`).
pub const LEGACY_OWNERS_FILE: &str = "legacy-owners.json";

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum StoredOwner {
    Local,
    Account { subject: String },
}

impl From<&Owner> for StoredOwner {
    fn from(owner: &Owner) -> Self {
        match owner {
            Owner::Local => Self::Local,
            Owner::Account(subject) => Self::Account {
                subject: subject.clone(),
            },
        }
    }
}

impl From<StoredOwner> for Owner {
    fn from(stored: StoredOwner) -> Self {
        match stored {
            StoredOwner::Local => Self::Local,
            StoredOwner::Account { subject } => Self::Account(subject),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LegacyScopeFile {
    version: u32,
    owner: StoredOwner,
    grants: Vec<String>,
}

/// Pinned owner scope for 0.1's `legacy` grants in the shared root `mcp/`
/// folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegacyScope {
    pub owner: Owner,
    pub grants: Arc<HashSet<String>>,
}

/// Load or initialize the 0.1 `legacy` owner pin file in `served` when
/// `served` is `<v1_data>/mcp` (the release-identity case where 0.1's
/// pre-registry library shares the root `mcp/` folder with the new app).
///
/// On the first run, records all grant IDs currently in `served/grants.json`
/// together with `legacy`'s owner into `served/legacy-owners.json` (even if
/// `grants` is empty, so grants created later in the new app are never
/// captured on subsequent startups). Returns `None` when `served` is not
/// `v1_data/mcp` or no `legacy` library exists under `v1_data`.
pub fn load_or_pin_legacy(v1_data: &Path, served: &Path) -> Option<LegacyScope> {
    if served != v1_data.join("mcp") {
        return None;
    }
    let path = served.join(LEGACY_OWNERS_FILE);
    match private_files::read_optional_private(&path) {
        Ok(Some(bytes)) => match serde_json::from_slice::<LegacyScopeFile>(&bytes) {
            Ok(file) if file.version == 1 => {
                return Some(LegacyScope {
                    owner: file.owner.into(),
                    grants: Arc::new(file.grants.into_iter().collect()),
                });
            }
            Ok(file) => {
                log::warn!(
                    "unsupported {LEGACY_OWNERS_FILE} version {}; leaving legacy MCP grants unscoped",
                    file.version
                );
                return None;
            }
            Err(error) => {
                log::warn!("could not parse {LEGACY_OWNERS_FILE}: {error}");
                return None;
            }
        },
        Ok(None) => {}
        Err(error) => {
            log::warn!("could not read {LEGACY_OWNERS_FILE}: {error}");
            return None;
        }
    }
    let libraries = match locate::discover(v1_data) {
        Ok(libraries) => libraries,
        Err(error) => {
            log::warn!("could not inspect 0.1 libraries for legacy MCP scoping: {error}");
            return None;
        }
    };
    let legacy = libraries
        .into_iter()
        .find(|library| library.root.join("mcp") == served)?;
    let owner = match legacy.owner {
        None | Some(locate::Owner::Local) => Owner::Local,
        Some(locate::Owner::Account { subject }) => Owner::Account(subject),
    };
    let grant_ids = match grants::read_grant_ids(served) {
        Ok(ids) => ids,
        Err(error) => {
            log::warn!("could not read 0.1 legacy MCP grants: {error}");
            return None;
        }
    };
    let file = LegacyScopeFile {
        version: 1,
        owner: StoredOwner::from(&owner),
        grants: grant_ids.clone(),
    };
    match serde_json::to_vec_pretty(&file) {
        Ok(bytes) => {
            if let Err(error) = private_files::atomic_write(&path, &bytes, None, false, true) {
                log::warn!("could not persist {LEGACY_OWNERS_FILE}: {error}");
            }
        }
        Err(error) => {
            log::warn!("could not encode {LEGACY_OWNERS_FILE}: {error}");
        }
    }
    Some(LegacyScope {
        owner,
        grants: Arc::new(grant_ids.into_iter().collect()),
    })
}

/// Whose books a 0.1 library's connections reach in this client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owner {
    /// The local library: a 0.1 library without an account, or the
    /// pre-registry one that was never claimed.
    Local,
    /// That Hosted account's library, by the account's subject.
    Account(String),
}

impl Owner {
    /// Whether `other` is the same owner, account subjects compared trimmed
    /// as the import compares them.
    pub fn is(&self, other: &Owner) -> bool {
        match (self, other) {
            (Owner::Local, Owner::Local) => true,
            (Owner::Account(a), Owner::Account(b)) => a.trim() == b.trim(),
            _ => false,
        }
    }
}

/// Who owns the library at a root (the app adapter asks for the open one);
/// `None` when that cannot be told, which reaches no 0.1 folder.
pub type OwnerOf = Arc<dyn Fn(&Path) -> Option<Owner> + Send + Sync>;

/// One 0.1 library's MCP folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    /// The library's id in 0.1's registry (`local`, `account-<hex>`, …).
    pub library: String,
    pub owner: Owner,
    /// `<the library's root>/mcp`.
    pub directory: PathBuf,
}

/// The MCP folders of the 0.1 libraries under `v1_data` (0.1's
/// `libraries.json`, read-only, by the import's rules) that hold a grant
/// registry, except `served`: the folder this app already serves as its own
/// (under the release identity the pre-registry library's `<0.1 data>/mcp`;
/// a development run pointed at a synthetic 0.1 folder serves that one's
/// root `mcp/` like the others). A registry that cannot be read gives none.
pub fn folders(v1_data: &Path, served: &Path) -> Vec<Folder> {
    let libraries = match locate::discover(v1_data) {
        Ok(libraries) => libraries,
        Err(error) => {
            log::warn!("the 0.1 libraries' MCP connections could not be listed: {error}");
            return Vec::new();
        }
    };
    libraries
        .into_iter()
        .filter_map(|library| {
            let directory = library.root.join("mcp");
            let registry = std::fs::symlink_metadata(directory.join("grants.json"));
            if directory == served || !registry.is_ok_and(|meta| meta.is_file()) {
                return None;
            }
            let owner = match library.owner {
                None | Some(locate::Owner::Local) => Owner::Local,
                Some(locate::Owner::Account { subject }) => Owner::Account(subject),
            };
            Some(Folder {
                library: library.id,
                owner,
                directory,
            })
        })
        .collect()
}

type Opening = Shared<BoxFuture<'static, Result<Network>>>;

struct Served {
    folder: Folder,
    host: Host,
    opening: Opening,
}

/// The 0.1 folders being served, each with its own [`Host`], plus an optional
/// owner-scoped [`Host`] for 0.1 `legacy` grants pinned inside the shared root
/// `mcp/` folder.
#[derive(Default)]
pub struct Connections {
    served: Vec<Served>,
    legacy: Option<(Owner, Host)>,
}

impl Connections {
    /// Attach the owner-scoped [`Host`] for pinned 0.1 `legacy` grants in the
    /// shared root `mcp/` folder so `attach`/`select`/`suspend`/`follow` drive
    /// it with the same owner rules as `libraries/<id>/mcp/`.
    pub fn with_legacy(mut self, owner: Owner, host: Host) -> Self {
        self.legacy = Some((owner, host));
        self
    }

    /// Starts serving every folder on `reactor` (as the app's own folder:
    /// [`inbound::serve`] with `paths`' executable, clients and transport) and
    /// returns at once. The folders start one after another once `after`
    /// (the app's own folder starting) is done: each start repairs the
    /// client configurations it owns entries in, the same files for every
    /// folder, and those files have no lock (two at once would refuse one
    /// another's change). A folder that cannot be served is logged and left.
    pub fn serve(
        folders: Vec<Folder>,
        paths: &GrantPaths,
        reactor: &Handle,
        after: BoxFuture<'static, ()>,
    ) -> Self {
        let mut served = Vec::new();
        let mut starts = Vec::new();
        for folder in folders {
            let host = Host::new(reactor.clone());
            let (send, receive) = oneshot::channel();
            starts.push((
                paths.for_directory(folder.directory.clone()),
                host.clone(),
                folder.library.clone(),
                send,
            ));
            let opening = async move {
                receive
                    .await
                    .map_err(|_| "MCP initialization worker ended".to_owned())?
            }
            .boxed()
            .shared();
            served.push(Served {
                folder,
                host,
                opening,
            });
        }
        if !starts.is_empty() {
            reactor.spawn(async move {
                after.await;
                for (paths, host, library, send) in starts {
                    let result = inbound::serve(paths, host).await;
                    match &result {
                        Ok(network) => {
                            for warning in &network.warnings {
                                log::warn!(
                                    "0.1 library {library}'s MCP connections: {}",
                                    warning.message
                                );
                            }
                        }
                        Err(error) => {
                            log::warn!("0.1 library {library}'s MCP connections: {error}")
                        }
                    }
                    let _ = send.send(result);
                }
            });
        }
        Self {
            served,
            legacy: None,
        }
    }

    /// Each folder, with the Host its connections see the open book through.
    pub fn hosts(&self) -> impl Iterator<Item = (&Folder, &Host)> {
        self.served
            .iter()
            .map(|served| (&served.folder, &served.host))
    }

    /// The owner-scoped Host for pinned 0.1 `legacy` grants, if active.
    pub fn legacy_host(&self) -> Option<(&Owner, &Host)> {
        self.legacy.as_ref().map(|(owner, host)| (owner, host))
    }

    /// Lend `backend` and `book` to the folders `open` owns, the library
    /// being attached; every other folder sees no book. `None` (an owner
    /// that cannot be told, or a release) reaches none.
    pub fn attach(&self, open: Option<&Owner>, book: Option<BookId>, backend: Option<Backend>) {
        for served in &self.served {
            if open.is_some_and(|owner| owner.is(&served.folder.owner)) {
                served.host.replace(book.clone(), backend.clone());
            } else {
                served.host.replace(None, None);
            }
        }
        if let Some((owner, host)) = &self.legacy {
            if open.is_some_and(|open| open.is(owner)) {
                host.replace(book, backend);
            } else {
                host.replace(None, None);
            }
        }
    }

    /// The open book changed. A folder without the library's backend stays
    /// without a book.
    pub fn select(&self, book: Option<BookId>) {
        for served in &self.served {
            served.host.select(book.clone());
        }
        if let Some((_, host)) = &self.legacy {
            host.select(book);
        }
    }

    /// Before the library is released: every folder loses the backend.
    pub fn suspend(&self) {
        for served in &self.served {
            served.host.suspend();
        }
        if let Some((_, host)) = &self.legacy {
            host.suspend();
        }
    }

    /// The library's book edits, for each folder's catalog notifications (a
    /// folder without the book ignores them). Drop before the release.
    pub fn follow(&self, workspace: &Workspace) -> Vec<Subscription> {
        let mut subs: Vec<Subscription> = self
            .served
            .iter()
            .map(|served| served.host.follow(workspace))
            .collect();
        if let Some((_, host)) = &self.legacy {
            subs.push(host.follow(workspace));
        }
        subs
    }

    /// Every folder's network once it is served, or why it is not.
    pub fn opened(&self) -> BoxFuture<'static, Vec<Result<Network>>> {
        join_all(self.served.iter().map(|served| served.opening.clone())).boxed()
    }

    /// Waits for every served folder's queued grant operations.
    pub fn drain(&self) -> BoxFuture<'static, Result<()>> {
        let opened = self.opened();
        async move {
            let drained = join_all(
                opened
                    .await
                    .into_iter()
                    .flatten()
                    .map(|network| network.grants.drain()),
            )
            .await;
            drained.into_iter().collect::<Result<Vec<()>>>().map(drop)
        }
        .boxed()
    }

    /// Stops every folder's server and waits for its connections.
    pub fn close(&self) -> BoxFuture<'static, ()> {
        let opened = self.opened();
        async move {
            let closing = opened
                .await
                .into_iter()
                .flatten()
                .map(|network| network.server.close());
            let _ = join_all(closing).await;
        }
        .boxed()
    }
}
