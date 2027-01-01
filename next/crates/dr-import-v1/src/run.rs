//! One import, start to finish (`m10-import.md` "流程"):
//!
//! 1. stage the 0.1 database (the original is only read) and bring it up to
//!    the last 0.1 schema;
//! 2. classify every body's freshness and decide the gate; stop unless it is
//!    clear or the author accepted;
//! 3. per book: plan every body, give projected TODOs their ids, write each
//!    prose document (snapshot history first, then the current body) in
//!    memory with dr-doc (deterministic import peers and the 0.1
//!    timestamps) and store it in dr-store (origin `import`); then the book
//!    document, composed with all historical metadata versions and checkpointed
//!    before storing its successive versions with their historical labels; then
//!    the assets;
//! 4. write the receipt into the library and the archive beside it;
//! 5. build search, outlines and word counts (dr-index).
//!
//! [`import_with`] reports [`Progress`] all the way.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::time::Instant;

use dr_doc::Anchor;
use dr_doc::import_v1::BookDoc;
use dr_doc::loro_types::{Frontiers, VersionVector};
use dr_doc::peer::import_peer;
use dr_doc::prose::ProseDoc;
use dr_model::id::{BlockId, BookId, CommentId};
use dr_model::import_v1::{CategoryId, StorylineId, TemplateOwner};
use dr_model::kind::ProjectionKind;
use dr_model::{DocId, Origin, ProseProfile};
use dr_store::history::{LabelRetention, NewLabel};
use dr_store::{Device, DocHandle, Library, LibraryOptions, OpenDoc};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::anchors::{self, Resolution};
use crate::book;
use crate::error::{ImportError, Result};
use crate::gate::{Accept, BodyRef, Gate};
use crate::handoff::BookSettings;
use crate::legacy::{BookRows, HistoryRow, Legacy, ProseKind, ProseOwner};
use crate::locate;
use crate::meta::{self, Fields, Meta, Owner};
use crate::progress::{Callback, Reporter, Step};
use crate::prose::{self, BlockSpan, Context, DocBlocks, Notes, Para, Plan, pm, read, write};
use crate::receipt::{self, AnchorRecord, BookRecord, DocRecord, Receipt};
use crate::staging::{self, Staged};
use crate::time::parse_iso_ms;

/// The importer's name in receipts, with the version of the app it is in.
fn importer(options: &Options) -> String {
    format!("dr-import-v1 {}", options.app_version)
}

/// Local recovery checkpoint. Allocated v3 identities and the complete catalog
/// operation log are fixed before the first catalog write. Resume imports the
/// same operations, including historical frontiers; it never replays history
/// over the current tree or allocates another set of roots.
#[derive(Serialize, Deserialize)]
struct CatalogReplay {
    source: String,
    mapping: String,
    snapshot: Vec<u8>,
    frontiers: Vec<Vec<u8>>,
}

/// How to import.
#[derive(Clone, Debug)]
pub struct Options {
    /// Snapshot the caller validated before choosing this destination.
    pub expected_source_sha256: Option<String>,
    /// The canonical v3 import has explicit author policy and a
    /// separate integrity preflight; no novel defaults are inferred here.
    pub v3: crate::v3::MappingChoices,
    /// What the author accepted when the gate stopped ("仍然导入").
    pub accept: Accept,
    /// The 0.2 app version (dr-store's safety snapshots and library meta).
    pub app_version: String,
    /// The 0.1 library's data root: assets, installation identity. Without
    /// it no asset bytes are copied.
    pub old_root: Option<PathBuf>,
    /// This device's directory for dr-store's [`Device`]. When it has no
    /// installation identity yet, the 0.1 one is adopted
    /// ([`Device::adopt`]), so writing days continue under the same device
    /// key.
    pub device_dir: Option<PathBuf>,
    /// Keep the staging copy after a successful import.
    pub keep_staging: bool,
    /// Also check every history version by loading it at its frontiers:
    /// the body on its prose document, the metadata on the book document.
    pub verify_history: bool,
    /// Build search, outlines and word counts right after the import
    /// (dr-index). On by default; without it dr-store builds them the next
    /// time the library opens with a deriver.
    pub index: bool,
    /// Whether the history points brought from 0.1 (and the `import` point)
    /// are exempt from the 30-day retention. Kept by default: the author
    /// may import months after the last 0.1 edit, and thinning would drop
    /// them the moment they arrive.
    pub history_retention: LabelRetention,
    /// Stops the import ([`Cancel`]); clone it before starting and keep it.
    pub cancel: Cancel,
    /// Books this device has already ([`receipt::books_here`]): not written,
    /// and `already-imported` in the receipt.
    pub already: BTreeSet<String>,
}

/// Stops an import that is running (`m10-import.md` 「取消」). Clones share
/// the request.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicU8>, Arc<AtomicBool>);

impl Cancel {
    const AFTER_BOOK: u8 = 1;
    const NOW: u8 = 2;

    /// Stop once the book being written is finished, so no book is left
    /// half-written: the books not started yet are left out ("cancelled" in
    /// the receipt) and the import finishes as usual (receipt, indexes).
    /// Before anything is written (copying, checking), nothing is.
    pub fn after_book(&self) {
        self.0.fetch_max(Self::AFTER_BOOK, Ordering::SeqCst);
    }

    /// Stop at the next body, step or asset (the app quitting): the book
    /// being written stays half-written, marked as still importing, and the
    /// next import of the same library carries it on. No indexes are built.
    pub fn now(&self) {
        self.0.fetch_max(Self::NOW, Ordering::SeqCst);
    }

    /// The app quits: it is not the author who stops the import, and they are
    /// told at the next start that it did not finish.
    pub fn leave(&self) {
        self.1.store(true, Ordering::SeqCst);
        self.after_book();
    }

    /// Whether it stops for the app to quit ([`Self::leave`]).
    pub fn leaving(&self) -> bool {
        self.1.load(Ordering::SeqCst)
    }

    /// Whether a stop was asked for.
    pub fn requested(&self) -> bool {
        self.0.load(Ordering::SeqCst) >= Self::AFTER_BOOK
    }

    fn now_requested(&self) -> bool {
        self.0.load(Ordering::SeqCst) >= Self::NOW
    }
}

impl Options {
    pub fn new(app_version: impl Into<String>) -> Self {
        Self {
            expected_source_sha256: None,
            v3: crate::v3::MappingChoices::default(),
            accept: Accept::NOTHING,
            app_version: app_version.into(),
            old_root: None,
            device_dir: None,
            keep_staging: false,
            verify_history: false,
            index: true,
            history_retention: LabelRetention::Kept,
            cancel: Cancel::default(),
            already: BTreeSet::new(),
        }
    }
}

/// What an import (or an analysis) came to.
#[derive(Debug)]
pub enum Outcome {
    /// The gate stopped it; nothing was written to the new library.
    Blocked(Gate),
    /// Stopped ([`Cancel`]) before anything was written.
    Cancelled,
    /// Written, all of it or (stopped with [`Cancel`]) the books it got to:
    /// `Receipt::cancelled` says which.
    Imported(Box<Receipt>),
}

/// Timing of one import, for the measurements.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Timing {
    /// Copying, recovering and migrating the 0.1 database, and the gate.
    pub stage_ms: f64,
    pub prose_ms: f64,
    pub book_ms: f64,
    pub store_ms: f64,
    /// Writing the history points (dr-store `label_many`).
    pub labels_ms: f64,
    pub assets_ms: f64,
    pub receipt_ms: f64,
    /// Building search, outlines and word counts.
    pub index_ms: f64,
    pub indexed_docs: usize,
    pub total_ms: f64,
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1e3
}

/// Stage and analyse a 0.1 library without writing anything new.
pub fn analyse(
    source: &Path,
    staging_dir: &Path,
) -> Result<(Staged, Legacy, Vec<ProseOwner>, Gate)> {
    analyse_reporting(source, staging_dir, &mut Reporter::new(&mut |_| {}))
}

fn analyse_reporting(
    source: &Path,
    staging_dir: &Path,
    reporter: &mut Reporter<'_>,
) -> Result<(Staged, Legacy, Vec<ProseOwner>, Gate)> {
    let staged = staging::stage_with(source, staging_dir, "source", &mut |done, total| {
        reporter.copying(done, total)
    })?;
    reporter.checking();
    let legacy = Legacy::with_defaults(&staged)?;
    let (owners, _) = legacy.prose_owners()?;
    let sync = legacy.sync_blockers()?;
    let mut gate = Gate::decide(
        legacy.stamp.is_some(),
        legacy.stamp.as_ref().and_then(|s| s.app_version.clone()),
        &owners,
        sync,
    );
    fill_titles(&legacy, gate.doubtful.iter_mut().chain(&mut gate.trashed))?;
    Ok((staged, legacy, owners, gate))
}

/// The bodies whose text `pending` says cannot be read: which they are and in
/// which book.
pub fn unreadable(
    legacy: &Legacy,
    owners: &[ProseOwner],
    pending: &[crate::v3::Pending],
) -> Result<Vec<BodyRef>> {
    let mut bodies: Vec<BodyRef> = owners
        .iter()
        .filter(|o| {
            let doc = o.old_doc_id();
            pending
                .iter()
                .any(|p| p.code == crate::v3::UNREADABLE && p.source == doc)
        })
        .map(BodyRef::of)
        .collect();
    fill_titles(legacy, bodies.iter_mut())?;
    Ok(bodies)
}

fn fill_titles<'a>(legacy: &Legacy, bodies: impl Iterator<Item = &'a mut BodyRef>) -> Result<()> {
    for d in bodies {
        d.book_name = legacy
            .conn
            .query_row("SELECT name FROM project WHERE id = ?1", [&d.book], |r| {
                r.get(0)
            })
            .ok();
        let Some((kind, id)) = ProseKind::from_doc_id(&d.doc) else {
            continue;
        };
        let sql = match kind {
            ProseKind::NodeContent => "SELECT title, kind FROM book_node WHERE id = ?1",
            ProseKind::Element => "SELECT name, NULL FROM element WHERE id = ?1",
            ProseKind::Storyline => "SELECT name, NULL FROM storylines WHERE id = ?1",
            ProseKind::Category => "SELECT name, NULL FROM element_category WHERE id = ?1",
            ProseKind::LibraryItem => "SELECT title, NULL FROM library_item WHERE id = ?1",
        };
        if let Ok((title, node_kind)) = legacy.conn.query_row(sql, [id], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
            ))
        }) {
            d.title = title;
            d.drift = node_kind.is_some_and(|k| {
                dr_model::import_v1::NodeKind::parse(&k) == dr_model::import_v1::NodeKind::Drift
            });
        }
    }
    Ok(())
}

