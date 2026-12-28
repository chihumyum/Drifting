//! Complete entry checkpoints. Manifests live in `checkpoints:<book>`, beside
//! the book document (`kernel-v4.md` §8): saving or thinning one never
//! changes the book document. All versions refer to durable history,
//! including every retained body document. Restore is an opt-in atomic
//! holder operation, never successive prose writes.
use super::*;
use crate::Actor;
use dr_doc::side::BorrowedCheckpoints;
use dr_doc::{prose::ProseReader, v3::BorrowedBookV3};
use dr_store::{AtomicNewDocument, AtomicScope, DocHandle, Origin};
use loro::LoroDoc;
use serde_json::Value;

pub(crate) fn register(r: &mut Registry) {
    r.add::<Create>()
        .add::<CreateWithReceipt>()
        .add::<List>()
        .add::<Preview>()
        .add::<Restore>()
        .add::<Capture>();
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct EntryIn {
    pub book: String,
    pub entry: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PointIn {
    #[serde(flatten)]
    pub target: EntryIn,
    pub point: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct RestoreIn {
    #[serde(flatten)]
    pub point: PointIn,
    /// Exact versions returned by preview. All current entry bodies and the
    /// book must match; a new/removed body or any intervening edit rejects all.
    pub expected: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Point {
    pub id: String,
    pub format: u32,
    pub book: String,
    pub entry: String,
    pub ts: i64,
    pub title: String,
    pub reason: String,
    pub book_version: String,
    pub bodies: BTreeMap<String, String>,
    /// Detect a damaged/incomplete manifest before planning any restoration.
    pub checksum: String,
    pub content_hash: String,
}
/// Exact frontiers committed by checkpoint creation, captured while all
/// affected holders remain reserved. Later observations may include other edits.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Created {
    pub point: Point,
    pub versions: BTreeMap<String, String>,
}
fn created(docs: &BTreeMap<String, LoroDoc>, point: Point) -> Created {
    for doc in docs.values() {
        doc.commit();
    }
    Created {
        point,
        versions: versions(docs),
    }
}

/// The format-1 manifest checksum, shared with identity-preserving archive
/// import. This computes integrity only; owner and history validation remain
/// the caller's responsibility. It does not mutate a library or a manifest.
pub fn checkpoint_manifest_checksum(point: &Point) -> Result<String> {
    checksum(point)
}

/// Fingerprint a checkpoint's historical book and body copies using the same
/// algorithm as capture/preview. Archive import calls this on the rewritten
/// documents at the rewritten frontiers, never on current live documents.
pub fn checkpoint_history_fingerprint(
    documents: &BTreeMap<String, LoroDoc>,
    target: &EntryIn,
) -> Result<String> {
    if !documents.contains_key(&book_doc(&target.book)) {
        return Err(WsError::not_found("checkpoint book", &target.book));
    }
    content_hash(documents, target)
}

/// Whether a checkpoint's historical book and body copies are the content
/// its manifest's `content_hash` was taken of. Preview, restore and archive
/// import all ask this before trusting a manifest.
pub fn checkpoint_history_matches(
    documents: &BTreeMap<String, LoroDoc>,
    target: &EntryIn,
    content_hash: &str,
) -> Result<bool> {
    Ok(checkpoint_history_fingerprint(documents, target)? == content_hash)
}
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct BodyPreview {
    pub doc: String,
    pub text: String,
    /// Complete historical roots and attributes, including retained future data.
    pub raw_state: Value,
}
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PreviewOut {
    pub point: Point,
    /// Complete raw metadata and records, including keys unknown to this build.
    pub metadata: BTreeMap<String, Value>,
    /// The complete typed raw state, including unknown container kinds and
    /// rich-text attributes that deep JSON cannot express.
    pub raw_state: Value,
    pub records: BTreeMap<String, BTreeMap<String, BTreeMap<String, Value>>>,
    /// The historical template, not the entry's current template definition.
    pub template: Option<types::EntryTemplate>,
    /// Complete historical shared definition, for preview only.
    pub template_metadata: Option<BTreeMap<String, Value>>,
    pub bodies: Vec<BodyPreview>,
    pub expected: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Restored {
    pub before: String,
    pub versions: BTreeMap<String, String>,
}

fn book_doc(book: &str) -> String {
    format!("book:{book}")
}
fn checkpoints_doc(book: &str) -> String {
    format!("checkpoints:{book}")
}
/// The open `checkpoints:<book>` document; `create` makes it from its
/// genesis when the library has none (every book is created with one; a book
/// synced in before it arrives is the exception).
fn checkpoints_slot(
    ws: &crate::Workspace,
    book: &BookId,
    create: bool,
) -> Result<Option<Arc<crate::workspace::SideSlot>>> {
    ws.side_slot(&DocId::Checkpoints(book.clone()), book, create)
}
/// Every stored manifest of `book`; none when it has no checkpoints document.
fn manifests(ws: &crate::Workspace, book: &BookId) -> Result<Vec<(String, String)>> {
    let Some(slot) = checkpoints_slot(ws, book, false)? else {
        return Ok(Vec::new());
    };
    let id = book.clone();
    slot.handle.read(move |d| -> Result<_> {
        Ok(BorrowedCheckpoints::new(d, &id)?.view().entry_checkpoints())
    })?
}
fn point(cx: &Cx<'_>, s: &BookSlot, input: &PointIn) -> Result<Point> {
    let value = manifests(cx.workspace(), &s.book)?
        .into_iter()
        .find(|(id, _)| *id == input.point)
        .ok_or_else(|| WsError::not_found("entry checkpoint", &input.point))?
        .1;
    checked_point(&value, &input.target, &input.point)
}
/// The manifest stored under `id`, when it is a sound checkpoint of `target`
/// by the rules `entry_snapshot.list`, `preview` and `restore` apply (format,
/// owner, id, checksum, own bodies only). The 0.1 import checks the points
/// it writes with it; history content is checked apart
/// ([`checkpoint_history_matches`]).
pub fn checked_checkpoint(manifest: &str, target: &EntryIn, id: &str) -> Result<Point> {
    checked_point(manifest, target, id)
}
/// The manifest stored under `id`, when it is a sound checkpoint of `target`.
fn checked_point(value: &str, target: &EntryIn, id: &str) -> Result<Point> {
    let p: Point = serde_json::from_str(value).map_err(|e| WsError::invalid(e.to_string()))?;
    if p.format != 1
        || p.book != target.book
        || p.entry != target.entry
        || p.id != id
        || p.checksum != checksum(&p)?
    {
        return Err(WsError::invalid("checkpoint format or owner mismatch"));
    }
    for id in p.bodies.keys() {
        if !matches!(DocId::parse(id), Ok(DocId::Body(b)) if b.entry().as_str() == p.entry) {
            return Err(WsError::invalid("checkpoint contains a foreign body"));
        }
    }
    Ok(p)
}
/// Every sound checkpoint of `target`, each manifest read once.
fn points_of<'a>(
    manifests: Vec<(String, String)>,
    target: &'a EntryIn,
) -> impl Iterator<Item = Point> + use<'a> {
    manifests
        .into_iter()
        .filter_map(move |(id, value)| checked_point(&value, target, &id).ok())
}
fn newer(a: &Point, b: &Point) -> std::cmp::Ordering {
    a.ts.cmp(&b.ts).then(a.id.cmp(&b.id))
}
fn checksum(p: &Point) -> Result<String> {
    let mut payload = p.clone();
    payload.checksum.clear();
    Ok(dr_store::digest::sha256_hex(
        &serde_json::to_vec(&payload).map_err(|e| WsError::Internal(e.to_string()))?,
    ))
}
fn handles(
    cx: &Cx<'_>,
    s: &BookSlot,
    entry: &str,
) -> Result<(Vec<DocHandle>, Vec<AtomicNewDocument>)> {
    let mut out = vec![s.handle.clone()];
    let mut unwritten = Vec::new();
    // Raw document inventory, not the current template's visible modules.
    for info in cx.workspace().library().docs(Some(s.book.as_str()), None)? {
        if let Ok(doc @ DocId::Body(_)) = DocId::parse(&info.doc_id)
            && matches!(&doc, DocId::Body(b) if b.entry().as_str() == entry)
        {
            // Existing-only access must never initialize or repair a live
            // prose session before this command validates its complete guards.
            match cx
                .workspace()
                .library()
                .open_doc(&info.doc_id, dr_store::OpenDoc::Existing)
            {
                Ok(h) => out.push(h),
                Err(dr_store::StoreError::NotFound(_)) => unwritten.push(AtomicNewDocument {
                    id: info.doc_id,
                    kind: info.kind,
                    genesis: dr_doc::prose::genesis(&doc),
                    pre_registered: true,
                }),
                Err(e) => return Err(e.into()),
            }
        }
    }
    Ok((out, unwritten))
}
fn initialized_handles(cx: &Cx<'_>, s: &BookSlot, entry: &str) -> Result<Vec<DocHandle>> {
    let (handles, unwritten) = handles(cx, s, entry)?;
    if !unwritten.is_empty() {
        return Err(WsError::Conflict("entry has uninitialized body documents; create a current checkpoint before previewing restoration".into()));
    }
    Ok(handles)
}
/// The versions a caller guards on: the book and the entry's prose. The
/// checkpoints document is reserved alongside them but is bookkeeping, not
/// something a caller reads or depends on, so it is never among them.
fn versions(docs: &BTreeMap<String, LoroDoc>) -> BTreeMap<String, String> {
    docs.iter()
        .filter(|(id, _)| {
            !matches!(
                DocId::parse(id),
                Ok(DocId::Checkpoints(_) | DocId::Stats(_) | DocId::Layout(_))
            )
        })
        .map(|(id, d)| (id.clone(), frontiers_hex(&d.oplog_frontiers())))
        .collect()
}
fn scope<'a>(book: &'a str, prefix: &'a str) -> AtomicScope<'a> {
    AtomicScope {
        book_id: book,
        prefix,
    }
}
fn inventory_error(e: WsError) -> WsError {
    match e {
        WsError::Store(dr_store::StoreError::Invalid {
            what: "atomic inventory",
            value,
        }) => WsError::Conflict(value),
        other => other,
    }
}
fn make_point(docs: &BTreeMap<String, LoroDoc>, input: &EntryIn, reason: String) -> Result<Point> {
    for (id, d) in docs {
        if let Ok(doc @ DocId::Body(_)) = DocId::parse(id) {
            ProseReader::from_loro(doc, d)?;
        }
    }
    let book: BookId = pid("book", &input.book)?;
    let b = BorrowedBookV3::new(&docs[&book_doc(&input.book)], &book)?;
    // The entry by itself: its title is all that is read here, and reading
    // every entry of the book for it was most of what a checkpoint cost.
    let e = b
        .view()
        .entry_raw(&pid("entry", &input.entry)?)
        .ok_or_else(|| WsError::not_found("entry", &input.entry))?;
    let mut versions = versions(docs);
    versions.retain(|id, _| {
        id == &book_doc(&input.book)
            || matches!(DocId::parse(id), Ok(DocId::Body(b)) if b.entry().as_str() == input.entry)
    });
    let book_version = versions
        .remove(&book_doc(&input.book))
        .expect("book is reserved");
    let mut p = Point {
        id: EntryId::new_v7().to_string(),
        format: 1,
        book: input.book.clone(),
        entry: input.entry.clone(),
        ts: dr_store::now_ms(),
        title: e.title,
        reason,
        book_version,
        bodies: versions,
        checksum: String::new(),
        content_hash: content_hash(docs, input)?,
    };
    p.checksum = checksum(&p)?;
    Ok(p)
}
/// Write `p` into the reserved `checkpoints:<book>` copy `doc` and thin the
/// entry's automatic points there. The book document is not written.
fn save(doc: &LoroDoc, book: &BookId, p: &Point) -> Result<()> {
    let b = BorrowedCheckpoints::new(doc, book)?;
    b.txn().put_entry_checkpoint(
        &p.id,
        &serde_json::to_string(p).map_err(|e| WsError::Internal(e.to_string()))?,
    )?;
    // Apply F2's cadence/retention to automatic points only. Explicit author,
    // Agent-before-write and pre-restore recovery points are never thinned.
    let target = EntryIn {
        book: p.book.clone(),
        entry: p.entry.clone(),
    };
    let automatic: Vec<_> = points_of(b.view().entry_checkpoints(), &target)
        .filter(is_automatic)
        .collect();
    thin(&b, p, &automatic)
}
/// The points thinning looks at: the automatic ones.
fn is_automatic(p: &Point) -> bool {
    matches!(p.reason.as_str(), "periodic" | "close")
}
/// Thin `automatic`, the automatic points of `p`'s entry (`p` among them),
/// by F2's retention as of `p`'s time; `p` itself always stays.
fn thin(b: &BorrowedCheckpoints<'_>, p: &Point, automatic: &[Point]) -> Result<()> {
    let rows: Vec<_> = automatic
        .iter()
        .enumerate()
        .map(|(i, p)| (i as i64, p.ts))
        .collect();
    for index in dr_store::history::thinning_plan(&rows, p.ts) {
        let old = &automatic[index as usize];
        if old.id != p.id {
            b.txn().remove_entry_checkpoint(&old.id)?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptureReason {
    Periodic,
    Close,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct CaptureIn {
    #[serde(flatten)]
    pub target: EntryIn,
    pub reason: CaptureReason,
}
op! {
    Create="entry_snapshot.create",Write,Book,"Save a complete entry checkpoint, including retained modules and all body versions. Call before an Agent writes the entry.",fn(cx,input:EntryIn)->Point {
        create(cx, input, None)
    }
}
op! {
    CreateWithReceipt="entry_snapshot.create_with_receipt",Write,Book,"Save a complete entry checkpoint and return its exact committed versions for a guarded host write. Never infer these versions from a later observation.",fn(cx,input:EntryIn)->Created {
        create_with_receipt(cx, input, None)
    }
}
op! {
    Capture="entry_snapshot.capture",Write,Book,"Capture changed entry content periodically or on close using the existing history interval; unchanged content is skipped.",fn(cx,input:CaptureIn)->Point {
        create(cx, input.target, Some(input.reason))
    }
}
/// Whether an entry changed is decided by what it owns and nothing else:
/// its metadata and records, its parent and its own position among its
/// siblings (`BookViewV3::entry_change_state`), and the versions of its
/// bodies. Another entry created, deleted or moved beside it is not a change
/// of this one. Restoration does not read this: `restore_book` takes the
/// sibling order from the historical book itself.
fn content_hash(docs: &BTreeMap<String, LoroDoc>, input: &EntryIn) -> Result<String> {
    let book: BookId = pid("book", &input.book)?;
    let b = BorrowedBookV3::new(&docs[&book_doc(&input.book)], &book)?;
    let v = b.view();
    let id: EntryId = pid("entry", &input.entry)?;
    let state = v
        .entry_change_state(&id)
        .ok_or_else(|| WsError::not_found("entry", &input.entry))?;
    fingerprint(&state, &body_states(docs, &id))
}
/// The version of each of the entry's bodies among `docs`.
fn body_states(docs: &BTreeMap<String, LoroDoc>, entry: &EntryId) -> BTreeMap<String, String> {
    docs.iter()
        .filter(|(doc, _)| matches!(DocId::parse(doc),Ok(DocId::Body(b)) if b.entry()==entry))
        .map(|(doc, state)| (doc.clone(), frontiers_hex(&state.state_frontiers())))
        .collect()
}
fn fingerprint(state: &Value, bodies: &BTreeMap<String, String>) -> Result<String> {
    let mut value = serde_json::json!({"state":state,"bodies":bodies});
    value.sort_all_objects();
    Ok(dr_store::digest::sha256_hex(
        &serde_json::to_vec(&value).map_err(|e| WsError::Internal(e.to_string()))?,
    ))
}
/// The prose modules an entry has by its template. A checkpoint creates
/// the bodies of those that have none yet.
fn prose_modules(
    e: &m::Entry,
    templates: &BTreeMap<EntryTemplateId, m::EntryTemplate>,
) -> Vec<ModuleId> {
    e.effective_template(templates)
        .into_iter()
        .flat_map(|t| t.prose_modules().map(|m| m.id.clone()))
        .collect()
}

/// The entries of `book` an automatic capture has something to do for, in
/// tree order: all of them but those `entry_snapshot.capture` with reason
/// `close` would only look at and leave. A sweep (the last one on quitting)
/// captures these alone ([`CapturePlan::capture`], a batch per write). Each
/// write copies the whole book document to work on, which a book of
/// hundreds of entries cannot pay once per entry every time the app quits.
///
/// An entry is left out only when the command would find nothing to write:
/// every registered body has content and no default body is missing (so it
/// would create no document), and the content hash it would compute equals
/// that of the entry's latest sound checkpoint. The book and the bodies are
/// read as the command reads them, from the open holders, so operations a
/// holder could not store yet still count as a change; while the book itself
/// holds such operations every entry is due, and the commands settle them or
/// fail as before. A book that is not a v3 book has no entry checkpoints.
pub fn entries_due_for_capture(ws: &crate::Workspace, book: &str) -> Result<Vec<String>> {
    struct Row {
        entry: String,
        /// With a sound checkpoint: the entry's state now, that checkpoint's
        /// content hash and the bodies its template gives it.
        latest: Option<(Value, String, Vec<String>)>,
    }
    let id: BookId = pid("book", book)?;
    let lib = ws.library();
    let slot = match ws.book_slot(&id) {
        Ok(slot) => slot,
        Err(e) => {
            return match lib.load_copy(&book_doc(book)) {
                Ok(d) if !dr_doc::v3::is_book_doc(&d) => Ok(Vec::new()),
                _ => Err(e),
            };
        }
    };
    // A second read beside the book's: a manifest saved in between makes
    // this skip or add one call at most, and the command compares again on
    // its own reserved copies.
    let manifests = manifests(ws, &id)?;
    let (book_id, owner) = (id.clone(), book.to_owned());
    let (live, rows) = slot.handle.read(move |d| -> Result<_> {
        let b = BorrowedBookV3::new(d, &book_id)?;
        let v = b.view();
        let (entries, templates) = (v.entries_map(), v.templates_map());
        let mut latest: BTreeMap<String, Point> = BTreeMap::new();
        for (point, value) in manifests {
            // Sound for the entry it names, or not a checkpoint of any.
            let Ok(p) = serde_json::from_str::<Point>(&value) else {
                continue;
            };
            let target = EntryIn {
                book: owner.clone(),
                entry: p.entry,
            };
            let Ok(p) = checked_point(&value, &target, &point) else {
                continue;
            };
            if latest
                .get(&target.entry)
                .is_none_or(|old| newer(old, &p).is_lt())
            {
                latest.insert(target.entry, p);
            }
        }
        let rows: Vec<Row> = v
            .entry_change_states()
            .into_iter()
            .map(|(entry, state)| {
                let latest = latest.remove(entry.as_str()).and_then(|p| {
                    let defaults = prose_modules(entries.get(&entry)?, &templates)
                        .iter()
                        .map(|module| body_id(&entry, module).to_string())
                        .collect();
                    Some((state, p.content_hash, defaults))
                });
                Row {
                    entry: entry.to_string(),
                    latest,
                }
            })
            .collect();
        Ok((frontiers_hex(&d.oplog_frontiers()), rows))
    })??;
    if lib
        .head(&book_doc(book))?
        .is_none_or(|head| frontiers_hex(&head.frontiers) != live)
    {
        return Ok(rows.into_iter().map(|row| row.entry).collect());
    }
    // The raw document inventory, as `handles` reads it for one entry.
    let mut bodies: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for info in lib.docs(Some(book), None)? {
        if let Ok(DocId::Body(b)) = DocId::parse(&info.doc_id) {
            bodies
                .entry(b.entry().to_string())
                .or_default()
                .push(info.doc_id);
        }
    }
    let mut due = Vec::new();
    for row in rows {
        let unchanged = match &row.latest {
            None => false,
            Some((state, hash, defaults)) => {
                let registered = bodies.get(&row.entry).map_or(&[][..], Vec::as_slice);
                match body_versions(lib, registered) {
                    Some(versions) => {
                        defaults.iter().all(|doc| versions.contains_key(doc))
                            && fingerprint(state, &versions)? == *hash
                    }
                    None => false,
                }
            }
        };
        if !unchanged {
            due.push(row.entry);
        }
    }
    Ok(due)
}
/// The version of each of an entry's registered bodies, from its holder.
/// `None` when one has no content yet or cannot be opened: the capture
/// command initializes the first and reports the second.
fn body_versions(lib: &dr_store::Library, docs: &[String]) -> Option<BTreeMap<String, String>> {
    let mut versions = BTreeMap::new();
    for id in docs {
        let handle = lib.open_doc(id, dr_store::OpenDoc::Existing).ok()?;
        let version = handle.read(|d| frontiers_hex(&d.state_frontiers()));
        handle.close();
        versions.insert(id.clone(), version.ok()?);
    }
    Some(versions)
}

/// The entries of `book` without a sound checkpoint yet, in tree order:
/// every entry of a book just imported, seeded or synced in. Each of them is
/// due ([`entries_due_for_capture`]); unlike that, this opens no body.
pub fn entries_without_checkpoint(ws: &crate::Workspace, book: &str) -> Result<Vec<String>> {
    let id: BookId = pid("book", book)?;
    let slot = match ws.book_slot(&id) {
        Ok(slot) => slot,
        Err(e) => {
            return match ws.library().load_copy(&book_doc(book)) {
                Ok(d) if !dr_doc::v3::is_book_doc(&d) => Ok(Vec::new()),
                _ => Err(e),
            };
        }
    };
    let mut with = BTreeSet::new();
    for (point, value) in manifests(ws, &id)? {
        let Ok(p) = serde_json::from_str::<Point>(&value) else {
            continue;
        };
        let target = EntryIn {
            book: book.to_owned(),
            entry: p.entry,
        };
        if checked_point(&value, &target, &point).is_ok() {
            with.insert(target.entry);
        }
    }
    let id_ = id.clone();
    let all = slot.handle.read(move |d| -> Result<Vec<String>> {
        let b = BorrowedBookV3::new(d, &id_)?;
        Ok(b.view()
            .entries_raw()
            .into_iter()
            .map(|e| e.id.to_string())
            .collect())
    })??;
    Ok(all.into_iter().filter(|e| !with.contains(e)).collect())
}

/// The most entries one write of the automatic sweeps holds: a bounded
/// number of commits however big the book, and a bounded time each holder
/// stays reserved.
pub const CAPTURE_BATCH: usize = 64;

/// What an automatic capture reads of a book, read once for many writes
/// ([`CapturePlan::capture`]): its version, and at that version every
/// entry (the templates decide its bodies, the title goes into the
/// manifest) with its change state (`entry_change_state`, what the content
/// hash covers), and the templates. `entry_snapshot.capture` reads the same
/// for one entry, walking the whole book to find it, each time it is
/// called; the plan reads the whole book once and stays good until the
/// book's version moves.
pub struct CapturePlan {
    book: BookId,
    version: String,
    entries: BTreeMap<EntryId, (m::Entry, Value)>,
    templates: BTreeMap<EntryTemplateId, m::EntryTemplate>,
}

impl CapturePlan {
    /// One read job on the book's holder.
    pub fn read(ws: &crate::Workspace, book: &str) -> Result<Self> {
        let id: BookId = pid("book", book)?;
        let slot = ws.book_slot(&id)?;
        if !slot.is_v3() {
            return Err(WsError::invalid(format!(
                "book {book:?} is in an older format; reimport it into a new library"
            )));
        }
        let book = id.clone();
        slot.handle.read(move |d| -> Result<Self> {
            let b = BorrowedBookV3::new(d, &id)?;
            let v = b.view();
            let mut states: BTreeMap<EntryId, Value> =
                v.entry_change_states().into_iter().collect();
            let entries = v
                .entries_raw()
                .into_iter()
                .filter_map(|e| {
                    let state = states.remove(&e.id)?;
                    Some((e.id.clone(), (e, state)))
                })
                .collect();
            Ok(Self {
                book,
                version: frontiers_hex(&d.oplog_frontiers()),
                entries,
                templates: v.templates_map(),
            })
        })?
    }

    /// `entry_snapshot.capture` for several entries of the book at once:
    /// the same points, in one atomic write instead of one per entry. The
    /// book, the checkpoints document and every body of every entry are
    /// reserved together, the manifests are read once, and one SQLite
    /// transaction stores every manifest (and every default body a capture
    /// creates). It stores all of them or none: a failure, or a crash
    /// halfway, leaves no point of the batch and its entries still due, so
    /// the next sweep takes them.
    ///
    /// For each entry the outcome is what the command gives: the point it
    /// saved, or the latest one when nothing changed (or, for `Periodic`,
    /// when the latest is not 15 minutes old and no body is missing). An
    /// entry that is not in the book is left out, as the sweeps skip the
    /// command's not-found. The plan is read again first when the book has
    /// moved on since; the write itself refuses (`Conflict`, nothing stored)
    /// when the book changes between that and the reservation, as the
    /// command does. A host call, not a registered command: no Agent tool,
    /// no journal row (the command records no undo either). Keep a batch to
    /// [`CAPTURE_BATCH`] entries.
    pub fn capture(
        &mut self,
        ws: &crate::Workspace,
        entries: &[String],
        reason: CaptureReason,
    ) -> Result<BTreeMap<String, Point>> {
        use crate::registry::Op as _;
        let spec = crate::registry::registry()
            .get(Capture::NAME)
            .expect("entry_snapshot.capture is registered");
        let cx = Cx::new(ws, &Actor::User, spec);
        let book = self.book.to_string();
        let s = cx.book_v3(&book)?;
        if s.handle.read(|d| frontiers_hex(&d.oplog_frontiers()))? != self.version {
            *self = Self::read(ws, &book)?;
        }
        let mut found: Vec<&(m::Entry, Value)> = Vec::new();
        for e in entries {
            if let Some(entry) = self.entries.get(&pid::<EntryId>("entry", e)?) {
                found.push(entry);
            }
        }
        if found.is_empty() {
            return Ok(BTreeMap::new());
        }
        // The raw document inventory, once (`handles` reads it per entry).
        let mut registered: BTreeMap<String, Vec<dr_store::DocInfo>> = BTreeMap::new();
        for info in ws.library().docs(Some(&book), None)? {
            if let Ok(DocId::Body(b)) = DocId::parse(&info.doc_id) {
                registered
                    .entry(b.entry().to_string())
                    .or_default()
                    .push(info);
            }
        }
        let mut hs = vec![s.handle.clone()];
        let mut fresh: Vec<AtomicNewDocument> = Vec::new();
        // Per entry: its bodies (reserved or new), and the default bodies the
        // capture creates, each with the template body it copies.
        let mut bodies: BTreeMap<&EntryId, Vec<String>> = BTreeMap::new();
        let mut defaults: BTreeMap<&EntryId, Vec<(DocId, Option<DocId>)>> = BTreeMap::new();
        let mut sources: BTreeMap<String, Option<DocHandle>> = BTreeMap::new();
        for (e, _) in &found {
            let own = bodies.entry(&e.id).or_default();
            let mut missing = false;
            for info in registered.remove(e.id.as_str()).unwrap_or_default() {
                own.push(info.doc_id.clone());
                match ws
                    .library()
                    .open_doc(&info.doc_id, dr_store::OpenDoc::Existing)
                {
                    Ok(h) => hs.push(h),
                    Err(dr_store::StoreError::NotFound(_)) => {
                        missing = true;
                        let doc = DocId::parse(&info.doc_id)
                            .map_err(|e| WsError::invalid(e.to_string()))?;
                        fresh.push(AtomicNewDocument {
                            id: info.doc_id,
                            kind: info.kind,
                            genesis: dr_doc::prose::genesis(&doc),
                            pre_registered: true,
                        })
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            let template = e.effective_template(&self.templates);
            let mut made = Vec::new();
            for mid in prose_modules(e, &self.templates) {
                let doc = body_id(&e.id, &mid);
                if own.contains(&doc.to_string()) {
                    continue;
                }
                let source = match template
                    .map(|t| template_doc(&s.book, &t.id, &mid))
                    .transpose()?
                {
                    Some(d) => {
                        let key = d.to_string();
                        if !sources.contains_key(&key) {
                            let handle = if ws.library().doc_info(&key)?.is_some() {
                                owns(&cx, &s, &d)?;
                                match ws.library().open_doc(&key, dr_store::OpenDoc::Existing) {
                                    Ok(h) => Some(h),
                                    Err(dr_store::StoreError::NotFound(_)) => None,
                                    Err(e) => return Err(e.into()),
                                }
                            } else {
                                None
                            };
                            sources.insert(key.clone(), handle);
                        }
                        sources[&key].as_ref().map(|_| d)
                    }
                    None => None,
                };
                own.push(doc.to_string());
                made.push((doc.clone(), source));
                fresh.push(AtomicNewDocument {
                    id: doc.to_string(),
                    kind: doc.kind().prefix().into(),
                    genesis: dr_doc::prose::genesis(&doc),
                    pre_registered: false,
                });
            }
            if missing || !made.is_empty() {
                defaults.insert(&e.id, made);
            }
        }
        hs.extend(sources.into_values().flatten());
        hs.push(
            checkpoints_slot(ws, &s.book, true)?
                .ok_or_else(|| WsError::Internal("checkpoints document was not created".into()))?
                .handle
                .clone(),
        );
        let prefixes: Vec<String> = found
            .iter()
            .map(|(e, _)| format!("body:{}/", e.id))
            .collect();
        let scopes: Vec<AtomicScope<'_>> = prefixes.iter().map(|p| scope(&book, p)).collect();
        let faults = cx.faults();
        let version = &self.version;
        DocHandle::atomic_scoped_many(&hs, Origin::Command, &scopes, &fresh, |docs| {
            // The plan is the book as reserved: the same version.
            if frontiers_hex(&docs[&book_doc(&book)].oplog_frontiers()) != *version {
                return Err(WsError::Conflict(
                    "entry changed while preparing checkpoint".into(),
                ));
            }
            let points = BorrowedCheckpoints::new(&docs[&checkpoints_doc(&book)], &s.book)?;
            // Each entry's sound points, the manifests read once.
            let asked: BTreeSet<String> = found.iter().map(|(e, _)| e.id.to_string()).collect();
            let mut known: BTreeMap<String, Vec<Point>> = BTreeMap::new();
            for (point, value) in points.view().entry_checkpoints() {
                let Ok(p) = serde_json::from_str::<Point>(&value) else {
                    continue;
                };
                if !asked.contains(&p.entry) {
                    continue;
                }
                let target = EntryIn {
                    book: book.clone(),
                    entry: p.entry,
                };
                if let Ok(p) = checked_point(&value, &target, &point) {
                    known.entry(target.entry).or_default().push(p);
                }
            }
            let mut out = BTreeMap::new();
            for (e, state) in &found {
                let target = EntryIn {
                    book: book.clone(),
                    entry: e.id.to_string(),
                };
                let mut automatic = known.remove(&target.entry).unwrap_or_default();
                let latest = automatic.iter().max_by(|a, b| newer(a, b)).cloned();
                let made = defaults.get(&e.id);
                if made.is_none()
                    && matches!(reason, CaptureReason::Periodic)
                    && latest.as_ref().is_some_and(|p| {
                        !dr_store::history::periodic_due(Some(p.ts), dr_store::now_ms())
                    })
                {
                    out.insert(target.entry, latest.expect("checked"));
                    continue;
                }
                for (doc, source) in made.into_iter().flatten() {
                    if let Some(source) = source {
                        let source =
                            ProseReader::from_loro(source.clone(), &docs[&source.to_string()])?;
                        dr_doc::prose::BorrowedProse::new(&docs[&doc.to_string()], doc)?
                            .txn()
                            .insert_copy(0, &source.view())?;
                    }
                    docs[&doc.to_string()].commit();
                    faults.check("snapshot_create_after_body")?;
                }
                let own: Vec<(&String, &LoroDoc)> =
                    bodies[&e.id].iter().map(|id| (id, &docs[id])).collect();
                let p = batch_point(
                    &docs[&book_doc(&book)],
                    &own,
                    &target,
                    e.title.clone(),
                    state,
                    reason,
                )?;
                if latest
                    .as_ref()
                    .is_some_and(|old| old.content_hash == p.content_hash)
                {
                    out.insert(target.entry, latest.expect("checked"));
                    continue;
                }
                points.txn().put_entry_checkpoint(
                    &p.id,
                    &serde_json::to_string(&p).map_err(|e| WsError::Internal(e.to_string()))?,
                )?;
                automatic.retain(is_automatic);
                automatic.push(p.clone());
                thin(&points, &p, &automatic)?;
                faults.check("snapshot_create_after_manifest")?;
                out.insert(target.entry, p);
            }
            for doc in docs.values() {
                doc.commit();
            }
            Ok(out)
        })
        .map_err(inventory_error)
    }
}

/// [`CapturePlan::capture`] with a plan of its own, for one write.
pub fn capture_entries(
    ws: &crate::Workspace,
    book: &str,
    entries: &[String],
    reason: CaptureReason,
) -> Result<BTreeMap<String, Point>> {
    CapturePlan::read(ws, book)?.capture(ws, entries, reason)
}
/// [`make_point`] for one entry of a batch: the same manifest, from the
/// entry's state (`entry_change_state`) and title read once for the batch,
/// and its own bodies among the batch's documents.
fn batch_point(
    book: &LoroDoc,
    bodies: &[(&String, &LoroDoc)],
    input: &EntryIn,
    title: String,
    state: &Value,
    reason: CaptureReason,
) -> Result<Point> {
    for (id, d) in bodies {
        if let Ok(doc @ DocId::Body(_)) = DocId::parse(id) {
            ProseReader::from_loro(doc, d)?;
        }
    }
    let at = |state: bool| -> BTreeMap<String, String> {
        bodies
            .iter()
            .map(|(id, d)| {
                let f = if state {
                    d.state_frontiers()
                } else {
                    d.oplog_frontiers()
                };
                ((*id).clone(), frontiers_hex(&f))
            })
            .collect()
    };
    let mut p = Point {
        id: EntryId::new_v7().to_string(),
        format: 1,
        book: input.book.clone(),
        entry: input.entry.clone(),
        ts: dr_store::now_ms(),
        title,
        reason: match reason {
            CaptureReason::Periodic => "periodic".into(),
            CaptureReason::Close => "close".into(),
        },
        book_version: frontiers_hex(&book.oplog_frontiers()),
        bodies: at(false),
        checksum: String::new(),
        content_hash: fingerprint(state, &at(true))?,
    };
    p.checksum = checksum(&p)?;
    Ok(p)
}
fn create(cx: &Cx<'_>, input: EntryIn, automatic: Option<CaptureReason>) -> Result<Point> {
    Ok(create_with_receipt(cx, input, automatic)?.point)
}
fn create_with_receipt(
    cx: &Cx<'_>,
    input: EntryIn,
    automatic: Option<CaptureReason>,
) -> Result<Created> {
    let s = cx.book_v3(&input.book)?;
    let (book, entry) = (s.book.clone(), pid("entry", &input.entry)?);
    let (version, e, templates) = s.handle.read(move |d| -> Result<_> {
        let b = BorrowedBookV3::new(d, &book)?;
        // The entry by itself (its template decides its bodies); the name
        // conflicts `entry` resolves over the whole book are not used.
        let e = b
            .view()
            .entry_raw(&entry)
            .ok_or_else(|| WsError::not_found("entry", entry.to_string()))?;
        Ok((
            frontiers_hex(&d.oplog_frontiers()),
            e,
            b.view().templates_map(),
        ))
    })??;
    let (mut hs, mut fresh) = handles(cx, &s, &input.entry)?;
    let existing: BTreeSet<_> = hs.iter().map(|h| h.doc_id().to_owned()).collect();
    // Reserved with the others, so the manifest lands in the same SQLite
    // transaction as any default body this creates; not among `existing`:
    // no caller reads it or guards on it.
    hs.push(
        checkpoints_slot(cx.workspace(), &s.book, true)?
            .ok_or_else(|| WsError::Internal("checkpoints document was not created".into()))?
            .handle
            .clone(),
    );
    let mut defaults = Vec::new();
    let template = e.effective_template(&templates);
    for mid in prose_modules(&e, &templates) {
        let doc = body_id(&e.id, &mid);
        if existing.contains(&doc.to_string()) || fresh.iter().any(|n| n.id == doc.to_string()) {
            continue;
        }
        let source = template
            .map(|t| template_doc(&s.book, &t.id, &mid))
            .transpose()?;
        let source = match source {
            Some(d) if cx.workspace().library().doc_info(&d.to_string())?.is_some() => {
                owns(cx, &s, &d)?;
                match cx
                    .workspace()
                    .library()
                    .open_doc(&d.to_string(), dr_store::OpenDoc::Existing)
                {
                    Ok(h) => {
                        hs.push(h);
                        Some(d)
                    }
                    Err(dr_store::StoreError::NotFound(_)) => None,
                    Err(e) => return Err(e.into()),
                }
            }
            _ => None,
        };
        defaults.push((doc.clone(), source));
        fresh.push(AtomicNewDocument {
            id: doc.to_string(),
            kind: doc.kind().prefix().into(),
            genesis: dr_doc::prose::genesis(&doc),
            pre_registered: false,
        });
    }
    let prefix = format!("body:{}/", input.entry);
    let p = DocHandle::atomic_scoped(
        &hs,
        Origin::Command,
        scope(&input.book, &prefix),
        &fresh,
        |docs| -> Result<Created> {
            let observed = docs
                .iter()
                .filter(|(id, _)| existing.contains(*id))
                .map(|(id, d)| (id.clone(), d.clone()))
                .collect();
            cx.check_atomic_guards(&observed)?;
            for (id, doc) in docs {
                if matches!(DocId::parse(id), Ok(DocId::Template(_))) {
                    cx.check_atomic_read_guard(id, doc)?;
                }
            }
            if frontiers_hex(&docs[&book_doc(&input.book)].oplog_frontiers()) != version {
                return Err(WsError::Conflict(
                    "entry changed while preparing checkpoint".into(),
                ));
            }
            let current = BorrowedCheckpoints::new(&docs[&checkpoints_doc(&input.book)], &s.book)?;
            let latest = points_of(current.view().entry_checkpoints(), &input).max_by(newer);
            if fresh.is_empty()
                && matches!(automatic, Some(CaptureReason::Periodic))
                && latest.as_ref().is_some_and(|p| {
                    !dr_store::history::periodic_due(Some(p.ts), dr_store::now_ms())
                })
            {
                return Ok(created(docs, latest.expect("checked")));
            }
            for (doc, source) in &defaults {
                if let Some(source) = source {
                    let source =
                        ProseReader::from_loro(source.clone(), &docs[&source.to_string()])?;
                    dr_doc::prose::BorrowedProse::new(&docs[&doc.to_string()], doc)?
                        .txn()
                        .insert_copy(0, &source.view())?;
                }
                docs[&doc.to_string()].commit();
                cx.faults().check("snapshot_create_after_body")?;
            }
            let reason = match automatic {
                Some(CaptureReason::Periodic) => "periodic".into(),
                Some(CaptureReason::Close) => "close".into(),
                None => cx.actor().store_origin().to_string(),
            };
            let p = make_point(docs, &input, reason)?;
            if automatic.is_some()
                && latest
                    .as_ref()
                    .is_some_and(|old| old.content_hash == p.content_hash)
            {
                return Ok(created(docs, latest.expect("checked")));
            }
            save(&docs[&checkpoints_doc(&input.book)], &s.book, &p)?;
            cx.faults().check("snapshot_create_after_manifest")?;
            Ok(created(docs, p))
        },
    )
    .map_err(inventory_error)?;
    cx.undo_nothing();
    cx.follows_prose();
    Ok(p)
}
op! {
    List="entry_snapshot.list",Read,Shared,"List complete checkpoints of one entry, newest first.",fn(cx,input:EntryIn)->Vec<Point> {
        let s = cx.book_v3(&input.book)?;
        let mut out = Vec::new();
        for (id, value) in manifests(cx.workspace(), &s.book)? {
            let owner:Value=serde_json::from_str(&value).map_err(|e|WsError::invalid(format!("damaged checkpoint {id}: {e}")))?;
            let entry=owner.get("entry").and_then(Value::as_str).ok_or_else(||WsError::invalid(format!("checkpoint {id} has no owner")))?;
            if entry==input.entry {out.push(checked_point(&value, &input, &id)?);}
        }
        out.sort_by(|a, b| b.ts.cmp(&a.ts).then(b.id.cmp(&a.id)));
        Ok(out)
    }
}
fn fields(s: &dr_doc::v3::EntrySnapshotV3) -> Result<BTreeMap<String, Value>> {
    s.keys()
        .into_iter()
        .map(|k| {
            let v =
                serde_json::to_value(s.field(&k)).map_err(|e| WsError::Internal(e.to_string()))?;
            Ok((k, v))
        })
        .collect()
}
fn load_point(cx: &Cx<'_>, p: &Point) -> Result<BTreeMap<String, LoroDoc>> {
    let lib = cx.workspace().library();
    let mut out = BTreeMap::new();
    for (id, version) in
        std::iter::once((book_doc(&p.book), p.book_version.clone())).chain(p.bodies.clone())
    {
        let info = lib
            .doc_info(&id)?
            .ok_or_else(|| WsError::not_found("checkpoint document", &id))?;
        if info.book_id.as_deref() != Some(&p.book) {
            return Err(WsError::invalid(
                "checkpoint document belongs to another book",
            ));
        }
        out.insert(
            id.clone(),
            lib.load_copy_at(&id, &frontiers_from_hex(&version)?)?,
        );
    }
    let target = EntryIn {
        book: p.book.clone(),
        entry: p.entry.clone(),
    };
    if !checkpoint_history_matches(&out, &target, &p.content_hash)? {
        return Err(WsError::invalid(
            "checkpoint content does not match its manifest",
        ));
    }
    Ok(out)
}
op! {
    Preview="entry_snapshot.preview",Read,Shared,"Read all historical entry content and current version guards for an atomic restore.",fn(cx,input:PointIn)->PreviewOut {
        let s = cx.book_v3(&input.target.book)?;
        let p = point(cx, &s, &input)?;
        let old = load_point(cx, &p)?;
        let b = BorrowedBookV3::new(&old[&book_doc(&p.book)], &s.book)?;
        let view = b.view();
        let id: EntryId = pid("entry", &p.entry)?;
        let e = view.entry(&id).ok_or_else(|| WsError::not_found("checkpoint entry", &p.entry))?;
        let metadata = fields(&view.entry_snapshot(&id).expect("entry exists"))?;
        let mut records = BTreeMap::new();
        for (c, rows) in view.entry_owned_records(&id) {
            records.insert(c.root().to_string(), rows.into_iter().map(|(id, s)| Ok((id, fields(&s)?))).collect::<Result<_>>()?);
        }
        let mut bodies = Vec::new();
        for id in p.bodies.keys() {
            let doc = DocId::parse(id).map_err(|e| WsError::invalid(e.to_string()))?;
            let text=dr_text::plain_text(&ProseReader::from_loro(doc, &old[id])?.view());
            bodies.push(BodyPreview { doc: id.clone(), text, raw_state: dr_doc::v3::raw_document_state(&old[id])? });
        }
        let hs = initialized_handles(cx, &s, &p.entry)?;
        let prefix = format!("body:{}/", p.entry);
        let expected = DocHandle::atomic_scoped(&hs, Origin::Command, scope(&p.book, &prefix), &[], |docs| -> Result<_> { Ok(versions(docs)) }).map_err(inventory_error)?;
        let template_metadata=e.template.as_ref().and_then(|id|view.map_snapshot(CollectionV3::Templates,id.as_str())).map(|s|fields(&s)).transpose()?;
        let template = e.effective_template(&view.templates_map()).cloned().map(convert).transpose()?;
        let raw_state=view.entry_owned_raw_state(&id).expect("entry exists");
        Ok(PreviewOut { point: p, metadata, raw_state, records, template, template_metadata, bodies, expected })
    }
}

op! {
    Restore="entry_snapshot.restore",Write,Book,"Atomically restore all owned content of one entry with required version guards, preserving a complete pre-restore checkpoint.",fn(cx,input:RestoreIn)->Restored {
        if *cx.actor() != Actor::User { return Err(WsError::invalid("entry snapshot restoration is an author operation")); }
        let s = cx.book_v3(&input.point.target.book)?;
        let p = point(cx, &s, &input.point)?;
        let old = load_point(cx, &p)?; // Validate every historical frontier before any write.
        let mut hs = initialized_handles(cx, &s, &p.entry)?;
        let points = checkpoints_doc(&p.book);
        hs.push(
            checkpoints_slot(cx.workspace(), &s.book, true)?
                .ok_or_else(|| WsError::Internal("checkpoints document was not created".into()))?
                .handle
                .clone(),
        );
        let faults = cx.faults();
        let prefix = format!("body:{}/", p.entry);
        let (result, linked) = DocHandle::atomic_scoped(&hs, Origin::Command, scope(&p.book, &prefix), &[], |docs| -> Result<(Restored, Vec<String>)> {
            let guarded: BTreeMap<_, _> = docs.iter().filter(|(id, _)| **id != points).map(|(id, d)| (id.clone(), d.clone())).collect();
            cx.check_atomic_guards(&guarded)?;
            if versions(docs) != input.expected { return Err(WsError::Conflict("entry changed since preview; read a new preview".into())); }
            // The point itself must still be there, as it was read: the book's
            // version no longer says so now that manifests live beside it.
            let stored = BorrowedCheckpoints::new(&docs[&points], &s.book)?.view().entry_checkpoints();
            if !stored.iter().any(|(id, value)| *id == input.point.point && checked_point(value, &input.point.target, id).is_ok_and(|q| q.checksum == p.checksum)) {
                return Err(WsError::Conflict("checkpoint was removed or changed since preview".into()));
            }
            // Every historic body must still be present; a purged document is
            // not silently recreated with another identity/history.
            if p.bodies.keys().any(|id| !docs.contains_key(id)) { return Err(WsError::invalid("checkpoint body is missing")); }
            let before = make_point(docs, &input.point.target, "restore".into())?;
            restore_book(&docs[&book_doc(&p.book)], &old[&book_doc(&p.book)], &s.book, &p.entry)?;
            faults.check("snapshot_after_book")?;
            let mut linked = Vec::new();
            for (id, d) in docs.iter().filter(|(id, _)| matches!(DocId::parse(id), Ok(DocId::Body(_)))) {
                if let Some(at) = p.bodies.get(id) {
                    let doc = DocId::parse(id).map_err(|e| WsError::invalid(e.to_string()))?;
                    // Both readers materialize the same known empty `embeds`
                    // root without an operation. Unknown roots stay exact.
                    ProseReader::from_loro(doc.clone(), &old[id])?;
                    ProseReader::from_loro(doc, d)?;
                    d.revert_to(&frontiers_from_hex(at)?)?;
                    if dr_doc::v3::raw_document_state(d)? != dr_doc::v3::raw_document_state(&old[id])? {
                        return Err(WsError::invalid("body history cannot be restored without changing retained container identities"));
                    }
                    linked.extend(relink_comments(&docs[&book_doc(&p.book)], &s.book, id, d, &old[id])?);
                } else {
                    // Body added since this checkpoint: clear it while keeping
                    // its identity/history and the pre-restore content above.
                    let doc = DocId::parse(id).map_err(|e| WsError::invalid(e.to_string()))?;
                    let genesis = LoroDoc::new();
                    genesis.import(&dr_doc::prose::genesis(&doc))?;
                    ProseReader::from_loro(doc, &genesis)?;
                    d.revert_to(&genesis.oplog_frontiers())?;
                    if dr_doc::v3::raw_document_state(d)? != dr_doc::v3::raw_document_state(&genesis)? {
                        return Err(WsError::invalid("later body cannot be cleared without changing retained data"));
                    }
                }
                faults.check("snapshot_after_body")?;
            }
            save(&docs[&points], &s.book, &before)?;
            for d in docs.values() { d.commit(); }
            Ok((Restored { before: before.id, versions: versions(docs) }, linked))
        }).map_err(inventory_error)?;
        for id in &linked {
            cx.effect(EffectAction::Updated, "comment", id, None);
        }
        cx.effect(EffectAction::Restored, "entry", &p.entry, None);
        cx.undo_with(Invocation::new("entry_snapshot.restore", RestoreIn { point: PointIn { target: input.point.target, point: result.before.clone() }, expected: result.versions.clone() }));
        Ok(result)
    }
}

/// Puts the comments in the prose `doc` back on the words they were on
/// `then`: words deleted since come back as new characters, which no stored
/// anchor knows. `now` reads as `then` does, so a place in one is the same
/// place in the other. Returns the comments written.
fn relink_comments(
    book_now: &LoroDoc,
    book: &BookId,
    doc: &str,
    now: &LoroDoc,
    then: &LoroDoc,
) -> Result<Vec<String>> {
    let doc = DocId::parse(doc).map_err(|e| WsError::invalid(e.to_string()))?;
    let DocId::Body(body) = &doc else {
        return Ok(Vec::new());
    };
    let b = BorrowedBookV3::new(book_now, book)?;
    let comments = b.view().comments();
    let (now, then) = (
        ProseReader::from_loro(doc.clone(), now)?,
        ProseReader::from_loro(doc.clone(), then)?,
    );
    let mut linked = Vec::new();
    for c in comments {
        let here = c.target.as_ref().is_some_and(|t| {
            t.kind == dr_model::kind::EntityKind::Entry && t.id == body.entry().as_str()
        }) && c.target_module.as_ref() == Some(body.module());
        let Some(anchor) = c
            .anchor
            .as_ref()
            .filter(|_| here)
            .and_then(dr_doc::Anchor::decode)
        else {
            continue;
        };
        let Some(was) = then.view().resolve(&anchor).filter(|r| !r.collapsed) else {
            continue;
        };
        let same = |r: dr_doc::Resolved| !r.collapsed && r.range == was.range;
        if now.view().resolve(&anchor).is_some_and(same) {
            continue;
        }
        if let Some(anchor) = now.view().anchor(was.range) {
            b.txn().comment(&c.id)?.anchor(Some(&anchor))?;
            linked.push(c.id.to_string());
        }
    }
    Ok(linked)
}

fn restore_book(now: &LoroDoc, old: &LoroDoc, book: &BookId, entry: &str) -> Result<()> {
    let old = BorrowedBookV3::new(old, book)?;
    let ov = old.view();
    let id: EntryId = pid("entry", entry)?;
    let e = ov
        .entry(&id)
        .ok_or_else(|| WsError::not_found("checkpoint entry", entry))?;
    let b = BorrowedBookV3::new(now, book)?;
    let current = b.view();
    // Never resurrect a purged entry through history.
    if current.entry(&id).is_none() {
        return Err(WsError::not_found("entry", entry));
    }
    let before = current.graph();
    let mut entries = before.entries.clone();
    // Where the entry lived then can no longer hold it: gone from the book,
    // in Recently Deleted, or with its level switch off (author, 2026-11-23);
    // or it is still there but lives below the entry now, so moving back
    // would make a cycle (author, 2026-11-24, S2). It then stays where it
    // lives now, in its current place among its siblings, and the rest of
    // the point is restored.
    let stays = e.parent.as_ref().is_some_and(|p| {
        m::check_parent_is_level(Some(p), &entries).is_err()
            || m::check_entry_move(&entries, &id, Some(p)).is_err()
    });
    let parent = if stays {
        let here = entries
            .get(&id)
            .ok_or_else(|| WsError::not_found("entry", entry))?;
        // Staying must not bring the entry back from Recently Deleted under
        // an entry that cannot hold it either: refused as before.
        if here.is_trashed() && !e.is_trashed() {
            m::check_parent_is_level(here.parent.as_ref(), &entries)?;
        }
        here.parent.clone()
    } else {
        m::check_entry_move(&entries, &id, e.parent.as_ref())?;
        e.parent.clone()
    };
    entries.insert(
        id.clone(),
        m::Entry {
            parent: parent.clone(),
            ..e.clone()
        },
    );
    if !e.is_level()
        && entries
            .values()
            .any(|c| !c.is_trashed() && c.parent.as_ref() == Some(&id))
    {
        return Err(WsError::invalid(
            "restoration would leave entries under an entry whose switch is off",
        ));
    }
    let want = ov.entry_owned_records(&id);
    let have = current.entry_owned_records(&id);
    // What the point names that the book no longer has at all (deleted for
    // good, or never in it): a membership with such an entry at its other
    // end is not written back, nor a primary host that is one; both stay as
    // they are now (author, 2026-11-24, S2). An entry in Recently Deleted,
    // or one that takes no entries from elsewhere now, can come back, and
    // what names it is written back as before.
    let gone = |x: &EntryId| !entries.contains_key(x);
    let kept: BTreeSet<(CollectionV3, String)> = want
        .get(&CollectionV3::Memberships)
        .into_iter()
        .flat_map(|rows| rows.keys())
        .filter(|key| {
            m::Membership::parse_key(key)
                .is_some_and(|(host, member)| [host, member].iter().any(|x| *x != id && gone(x)))
        })
        .map(|key| (CollectionV3::Memberships, key.clone()))
        .collect();
    let keep_primary = e.primary.as_ref().is_some_and(gone);
    for (c, rows) in &want {
        for key in rows.keys() {
            if !kept.contains(&(*c, key.clone()))
                && !have[c].contains_key(key)
                && current.map_snapshot(*c, key).is_some()
            {
                return Err(WsError::Conflict(format!(
                    "record now belongs to another entry: {key}"
                )));
            }
        }
    }
    // The kept parts as they are now, for the check after the writes.
    let kept_now = (!kept.is_empty() || keep_primary)
        .then(|| current.entry_owned_raw_state(&id).expect("current entry"));
    let mut txn = b.txn();
    txn.restore_entry_owned_at_except(&id, &ov, &kept, keep_primary)?;
    // An entry that stays is not moved: its tree node keeps its parent and
    // its own position key (restoring owned content never touches the tree).
    if !stays {
        // Restore sibling order relative to surviving historical neighbours.
        let siblings: Vec<_> = current
            .entries_raw()
            .into_iter()
            .filter(|x| x.parent == e.parent && x.id != id)
            .map(|x| x.id)
            .collect();
        let historical: Vec<_> = ov
            .entries_raw()
            .into_iter()
            .filter(|x| x.parent == e.parent)
            .map(|x| x.id)
            .collect();
        let pos = historical.iter().position(|x| x == &id).unwrap_or(0);
        let index = historical[..pos]
            .iter()
            .rev()
            .find_map(|x| siblings.iter().position(|s| s == x).map(|i| i + 1))
            .or_else(|| {
                historical[pos + 1..]
                    .iter()
                    .find_map(|x| siblings.iter().position(|s| s == x))
            })
            .unwrap_or(pos.min(siblings.len()));
        txn.entries().move_to_at(&id, e.parent.as_ref(), index)?;
    }
    let view = txn.view();
    changes_ok(&before, &view.graph())?;
    let mut want = ov.entry_owned_raw_state(&id).expect("historical entry");
    let mut got = view.entry_owned_raw_state(&id).expect("restored entry");
    // Other entries keep their current positions. Their ids in the sibling
    // inventory are not part of this entry's owned metadata or records.
    want.as_object_mut().expect("raw object").remove("siblings");
    got.as_object_mut().expect("raw object").remove("siblings");
    // Where it lives is the plan above: the historical place, or where it
    // lives now when that place is gone. The memberships and primary host
    // kept above are as they are now. Everything else is the point's.
    want["parent"] = serde_json::to_value(&parent).map_err(|e| WsError::Internal(e.to_string()))?;
    if let Some(kept_now) = &kept_now {
        let mut keep = |path: [&str; 3]| {
            let [group, root, key] = path;
            let slot = &mut want[group][root];
            match kept_now[group][root].get(key) {
                Some(value) => slot[key] = value.clone(),
                None => {
                    if let Some(map) = slot.as_object_mut() {
                        map.remove(key);
                    }
                }
            }
        };
        for (c, key) in &kept {
            keep(["records", c.root(), key.as_str()]);
        }
        if keep_primary {
            keep(["metadata", "map", "primary"]);
        }
    }
    if want != got {
        return Err(WsError::invalid(
            "entry history cannot be restored without changing retained container identities",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Workspace;
    use serde_json::json;

    /// A new novel book with chapters `a`, `b`, `c`, `d` in its manuscript.
    struct Shelf {
        _dir: tempfile::TempDir,
        ws: Workspace,
        book: String,
        manuscript: String,
        chapters: BTreeMap<&'static str, String>,
    }
    fn shelf() -> Shelf {
        shelf_with(crate::WorkspaceOptions::default())
    }
    fn shelf_with(options: crate::WorkspaceOptions) -> Shelf {
        let dir = tempfile::tempdir().unwrap();
        let lib = dr_store::Library::open(dir.path(), crate::library_options("test")).unwrap();
        let ws = Workspace::open(lib, options).unwrap();
        let out = |name: &str, input: Value| ws.call(&Actor::User, name, input).unwrap();
        let book = out("project.create", json!({"name":"Synthetic checkpoints"}))["output"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let manuscript = out("entry.list", json!({"book":book,"all":true}))["output"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["template"] == "tpl-manuscript")
            .expect("the manuscript")["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut s = Shelf {
            _dir: dir,
            ws,
            book,
            manuscript,
            chapters: BTreeMap::new(),
        };
        for name in ["a", "b", "c", "d"] {
            let id = s.chapter(name);
            s.chapters.insert(name, id);
        }
        s
    }
    impl Shelf {
        fn out(&self, name: &str, input: Value) -> Value {
            self.ws.call(&Actor::User, name, input).unwrap()["output"].clone()
        }
        fn id(&self, name: &str) -> &str {
            &self.chapters[name]
        }
        /// A chapter at the end of the manuscript.
        fn chapter(&self, title: &str) -> String {
            self.out(
                "entry.create",
                json!({"book":self.book,"title":title,"parent":self.manuscript,"template":"tpl-chapter"}),
            )["id"]
                .as_str()
                .unwrap()
                .to_owned()
        }
        fn move_to(&self, name: &str, parent: Option<&str>, index: usize) {
            self.out(
                "entry.move",
                json!({"book":self.book,"id":self.id(name),"parent":parent,"index":index}),
            );
        }
        /// The automatic checkpoint a quit saves or finds.
        fn close(&self, entry: &str) -> String {
            self.out(
                "entry_snapshot.capture",
                json!({"book":self.book,"entry":entry,"reason":"close"}),
            )["id"]
                .as_str()
                .unwrap()
                .to_owned()
        }
        fn points(&self, entry: &str) -> usize {
            self.out(
                "entry_snapshot.list",
                json!({"book":self.book,"entry":entry}),
            )
            .as_array()
            .unwrap()
            .len()
        }
        /// The titles under `parent`, in manuscript order.
        fn order(&self, parent: Option<&str>) -> String {
            self.out("entry.list", json!({"book":self.book,"all":true}))
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["parent"].as_str() == parent && e["template"] == "tpl-chapter")
                .map(|e| e["title"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
                .join(" ")
        }
        fn restore(&self, name: &str, point: &str) {
            let target = json!({"book":self.book,"entry":self.id(name),"point":point});
            let preview = self.out("entry_snapshot.preview", target.clone());
            let mut input = target;
            input["expected"] = preview["expected"].clone();
            self.out("entry_snapshot.restore", input);
        }
        fn point(&self, name: &str, point: &str) -> Value {
            json!({"book":self.book,"entry":self.id(name),"point":point})
        }
        /// A checkpoint of chapter `name` as it is stored.
        fn stored(&self, name: &str, point: &str) -> Point {
            let all: Vec<Point> = serde_json::from_value(self.out(
                "entry_snapshot.list",
                json!({"book":self.book,"entry":self.id(name)}),
            ))
            .unwrap();
            all.into_iter().find(|p| p.id == point).expect("the point")
        }
        /// Put `p` where the manifest of that id is stored, with the checksum
        /// its fields give. A raw write: no command rewrites a checkpoint.
        fn store(&self, mut p: Point) -> Point {
            p.checksum = checksum(&p).unwrap();
            let (id, manifest) = (p.id.clone(), serde_json::to_string(&p).unwrap());
            self.ws
                .library()
                .open_doc(&checkpoints_doc(&self.book), dr_store::OpenDoc::Existing)
                .unwrap()
                .write(dr_store::Origin::User, move |d| {
                    d.get_map("entry_checkpoints")
                        .insert(&id, manifest)
                        .unwrap();
                })
                .unwrap();
            p
        }
        /// What a restore of chapter `b` puts back: its place, title and text.
        fn b(&self) -> (String, Value, Value) {
            let entry = self.out("entry.get", json!({"book":self.book,"id":self.id("b")}));
            let text = self.out(
                "module.read_prose",
                json!({"book":self.book,"owner":self.id("b"),"module":"mod-prose"}),
            )["paragraphs"]
                .clone();
            (
                self.order(Some(&self.manuscript)),
                json!([entry["title"], entry["parent"]]),
                text,
            )
        }
        /// Chapter `b` renamed, rewritten and moved to the end.
        fn change_b(&self, text: &str) {
            self.out(
                "entry.update",
                json!({"book":self.book,"id":self.id("b"),"title":text}),
            );
            self.out(
                "module.set_prose",
                json!({"book":self.book,"owner":self.id("b"),"module":"mod-prose","paragraphs":[{"text":text}]}),
            );
            self.move_to("b", Some(&self.manuscript), 3);
        }
    }

    #[test]
    fn a_sibling_created_moved_trashed_or_removed_earns_an_entry_no_checkpoint() {
        let s = shelf();
        let first: BTreeMap<_, _> = ["a", "b", "c"]
            .into_iter()
            .map(|name| (name, s.close(s.id(name))))
            .collect();
        let unchanged = |step: &str, names: &[&str]| {
            for name in names {
                assert_eq!(s.close(s.id(name)), first[name], "{name} after {step}");
                assert_eq!(s.points(s.id(name)), 1, "{name} after {step}");
            }
        };
        let e = s.chapter("e");
        unchanged("a sibling was created", &["a", "b", "c"]);
        s.move_to("c", Some(&s.manuscript), 0);
        assert_eq!(s.order(Some(&s.manuscript)), "c a b d e");
        unchanged("a sibling moved in front", &["a", "b"]);
        assert_ne!(s.close(s.id("c")), first["c"], "the mover itself changed");
        s.out("entry.trash", json!({"book":s.book,"id":e}));
        unchanged("a sibling was trashed", &["a", "b"]);
        s.move_to("d", None, 0);
        unchanged("a sibling left for another parent", &["a", "b"]);
        // A creation undone, and a sibling's node deleted from the tree
        // outright (no command does that today; another device's purge
        // arriving by sync would).
        let f = s.chapter("f");
        unchanged("another sibling was created", &["a", "b"]);
        s.ws.undo(&Actor::User).unwrap().expect("the creation");
        let listed = |id: &str| {
            s.out(
                "entry.list",
                json!({"book":s.book,"all":true,"trashed":true}),
            )
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["id"] == id)
        };
        assert!(!s.order(Some(&s.manuscript)).contains('f'));
        unchanged("a sibling's creation was undone", &["a", "b"]);
        let (book, gone): (BookId, EntryId) =
            (pid("book", &s.book).unwrap(), pid("entry", &f).unwrap());
        s.ws.library()
            .open_doc(&book_doc(&s.book), dr_store::OpenDoc::Existing)
            .unwrap()
            .write(dr_store::Origin::User, move |d| {
                BorrowedBookV3::new(d, &book)
                    .unwrap()
                    .txn()
                    .entries()
                    .purge_subtree(&gone)
                    .unwrap();
            })
            .unwrap();
        assert!(listed(&e) && !listed(&f));
        unchanged("a sibling was deleted", &["a", "b"]);
        // An entry's own content still earns one.
        s.out(
            "entry.update",
            json!({"book":s.book,"id":s.id("a"),"title":"a2"}),
        );
        assert_ne!(s.close(s.id("a")), first["a"]);
        unchanged("another entry was renamed", &["b"]);
    }

    #[test]
    fn an_entry_moved_among_its_siblings_or_to_another_parent_earns_a_checkpoint() {
        let s = shelf();
        let (a, first) = (s.close(s.id("a")), s.close(s.id("b")));
        s.move_to("b", Some(&s.manuscript), 0);
        assert_eq!(s.order(Some(&s.manuscript)), "b a c d");
        let reordered = s.close(s.id("b"));
        assert_ne!(reordered, first);
        assert_eq!(s.close(s.id("b")), reordered, "and only one");
        s.move_to("b", None, 0);
        assert_eq!(s.order(Some(&s.manuscript)), "a c d");
        let rehomed = s.close(s.id("b"));
        assert_ne!(rehomed, reordered);
        assert_eq!(s.points(s.id("b")), 3);
        // The entry it passed and then left behind was never touched.
        assert_eq!(s.close(s.id("a")), a);
        assert_eq!(s.points(s.id("a")), 1);
    }

    #[test]
    fn restore_puts_an_entry_back_among_its_historical_neighbours() {
        let s = shelf();
        let point = s.out(
            "entry_snapshot.create",
            json!({"book":s.book,"entry":s.id("b")}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned();
        // The preview still lists the siblings of that time; the content
        // hash no longer covers them.
        let preview = s.out(
            "entry_snapshot.preview",
            json!({"book":s.book,"entry":s.id("b"),"point":point}),
        );
        assert_eq!(
            preview["raw_state"]["siblings"],
            json!([s.id("a"), s.id("b"), s.id("c"), s.id("d")])
        );

        // After its historical predecessor, whatever came since.
        s.move_to("b", Some(&s.manuscript), 3);
        s.chapter("e");
        assert_eq!(s.order(Some(&s.manuscript)), "a c d b e");
        s.restore("b", &point);
        assert_eq!(s.order(Some(&s.manuscript)), "a b c d e");

        // The predecessor has left: before its historical successor.
        s.move_to("b", Some(&s.manuscript), 4);
        s.move_to("a", None, 0);
        assert_eq!(s.order(Some(&s.manuscript)), "c d e b");
        s.restore("b", &point);
        assert_eq!(s.order(Some(&s.manuscript)), "b c d e");

        // From another parent: home again, in the same place.
        s.move_to("b", None, 0);
        assert_eq!(s.order(Some(&s.manuscript)), "c d e");
        s.restore("b", &point);
        assert_eq!(s.order(Some(&s.manuscript)), "b c d e");
        assert_eq!(s.order(None), "a");
    }

    impl Shelf {
        /// A folder (`tpl-group`, its level switch on) at the end of the
        /// manuscript.
        fn folder(&self, title: &str) -> String {
            self.out(
                "entry.create",
                json!({"book":self.book,"title":title,"parent":self.manuscript,"template":"tpl-group"}),
            )["id"]
                .as_str()
                .unwrap()
                .to_owned()
        }
        /// A checkpoint of `entry` as it is now.
        fn checkpoint(&self, entry: &str) -> String {
            self.out(
                "entry_snapshot.create",
                json!({"book":self.book,"entry":entry}),
            )["id"]
                .as_str()
                .unwrap()
                .to_owned()
        }
        /// What the history dialog's 「恢复」 does: preview, then restore
        /// with the preview's guards.
        fn try_restore(&self, entry: &str, point: &str) -> crate::Result<Value> {
            let target = json!({"book":self.book,"entry":entry,"point":point});
            let preview = self.out("entry_snapshot.preview", target.clone());
            let mut input = target;
            input["expected"] = preview["expected"].clone();
            self.ws.call(&Actor::User, "entry_snapshot.restore", input)
        }
        /// Chapter `name`'s title, summary and text all say `text`.
        fn write(&self, name: &str, text: &str) {
            let (book, id) = (&self.book, self.id(name));
            self.out("entry.update", json!({"book":book,"id":id,"title":text}));
            self.out(
                "module.set_field",
                json!({"book":book,"entry":id,"module":"mod-fields","field":"summary","value":text}),
            );
            self.out(
                "module.set_prose",
                json!({"book":book,"owner":id,"module":"mod-prose","paragraphs":[{"text":text}]}),
            );
        }
        /// Chapter `name` as a restore leaves it: its title, summary and
        /// text, where it lives and the order of the chapters there (by
        /// their names here, whatever their titles say).
        fn state(&self, name: &str) -> Value {
            let (book, id) = (&self.book, self.id(name));
            let entry = self.out("entry.get", json!({"book":book,"id":id}));
            let order: Vec<&str> = self
                .out("entry.list", json!({"book":book,"all":true}))
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["parent"] == entry["parent"] && e["template"] == "tpl-chapter")
                .filter_map(|e| {
                    let id = e["id"].as_str()?;
                    self.chapters
                        .iter()
                        .find(|(_, c)| *c == id)
                        .map(|(n, _)| *n)
                })
                .collect();
            let text: Vec<Value> = self.out(
                "module.read_prose",
                json!({"book":book,"owner":id,"module":"mod-prose"}),
            )["paragraphs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p["text"].clone())
                .collect();
            json!({
                "title": entry["title"],
                "summary": entry["fields"]["mod-fields"]["summary"],
                "text": text,
                "parent": entry["parent"],
                "order": order.join(" "),
            })
        }
    }

    /// The place an entry lived in at a point is deleted now, in Recently
    /// Deleted or deleted for good: restoring the point brings back its
    /// title, fields and text, and the entry stays where it lives now, in
    /// its current place among its siblings (author, 2026-11-23). One undo
    /// goes back to the state before the restore.
    #[test]
    fn restore_leaves_an_entry_where_it_lives_when_its_place_then_is_deleted() {
        let s = shelf();
        let folder = s.folder("卷");
        s.move_to("b", Some(&folder), 0);
        s.write("b", "旧");
        let point = s.checkpoint(s.id("b"));
        let then = s.state("b");
        assert_eq!(
            (&then["parent"], &then["text"]),
            (&json!(folder), &json!(["旧"]))
        );
        s.write("b", "新");
        s.move_to("b", Some(&s.manuscript), 0);
        for gone in ["entry.trash", "entry.purge"] {
            s.out(gone, json!({"book":s.book,"id":folder}));
            let now = s.state("b");
            assert_eq!(
                (&now["parent"], &now["order"]),
                (&json!(s.manuscript), &json!("b a c d")),
                "{gone}"
            );
            s.restore("b", &point);
            let restored = s.state("b");
            for key in ["title", "summary", "text"] {
                assert_eq!(restored[key], then[key], "{gone}: {key}");
            }
            for key in ["parent", "order"] {
                assert_eq!(restored[key], now[key], "{gone}: {key}");
            }
            s.ws.undo(&Actor::User).unwrap().expect("the restore");
            assert_eq!(s.state("b"), now, "{gone}");
        }
    }

    /// The place an entry lived in at a point holds no entries now, its level
    /// switch off: the same, the entry stays where it lives now.
    #[test]
    fn restore_leaves_an_entry_where_it_lives_when_its_place_then_holds_no_entries() {
        let s = shelf();
        let folder = s.folder("卷");
        s.move_to("b", Some(&folder), 0);
        s.write("b", "旧");
        let point = s.checkpoint(s.id("b"));
        let then = s.state("b");
        s.write("b", "新");
        s.move_to("b", Some(&s.manuscript), 2);
        let off = s.out(
            "entry.set_level",
            json!({"book":s.book,"id":folder,"level":false}),
        );
        assert_eq!(off["trashed"], json!([]), "nothing lived in it any more");
        let now = s.state("b");
        assert_eq!(now["order"], "a c b d");
        s.restore("b", &point);
        let restored = s.state("b");
        for key in ["title", "summary", "text"] {
            assert_eq!(restored[key], then[key], "{key}");
        }
        for key in ["parent", "order"] {
            assert_eq!(restored[key], now[key], "{key}");
        }
        s.ws.undo(&Actor::User).unwrap().expect("the restore");
        assert_eq!(s.state("b"), now);
        // The folder's own switch is not the entry's to restore.
        let folder = s.out("entry.get", json!({"book":s.book,"id":folder}));
        assert_eq!(folder["level"], false);
    }

    /// The place an entry lived in at a point is still there, but lives
    /// below the entry now: moving back would put the entry under itself.
    /// The same as a place that is gone (author, 2026-11-24, S2): the rest
    /// of the point comes back, the entry and what lives below it stay where
    /// they are. One undo goes back to the state before the restore.
    #[test]
    fn restore_leaves_an_entry_where_it_lives_when_its_place_then_lies_below_it() {
        let s = shelf();
        // `mover` lived in `home` at the point; `home` lives in `mover` now.
        let (mover, home) = (s.folder("上卷"), s.folder("下卷"));
        s.out(
            "entry.move",
            json!({"book":s.book,"id":mover,"parent":home}),
        );
        let point = s.checkpoint(&mover);
        s.out(
            "entry.update",
            json!({"book":s.book,"id":mover,"title":"中卷"}),
        );
        s.out(
            "entry.move",
            json!({"book":s.book,"id":mover,"parent":s.manuscript,"index":0}),
        );
        s.out(
            "entry.move",
            json!({"book":s.book,"id":home,"parent":mover}),
        );
        let entry = |id: &str| s.out("entry.get", json!({"book":s.book,"id":id}));
        // Where `id` lives, and every entry there in order.
        let place = |id: &str| {
            let parent = entry(id)["parent"].clone();
            let there: Vec<Value> = s
                .out("entry.list", json!({"book":s.book,"parent":parent}))
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["id"].clone())
                .collect();
            (parent, there)
        };
        let now = (place(&mover), place(&home));
        assert_eq!(now.0.0, json!(s.manuscript));
        assert_eq!(now.1.0, json!(mover));
        let points = s.points(&mover);
        s.try_restore(&mover, &point).unwrap();
        assert_eq!(entry(&mover)["title"], "上卷", "the point's title");
        assert_eq!((place(&mover), place(&home)), now, "nothing moved");
        assert_eq!(s.points(&mover), points + 1, "the point before it");
        s.ws.undo(&Actor::User).unwrap().expect("the restore");
        assert_eq!(entry(&mover)["title"], "中卷");
        assert_eq!((place(&mover), place(&home)), now);
    }

    /// What a point names that the book no longer has at all (author,
    /// 2026-11-24, S2): a membership whose other end is deleted for good is
    /// not written back, either way round, nor a primary host deleted for
    /// good; both stay as they are now. A host in Recently Deleted, or one
    /// taking no entries from elsewhere now, can come back: its membership
    /// is written back as before. Afterwards nothing in the book names an
    /// entry it does not have, and one undo goes back.
    #[test]
    fn restore_skips_memberships_and_a_primary_host_deleted_for_good() {
        let s = shelf();
        let accept = |id: &str, on: bool| {
            s.out(
                "entry.update",
                json!({"book":s.book,"id":id,"overrides":{"accept":on}}),
            );
        };
        let hang = |host: &str, member: &str, on: bool| {
            s.out(
                if on {
                    "membership.add"
                } else {
                    "membership.remove"
                },
                json!({"book":s.book,"host":host,"member":member}),
            );
        };
        let (b, c) = (s.id("b").to_owned(), s.id("c").to_owned());
        let (purged, trashed, closed) = (s.folder("线一"), s.folder("线二"), s.folder("线三"));
        let doomed = s.chapter("e");
        for host in [&purged, &trashed, &closed] {
            accept(host, true);
            hang(host, &b, true);
        }
        s.out(
            "membership.primary",
            json!({"book":s.book,"member":b,"host":purged}),
        );
        // `b` takes entries from elsewhere too: `c` and `doomed` hang on it.
        accept(&b, true);
        for member in [&c, &doomed] {
            hang(&b, member, true);
        }
        s.write("b", "旧");
        let point = s.checkpoint(&b);
        s.write("b", "新");
        hang(&trashed, &b, false);
        hang(&closed, &b, false);
        hang(&b, &c, false);
        for gone in [&purged, &doomed] {
            s.out("entry.trash", json!({"book":s.book,"id":gone}));
            s.out("entry.purge", json!({"book":s.book,"id":gone}));
        }
        s.out("entry.trash", json!({"book":s.book,"id":trashed}));
        accept(&closed, false);

        let stored = || -> BTreeSet<String> {
            let doc = s.ws.library().load_copy(&book_doc(&s.book)).unwrap();
            match doc.get_map("memberships").get_deep_value() {
                loro::LoroValue::Map(rows) => rows.keys().cloned().collect(),
                _ => BTreeSet::new(),
            }
        };
        let primary = || s.out("entry.get", json!({"book":s.book,"id":b}))["primary"].clone();
        let now = (stored(), primary(), s.state("b"));
        assert_eq!(now.0, BTreeSet::new(), "nothing hangs now");
        assert_eq!(now.1, Value::Null, "the purge took the primary host away");

        s.restore("b", &point);
        let key = |host: &str, member: &str| {
            m::Membership::key(
                &EntryId::parse(host).unwrap(),
                &EntryId::parse(member).unwrap(),
            )
        };
        assert_eq!(
            stored(),
            BTreeSet::from([key(&trashed, &b), key(&closed, &b), key(&b, &c)]),
            "written back but for the two deleted for good"
        );
        assert_eq!(primary(), Value::Null, "not written back");
        assert_eq!(s.state("b")["title"], "旧", "the rest of the point");
        // Nothing names an entry the book does not have.
        let all = s.out(
            "entry.list",
            json!({"book":s.book,"all":true,"trashed":true}),
        );
        let ids: BTreeSet<&str> = all
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_str().unwrap())
            .collect();
        for row in stored() {
            let (host, member) = row.split_once('|').unwrap();
            assert!(ids.contains(host) && ids.contains(member), "{row}");
        }
        for e in all.as_array().unwrap() {
            if let Some(host) = e["primary"].as_str() {
                assert!(ids.contains(host), "{e}");
            }
        }
        s.ws.undo(&Actor::User).unwrap().expect("the restore");
        assert_eq!((stored(), primary(), s.state("b")), now);
    }

    /// The other refusal about where the entry lives stays: an entry in
    /// Recently Deleted with the place it lived in, whose point from before
    /// would bring it back to life where it lives now, which cannot hold it
    /// either. Refused before any write, as before.
    #[test]
    fn restore_still_refuses_a_life_where_nothing_can_hold_the_entry() {
        let s = shelf();
        // The book and the checkpoints beside it: a write, or a point saved
        // before one, would show here.
        let versions = || {
            (
                s.ws.observe(&checkpoints_doc(&s.book)).unwrap().version,
                s.ws.observe(&book_doc(&s.book)).unwrap().version,
            )
        };
        let folder = s.folder("卷");
        s.move_to("b", Some(&folder), 0);
        let point = s.checkpoint(s.id("b"));
        s.out("entry.trash", json!({"book":s.book,"id":folder}));
        let before = versions();
        let refused = s.try_restore(s.id("b"), &point).unwrap_err();
        assert!(refused.to_string().contains("is trashed"), "{refused}");
        assert_eq!(versions(), before, "back to life under a deleted place");
    }

    #[test]
    fn a_manifest_whose_content_hash_is_not_its_history_is_refused_before_any_write() {
        let s = shelf();
        s.out(
            "module.set_prose",
            json!({"book":s.book,"owner":s.id("b"),"module":"mod-prose","paragraphs":[{"text":"first text"}]}),
        );
        let create = || {
            s.out(
                "entry_snapshot.create",
                json!({"book":s.book,"entry":s.id("b")}),
            )["id"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let (sound, wrong) = (create(), create());
        let mut claimed = s.stored("b", &wrong);
        claimed.content_hash = dr_store::digest::sha256_hex(b"not this history");
        s.store(claimed);
        let before = s.b();
        s.change_b("later");
        // The sound one restores; the one whose content hash is not its
        // history is refused by preview and restore, and nothing is written.
        s.restore("b", &sound);
        assert_eq!(s.b(), before);
        s.change_b("kept");
        let kept = s.b();
        let mut restore = s.point("b", &wrong);
        restore["expected"] = json!({});
        for (name, input) in [
            ("entry_snapshot.preview", s.point("b", &wrong)),
            ("entry_snapshot.restore", restore),
        ] {
            let refused = s.ws.call(&Actor::User, name, input).unwrap_err();
            assert!(
                refused
                    .to_string()
                    .contains("checkpoint content does not match its manifest"),
                "{name}: {refused}"
            );
        }
        assert_eq!(s.b(), kept);
    }

    impl Shelf {
        /// Every entry of the book, trashed ones too.
        fn all(&self) -> Vec<String> {
            self.out(
                "entry.list",
                json!({"book":self.book,"all":true,"trashed":true}),
            )
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_str().unwrap().to_owned())
            .collect()
        }
        /// The manifests stored, as SQLite has them.
        fn manifests(&self) -> usize {
            self.ws
                .library()
                .load_copy(&checkpoints_doc(&self.book))
                .unwrap()
                .get_map("entry_checkpoints")
                .len()
        }
        /// The documents of the book, as the registry lists them.
        fn docs(&self) -> BTreeSet<String> {
            self.ws
                .library()
                .docs(Some(&self.book), None)
                .unwrap()
                .into_iter()
                .map(|d| d.doc_id)
                .collect()
        }
        /// A second prose module on the chapters: none of them has that
        /// body yet, and a capture creates it.
        fn second_module(&self) {
            self.out(
                "entry_template.put_module",
                json!({"book":self.book,"template":"tpl-chapter","module":{"id":"second","kind":"prose","name":"second"}}),
            );
        }
    }

    #[test]
    fn a_batch_saves_the_points_the_command_would_save_entry_by_entry() {
        let s = shelf();
        s.second_module();
        s.out(
            "module.set_prose",
            json!({"book":s.book,"owner":s.id("b"),"module":"mod-prose","paragraphs":[{"text":"b as it was"}]}),
        );
        let all = s.all();
        assert!(all.len() > 4, "{all:?}");
        let docs = s.docs();
        let mut plan = CapturePlan::read(&s.ws, &s.book).unwrap();
        let batch = plan.capture(&s.ws, &all, CaptureReason::Close).unwrap();
        assert_eq!(
            batch.keys().collect::<BTreeSet<_>>(),
            all.iter().collect::<BTreeSet<_>>()
        );
        assert_eq!(s.manifests(), all.len(), "one point each, one write");
        // The chapters' second bodies came with them.
        let made: BTreeSet<String> = s.docs().difference(&docs).cloned().collect();
        let chapters: BTreeSet<String> = s
            .chapters
            .values()
            .map(|id| format!("body:{id}/second"))
            .collect();
        assert!(made.is_superset(&chapters), "{made:?}");
        for (entry, p) in &batch {
            assert_eq!(p.reason, "close");
            assert_eq!(p.checksum, checksum(p).unwrap());
            // The command finds the batch's point to be the one it would
            // have saved: nothing to do.
            assert_eq!(s.close(entry), p.id, "{entry}");
            // A point the command saves now is the same content.
            let own: Point = serde_json::from_value(s.out(
                "entry_snapshot.create",
                json!({"book":s.book,"entry":entry}),
            ))
            .unwrap();
            assert_eq!(
                (
                    own.format,
                    &own.book,
                    &own.entry,
                    &own.title,
                    &own.book_version,
                    &own.bodies,
                    &own.content_hash
                ),
                (
                    p.format,
                    &p.book,
                    &p.entry,
                    &p.title,
                    &p.book_version,
                    &p.bodies,
                    &p.content_hash
                ),
                "{entry}"
            );
            let preview = |point: &str| {
                let mut v = s.out(
                    "entry_snapshot.preview",
                    json!({"book":s.book,"entry":entry,"point":point}),
                );
                v.as_object_mut().unwrap().remove("point");
                v
            };
            assert_eq!(preview(&p.id), preview(&own.id), "{entry}");
        }
        // And it restores.
        let before = s.b();
        s.change_b("later");
        assert_ne!(s.b(), before);
        s.restore("b", &batch[s.id("b")].id);
        assert_eq!(s.b(), before);
    }

    #[test]
    fn a_batch_follows_the_commands_rules_for_unchanged_entries_and_periodic_captures() {
        let s = shelf();
        let all = s.all();
        let first = capture_entries(&s.ws, &s.book, &all, CaptureReason::Close).unwrap();
        let n = s.manifests();
        let ids = |points: &BTreeMap<String, Point>| -> BTreeMap<String, String> {
            points
                .iter()
                .map(|(e, p)| (e.clone(), p.id.clone()))
                .collect()
        };
        // Nothing changed: the same points, nothing written.
        for reason in [CaptureReason::Close, CaptureReason::Periodic] {
            let again = capture_entries(&s.ws, &s.book, &all, reason).unwrap();
            assert_eq!(ids(&again), ids(&first));
            assert_eq!(s.manifests(), n);
        }
        // An entry that changed: a periodic capture within 15 minutes of its
        // last point keeps that one, as the command does; a close saves one.
        let (a, b) = (s.id("a").to_owned(), s.id("b").to_owned());
        s.out(
            "entry.update",
            json!({"book":s.book,"id":a,"title":"a renamed"}),
        );
        let periodic = capture_entries(
            &s.ws,
            &s.book,
            std::slice::from_ref(&a),
            CaptureReason::Periodic,
        )
        .unwrap();
        assert_eq!(periodic[&a].id, first[&a].id);
        let command = s.out(
            "entry_snapshot.capture",
            json!({"book":s.book,"entry":a,"reason":"periodic"}),
        );
        assert_eq!(command["id"], first[&a].id.as_str());
        assert_eq!(s.manifests(), n);
        // An entry the book does not have is left out, as the sweeps leave
        // out the command's not-found.
        let gone = EntryId::new_v7().to_string();
        let closed = capture_entries(
            &s.ws,
            &s.book,
            &[a.clone(), b.clone(), gone.clone()],
            CaptureReason::Close,
        )
        .unwrap();
        assert!(!closed.contains_key(&gone));
        assert_ne!(closed[&a].id, first[&a].id);
        assert_eq!(closed[&a].title, "a renamed");
        assert_eq!(closed[&b].id, first[&b].id);
        assert_eq!(s.manifests(), n + 1);
        assert_eq!(s.close(&a), closed[&a].id);
        // A plan read before a change of the book is read again.
        let mut plan = CapturePlan::read(&s.ws, &s.book).unwrap();
        s.out(
            "entry.update",
            json!({"book":s.book,"id":b,"title":"b renamed"}),
        );
        let later = plan
            .capture(&s.ws, std::slice::from_ref(&b), CaptureReason::Close)
            .unwrap();
        assert_eq!(later[&b].title, "b renamed");
        assert_eq!(s.close(&b), later[&b].id);
    }

    #[test]
    fn a_batch_thins_the_automatic_points_as_the_command_does() {
        let s = shelf();
        let hour = dr_store::history::HOUR_MS;
        // Two earlier automatic points of `b` and of `c`, in one hour
        // between two and four hours ago: a new point keeps the later.
        let base = (dr_store::now_ms() - 3 * hour).div_euclid(hour) * hour;
        let mut planted = BTreeMap::new();
        for name in ["b", "c"] {
            let real = s.stored(name, &s.close(s.id(name)));
            let mut olds = Vec::new();
            for minutes in [10, 20] {
                let mut p = real.clone();
                p.id = EntryId::new_v7().to_string();
                p.ts = base + minutes * 60_000;
                olds.push(s.store(p).id);
            }
            planted.insert(name, olds);
        }
        for name in ["b", "c"] {
            s.out(
                "entry.update",
                json!({"book":s.book,"id":s.id(name),"title":format!("{name} later")}),
            );
        }
        // `b` by the command, `c` in a batch.
        s.close(s.id("b"));
        capture_entries(
            &s.ws,
            &s.book,
            &[s.id("c").to_owned()],
            CaptureReason::Close,
        )
        .unwrap();
        for name in ["b", "c"] {
            let left: Vec<String> = s
                .out(
                    "entry_snapshot.list",
                    json!({"book":s.book,"entry":s.id(name)}),
                )
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p["id"].as_str().unwrap().to_owned())
                .collect();
            let [older, newer] = [&planted[name][0], &planted[name][1]];
            assert!(!left.contains(older), "{name}: the older one is thinned");
            assert!(left.contains(newer), "{name}: the later one stays");
            assert_eq!(left.len(), 3, "{name}: the new, the real and the later");
        }
    }

    #[test]
    fn a_batch_that_fails_halfway_stores_no_point_and_no_body() {
        let faults = Arc::new(crate::Faults::default());
        let s = shelf_with(crate::WorkspaceOptions {
            faults: Some(faults.clone()),
            ..Default::default()
        });
        s.second_module();
        let (all, docs) = (s.all(), s.docs());
        for point in [
            "snapshot_create_after_manifest",
            "snapshot_create_after_body",
        ] {
            faults.arm(point);
            let failed = capture_entries(&s.ws, &s.book, &all, CaptureReason::Close);
            assert!(
                matches!(failed, Err(WsError::Fault(p)) if p == point),
                "{point}"
            );
            assert_eq!(s.manifests(), 0, "{point}");
            assert_eq!(s.docs(), docs, "{point}: no default body registered");
        }
        // Nor in a store opened again; and the next capture takes them all.
        let dir = s.ws.library().paths().root.clone();
        let Shelf { _dir, ws, book, .. } = s;
        ws.shutdown().unwrap();
        let ws = Workspace::open_dir(&dir, "test").unwrap();
        let points = ws.library().load_copy(&checkpoints_doc(&book)).unwrap();
        assert_eq!(points.get_map("entry_checkpoints").len(), 0);
        let done = capture_entries(&ws, &book, &all, CaptureReason::Close).unwrap();
        assert_eq!(done.len(), all.len());
        ws.shutdown().unwrap();
        drop(_dir);
    }
}
