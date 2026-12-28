//! Sync status query (`sync.status`), manual trigger (`sync.now`) and
//! coordinator controller hook on [`crate::Workspace`].
//!
//! Dispatched directly by [`crate::Workspace::call`] without altering the
//! static Agent tool capability registry (`crate::registry`).

use dr_store::UpdateOutcome;
use serde::{Deserialize, Serialize};

use crate::error::Result;

/// Snapshot returned by `Workspace::sync_status` and `sync.status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncStatusSnapshot {
    pub mode: String,
    pub hosted_enabled: bool,
    pub paused: bool,
    pub offline: bool,
    pub reauth_required: bool,
    pub quota_exceeded: bool,
    pub busy: bool,
    pub cursor: u64,
    pub completed_cycles: u64,
    pub consecutive_failures: u32,
    pub last_sync_ok_ms: Option<u64>,
    pub last_error: Option<String>,
    pub pending_docs: usize,
    pub pending_assets: usize,
    pub pending_purges: usize,
    pub blocked_on_open_doc: bool,
}

impl Default for SyncStatusSnapshot {
    fn default() -> Self {
        Self {
            mode: "local_only".into(),
            hosted_enabled: false,
            paused: false,
            offline: false,
            reauth_required: false,
            quota_exceeded: false,
            busy: false,
            cursor: 0,
            completed_cycles: 0,
            consecutive_failures: 0,
            last_sync_ok_ms: None,
            last_error: None,
            pending_docs: 0,
            pending_assets: 0,
            pending_purges: 0,
            blocked_on_open_doc: false,
        }
    }
}

/// Summary returned by `Workspace::sync_now` and `sync.now`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncNowOutput {
    pub uploaded_docs: usize,
    pub uploaded_assets: usize,
    pub uploaded_purges: usize,
    pub downloaded_docs: usize,
    pub downloaded_assets: usize,
    pub applied_purges: usize,
    pub cursor: u64,
}

/// Runtime sync controller attached to a [`crate::Workspace`] by the app or
/// sync harness.
pub trait SyncController: Send + Sync {
    fn status(&self) -> SyncStatusSnapshot;
    fn sync_now(&self) -> Result<SyncNowOutput>;
    /// Runs a cycle now, unless the author paused sync. `None` unless
    /// everything went up and everything the account has came down.
    fn settle(&self) -> Option<Settled> {
        None
    }
}

/// This device and its account are in step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settled {
    /// The service's clock (Unix milliseconds), if it told.
    pub service_ms: Option<u64>,
}

/// Scope of the sync engine's rows in `local_state` (dr-sync's `memory`).
pub const SYNC_STATE_SCOPE: &str = "sync-log";
/// The account's stream the library syncs with.
pub const STREAM_KEY: &str = "stream";

/// Whether the library has synced with an account. Not after that account
/// was deleted: then it is this device's alone.
pub fn belongs_to_account(lib: &dr_store::Library) -> dr_store::Result<bool> {
    Ok(lib.local_get(SYNC_STATE_SCOPE, STREAM_KEY)?.is_some())
}

/// Rows, one a document, of the bodies the account has words for while there
/// are none here (dr-sync writes them, [`awaited`] reads them).
pub const AWAITED_KEY: &str = "awaited/";

/// Why a body has no words to show here though the account has some.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Awaited {
    /// They are on their way.
    Coming,
    /// They could not be fetched or used; it is tried again.
    Failed,
}

impl Awaited {
    pub fn as_str(self) -> &'static str {
        match self {
            Awaited::Coming => "coming",
            Awaited::Failed => "failed",
        }
    }
}

/// Whether the account has words for the body `doc_id` that are not here: it
/// is no blank page.
pub fn awaited(lib: &dr_store::Library, doc_id: &str) -> dr_store::Result<Option<Awaited>> {
    let row = lib.local_get(SYNC_STATE_SCOPE, &format!("{AWAITED_KEY}{doc_id}"))?;
    if row.is_none() || !is_blank_body(lib, doc_id)? {
        return Ok(None);
    }
    Ok(Some(if row.as_deref() == Some(Awaited::Failed.as_str()) {
        Awaited::Failed
    } else {
        Awaited::Coming
    }))
}