fn secs(ms: i64) -> i64 {
    ms.div_euclid(1000)
}

/// Adopt the 0.1 installation identity into `device_dir` when it has none.
fn adopt_identity(old_root: Option<&Path>, device_dir: &Path) -> bool {
    let Some(id) = old_root.and_then(locate::installation_id) else {
        return false;
    };
    match Device::adopt(device_dir, &id) {
        Ok(adopted) => adopted,
        Err(e) => {
            log::warn!("not adopting the 0.1 installation identity: {e}");
            false
        }
    }
}

/// The device of an open library takes over the 0.1 installation id (it
/// has one already: the app made it, or found the 0.1 file).
fn take_over_identity(old_root: Option<&Path>, lib: &Library) -> bool {
    let Some(id) = old_root.and_then(locate::installation_id) else {
        return false;
    };
    match lib.adopt_installation_id(&id) {
        Ok(adopted) => adopted,
        Err(e) => {
            log::warn!("not taking over the 0.1 installation identity: {e}");
            false
        }
    }
}

struct Body<'a> {
    owner: &'a ProseOwner,
    doc_id: DocId,
    profile: ProseProfile,
    lines: pm::Prose,
    blocks: DocBlocks,
    history: Vec<&'a HistoryRow>,
}

/// One 0.1 history row, replayed: the prose version it became, and the
/// metadata to replay into the book document.
struct Point {
    doc_id: String,
    row_id: String,
    ts_ms: i64,
    frontiers: Frontiers,
    owner: Option<Owner>,
    meta: Option<Meta>,
    /// The version's paragraphs, kept to check its entry checkpoint
    /// against (`Options::verify_history` only).
    paras: Option<Vec<Para>>,
}

fn old_doc_of_target(kind: &str, id: &str) -> Option<String> {
    let prefix = match kind {
        "node" => "node-content",
        "element" => "element",
        "storyline" => "storyline",
        "category" => "category",
        "library_item" | "material" => "library-item",
        _ => return None,
    };
    Some(format!("{prefix}:{id}"))
}

fn open_new(lib: &Library, doc_id: &DocId, book: &str, genesis: Vec<u8>) -> Result<DocHandle> {
    let g = genesis;
    Ok(lib.open_doc(
        &doc_id.to_string(),
        OpenDoc::CreateIfMissing {
            kind: doc_id.kind().prefix(),
            book_id: Some(book),
            genesis: &move |d: &loro::LoroDoc| {
                d.import(&g)
                    .expect("dr-doc's genesis imports into an empty document");
            },
        },
    )?)
}

fn import_into(h: &DocHandle, id: &str, bytes: Vec<u8>) -> Result<()> {
    let imported = h.import(bytes, dr_store::Origin::Import)?;
    if imported.status.pending.is_some() {
        return Err(ImportError::Invalid(format!(
            "{id}: imported updates wait for missing ones"
        )));
    }
    Ok(())
}

fn store_doc(
    lib: &Library,
    doc_id: &DocId,
    book: &str,
    genesis: Vec<u8>,
    bytes: Vec<u8>,
) -> Result<()> {
    let h = open_new(lib, doc_id, book, genesis)?;
    import_into(&h, &doc_id.to_string(), bytes)?;
    h.close();
    Ok(())
}

/// The book's 0.1 body templates (a category's `element_template`, a
/// storyline's `chapter_template`: editor JSON), each written into its
/// template document (dr-doc's `template:category:<id>` /
/// `template:storyline:<id>`) the way a body is: headings, marks, entity
/// links, tables. F3 copies a registered template document into new
/// elements and chapters; the field stays on the book document as it was,
/// read only. An empty field (`{}`, or nothing but empty paragraphs) is no
/// template. The import peer is deterministic, so a book carried on after
/// an interruption stores the same updates again without change. Returns
/// how many were written.
fn material_asset_map(rows: &BookRows) -> HashMap<&str, dr_model::id::AssetId> {
    use dr_model::id::AssetId;
    use dr_model::import_v1::MaterialKind;
    use dr_model::kind::AssetKind;
    let mut asset_kinds = HashMap::new();
    for a in &rows.assets {
        if AssetId::parse(&a.id).is_ok() {
            asset_kinds.insert(a.id.as_str(), AssetKind::parse(&a.kind));
        }
    }
    let mut out = HashMap::new();
    for m in &rows.materials {
        if m.id.is_empty() {
            continue;
        }
        let want = match MaterialKind::parse(&m.kind) {
            MaterialKind::Image => AssetKind::Image,
            MaterialKind::Pdf => AssetKind::Pdf,
            _ => continue,
        };
        if let Some(aid) = m.asset.as_deref().and_then(|a| AssetId::parse(a).ok())
            && asset_kinds.get(aid.as_str()) == Some(&want)
        {
            out.insert(m.id.as_str(), aid);
        }
    }
    for (merged_id, kept_id) in &rows.asset_aliases {
        if !out.contains_key(merged_id.as_str())
            && let Ok(aid) = AssetId::parse(kept_id)
        {
            out.insert(merged_id.as_str(), aid);
        }
    }
    out
}

/// What the import report lists of the 0.1 materials (`kernel-v5.md` §13, §15 #19):
/// counts of descriptions and provenances converted into resolved comments, and
/// what did not come over (empty folders, folders whose materials all failed to
/// come over, image or PDF materials without their file, unknown kinds, a
/// second material on the same file).
pub(crate) fn material_report(
    rows: &BookRows,
    material_assets: &HashMap<&str, dr_model::id::AssetId>,
) -> (usize, usize, Vec<receipt::MaterialDropped>) {
    use receipt::MaterialDropped;
    let mut descriptions_to_comments = 0usize;
    let mut provenances_to_comments = 0usize;
    let mut dropped = Vec::new();
    let element_names: HashMap<&str, &str> = rows
        .elements
        .iter()
        .map(|e| (e.id.as_str(), e.name.as_str()))
        .collect();
    // Folders that hold something that came over (directly or below), vs
    // folders that held materials none of which came over.
    let parents: HashMap<&str, Option<&str>> = rows
        .folders
        .iter()
        .map(|f| (f.id.as_str(), f.parent.as_deref()))
        .collect();
    let mut has_any_material: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut used: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut kept_title: HashMap<String, &str> = HashMap::new();
    for m in rows.materials.iter().filter(|m| !m.id.is_empty()) {
        {
            let mut cur = m.folder.as_deref();
            let mut guard = 0;
            while let Some(f) = cur
                && guard <= parents.len()
            {
                if !has_any_material.insert(f) {
                    break;
                }
                cur = parents.get(f).copied().flatten();
                guard += 1;
            }
        }
        let description = m
            .notes_json
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .map(|n| crate::book::plain_text(n).0)
            .unwrap_or_default();
        let non_empty_desc = (!description.trim().is_empty()).then_some(description);
        let has_valid_id = dr_model::import_v1::MaterialId::parse(&m.id).is_ok();
        let has_provenance = m
            .provenance_json
            .as_deref()
            .and_then(|p| {
                // Whether it is one is the same in every language.
                let words = crate::v3::words(&Default::default());
                crate::book::format_material_provenance(&words, p, &|eid| {
                    element_names.get(eid).copied()
                })
            })
            .is_some();
        let came_over = match m.kind.as_str() {
            "text" => {
                if has_valid_id {
                    if non_empty_desc.is_some() {
                        descriptions_to_comments += 1;
                    }
                    if has_provenance {
                        provenances_to_comments += 1;
                    }
                }
                true
            }
            "image" | "pdf" => {
                if let Some(asset) = material_assets.get(m.id.as_str()) {
                    if has_valid_id {
                        if non_empty_desc.is_some() {
                            descriptions_to_comments += 1;
                        }
                        if has_provenance {
                            provenances_to_comments += 1;
                        }
                    }
                    match kept_title.get(asset.as_str()) {
                        Some(first) => dropped.push(MaterialDropped::SameFile {
                            material_id: m.id.clone(),
                            material_title: m.title.clone(),
                            kept_title: (*first).to_owned(),
                            asset_id: asset.to_string(),
                        }),
                        None => {
                            kept_title.insert(asset.to_string(), m.title.as_str());
                        }
                    }
                    true
                } else {
                    let relations = rows
                        .relations
                        .iter()
                        .filter(|r| {
                            let at = |kind: &str, id: &str| {
                                matches!(kind, "library_item" | "material") && id == m.id
                            };
                            at(&r.from_kind, &r.from_id) || at(&r.to_kind, &r.to_id)
                        })
                        .map(|r| r.id.clone())
                        .collect();
                    let comments = rows
                        .comments
                        .iter()
                        .filter(|c| {
                            matches!(c.target_kind.as_deref(), Some("library_item" | "material"))
                                && c.target_id.as_deref() == Some(m.id.as_str())
                        })
                        .map(|c| c.id.clone())
                        .collect();
                    dropped.push(MaterialDropped::WithoutFile {
                        material_id: m.id.clone(),
                        material_title: m.title.clone(),
                        description: non_empty_desc,
                        relations,
                        comments,
                    });
                    false
                }
            }
            other => {
                dropped.push(MaterialDropped::UnknownKind {
                    material_id: m.id.clone(),
                    material_title: m.title.clone(),
                    material_kind: other.to_owned(),
                });
                false
            }
        };
        if !came_over {
            continue;
        }
        let mut cur = m.folder.as_deref();
        let mut guard = 0;
        while let Some(f) = cur
            && guard <= parents.len()
        {
            if !used.insert(f) {
                break;
            }
            cur = parents.get(f).copied().flatten();
            guard += 1;
        }
    }
    for f in &rows.folders {
        if !used.contains(f.id.as_str()) {
            if has_any_material.contains(f.id.as_str()) {
                dropped.push(MaterialDropped::UnimportedFolder {
                    folder_id: f.id.clone(),
                    name: f.name.clone(),
                });
            } else {
                dropped.push(MaterialDropped::EmptyFolder {
                    folder_id: f.id.clone(),
                    name: f.name.clone(),
                });
            }
        }
    }
    (descriptions_to_comments, provenances_to_comments, dropped)
}