/// The bodies of `book_id` whose words are on their way
/// ([`Awaited::Coming`]): nothing is known of how many they are.
pub fn coming_bodies(
    lib: &dr_store::Library,
    book_id: &str,
) -> dr_store::Result<std::collections::BTreeSet<String>> {
    let mut coming = std::collections::BTreeSet::new();
    for row in lib.local_entries(SYNC_STATE_SCOPE, Some(book_id))? {
        if let Some(doc_id) = row.key.strip_prefix(AWAITED_KEY)
            && row.value == Awaited::Coming.as_str()
            && is_blank_body(lib, doc_id)?
        {
            coming.insert(doc_id.to_owned());
        }
    }
    Ok(coming)
}

/// Whether nobody has written in the body `doc_id`, as far as this device
/// knows: it is not here, or only as every device begins it.
pub fn is_blank_body(lib: &dr_store::Library, doc_id: &str) -> dr_store::Result<bool> {
    if !matches!(dr_model::DocId::parse(doc_id), Ok(dr_model::DocId::Body(_))) {
        return Ok(false);
    }
    let genesis = dr_doc::peer::genesis_peer(doc_id, dr_doc::schema::GENESIS_VERSION);
    Ok(lib
        .head(doc_id)?
        .is_none_or(|head| head.vv.iter().all(|(peer, _)| *peer == genesis)))
}

/// Whether the body `doc_id` has words here that the account never got:
/// nobody who deletes it elsewhere can have seen them. What linking and
/// other marks changed is no word.
pub fn unsent_words(lib: &dr_store::Library, doc_id: &str) -> dr_store::Result<bool> {
    let Ok(id @ dr_model::DocId::Body(_)) = dr_model::DocId::parse(doc_id) else {
        return Ok(false);
    };
    let sent = lib.remote_vv(doc_id)?;
    if lib
        .head(doc_id)?
        .is_none_or(|head| dr_store::vv::covers(&sent, &head.vv))
        || is_blank_body(lib, doc_id)?
    {
        return Ok(false);
    }
    let now = lib.load_copy(doc_id)?;
    let have = now.oplog_vv();
    let sent: loro::VersionVector = sent
        .iter()
        .filter_map(|(peer, end)| Some((*peer, *have.get(peer)?.min(end))))
        .collect();
    let before = now.fork_at(&now.vv_to_frontiers(&sent))?;
    let text = |doc: &loro::LoroDoc| {
        dr_doc::prose::ProseReader::from_loro(id.clone(), doc)
            .map(|prose| prose.view().plain_text())
            .ok()
    };
    Ok(text(&now) != text(&before))
}

/// Whether `info` is a body or template a project registered and no editor
/// opened yet: nothing is stored for it, and whoever opens it first, here or
/// on another device, starts from the same genesis.
pub fn is_unopened_prose(
    lib: &dr_store::Library,
    info: &dr_store::DocInfo,
) -> dr_store::Result<bool> {
    Ok(lazy_prose(info).is_some()
        && lib.head(&info.doc_id)?.is_none()
        && lib.doc_info(&info.doc_id)?.as_ref() == Some(info))
}

/// The content format this version writes the document in, and the highest it
/// reads (`meta.v`); `None` for a kind of document it does not know.
pub fn content_format(doc_id: &str) -> Option<u32> {
    use dr_doc::schema as s;
    use dr_model::DocId;
    let version = match DocId::parse(doc_id).ok()? {
        DocId::Book(_) => s::BOOK_SCHEMA_VERSION,
        DocId::Stats(_) | DocId::Checkpoints(_) | DocId::Layout(_) => s::SIDE_SCHEMA_VERSION,
        DocId::ProjectTemplate(_) => s::PROJECT_TEMPLATE_SCHEMA_VERSION,
        DocId::Module(_) => s::CUSTOM_MODULE_SCHEMA_VERSION,
        DocId::Skill(_) => s::SKILL_SCHEMA_VERSION,
        DocId::Body(_)
        | DocId::Template(_)
        | DocId::Conversation(_)
        | DocId::Node(_)
        | DocId::Element(_)
        | DocId::Storyline(_)
        | DocId::Category(_)
        | DocId::Material(_) => s::SCHEMA_VERSION,
    };
    u32::try_from(version).ok()
}

fn lazy_prose(info: &dr_store::DocInfo) -> Option<dr_model::DocId> {
    use dr_model::DocId;
    let id = DocId::parse(&info.doc_id).ok()?;
    dr_model::id::BookId::parse(info.book_id.as_deref()?).ok()?;
    (matches!(id, DocId::Body(_) | DocId::Template(_)) && id.kind().prefix() == info.kind)
        .then_some(id)
}