#[allow(clippy::too_many_arguments)]
fn write_templates(
    lib: &Library,
    book: &BookId,
    rows: &BookRows,
    span: &dyn Fn(&str) -> Option<BlockSpan>,
    asset: &dyn Fn(&str) -> Option<dr_model::id::AssetId>,
    non_text_material: &dyn Fn(&str) -> Option<String>,
    ts: i64,
    notes: &mut Notes,
    unlinked_out: &mut Vec<receipt::UnlinkedAssetLink>,
    options: &Options,
) -> Result<usize> {
    let owners = rows
        .categories
        .iter()
        .filter_map(|c| {
            let id = CategoryId::parse(&c.id).ok()?;
            Some((TemplateOwner::Category(id), c.template_json.as_deref()?))
        })
        .chain(rows.storylines.iter().filter_map(|s| {
            let id = StorylineId::parse(&s.id).ok()?;
            Some((TemplateOwner::Storyline(id), s.template.as_str()))
        }));
    let mut written = 0;
    for (owner, json) in owners {
        let json = json.trim();
        if json.is_empty() || json == "{}" {
            continue;
        }
        let Ok(lines) = pm::parse(json) else {
            notes.add("template-unreadable");
            continue;
        };
        let blocks = prose::doc_blocks(&lines);
        let ctx = Context {
            profile: ProseProfile::Prose,
            span,
            todo: &|_| None,
            asset,
            non_text_material,
        };
        let planned = prose::plan_v3(&lines, &blocks, &ctx);
        if planned.paras.iter().all(Para::is_empty) {
            continue;
        }
        notes.merge(&planned.notes);
        let old_id = owner.doc_id().to_string();
        let doc_id = crate::v3::doc_id(options, book, &owner.doc_id());
        let id_s = doc_id.to_string();
        for (material_id, material_title, text) in &planned.unlinked_asset_links {
            unlinked_out.push(receipt::UnlinkedAssetLink {
                doc_id: id_s.clone(),
                old_doc_id: old_id.clone(),
                material_id: material_id.clone(),
                material_title: material_title.clone(),
                text: text.clone(),
            });
        }
        let mut doc = ProseDoc::create(doc_id.clone(), import_peer(&id_s))?;
        let (r, _) = doc.edit_at(Origin::Import, Some(ts), |t| {
            write::sync_v3(t, &planned.paras)
        });
        r?;
        let (r, _) = doc.edit_at(Origin::Repair, Some(ts), |t| t.repair_block_ids());
        r?;
        let bytes = doc.export_updates_since(&VersionVector::default())?;
        store_doc(
            lib,
            &doc_id,
            book.as_str(),
            dr_doc::prose::genesis(&doc_id),
            bytes,
        )?;
        written += 1;
    }
    Ok(written)
}

/// Bodies and assets of each book, for the overall estimate.
fn book_units(legacy: &Legacy, owners: &[ProseOwner]) -> HashMap<String, u64> {
    let mut units: HashMap<String, u64> = HashMap::new();
    for o in owners {
        *units.entry(o.project_id.clone()).or_default() += 1;
    }
    if let Ok(mut stmt) = legacy
        .conn
        .prepare("SELECT project_id, count(*) FROM project_asset GROUP BY project_id")
        && let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
    {
        for (p, n) in rows.flatten() {
            *units.entry(p).or_default() += n.max(0) as u64;
        }
    }
    units
}

/// Import the 0.1 library at `source` into the 0.2 library at `target`.
pub fn import(source: &Path, target: &Path, options: &Options) -> Result<(Outcome, Timing)> {
    import_with(source, target, options, &mut |_| {})
}

/// [`import`], reporting what it is doing to `progress`. A failed import
/// leaves no copy of the 0.1 library; what it wrote stays, to be carried on.
pub fn import_with(
    source: &Path,
    target: &Path,
    options: &Options,
    progress: Callback<'_>,
) -> Result<(Outcome, Timing)> {
    let result = import_new(source, target, options, progress);
    if result.is_err() && !options.keep_staging {
        clear_staging(target);
    }
    result
}

/// Removes the copy of the 0.1 library that an import into `root` made to
/// read, and the folders that held nothing else.
pub fn clear_staging(root: &Path) {
    let receipts = receipt::directory(root);
    let _ = std::fs::remove_dir_all(receipts.join("staging"));
    let _ = std::fs::remove_dir(receipts);
    let _ = std::fs::remove_dir(root);
}

fn import_new(
    source: &Path,
    target: &Path,
    options: &Options,
    progress: Callback<'_>,
) -> Result<(Outcome, Timing)> {
    let mut reporter = Reporter::new(progress);
    let started = Instant::now();
    let mut timing = Timing::default();
    let analysed = match stage_and_gate(source, target, options, &mut reporter, &mut timing)? {
        Gated::Clear(a) => a,
        stopped => {
            if !options.keep_staging {
                // A library folder this import made, and nothing else.
                let _ = std::fs::remove_dir(target);
            }
            return Ok((stopped.outcome(), timing));
        }
    };
    let mut analysed = analysed;
    let found = crate::v3::preflight(&analysed.legacy, options)?;
    analysed.legacy.adjustments.extend(found);
    let adopted = match &options.device_dir {
        Some(dir) => adopt_identity(options.old_root.as_deref(), dir),
        None => false,
    };
    let library_options = || -> Result<LibraryOptions> {
        let mut o = LibraryOptions::new(options.app_version.clone());
        o.configure_doc = Some(std::sync::Arc::new(dr_doc::schema::configure));
        if let Some(dir) = &options.device_dir {
            o.device = Some(Device::open(dir)?);
        }
        Ok(o)
    };
    let lib = Library::open(target, library_options()?)?;
    let written = write_library(&lib, analysed, options, adopted, &mut reporter, &mut timing);
    // Failure must also release the target before the UI offers a retry or
    // activation. Preserve the original error after draining every holder.
    let closed = lib.close();
    let written = written?;
    closed?;
    let receipt = finish(target, written, options, &mut timing)?;
    if options.index && !options.cancel.now_requested() {
        let t9 = Instant::now();
        let mut o = library_options()?;
        dr_index::attach(&mut o);
        o.rebuild_indexes_on_open = false;
        let lib = reopen(target, o)?;
        let indexed = build_indexes(&lib, &mut reporter);
        let closed = lib.close();
        timing.indexed_docs = indexed?;
        closed?;
        timing.index_ms = ms(t9);
    }
    reporter.done();
    timing.total_ms = ms(started);
    Ok((Outcome::Imported(receipt), timing))
}

/// [`import_with`] into a library that is already open (the app's): the
/// same import, written through `lib`, which stays open. The receipt
/// archive and the staging copy go beside it as usual. Indexes are built
/// right away when `lib` has a deriver (the app's does: dr-index through
/// F3); without one dr-store builds them the next time the library opens
/// with a deriver. Once the gate lets it through, the device `lib` was
/// opened with takes over the 0.1 library's installation id
/// (`Library::adopt_installation_id`), so this device's writing days continue
/// under the 0.1 device key; `options.device_dir` is not used.
pub fn import_into_library(
    source: &Path,
    lib: &Library,
    options: &Options,
    progress: Callback<'_>,
) -> Result<(Outcome, Timing)> {
    if lib.options().deriver.is_some() {
        return Err(ImportError::Blocked(
            "import requires a separate target without an active index deriver".into(),
        ));
    }
    let mut reporter = Reporter::new(progress);
    let started = Instant::now();
    let mut timing = Timing::default();
    let root = lib.paths().root.clone();
    let analysed = match stage_and_gate(source, &root, options, &mut reporter, &mut timing)? {
        Gated::Clear(a) => a,
        stopped => return Ok((stopped.outcome(), timing)),
    };
    let mut analysed = analysed;
    let found = crate::v3::preflight(&analysed.legacy, options)?;
    analysed.legacy.adjustments.extend(found);
    let adopted = take_over_identity(options.old_root.as_deref(), lib);
    let written = write_library(lib, analysed, options, adopted, &mut reporter, &mut timing)?;
    let receipt = finish(&root, written, options, &mut timing)?;

    reporter.done();
    timing.total_ms = ms(started);
    Ok((Outcome::Imported(receipt), timing))
}

/// The staged and checked 0.1 library, ready to write.
struct Analysed {
    started_ms: i64,
    /// The 0.1 database imported (recorded in the receipt).
    source: PathBuf,
    staging_dir: PathBuf,
    staged: Staged,
    legacy: Legacy,
    owners: Vec<ProseOwner>,
    gate: Gate,
}

enum Gated {
    Clear(Box<Analysed>),
    Blocked(Gate),
    Cancelled,
}

impl Gated {
    fn outcome(self) -> Outcome {
        match self {
            Gated::Blocked(gate) => Outcome::Blocked(gate),
            Gated::Cancelled | Gated::Clear(_) => Outcome::Cancelled,
        }
    }
}

/// Steps 1 and 2: stage a copy beside the library at `root` and decide the
/// gate. Blocked: nothing is left behind (the staging folder goes, and the
/// receipt folder when it is empty) and the progress is done.
fn stage_and_gate(
    source: &Path,
    root: &Path,
    options: &Options,
    reporter: &mut Reporter<'_>,
    timing: &mut Timing,
) -> Result<Gated> {
    let started = Instant::now();
    let started_ms = dr_store::now_ms();
    let staging_dir = receipt::directory(root).join("staging");
    let (staged, legacy, owners, gate) = analyse_reporting(source, &staging_dir, reporter)?;
    timing.stage_ms = ms(started);
    let cancelled = options.cancel.requested();
    let changed = options
        .expected_source_sha256
        .as_ref()
        .is_some_and(|expected| *expected != staged.source.sha256);
    if cancelled || changed || !gate.allows(options.accept) {
        drop(legacy);
        if !options.keep_staging {
            let _ = std::fs::remove_dir_all(&staging_dir);
            let _ = std::fs::remove_dir(receipt::directory(root));
        }
        reporter.done();
        if changed && !cancelled {
            return Err(ImportError::Blocked(
                "source changed after validation; select the source again".into(),
            ));
        }
        return Ok(if cancelled {
            Gated::Cancelled
        } else {
            Gated::Blocked(gate)
        });
    }
    Ok(Gated::Clear(Box::new(Analysed {
        started_ms,
        source: source.to_path_buf(),
        staging_dir,
        staged,
        legacy,
        owners,
        gate,
    })))
}

/// What [`write_library`] leaves for [`finish`].
struct Written {
    receipt: Box<Receipt>,
    staged: Staged,
    staging_dir: PathBuf,
    settings: BTreeMap<String, String>,
}