/// Apply downloaded updates of one document on the local side of the network
/// boundary, all of them at once: one transaction, one change event, one
/// derivation of its index, one repair. They may come in any order and
/// overlap; the answer says of each whether it is applied, waits for
/// operations this device lacks, or cannot be used and why. `None` stands
/// for the version when the document is still not here (nothing could be
/// applied: it is not created for that).
///
/// An empty update carries no operations: the service has the document
/// registered, and now this device does.
///
/// `Err` is about the document or this library: [`Purged`] when it was
/// deleted for good here, [`OtherDocument`] when it is another kind of
/// document or another book's here (every update given is at odds with it
/// then), anything else may be tried again.
///
/// [`Purged`]: dr_store::StoreError::Purged
/// [`OtherDocument`]: dr_store::StoreError::OtherDocument
pub fn apply_remote_updates(
    workspace: Option<&crate::Workspace>,
    lib: &dr_store::Library,
    doc: &dr_store::DocInfo,
    updates: Vec<Vec<u8>>,
) -> dr_store::Result<AppliedUpdates> {
    let doc_id = doc.doc_id.as_str();
    let apply = || {
        let empty: Vec<bool> = updates.iter().map(Vec::is_empty).collect();
        let updates: Vec<Vec<u8>> = updates.into_iter().filter(|u| !u.is_empty()).collect();
        if empty.contains(&true) {
            lib.register(doc_id, &doc.kind, doc.book_id.as_deref())?;
            lib.mark_uploaded(doc_id, &loro::VersionVector::default())?;
        }
        if updates.is_empty() {
            return Ok(AppliedUpdates {
                outcomes: empty.iter().map(|_| UpdateOutcome::Applied).collect(),
                vv: lib.head(doc_id)?.map(|head| head.vv),
            });
        }
        // A body the project registered and nobody opened yet starts from
        // its genesis, as it would in an editor.
        let _lazy = match lib.doc_info(doc_id)? {
            Some(info) if lib.head(doc_id)?.is_none() => lazy_prose(&info)
                .map(|id| {
                    lib.open_doc(
                        doc_id,
                        dr_store::OpenDoc::CreateIfMissing {
                            kind: &info.kind,
                            book_id: info.book_id.as_deref(),
                            genesis: &|doc| {
                                doc.import(&dr_doc::prose::genesis(&id))
                                    .expect("deterministic prose genesis");
                            },
                        },
                    )
                })
                .transpose()?,
            _ => None,
        };
        let (batch, handle) = lib.receive(doc, updates, dr_store::Origin::Sync)?;
        let changed = batch.committed.seq.is_some();
        if let Some(handle) = &handle
            && changed
            && let Err(e) = handle.reindex_now()
        {
            // The catch-up at the next open derives it.
            log::warn!("indexing {doc_id} after sync failed: {e}");
        }
        drop(_lazy);
        if let Some(handle) = handle {
            handle.close();
        }
        if changed && let Some(ws) = workspace {
            ws.repair_after_sync(doc_id);
        }
        let mut outcomes = batch.outcomes.into_iter();
        Ok(AppliedUpdates {
            outcomes: empty
                .iter()
                .map(|empty| match empty {
                    true => UpdateOutcome::Applied,
                    false => outcomes.next().expect("one outcome per update"),
                })
                .collect(),
            vv: (!batch.vv.is_empty()).then_some(batch.vv),
        })
    };
    match workspace {
        Some(ws) => ws.with_remote_write(doc_id, doc.book_id.as_deref(), apply),
        None => apply(),
    }
}