/// Steps 3 and 4: every book into `lib`, then the receipt into it.
fn write_library(
    lib: &Library,
    analysed: Box<Analysed>,
    options: &Options,
    adopted: bool,
    reporter: &mut Reporter<'_>,
    timing: &mut Timing,
) -> Result<Written> {
    let Analysed {
        started_ms,
        source,
        staging_dir,
        staged,
        legacy,
        owners,
        gate,
    } = *analysed;
    let run_id = lib.local_transaction(|tx| {
        // Body updates have deterministic peer IDs. Replaying a different
        // source over a prefix can silently keep the first source's suffix,
        // even before a catalog checkpoint exists. Check the entire batch.
        let mismatch: bool = tx.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM import_book b LEFT JOIN import_run r ON r.id=b.run_id
                WHERE b.status IN ('importing', 'cancelled')
                  AND NOT EXISTS (SELECT 1 FROM import_book d
                                  WHERE d.book_id=b.book_id AND d.status='imported')
                  AND r.source_sha256 IS NOT ?1
            )",
            [&staged.source.sha256],
            |row| row.get(0),
        )?;
        if mismatch {
            return Ok(None);
        }
        Ok(Some(receipt::begin_run(
            tx,
            &receipt::RunStart {
                importer: &importer(options),
                started_ms,
                source_database: &source,
                source_root: options.old_root.as_deref(),
                source_sha256: &staged.source.sha256,
                source_bytes: staged.source.database_bytes + staged.source.wal_bytes,
                schema_level_before: staged.level_before.applied,
                gate: &gate,
                accepted: options.accept,
            },
        )?))
    })?.ok_or_else(|| ImportError::Blocked(
        "unfinished import belongs to a different source snapshot; preserve this target and import into a new target".into()
    ))?;

    let (_, orphans) = legacy.prose_owners()?;
    let history = legacy.history()?;
    let stamp = legacy.stamp.clone();
    let projects = legacy.projects()?;
    let units = book_units(&legacy, &owners);
    reporter.plan_books(
        projects.len(),
        projects
            .iter()
            .map(|p| units.get(&p.id).copied().unwrap_or(0) + 1)
            .sum(),
    );
    let retention = options.history_retention;
    let mut books = Vec::new();
    let mut docs = Vec::new();
    let mut anchors_out = Vec::new();
    let mut originals = Vec::new();

    for (book_no, project) in projects.iter().enumerate() {
        let book_no = book_no + 1;
        let here = (book_no, project.name.as_str());
        let book_units = units.get(&project.id).copied().unwrap_or(0) + 1;
        let mut rec = BookRecord {
            book_id: project.id.clone(),
            name: project.name.clone(),
            trashed: project.deleted_at.is_some(),
            ..BookRecord::default()
        };
        if options.cancel.requested() {
            rec.status = "cancelled".into();
            books.push(rec);
            reporter.book_done(book_units);
            continue;
        }
        let Ok(book_id) = BookId::parse(&project.id) else {
            rec.status = "invalid-book-id".into();
            books.push(rec);
            reporter.book_done(book_units);
            continue;
        };
        let book_doc_id = DocId::Book(book_id.clone());
        let book_doc_s = book_doc_id.to_string();
        // Imported once on this device: never again (the import peers are
        // deterministic, see m10-import.md 待协调 8). Interrupted on this
        // device: carry on; the documents stored so far take the same
        // updates again without change, and history points are not doubled.
        // In the library without a receipt (synced from another device, or
        // made here): leave it alone.
        let (finished, interrupted) =
            lib.local_read(|c| Ok(receipt::book_state(c, &project.id)?))?;
        let exists = lib.doc_info(&book_doc_s)?.is_some();
        let status = if finished || (options.already.contains(&project.id) && !exists) {
            Some("already-imported")
        } else if exists && !interrupted {
            Some("already-in-library")
        } else {
            None
        };
        if let Some(status) = status {
            rec.status = status.into();
            books.push(rec);
            reporter.book_done(book_units);
            continue;
        }
        let resuming = exists || interrupted;
        let wanted = crate::v3::mapping_key(options)?;
        let previous: Option<String> = lib.local_read(|c| {
            Ok(c.query_row(
                "SELECT value FROM local_state WHERE scope='import-v1-kernel' AND key=?1",
                [&project.id],
                |r| r.get(0),
            )
            .optional()?)
        })?;
        if interrupted && previous.as_deref().unwrap_or("2") != wanted {
            return Err(ImportError::Invalid(
                "interrupted book belongs to another import path or mapping policy".into(),
            ));
        }
        let cached: Option<CatalogReplay> = lib.local_read(|c| {
            let json: Option<String> = c
                .query_row(
                    "SELECT value FROM local_state WHERE scope='import-v3-replay' AND key=?1",
                    [&project.id],
                    |r| r.get(0),
                )
                .optional()?;
            json.map(|s| {
                serde_json::from_str(&s).map_err(|e| dr_store::StoreError::Invalid {
                    what: "catalog recovery checkpoint",
                    value: e.to_string(),
                })
            })
            .transpose()
        })?;
        if let Some(replay) = &cached {
            if replay.source != staged.source.sha256 || replay.mapping != wanted {
                return Err(ImportError::Invalid("interrupted catalog checkpoint belongs to another source or mapping policy; use a new target".into()));
            }
        } else if exists {
            return Err(ImportError::Blocked("interrupted catalog predates the recovery checkpoint; preserve this target and import into a new target".into()));
        }
        lib.local_transaction(|tx| {
            // A quit can leave prose before the catalog exists. Its
            // kernel is recorded atomically with begin_book, so retrying
            // with the other path cannot mix documents or histories.
            tx.execute("INSERT INTO local_state (scope,key,value,book_id,changed_ms) VALUES ('import-v1-kernel',?1,?2,?1,?3) ON CONFLICT(scope,key) DO UPDATE SET value=excluded.value,changed_ms=excluded.changed_ms", rusqlite::params![project.id,wanted,started_ms])?;
            Ok(receipt::begin_book(tx, run_id, &project.id, &project.name)?)
        })?;
        let rows = legacy.book(&project.id)?;
        let mut notes = Notes::default();
        // Stopped now (the app quitting): this book stays "importing", and
        // the next import carries it on.
        macro_rules! stop_in_book {
            () => {{
                notes.add("stopped-before-finishing");
                rec.notes = notes;
                rec.status = "importing".into();
                books.push(rec);
                reporter.book_done(book_units);
                continue;
            }};
        }
        if resuming {
            notes.add("resumed-after-interruption");
        }

        // Whether a history point is already there (an interrupted import
        // wrote it): the same label on the same version (and, for the 0.1
        // points, at the same time).
        let has_label = |doc: &str, label: &str, at: &Frontiers, ts: Option<i64>| -> Result<bool> {
            Ok(resuming
                && lib.history(doc)?.iter().any(|l| {
                    l.label == label && l.frontiers == *at && ts.is_none_or(|t| l.ts == t)
                }))
        };
        let empty = BookSettings::default();
        let settings = stamp
            .as_ref()
            .and_then(|s| s.books.get(&project.id))
            .unwrap_or(&empty);

        // Pass 1: every body's lines and block ids.
        let mut bodies: Vec<Body<'_>> = Vec::new();
        for o in owners.iter().filter(|o| o.project_id == project.id) {
            let Ok(doc_id) =
                DocId::parse(&o.new_doc_id()).map(|id| crate::v3::doc_id(options, &book_id, &id))
            else {
                notes.add("invalid-id");
                continue;
            };
            let profile = doc_id.profile().unwrap_or(ProseProfile::Prose);
            let lines = match pm::parse(o.cache.as_deref().unwrap_or("")) {
                Ok(l) => l,
                Err(_) => {
                    notes.add("cache-unreadable");
                    pm::Prose::default()
                }
            };
            let blocks = prose::doc_blocks(&lines);
            let old = o.old_doc_id();
            let mut hist: Vec<&HistoryRow> =
                history.iter().filter(|h| h.old_doc_id() == old).collect();
            hist.sort_by(|a, b| {
                (parse_iso_ms(&a.created_at), &a.id).cmp(&(parse_iso_ms(&b.created_at), &b.id))
            });
            bodies.push(Body {
                owner: o,
                doc_id,
                profile,
                lines,
                blocks,
                history: hist,
            });
        }
        let bodies_by_doc: HashMap<DocId, &Body<'_>> =
            bodies.iter().map(|b| (b.doc_id.clone(), b)).collect();
        let mut spans: HashMap<String, BlockSpan> = HashMap::new();
        for b in &bodies {
            for id in b.blocks.ranges.keys() {
                if let Some(s) = b.blocks.span(id) {
                    spans.entry(id.clone()).or_insert(s);
                }
            }
        }
        let span = |old: &str| spans.get(old).cloned();

        // Projected TODOs get deterministic ids.
        let mut projected: HashMap<String, (CommentId, ProjectionKind, DocId, BlockId)> =
            HashMap::new();
        // The tick of every 0.1 checklist item, keyed per document by the ids
        // of the item and of its paragraph: a checklist comment's status
        // follows its own document's tick (`kernel-v5.md` §13).
        let mut ticks: HashMap<(DocId, String), bool> = HashMap::new();
        for b in &bodies {
            for (line_idx, l) in b.lines.lines.iter().enumerate() {
                for c in l.path.iter().filter(|c| c.kind == "taskItem") {
                    let checked = c.attrs.get("checked").and_then(Value::as_bool) == Some(true);
                    let line_block = b
                        .blocks
                        .line_ids
                        .get(line_idx)
                        .and_then(|o| o.as_ref())
                        .map(BlockId::as_str);
                    for id in [
                        c.attrs.get("id").and_then(Value::as_str),
                        l.attrs.get("id").and_then(Value::as_str),
                        line_block,
                    ]
                    .into_iter()
                    .flatten()
                    {
                        ticks
                            .entry((b.doc_id.clone(), id.to_owned()))
                            .or_insert(checked);
                    }
                }
            }
        }
        let mut task_ticks: HashMap<String, bool> = HashMap::new();
        for c in &rows.comments {
            let meta: Value = c
                .metadata_json
                .as_deref()
                .and_then(|m| serde_json::from_str(m).ok())
                .unwrap_or(Value::Null);
            let kind = match meta.get("kind").and_then(Value::as_str) {
                Some("todo-autoparse") => ProjectionKind::Marker,
                Some("note-task") => ProjectionKind::NoteTask,
                _ => continue,
            };
            let (Some(tk), Some(tid)) = (c.target_kind.as_deref(), c.target_id.as_deref()) else {
                notes.add("projected-todo-without-target");
                continue;
            };
            let Some(doc) = old_doc_of_target(tk, tid)
                .and_then(|o| {
                    ProseKind::from_doc_id(&o).map(|(k, id)| format!("{}:{id}", k.new_prefix()))
                })
                .and_then(|d| DocId::parse(&d).ok())
                .map(|id| crate::v3::doc_id(options, &book_id, &id))
            else {
                notes.add("projected-todo-without-target");
                continue;
            };
            let old_block = meta
                .get("blockId")
                .and_then(Value::as_str)
                .or(c.target_block_id.as_deref());
            let doc_span = |b_str: &str| {
                bodies_by_doc
                    .get(&doc)
                    .and_then(|body| body.blocks.span(b_str))
                    .or_else(|| span(b_str))
            };
            let Some(block) = old_block.and_then(|b| {
                doc_span(b)
                    .and_then(|s| s.first)
                    .or_else(|| BlockId::parse(b).ok())
            }) else {
                notes.add("projected-todo-without-block");
                continue;
            };
            if kind == ProjectionKind::NoteTask
                && let Some(tick) = old_block
                    .and_then(|b| ticks.get(&(doc.clone(), b.to_owned())).copied())
                    .or_else(|| {
                        ticks
                            .get(&(doc.clone(), block.as_str().to_owned()))
                            .copied()
                    })
            {
                task_ticks.insert(c.id.clone(), tick);
            }
            let new = CommentId::for_projection(&kind, &doc, &block);
            projected.insert(c.id.clone(), (new, kind, doc, block));
        }
        rec.projected_todos = projected.len();
        let todo = |old: &str| projected.get(old).map(|p| p.0.clone());
        let material_assets = material_asset_map(&rows);
        (
            rec.material_descriptions_to_comments,
            rec.material_provenances_to_comments,
            rec.materials_dropped,
        ) = material_report(&rows, &material_assets);
        rec.merged_assets = rows
            .asset_aliases
            .iter()
            .map(|(merged, kept)| (merged.clone(), kept.clone()))
            .collect();
        rec.material_assets = material_assets
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.to_string()))
            .collect();
        rec.non_text_materials = rows
            .materials
            .iter()
            .filter(|m| m.kind != "text")
            .map(|m| (m.id.clone(), m.title.clone()))
            .collect();
        let asset = |old: &str| material_assets.get(old).cloned();
        let non_text_material = |old: &str| rec.non_text_materials.get(old).cloned();

        // Pass 2: plan, write, check and store every body, history first.
        let mut anchors_made: HashMap<String, Anchor> = HashMap::new();
        let mut points: Vec<Point> = Vec::new();
        let mut import_points: Vec<(String, Frontiers)> = Vec::new();
        let mut unlinked_tasks: Vec<book::UnlinkedTask> = Vec::new();
        let mut seen_unlinked_tasks: std::collections::HashSet<(DocId, BlockId)> =
            std::collections::HashSet::new();
        let n_bodies = bodies.len() as u64;
        let mut stopped = false;
        // The lines projected comments follow, from the final bodies.
        let mut projected_lines = dr_samples::v3::ProjectedLines::default();
        let marked: std::collections::HashSet<(&DocId, &BlockId)> = projected
            .values()
            .filter(|(_, kind, ..)| *kind == ProjectionKind::Marker)
            .map(|(_, _, doc, block)| (doc, block))
            .collect();
        for (body_no, b) in bodies.iter().enumerate() {
            if options.cancel.now_requested() {
                stopped = true;
                break;
            }
            let t0 = Instant::now();
            let ctx = Context {
                profile: b.profile,
                span: &span,
                todo: &todo,
                asset: &asset,
                non_text_material: &non_text_material,
            };
            let current = prose::plan_v3(&b.lines, &b.blocks, &ctx);
            let mut versions: Vec<(Plan, &HistoryRow, i64)> = Vec::new();
            for h in &b.history {
                let Some(preview) = h.preview.as_deref() else {
                    notes.add("history-row-without-preview");
                    continue;
                };
                let Ok(lines) = pm::parse(preview) else {
                    notes.add("history-preview-unreadable");
                    continue;
                };
                let blocks = prose::doc_blocks(&lines);
                let ts = parse_iso_ms(&h.created_at).unwrap_or(0);
                versions.push((prose::plan_v3(&lines, &blocks, &ctx), h, ts));
            }
            let final_ms = parse_iso_ms(&b.owner.updated_at)
                .unwrap_or(0)
                .max(versions.last().map_or(0, |v| v.2));
            let id_s = b.doc_id.to_string();
            let owner = Owner::of(b.owner.kind, &b.owner.id);
            let mut doc = ProseDoc::create(b.doc_id.clone(), import_peer(&id_s))?;
            let first_point = points.len();
            for (p, h, ts) in &versions {
                let (r, _) = doc.edit_at(Origin::Import, Some(secs(*ts)), |t| {
                    write::sync_v3(t, &p.paras)
                });
                r?;
                let parsed = h.meta.as_deref().and_then(meta::parse);
                if h.meta.is_some() && parsed.is_none() {
                    notes.add("history-meta-unreadable");
                }
                points.push(Point {
                    doc_id: id_s.clone(),
                    row_id: h.id.clone(),
                    ts_ms: *ts,
                    frontiers: doc.frontiers(),
                    owner: owner.clone(),
                    meta: parsed,
                    paras: options.verify_history.then(|| p.paras.clone()),
                });
            }
            let (r, _) = doc.edit_at(Origin::Import, Some(secs(final_ms)), |t| {
                write::sync_v3(t, &current.paras)
            });
            r?;
            let back: Vec<Para> = read::read_paras_v3(&doc.view());
            if options.verify_history && !versions.is_empty() {
                // Every version checks out on a detached copy.
                let bytes = vec![doc.export_snapshot()?];
                for (n, (p, _, _)) in versions.iter().enumerate() {
                    let at = &points[first_point + n].frontiers;
                    let copy = dr_doc::prose::ProseReader::load_at(b.doc_id.clone(), &bytes, at)?;
                    if read::read_paras_v3(&copy.view()) != p.paras {
                        notes.add("history-version-differs");
                    }
                }
            }
            // Anchors on this body (comments and patches), on the current version.
            let old = b.owner.old_doc_id();
            {
                let starts = current.starts();
                let view = doc.view();
                let mut make =
                    |entity: &'static str,
                     id: &str,
                     resolved: (Resolution, Option<anchors::BodyRange>)| {
                        let (resolution, range) = resolved;
                        let range = range.filter(|r| !r.is_empty());
                        let resolution = if range.is_none() && resolved_some(resolution) {
                            Resolution::Empty
                        } else {
                            resolution
                        };
                        let made = range.as_ref().and_then(|r| {
                            let a = view.anchor(r.clone())?;
                            let back = view.resolve(&a)?;
                            (back.range == *r).then_some(a)
                        });
                        let cursor = made.is_some();
                        if let Some(a) = made {
                            anchors_made.insert(id.to_string(), a);
                        }
                        anchors_out.push(AnchorRecord {
                            entity,
                            id: id.to_string(),
                            doc_id: id_s.clone(),
                            resolution,
                            cursor,
                        });
                        cursor
                    };
                for c in &rows.comments {
                    if c.target_kind
                        .as_deref()
                        .zip(c.target_id.as_deref())
                        .and_then(|(k, i)| old_doc_of_target(k, i))
                        .as_deref()
                        != Some(old.as_str())
                    {
                        continue;
                    }
                    if projected.contains_key(&c.id) {
                        // A projected TODO's position is its block.
                        continue;
                    }
                    let a = anchors::parse_anchor(&c.anchor_json);
                    let ids: Vec<String> =
                        serde_json::from_str::<Vec<String>>(&c.target_block_ids_json)
                            .ok()
                            .filter(|v| !v.is_empty())
                            .or_else(|| c.target_block_id.clone().map(|b| vec![b]))
                            .unwrap_or_default();
                    let resolved = match &a.text {
                        Some(t) => anchors::resolve_text(&b.lines, &current, &starts, t),
                        None if !ids.is_empty() => {
                            anchors::resolve_blocks(&b.lines, &current, &starts, &ids)
                        }
                        None => continue,
                    };
                    if make("comment", &c.id, resolved) {
                        rec.anchors_with_cursors += 1;
                    } else {
                        rec.anchors_without_cursors += 1;
                    }
                }
                if b.owner.kind == ProseKind::NodeContent {
                    for p in rows
                        .patches
                        .iter()
                        .filter(|p| p.source_node.as_deref() == Some(b.owner.id.as_str()))
                    {
                        let resolved = match p
                            .text_anchor_json
                            .as_deref()
                            .and_then(|j| serde_json::from_str::<Value>(j).ok())
                            .and_then(|v| anchors::parse_text_anchor(&v))
                        {
                            Some(t) => anchors::resolve_text(&b.lines, &current, &starts, &t),
                            None => match &p.source_block {
                                Some(sb) => anchors::resolve_blocks(
                                    &b.lines,
                                    &current,
                                    &starts,
                                    std::slice::from_ref(sb),
                                ),
                                None => continue,
                            },
                        };
                        if make("patch", &p.id, resolved) {
                            rec.anchors_with_cursors += 1;
                        } else {
                            rec.anchors_without_cursors += 1;
                        }
                    }
                }
            }
            // Duplicate block ids from the 0.1 data, fixed the dr-doc way.
            let (repaired, _) = doc.edit_at(Origin::Repair, Some(secs(final_ms)), |t| {
                t.repair_block_ids()
            });
            let repaired = repaired?;
            projected_lines.add(&b.doc_id, &doc.view(), |block| {
                marked.contains(&(&b.doc_id, block))
            });
            if let Ok(v2_doc) = DocId::parse(&b.owner.new_doc_id()) {
                for p in doc.view().paragraphs() {
                    if p.attrs.list != Some(dr_model::kind::ListKind::Task) {
                        continue;
                    }
                    let Some(final_block) = p.id.clone() else {
                        continue;
                    };
                    let mut linked_to_old_todo = false;
                    for (old_cid, (_, kind, d, bl)) in &projected {
                        if *kind == ProjectionKind::NoteTask && d == &b.doc_id && bl == &final_block
                        {
                            linked_to_old_todo = true;
                            task_ticks.entry(old_cid.clone()).or_insert(p.attrs.checked);
                        }
                    }
                    if !linked_to_old_todo
                        && seen_unlinked_tasks.insert((b.doc_id.clone(), final_block.clone()))
                    {
                        unlinked_tasks.push(book::UnlinkedTask {
                            v2_doc: v2_doc.clone(),
                            block: final_block,
                            text: p.text().trim().to_string(),
                            checked: p.attrs.checked,
                            updated_at: b.owner.updated_at.clone(),
                        });
                    }
                }
            }
            import_points.push((id_s.clone(), doc.frontiers()));
            let bytes = doc.export_updates_since(&VersionVector::default())?;
            timing.prose_ms += ms(t0);
            let t1 = Instant::now();
            store_doc(
                lib,
                &b.doc_id,
                &project.id,
                dr_doc::prose::genesis(&b.doc_id),
                bytes,
            )?;
            // Verify the durable result, including repairs, before claiming
            // fidelity to the source. A previous import can already own ops.
            let stored = lib.load_copy(&id_s)?;
            let reader = dr_doc::prose::ProseReader::from_loro(b.doc_id.clone(), &stored)?;
            let saved = read::read_paras_v3(&reader.view());
            let repaired_view = (repaired > 0).then(|| read::read_paras_v3(&doc.view()));
            if &saved != repaired_view.as_ref().unwrap_or(&back) {
                return Err(ImportError::Blocked(format!(
                    "{id_s}: stored body differs from the import; preserve this target and import into a new target"
                )));
            }
            // The receipt compares source IDs before deterministic duplicate
            // ID repair. Restore only those IDs after verifying the stored body.
            let mut source_view = saved;
            if repaired > 0 {
                for (saved, original) in source_view.iter_mut().zip(back) {
                    saved.id = original.id;
                }
            }
            let stored_exactly = source_view == current.paras;
            let round_trips = prose::round_trips_v3(&source_view, b.profile);
            timing.store_ms += ms(t1);
            let mut doc_notes = current.notes.clone();
            notes.merge(&doc_notes);
            for (material_id, material_title, text) in &current.unlinked_asset_links {
                rec.unlinked_asset_links.push(receipt::UnlinkedAssetLink {
                    doc_id: id_s.clone(),
                    old_doc_id: old.clone(),
                    material_id: material_id.clone(),
                    material_title: material_title.clone(),
                    text: text.clone(),
                });
            }
            if repaired > 0 {
                doc_notes.add("block-id-assigned");
            }
            rec.history_points += versions.len();
            docs.push(DocRecord {
                doc_id: id_s,
                old_doc_id: old,
                book_id: project.id.clone(),
                kind: b.owner.kind,
                freshness: b.owner.freshness,
                revision: b.owner.revision,
                cache_sha256: b.owner.cache_sha256(),
                history_versions: versions.len(),
                paragraphs: source_view.len(),
                chars: source_view.iter().map(Para::len).sum(),
                stored_exactly,
                round_trips,
                repaired_block_ids: repaired,
                notes: doc_notes,
                dropped_inline: current.dropped_inline.clone(),
            });
            let done = body_no as u64 + 1;
            reporter.book_step(Step::Bodies, here, done, n_bodies, done);
        }
        rec.bodies = bodies.len();
        if stopped || options.cancel.now_requested() {
            stop_in_book!();
        }
        // Body templates, written when the book was last changed (0.1 kept
        // no time for them).
        let t0 = Instant::now();
        let changed = secs(parse_iso_ms(&project.updated_at).unwrap_or(0));
        rec.templates = write_templates(
            lib,
            &book_id,
            &rows,
            &span,
            &asset,
            &non_text_material,
            changed,
            &mut notes,
            &mut rec.unlinked_asset_links,
            options,
        )?;
        timing.prose_ms += ms(t0);

        // The book document, with the snapshot history's metadata replayed:
        // stored after each history row, so every point is labelled while
        // its version is the stored head (`meta.rs`).
        points.sort_by(|a, b| (a.ts_ms, &a.row_id).cmp(&(b.ts_ms, &b.row_id)));
        let mut currents: BTreeMap<Owner, Fields> = BTreeMap::new();
        let mut steps: Vec<Option<(Owner, Fields)>> = Vec::with_capacity(points.len());
        for p in &points {
            let (Some(o), Some(m)) = (&p.owner, &p.meta) else {
                steps.push(None);
                continue;
            };
            if !currents.contains_key(o) {
                match meta::current(o, &rows) {
                    Some(f) => {
                        currents.insert(o.clone(), f);
                    }
                    None => {
                        notes.add("history-meta-entity-missing");
                        steps.push(None);
                        continue;
                    }
                }
            }
            steps.push(Some((o.clone(), meta::historical(o, m, &currents[o]))));
        }
        let book_ts = secs(parse_iso_ms(&project.updated_at).unwrap_or(0));
        let first_ts = points
            .iter()
            .zip(&steps)
            .find(|(_, s)| s.is_some())
            .map(|(p, _)| secs(p.ts_ms));
        let base_ts = first_ts.map_or(book_ts, |t| t.min(book_ts));
        let final_ts = points
            .last()
            .map_or(book_ts, |p| secs(p.ts_ms).max(book_ts));

        let t2 = Instant::now();
        let mut bdoc = BookDoc::create(book_id.clone(), import_peer(&book_doc_s))?;
        // The legacy catalog is an in-memory replay model only. All stored
        // book frontiers and history labels below belong to the v3 writer.
        let mut v3doc = if let Some(replay) = &cached {
            dr_doc::v3::BookDocV3::load(
                book_id.clone(),
                import_peer(&book_doc_s),
                std::slice::from_ref(&replay.snapshot),
            )?
        } else {
            dr_doc::v3::BookDocV3::create(book_id.clone(), import_peer(&book_doc_s))?
        };
        rec.projected_todos = projected.len() + unlinked_tasks.len();
        for c in &rows.comments {
            if let Some(&tick) = task_ticks.get(&c.id) {
                let status = dr_model::import_v1::legacy::comment_status(&c.status);
                let want = if tick {
                    dr_model::kind::CommentStatus::Resolved
                } else {
                    dr_model::kind::CommentStatus::Open
                };
                if want != status {
                    let old_doc_id = c
                        .target_kind
                        .as_deref()
                        .zip(c.target_id.as_deref())
                        .and_then(|(tk, tid)| old_doc_of_target(tk, tid))
                        .unwrap_or_default();
                    rec.task_status_changes.push(receipt::TaskStatusChange {
                        comment_id: c.id.clone(),
                        old_doc_id,
                        body: book::plain_text(&c.body_json).0,
                        checked: tick,
                    });
                }
            }
        }
        let catalog_projected = crate::v3::catalog_projections(options, &projected, &rows);
        let inputs = book::Inputs {
            book: &book_id,
            project,
            rows: &rows,
            settings: Some(settings),
            projected: &catalog_projected,
            task_ticks: &task_ticks,
            unlinked_tasks: &unlinked_tasks,
            anchors: &anchors_made,
            span: &span,
            words: &crate::v3::words(&options.v3),
            import_ts: secs(started_ms),
        };
        // Each entity with history starts as its earliest row has it.
        let mut state: BTreeMap<Owner, Fields> = BTreeMap::new();
        for (o, step) in steps.iter().flatten() {
            if !state.contains_key(o) {
                state.insert(o.clone(), currents[o].then(step));
            }
        }
        let (r, _) = bdoc.edit_at(Origin::Import, Some(base_ts), |t| {
            let written = book::write_catalog(t, &inputs, &mut notes)?;
            for (o, earliest) in &state {
                meta::apply(t, o, earliest, &currents[o])?;
            }
            Ok(written)
        });
        let written = r?;
        for (c, id, f, json) in written.originals {
            originals.push((c.to_string(), id, f.to_string(), json));
        }
        let rich_comments = written.rich_comments;
        timing.book_ms += ms(t2);

        let t3 = Instant::now();
        let mut replay_frontiers = Vec::new();
        let mut expected: Vec<(Frontiers, Owner, Fields)> = Vec::new();
        // The fields each replayed row holds at its version, by row.
        let mut held_by_row: HashMap<String, (Owner, Fields)> = HashMap::new();
        let relation_times = crate::v3::relation_times(&rows);
        let t5;
        {
            let mut push = |bdoc: &BookDoc, ts: i64| -> Result<Frontiers> {
                let at = if let Some(replay) = &cached {
                    Frontiers::decode(replay.frontiers.get(replay_frontiers.len()).ok_or_else(
                        || {
                            ImportError::Invalid(
                                "catalog recovery checkpoint has missing versions".into(),
                            )
                        },
                    )?)
                    .map_err(|e| ImportError::Invalid(format!("catalog recovery frontier: {e}")))?
                } else {
                    let (r, _) = v3doc.edit_at(Origin::Import, Some(ts), |t| {
                        dr_samples::v3::sync_catalog_with_relation_times(
                            t,
                            &bdoc.view(),
                            &options.v3,
                            &projected_lines,
                            &relation_times,
                        )?;
                        book::apply_rich_comments(t, &rich_comments)
                    });
                    r?;
                    dr_samples::v3::validate(&v3doc.view()).map_err(ImportError::Invalid)?;
                    v3doc.frontiers()
                };
                replay_frontiers.push(at.clone());
                Ok(at)
            };
            push(&bdoc, base_ts)?;
            timing.store_ms += ms(t3);
            let mut catalog_cancelled = false;
            let n_points = points.len() as u64;
            reporter.book_step(Step::Book, here, 0, n_points, n_bodies);
            for (i, (p, step)) in points.iter().zip(&steps).enumerate() {
                if options.cancel.now_requested() {
                    catalog_cancelled = true;
                    break;
                }
                if let Some((o, f)) = step {
                    let t = Instant::now();
                    let before = state[o].clone();
                    let (r, _) = bdoc.edit_at(Origin::Import, Some(secs(p.ts_ms)), |t| {
                        meta::apply(t, o, f, &before)
                    });
                    r?;
                    let after = before.then(f);
                    state.insert(o.clone(), after.clone());
                    timing.book_ms += ms(t);
                    let t = Instant::now();
                    let frontiers = push(&bdoc, secs(p.ts_ms))?;
                    timing.store_ms += ms(t);
                    rec.history_meta_replayed += 1;
                    if options.verify_history {
                        held_by_row.insert(p.row_id.clone(), (o.clone(), after.clone()));
                    }
                    expected.push((frontiers, o.clone(), after));
                }
                reporter.book_step(Step::Book, here, i as u64 + 1, n_points, n_bodies);
            }
            if catalog_cancelled {
                stop_in_book!();
            }
            // The current fields back, then the book's own repairs.
            let t4 = Instant::now();
            let (r, _) = bdoc.edit_at(Origin::Import, Some(final_ts), |t| {
                for (o, was) in &state {
                    meta::apply(t, o, &currents[o], was)?;
                }
                Ok(())
            });
            r?;
            let (r, _) = bdoc.edit_at(Origin::Repair, Some(final_ts), |t| {
                let plan = t.view().repair_plan();
                t.apply_repair(&plan)
            });
            r?;
            timing.book_ms += ms(t4);
            t5 = Instant::now();
            push(&bdoc, final_ts)?;
        }
        if let Some(replay) = &cached {
            if replay.frontiers.len() != replay_frontiers.len() {
                return Err(ImportError::Invalid(
                    "catalog recovery checkpoint has extra versions".into(),
                ));
            }
        } else {
            let replay = CatalogReplay {
                source: staged.source.sha256.clone(),
                mapping: wanted.clone(),
                snapshot: v3doc.export_snapshot()?,
                frontiers: replay_frontiers.iter().map(Frontiers::encode).collect(),
            };
            let json =
                serde_json::to_string(&replay).map_err(|e| ImportError::Invalid(e.to_string()))?;
            lib.local_transaction(|tx| { tx.execute("INSERT INTO local_state(scope,key,value,book_id,changed_ms) VALUES('import-v3-replay',?1,?2,?1,?3)",rusqlite::params![project.id,json,started_ms])?;Ok(()) })?;
        }
        if options.cancel.now_requested() {
            stop_in_book!();
        }
        // The chapters 0.1 let stand on each other were moved apart, and what
        // came after them moved on by as much: one thing about the book,
        // however many of its chapters moved.
        {
            let placed = v3doc.view().timeline_views_raw();
            let placed = placed.iter().flat_map(|view| &view.placements);
            let placed: HashMap<&str, f64> = placed.map(|p| (p.entry.as_str(), p.at)).collect();
            let opened = bdoc.view().chapters().iter().any(|node| {
                let at = placed.get(node.id.as_str());
                node.narrative_order
                    .zip(at)
                    .is_some_and(|(was, at)| (at - was).abs() > 1e-6)
            });
            if opened {
                notes.add("timeline-opened");
            }
        }
        // The documents beside the book before the book itself, like its
        // bodies: writing days from the source, an empty checkpoint list (the
        // 0.1 history's checkpoints follow once the book is stored), and
        // canvas coordinates. Deterministic, so a resumed import stores the
        // same changes again.
        let (stats, mut checkpoints, layout) =
            dr_samples::v3::side_documents(&book_id, &bdoc.view(), &v3doc.view(), final_ts)?;
        let all = loro::VersionVector::default();
        store_doc(
            lib,
            stats.doc_id(),
            &project.id,
            dr_doc::side::stats_genesis(&book_id),
            stats.export_updates_since(&all)?,
        )?;
        store_doc(
            lib,
            checkpoints.doc_id(),
            &project.id,
            dr_doc::side::checkpoints_genesis(&book_id),
            checkpoints.export_updates_since(&all)?,
        )?;
        store_doc(
            lib,
            layout.doc_id(),
            &project.id,
            dr_doc::side::layout_genesis(&book_id),
            layout.export_updates_since(&all)?,
        )?;
        let bh = open_new(
            lib,
            &book_doc_id,
            &project.id,
            dr_doc::v3::book_genesis(&book_id),
        )?;
        let catalog = loro::LoroDoc::new();
        dr_doc::schema::configure(&catalog);
        catalog
            .import(&v3doc.export_snapshot()?)
            .map_err(dr_doc::DocError::from)?;
        let persist_at = |at: &Frontiers| -> Result<()> {
            let vv = catalog
                .frontiers_to_vv(at)
                .ok_or_else(|| ImportError::Invalid("unknown catalog recovery frontier".into()))?;
            import_into(
                &bh,
                &book_doc_s,
                catalog.export(loro::ExportMode::updates_till(&vv))?,
            )
        };
        let mut version = 0;
        persist_at(&replay_frontiers[version])?;
        for (p, step) in points.iter().zip(&steps) {
            if options.cancel.now_requested() {
                break;
            }
            if step.is_some() {
                version += 1;
                persist_at(&replay_frontiers[version])?;
            }
            let periodic = dr_store::history::labels::PERIODIC;
            if !has_label(&p.doc_id, periodic, &p.frontiers, Some(p.ts_ms))? {
                lib.label_at(&p.doc_id, &p.frontiers, periodic, p.ts_ms, retention)?;
            }
        }
        if options.cancel.now_requested() {
            bh.close();
            stop_in_book!();
        }
        persist_at(replay_frontiers.last().expect("catalog current version"))?;
        bh.close();
        timing.store_ms += ms(t5);

        // Each history row an entry checkpoint, at the book version that
        // carries its metadata (`crate::checkpoints`): what the history
        // dialog lists, previews and restores. Written after the book is
        // stored whole, into the side document stored before it; the same
        // manifests again when the import carries on after a stop.
        let t = Instant::now();
        let mut version = 0;
        let replayed: Vec<crate::checkpoints::Row<'_>> = points
            .iter()
            .zip(&steps)
            .map(|(p, step)| {
                if step.is_some() {
                    version += 1;
                }
                crate::checkpoints::Row {
                    row: &p.row_id,
                    doc: &p.doc_id,
                    ts_ms: p.ts_ms,
                    body_at: &p.frontiers,
                    book_at: &replay_frontiers[version],
                }
            })
            .collect();
        let planned = crate::checkpoints::plan(lib, &book_id, &replayed)?;
        if !planned.points.is_empty() {
            let manifests = planned
                .points
                .iter()
                .map(|p| Ok((p.id.as_str(), serde_json::to_string(p)?)))
                .collect::<Result<Vec<_>>>()?;
            let (r, _) = checkpoints.edit_at(Origin::Import, Some(final_ts), |t| {
                for (id, manifest) in &manifests {
                    t.put_entry_checkpoint(id, manifest)?;
                }
                Ok(())
            });
            r?;
            store_doc(
                lib,
                checkpoints.doc_id(),
                &project.id,
                dr_doc::side::checkpoints_genesis(&book_id),
                checkpoints.export_updates_since(&all)?,
            )?;
        }
        rec.history_checkpoints = planned.points.len();
        for code in planned.without.values() {
            notes.add(code.clone());
        }
        for _ in &planned.place_gone {
            notes.add(crate::checkpoints::PLACE_GONE);
        }
        rec.history_without_checkpoint = planned.without;
        if options.verify_history && !planned.points.is_empty() {
            let wants: HashMap<String, crate::checkpoints::Want<'_>> = points
                .iter()
                .filter_map(|p| {
                    Some((
                        crate::checkpoints::checkpoint_id(&p.row_id),
                        crate::checkpoints::Want {
                            doc: &p.doc_id,
                            paras: p.paras.as_deref()?,
                            meta: held_by_row.get(&p.row_id).map(|(o, f)| (o, f)),
                        },
                    ))
                })
                .collect();
            rec.history_checkpoints_checked =
                crate::checkpoints::verify(lib, &book_id, &planned.points, &wants, &mut notes)?;
        }
        timing.store_ms += ms(t);
        if options.verify_history && !expected.is_empty() {
            let snapshot = vec![v3doc.export_snapshot()?];
            for (at, o, want) in &expected {
                let reader = dr_doc::v3::BookReaderV3::load_at(book_id.clone(), &snapshot, at)?;
                let holds = crate::v3::holds(&reader.view(), o, want);
                if holds {
                    rec.history_meta_checked += 1;
                } else {
                    notes.add("history-meta-differs");
                }
            }
        }
        // The version as imported, on every body.
        let t6 = Instant::now();
        let mut labels: Vec<NewLabel<'_>> = Vec::with_capacity(import_points.len());
        for (doc_id, frontiers) in &import_points {
            if !has_label(doc_id, IMPORT_LABEL, frontiers, None)? {
                labels.push(NewLabel {
                    doc_id,
                    frontiers,
                    label: IMPORT_LABEL,
                    ts_ms: started_ms,
                    retention,
                });
            }
        }
        lib.label_many(&labels)?;
        timing.labels_ms += ms(t6);

        // Asset bytes.
        let t7 = Instant::now();
        let copied_all = copy_assets(
            lib,
            options.old_root.as_deref(),
            &project.id,
            &rows.assets,
            &mut rec,
            &mut notes,
            &mut |done, total| {
                reporter.book_step(Step::Assets, here, done, total, n_bodies + done);
                !options.cancel.now_requested()
            },
        )?;
        timing.assets_ms += ms(t7);
        if !copied_all {
            stop_in_book!();
        }

        rec.rows = [
            ("book_node", rows.nodes.len()),
            ("book_act", rows.acts.len()),
            ("storylines", rows.storylines.len()),
            ("element", rows.elements.len()),
            ("element_category", rows.categories.len()),
            ("entity_kv_entry", rows.kv.len()),
            ("entity_relation_type", rows.relation_types.len()),
            ("entity_relation", rows.relations.len()),
            ("timeline_marker", rows.time_pins.len()),
            ("plot_grid_document", rows.plot_docs.len()),
            ("comment", rows.comments.len()),
            ("comment_action", rows.comment_actions.len()),
            ("element_patch", rows.patches.len()),
            ("library_item", rows.materials.len()),
            ("material_folder", rows.folders.len()),
            ("drift_group", rows.groups.len()),
            ("agent_memory", rows.memory.len()),
            ("writing_day", rows.writing_days.len()),
            ("project_asset", rows.assets.len()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        rec.adjustments = legacy
            .adjustments
            .iter()
            .filter(|a| a.book == project.id)
            .cloned()
            .collect();
        for a in &rec.adjustments {
            originals.push((
                format!("adjusted:{}", a.table),
                a.id.clone(),
                a.code.clone(),
                a.original.clone().unwrap_or_else(|| a.done.clone()),
            ));
        }
        rec.notes = notes;
        rec.status = "imported".into();
        books.push(rec);
        reporter.book_done(book_units);
    }

    reporter.finishing();
    let t8 = Instant::now();
    let counts = legacy.table_counts()?;
    let pick = |tables: &[&str]| -> BTreeMap<String, i64> {
        tables
            .iter()
            .map(|t| (t.to_string(), counts.get(*t).copied().unwrap_or(0)))
            .collect()
    };
    let receipt = Receipt {
        importer: importer(options),
        started_ms,
        finished_ms: dr_store::now_ms(),
        source_sha256: staged.source.sha256.clone(),
        source_bytes: staged.source.database_bytes + staged.source.wal_bytes,
        schema_level_before: staged.level_before.applied,
        gate,
        accepted: options.accept,
        books,
        docs,
        anchors: anchors_out,
        originals,
        orphan_yjs_docs: orphans.owner_missing + orphans.unknown_prefix,
        archived_rows: pick(receipt::AGENT_ARCHIVE),
        local_rows: pick(receipt::LOCAL),
        installation_id_adopted: adopted,
        history_retention: match retention {
            LabelRetention::Kept => "kept",
            LabelRetention::Thinned => "thinned",
        },
        cancelled: options.cancel.requested(),
    };
    lib.local_transaction(|tx| Ok(receipt::write_records(tx, run_id, &receipt)?))?;
    let settings = stamp.map(|s| s.settings).unwrap_or_default();
    drop(legacy);
    timing.receipt_ms = ms(t8);
    Ok(Written {
        receipt: Box::new(receipt),
        staged,
        staging_dir,
        settings,
    })
}