/// Apply another device's deletion of a whole book: whatever this workspace
/// only keeps cached of it is let go first. `Err` is
/// [`AlreadyOpen`](dr_store::StoreError::AlreadyOpen), with nothing
/// deleted, while the book is on screen or one of its documents is in use;
/// the window it is on is told that it goes ([`Removed`](crate::Removed)),
/// and lets go of it.
pub fn apply_remote_book_purge(
    workspace: Option<&crate::Workspace>,
    lib: &dr_store::Library,
    book: &dr_store::purge::PurgedBook,
) -> dr_store::Result<dr_store::purge::BookPurge> {
    let book_id = book.book_id.as_str();
    let book_doc = format!("{}:{book_id}", dr_model::DocKind::Book.prefix());
    let apply = || {
        if let Some(ws) = workspace {
            // The book's own document last: its slot is what says the book
            // is in use.
            let docs = lib.docs(Some(book_id), None)?;
            for doc in docs.iter().filter(|d| d.doc_id != book_doc) {
                ws.release_idle_doc_for_remote_purge(&doc.doc_id);
            }
            ws.release_idle_doc_for_remote_purge(&book_doc);
        }
        let purged = lib.apply_remote_book_purge(book)?;
        if let Some(ws) = workspace {
            ws.cleanup_purged_book(book_id);
        }
        Ok(purged)
    };
    let Some(ws) = workspace else {
        return apply();
    };
    let purged = ws.with_remote_write(&book_doc, Some(book_id), apply);
    if matches!(purged, Err(dr_store::StoreError::AlreadyOpen(_)))
        && let Some(open) = ws.active_book().filter(|open| open.as_str() == book_id)
    {
        ws.publish_purged(open);
    }
    purged
}

/// What became of the updates given to [`apply_remote_updates`].
#[derive(Debug)]
pub struct AppliedUpdates {
    /// One per update, in the order they were given.
    pub outcomes: Vec<UpdateOutcome>,
    /// The document's version here now.
    pub vv: Option<loro::VersionVector>,
}

/// [`apply_remote_updates`] for a single one: whether it waits for others.
/// An update that cannot be used is an error.
pub fn apply_remote_update(
    workspace: Option<&crate::Workspace>,
    lib: &dr_store::Library,
    doc_id: &str,
    kind: &str,
    book_id: Option<&str>,
    bytes: Vec<u8>,
) -> dr_store::Result<bool> {
    let doc = dr_store::DocInfo {
        doc_id: doc_id.into(),
        kind: kind.into(),
        book_id: book_id.map(Into::into),
    };
    let applied = apply_remote_updates(workspace, lib, &doc, vec![bytes])?;
    match applied.outcomes.into_iter().next() {
        Some(UpdateOutcome::Waiting) => Ok(true),
        Some(UpdateOutcome::Refused { error, .. }) => Err(error),
        _ => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::{Actor, Workspace, WorkspaceOptions, library_options};

    #[test]
    fn check_book_revision_freshness_detects_superseded_and_behind_live_frontiers() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = dr_store::Library::open(dir.path(), library_options("test")).expect("store");
        let ws = Workspace::open(store, WorkspaceOptions::default()).expect("workspace");
        let created = ws
            .call(
                &Actor::User,
                "project.create",
                json!({ "name": "RevCheck" }),
            )
            .expect("create book");
        let book_id = created["output"]["id"].as_str().expect("book id");

        let rev1 = ws
            .read_book_v3(book_id, |_, version| Ok(version))
            .expect("rev1");
        ws.call(
            &Actor::User,
            "book.update",
            json!({ "book": book_id, "name": "RevCheck 2" }),
        )
        .expect("rename 1");
        let rev2 = ws
            .read_book_v3(book_id, |_, version| Ok(version))
            .expect("rev2");
        assert_ne!(rev1, rev2);

        // `rev1` is strictly older than `rev2`, while `rev2` matches live (`behind_live == false`).
        assert_eq!(
            ws.check_book_revision_freshness(book_id, &rev1, Some(&rev2))
                .expect("freshness rev1 vs rev2"),
            (true, false)
        );
        // `rev2` vs `rev2` is not strictly older and matches live.
        assert_eq!(
            ws.check_book_revision_freshness(book_id, &rev2, Some(&rev2))
                .expect("freshness rev2 vs rev2"),
            (false, false)
        );

        ws.call(
            &Actor::User,
            "book.update",
            json!({ "book": book_id, "name": "RevCheck 3" }),
        )
        .expect("rename 2");
        // Now `rev2` is behind live (`rev3`), while `rev1` is strictly older than `rev2` AND `rev2` is behind live.
        assert_eq!(
            ws.check_book_revision_freshness(book_id, &rev1, Some(&rev2))
                .expect("freshness rev1 vs rev2 behind rev3"),
            (true, true)
        );
        assert_eq!(
            ws.check_book_revision_freshness(book_id, &rev2, Some(&rev1))
                .expect("freshness rev2 vs rev1 behind rev3"),
            (false, true)
        );
    }
}