/// Step 5's rest: the archive and the summary beside the library at
/// `root`; the staging copy goes.
fn finish(
    root: &Path,
    written: Written,
    options: &Options,
    timing: &mut Timing,
) -> Result<Box<Receipt>> {
    let t = Instant::now();
    receipt::write_archive(
        root,
        &written.staged.path,
        &written.receipt,
        &written.settings,
    )?;
    timing.receipt_ms += ms(t);
    if !options.keep_staging {
        let _ = std::fs::remove_dir_all(&written.staging_dir);
    }
    Ok(written.receipt)
}

/// Open the library this import has just closed. dr-store sometimes still
/// holds its lock for a moment after `Library::close` returns when other
/// threads are busy (`m10-import.md` 待协调 12), so an "already open" is
/// retried for up to two seconds.
fn reopen(target: &Path, options: LibraryOptions) -> Result<Library> {
    let started = Instant::now();
    loop {
        match Library::open(target, options.clone()) {
            Err(e)
                if e.to_string().contains("already open")
                    && started.elapsed() < std::time::Duration::from_secs(2) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            r => return Ok(r?),
        }
    }
}

/// Derive every document's index that is missing or behind, on a few
/// threads (deriving is independent per document; dr-store serialises the
/// reads and writes). Returns how many were written.
fn build_indexes(lib: &Library, reporter: &mut Reporter<'_>) -> Result<usize> {
    let stale = lib.stale_index_docs()?;
    let total = stale.len() as u64;
    reporter.indexing(0, total);
    if stale.is_empty() {
        return Ok(0);
    }
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, 8)
        .min(stale.len());
    let next = AtomicUsize::new(0);
    let (tx, rx) = std::sync::mpsc::channel::<dr_store::Result<bool>>();
    let mut written = 0;
    let mut failed: Option<dr_store::StoreError> = None;
    std::thread::scope(|s| {
        for _ in 0..threads {
            let tx = tx.clone();
            let lib = lib.clone();
            let (next, stale) = (&next, &stale);
            s.spawn(move || {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(doc) = stale.get(i) else {
                        break;
                    };
                    if tx.send(lib.reindex_doc(doc)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        for (n, r) in rx.iter().enumerate() {
            match r {
                Ok(true) => written += 1,
                Ok(false) => {}
                Err(e) => {
                    failed.get_or_insert(e);
                }
            }
            reporter.indexing(n as u64 + 1, total);
        }
    });
    match failed {
        Some(e) => Err(e.into()),
        None => Ok(written),
    }
}

/// The history label on the version as imported.
pub const IMPORT_LABEL: &str = "import";

fn resolved_some(r: Resolution) -> bool {
    matches!(
        r,
        Resolution::Exact
            | Resolution::Relocated
            | Resolution::TextChanged
            | Resolution::WholeBlock
            | Resolution::SomeBlocksMissing
    )
}

fn copy_assets(
    lib: &Library,
    old_root: Option<&Path>,
    book: &str,
    assets: &[crate::legacy::AssetRow],
    rec: &mut BookRecord,
    notes: &mut Notes,
    // Reports `(done, total)` before each file; `false`: stop now.
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<bool> {
    use sha2::{Digest, Sha256};
    let Some(root) = old_root else {
        if !assets.is_empty() {
            notes.add("asset-bytes-not-copied");
        }
        return Ok(true);
    };
    let total = assets.len() as u64;
    for (n, a) in assets.iter().enumerate() {
        if !progress(n as u64, total) {
            return Ok(false);
        }
        let dir = root
            .join("assets")
            .join(dr_store::asset::sanitized_segment(book)?)
            .join(dr_store::asset::sanitized_segment(&a.id)?);
        let source = std::fs::read_dir(&dir).ok().and_then(|entries| {
            entries
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .find(|p| p.file_stem().is_some_and(|s| s == "source") && p.is_file())
        });
        let Some(source) = source else {
            rec.assets_missing += 1;
            rec.asset_files_missing.push(a.id.clone());
            continue;
        };
        if lib
            .asset(&a.id, dr_store::asset::Variant::Source)?
            .is_some_and(|r| r.sha256 == a.sha256)
        {
            // Already copied (an interrupted import carrying on).
            rec.assets_copied += 1;
            carry_copies(lib, &dir, a, rec)?;
            continue;
        }
        let bytes = std::fs::read(&source)?;
        let sha: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if sha != a.sha256 || bytes.len() as i64 != a.size {
            rec.assets_mismatched += 1;
            rec.asset_files_mismatched.push(a.id.clone());
            continue;
        }
        let ext = source
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("bin")
            .to_ascii_lowercase();
        let dims = match (a.width, a.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => Some((w as u32, h as u32)),
            _ => None,
        };
        // The author's own 0.1 library comes in whole; Hosted's quota
        // speaks at the next sync, not here (dr-store's `AssetGate`).
        lib.import_asset_unchecked(&dr_store::asset::SourceImport {
            book_id: book,
            asset_id: &a.id,
            source: &source,
            mime: &a.mime,
            ext: &ext,
            dimensions: dims,
            limit: 512 * 1024 * 1024,
        })?;
        rec.assets_copied += 1;
        carry_copies(lib, &dir, a, rec)?;
    }
    if total > 0 {
        progress(total, total);
    }
    Ok(true)
}

/// 0.1's display and thumbnail copies of `a`, whose source is in `lib`,
/// carried from its 0.1 folder `dir` when the new client cannot decode the
/// source itself (`crate::copies`): each copy the library lacks is checked
/// and stored as that variant, or the receipt says why not. The 0.1 folder
/// is only read.
fn carry_copies(
    lib: &Library,
    dir: &Path,
    a: &crate::legacy::AssetRow,
    rec: &mut BookRecord,
) -> Result<()> {
    if !crate::copies::wanted(&a.kind, &a.mime) {
        return Ok(());
    }
    for variant in crate::copies::VARIANTS {
        let held = lib.asset(&a.id, variant)?.is_some();
        let carried = if held {
            Ok(())
        } else {
            match crate::copies::read(dir, variant) {
                Ok(copy) => {
                    lib.put_variant(&a.id, variant, &copy)?;
                    Ok(())
                }
                Err(why) => Err(why),
            }
        };
        match carried {
            Ok(()) => rec
                .asset_copies_carried
                .entry(a.id.clone())
                .or_default()
                .push(variant.as_str().to_owned()),
            Err(why) => {
                rec.asset_copies_missing
                    .entry(a.id.clone())
                    .or_default()
                    .insert(variant.as_str().to_owned(), why.to_owned());
            }
        }
    }
    Ok(())
}
