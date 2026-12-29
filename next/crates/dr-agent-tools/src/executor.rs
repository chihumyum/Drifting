use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, Ordering},
};

use dr_agent::{
    ToolAccess, ToolCall, ToolContext, ToolDescriptor, ToolExecutor, ToolPolicy, tools::ToolOutput,
};
use dr_model::id::BookId;
use dr_workspace::{
    Actor, RecordKey, RecordObservation, RecordPrecondition, Workspace, WritePreconditions, WsError,
};
use futures::{FutureExt, channel::oneshot, future::BoxFuture};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Error, Result,
    catalog::{ActionRef, ActionTarget, Catalog, CatalogStamp, Search, catalog_inputs, is_v3_book},
    prose::{self, Projection},
    resolve::{self, ResolvedCall},
    structure::{FocusRequest, StructureContext},
};

#[path = "checkpoints.rs"]
mod checkpoints;
#[path = "evidence.rs"]
mod evidence;
#[path = "records.rs"]
mod records;
#[path = "timeline.rs"]
mod timeline;

use records::{Backing, BookReads};

#[derive(Clone, Debug)]
pub struct CallRequest {
    pub name: String,
    pub arguments: Value,
    pub revision: Option<String>,
    /// The exact edited projection returned by prose.read, for prose.replace.
    /// Other operations use their registry-generated input directly.
    pub edited_text: Option<String>,
}

impl CallRequest {
    pub fn for_action(reference: &ActionRef, arguments: Value, revision: Option<String>) -> Self {
        Self {
            name: reference.canonical_id(),
            arguments,
            revision,
            edited_text: None,
        }
    }

    pub fn for_action_target(
        target: &ActionTarget,
        arguments: Value,
        revision: Option<String>,
    ) -> Self {
        Self {
            name: target.canonical_id(),
            arguments,
            revision,
            edited_text: None,
        }
    }

    pub fn is_action(&self) -> bool {
        self.name.starts_with("action:") || self.name.starts_with("action_json:")
    }

    pub(crate) fn descriptor_in(
        &self,
        catalog: &Catalog,
        book: &BookId,
    ) -> Result<Option<ToolDescriptor>> {
        if self.is_action() {
            let canonical = self.canonical_name_in(catalog, book)?;
            return Ok(catalog.descriptor(&canonical));
        }
        Ok(catalog.descriptor(&self.name))
    }

    pub(crate) fn canonical_name_in(&self, catalog: &Catalog, book: &BookId) -> Result<String> {
        if let Some(encoded) = self.name.strip_prefix("action_json:") {
            let val: Value =
                serde_json::from_str(encoded).map_err(|e| Error::Invalid(e.to_string()))?;
            let binding = catalog.resolve_action_target(book, &val)?;
            return Ok(binding.id);
        }
        if self.name.starts_with("action:") {
            let binding = catalog.resolve_action_target(book, &Value::String(self.name.clone()))?;
            return Ok(binding.id);
        }
        Ok(self.name.clone())
    }
}

impl<'de> Deserialize<'de> for CallRequest {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct WireCallRequest {
            #[serde(default)]
            name: Option<String>,
            #[serde(default)]
            action: Option<Value>,
            #[serde(default = "empty_arguments")]
            arguments: Value,
            #[serde(default)]
            revision: Option<String>,
            #[serde(default)]
            edited_text: Option<String>,
        }
        let wire = WireCallRequest::deserialize(deserializer)?;
        let name = match (wire.name, wire.action) {
            (Some(name), None) => {
                let trimmed = name.trim();
                if trimmed.is_empty() {
                    return Err(serde::de::Error::custom("tool name must not be empty"));
                }
                if trimmed.starts_with("action:") || trimmed.starts_with("action_json:") {
                    return Err(serde::de::Error::custom(
                        "template actions must be called with the action field, not name",
                    ));
                }
                name
            }
            (None, Some(action)) => {
                if let Some(raw) = action.as_str() {
                    if ActionRef::parse_canonical(raw).is_none() {
                        return Err(serde::de::Error::custom(
                            "action string must be a canonical action:<book>/<level>/<template>/<verb> reference",
                        ));
                    }
                    raw.to_owned()
                } else if action.is_object() {
                    let encoded =
                        serde_json::to_string(&action).map_err(serde::de::Error::custom)?;
                    format!("action_json:{encoded}")
                } else {
                    return Err(serde::de::Error::custom(
                        "action must be a canonical string or object",
                    ));
                }
            }
            (Some(_), Some(_)) => {
                return Err(serde::de::Error::custom(
                    "name and action are mutually exclusive",
                ));
            }
            (None, None) => {
                return Err(serde::de::Error::custom(
                    "call_tool requires either name or action",
                ));
            }
        };
        Ok(Self {
            name,
            arguments: wire.arguments,
            revision: wire.revision,
            edited_text: wire.edited_text,
        })
    }
}

fn empty_arguments() -> Value {
    json!({})
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct TurnKey {
    book: String,
    session: String,
    turn: u32,
}

/// What a turn has read of one prose document, bound to that version.
#[derive(Default)]
struct ReadState {
    version: String,
    subjects: HashSet<String>,
    blocks: HashMap<String, String>,
    full_prose: bool,
    projection: Option<Projection>,
}

#[derive(Default)]
struct TurnState {
    /// Prose documents, each held to the version it was read at.
    reads: HashMap<String, ReadState>,
    /// The book document, held record by record.
    book: BookReads,
    /// By document, or by `<book document> record <key>`.
    conflicts: HashMap<String, u32>,
    checkpointed: HashSet<String>,
    /// Saved project templates (library documents, not the book's) this
    /// turn read, by id, at the revision it was shown. A save replacing one
    /// is held to it.
    templates: HashMap<String, i64>,
    /// Modules of mine (library documents too) this turn read, by id, as
    /// they were shown. A change to one is held to it.
    modules: HashMap<String, ModuleSeen>,
}

/// What a read showed of a module of mine: when it last changed, and (from
/// `custom_module.get`, which shows it whole) a digest of the whole module.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ModuleSeen {
    updated_at: Option<i64>,
    value: Option<String>,
}

impl ModuleSeen {
    fn of_row(row: &Value) -> Self {
        Self {
            updated_at: row["updated_at"].as_i64(),
            value: None,
        }
    }

    /// `custom_module.get`'s output.
    fn of_detail(output: &Value) -> Self {
        Self {
            updated_at: output["summary"]["updated_at"].as_i64(),
            value: Some(crate::catalog::digest(&output["value"])),
        }
    }

    /// `now` (as `custom_module.get` shows it now) is what this read showed.
    fn still(&self, now: &ModuleSeen) -> bool {
        self.updated_at == now.updated_at
            && self
                .value
                .as_ref()
                .is_none_or(|v| now.value.as_ref() == Some(v))
    }
}

impl TurnState {
    fn has(&self, subject: &str) -> bool {
        self.book.has(subject)
            || self
                .reads
                .values()
                .any(|read| read.subjects.contains(subject))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CatalogCacheKey {
    book: String,
}

#[derive(Clone)]
struct CachedCatalog {
    last_version: String,
    stamp: CatalogStamp,
    catalog: Arc<Catalog>,
}

type V3CatalogCache = HashMap<CatalogCacheKey, CachedCatalog>;

#[derive(Clone)]
pub struct AgentTools {
    catalog: Arc<Catalog>,
    v3_cache: Arc<Mutex<V3CatalogCache>>,
    turns: Arc<Mutex<HashMap<TurnKey, TurnState>>>,
    leases: Arc<Mutex<HashMap<String, Weak<AtomicBool>>>>,
    focus: Arc<Mutex<HashMap<String, FocusRequest>>>,
}

impl Default for AgentTools {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentTools {
    pub fn new() -> Self {
        Self {
            catalog: Arc::new(Catalog::new()),
            v3_cache: Arc::default(),
            turns: Arc::default(),
            leases: Arc::default(),
            focus: Arc::default(),
        }
    }

    /// Tools that also make, change and place custom modules (the App's own
    /// switch, off in a release).
    pub fn with_custom_modules() -> Self {
        Self {
            catalog: Arc::new(Catalog::with_custom_modules()),
            ..Self::new()
        }
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    pub fn set_focus(&self, session: &str, focus: Option<FocusRequest>) {
        let mut map = self.focus.lock().expect("tool focus");
        if let Some(focus) = focus {
            map.insert(session.to_owned(), focus);
        } else {
            map.remove(session);
        }
    }

    pub fn structure_context(
        &self,
        ws: &Workspace,
        book: &BookId,
        focus: Option<&FocusRequest>,
    ) -> Result<Option<StructureContext>> {
        if !is_v3_book(ws, book)? {
            return StructureContext::for_book(ws, book, focus);
        }
        let catalog = self.catalog_for_book(ws, book)?;
        StructureContext::for_book_with_catalog(ws, book, Some(catalog), focus)
    }

    pub fn catalog_for_book(&self, ws: &Workspace, book: &BookId) -> Result<Arc<Catalog>> {
        if !is_v3_book(ws, book)? {
            return Err(Error::Invalid(
                "only books in the current format support tools".into(),
            ));
        }
        let book_doc = format!("book:{book}");
        let version = ws.version(&book_doc)?;
        let cache_key = CatalogCacheKey {
            book: book.to_string(),
        };
        let prev = {
            let cache = self.v3_cache.lock().expect("v3 catalog cache");
            if let Some(cached) = cache.get(&cache_key)
                && cached.last_version == version
            {
                return Ok(Arc::clone(&cached.catalog));
            }
            cache.get(&cache_key).cloned()
        };
        let book_id = book.clone();
        let custom_modules = self.catalog.opens_custom_modules();
        let (live_version, stamp, catalog) =
            ws.read_book_v3(book.as_str(), move |doc, live_version| {
                Ok((|| -> Result<(String, CatalogStamp, Arc<Catalog>)> {
                    let borrowed = dr_doc::v3::BorrowedBookV3::new(doc, &book_id)
                        .map_err(|e| Error::Invalid(format!("invalid book {book_id}: {e}")))?;
                    let view = borrowed.view();
                    let (stamp, headers, ordered_levels) = catalog_inputs(&view);
                    if let Some(prev) = prev
                        && (prev.last_version == live_version || prev.stamp == stamp)
                    {
                        return Ok((live_version, prev.stamp, prev.catalog));
                    }
                    let catalog = Arc::new(Catalog::from_v3_parts(
                        &book_id,
                        &stamp.templates,
                        &headers,
                        &ordered_levels,
                        custom_modules,
                    ));
                    Ok((live_version, stamp, catalog))
                })())
            })??;
        self.v3_cache.lock().expect("v3 catalog cache").insert(
            cache_key,
            CachedCatalog {
                last_version: live_version,
                stamp,
                catalog: Arc::clone(&catalog),
            },
        );
        Ok(catalog)
    }

    /// A connection owner (MCP) can discard observations when its session ends.
    /// Runtime calls the same hook at run settlement.
    pub fn forget_session(&self, session: &str) {
        if let Some(lease) = self
            .leases
            .lock()
            .expect("tool leases")
            .remove(session)
            .and_then(|lease| lease.upgrade())
        {
            lease.store(true, Ordering::SeqCst);
        }
        self.turns
            .lock()
            .expect("tool observations")
            .retain(|key, _| key.session != session);
        self.focus.lock().expect("tool focus").remove(session);
    }

    fn lease(&self, session: &str) -> Arc<AtomicBool> {
        let mut leases = self.leases.lock().expect("tool leases");
        if let Some(lease) = leases.get(session).and_then(Weak::upgrade) {
            return lease;
        }
        let lease = Arc::new(AtomicBool::new(false));
        leases.insert(session.into(), Arc::downgrade(&lease));
        lease
    }

    /// The shared, synchronous facade. UI/runtime callers offload this work;
    /// MCP can use the same catalog, names, barriers and guarded dispatcher.
    pub fn invoke(
        &self,
        ws: &Workspace,
        book: &BookId,
        actor: &Actor,
        request: CallRequest,
    ) -> Result<Value> {
        let lease = self.lease(&turn_key(book, actor).session);
        self.invoke_leased(ws, book, actor, request, &lease)
    }

    fn invoke_leased(
        &self,
        ws: &Workspace,
        book: &BookId,
        actor: &Actor,
        request: CallRequest,
        lease: &AtomicBool,
    ) -> Result<Value> {
        let (value, _) = self.invoke_leased_with_resolved(ws, book, actor, request, lease)?;
        Ok(value)
    }

    fn invoke_leased_with_resolved(
        &self,
        ws: &Workspace,
        book: &BookId,
        actor: &Actor,
        request: CallRequest,
        lease: &AtomicBool,
    ) -> Result<(Value, ResolvedCall)> {
        if lease.load(Ordering::SeqCst) {
            return Err(Error::Invalid("the tool session ended".into()));
        }
        let catalog = self.catalog_for_book(ws, book)?;
        let descriptor = request
            .descriptor_in(&catalog, book)?
            .ok_or_else(|| Error::Invalid("unknown book tool".into()))?;
        if request
            .revision
            .as_ref()
            .is_some_and(|revision| revision != &descriptor.revision)
        {
            return Err(Error::Invalid(
                "tool definition changed; search it again".into(),
            ));
        }
        let canonical_name = request.canonical_name_in(&catalog, book)?;
        let key = turn_key(book, actor);
        let mut resolved = resolve::resolve_with_catalog(
            ws,
            book,
            Some(&catalog),
            &canonical_name,
            request.arguments,
        )?;
        if descriptor.access == ToolAccess::Read {
            if request.edited_text.is_some() {
                return Err(Error::Invalid(
                    "edited_text is only for prose.replace".into(),
                ));
            }
            let value = self.read(ws, actor, &key, &resolved, lease)?;
            return Ok((value, resolved));
        }
        if let Some(edited) = request.edited_text {
            if canonical_name != "prose.replace" {
                return Err(Error::Invalid(
                    "edited_text is only for prose.replace".into(),
                ));
            }
            let doc = resolved.arguments["doc"]
                .as_str()
                .ok_or_else(|| Error::Invalid("missing prose document".into()))?;
            let projection = self
                .turns
                .lock()
                .expect("tool observations")
                .get(&key)
                .and_then(|turn| turn.reads.get(doc))
                .and_then(|read| read.projection.clone())
                .ok_or_else(|| Error::ReadRequired(doc.into()))?;
            let Some(replacement) = prose::plan(&projection, &edited)? else {
                if ws.version(doc)? != projection.version {
                    let mut turns = self.turns.lock().expect("tool observations");
                    let turn = turns.entry(key.clone()).or_default();
                    turn.reads.remove(doc);
                    let count = turn.conflicts.entry(doc.to_owned()).or_default();
                    *count += 1;
                    return Err(if *count >= 2 {
                        Error::ConflictLimit(doc.into())
                    } else {
                        Error::Conflict(doc.into())
                    });
                }
                return Ok((json!({"output":{"unchanged":true},"effects":[]}), resolved));
            };
            resolved.arguments = replacement.input();
        }
        let value = self.write(ws, actor, &key, resolved.clone())?;
        Ok((value, resolved))
    }

    fn read(
        &self,
        ws: &Workspace,
        actor: &Actor,
        key: &TurnKey,
        call: &ResolvedCall,
        lease: &AtomicBool,
    ) -> Result<Value> {
        let book_doc = format!("book:{}", key.book);
        let book_id = BookId::parse(&key.book)
            .map_err(|e| Error::Invalid(format!("invalid book id: {e}")))?;
        if !is_v3_book(ws, &book_id)? {
            return Err(Error::Invalid(
                "only books in the current format support tools".into(),
            ));
        }
        // Equal versions before and after mean the query, the comments and
        // the record observation below all saw one state of these documents.
        // The bracket lasts this one call. Afterwards a prose document is held
        // to its version, and the book only to the records this read showed:
        // any other change to the book costs the turn nothing it has read.
        // Derived search/count projections never establish entity coverage.
        let mut bracket = call.targets.clone();
        if !bracket.contains(&book_doc) {
            bracket.push(book_doc.clone());
        }
        let versions = || {
            bracket
                .iter()
                .map(|doc| ws.version(doc))
                .collect::<dr_workspace::Result<Vec<_>>>()
        };
        for _ in 0..3 {
            let before = versions()?;
            let mut value = ws.call(actor, &call.name, call.arguments.clone())?;
            let comments_v3 = if call.name == "prose.read" {
                let id = book_id.clone();
                Some(ws.read_book_v3(&key.book, move |doc, _| {
                    Ok(dr_doc::v3::BorrowedBookV3::new(doc, &id)?.view().comments())
                })?)
            } else {
                None
            };
            let output = value.get("output").cloned().unwrap_or(Value::Null);
            let mut subjects = resolve::coverage(&call.name, &call.arguments, &output);
            subjects.extend(records::also_read(&call.name, &output));
            let backed: Vec<(String, Backing)> = subjects
                .iter()
                .map(|subject| {
                    (
                        subject.clone(),
                        records::backing(subject, &call.name, &output),
                    )
                })
                .collect();
            let mut keys: Vec<RecordKey> = Vec::new();
            let mut seen = HashSet::new();
            for (_, backing) in &backed {
                if let Backing::Records(read) = backing {
                    keys.extend(read.iter().filter(|key| seen.insert(*key)).cloned());
                }
            }
            let observed = if keys.is_empty() {
                Vec::new()
            } else {
                ws.observe_records(&book_doc, &keys)?
            };
            if before != versions()? {
                continue;
            }
            let observed: HashMap<&RecordKey, &RecordObservation> =
                observed.iter().map(|o| (&o.key, o)).collect();
            let projection = if call.name == "prose.read" {
                let doc = call.arguments["doc"]
                    .as_str()
                    .ok_or_else(|| Error::Invalid("missing prose document".into()))?;
                let anchors =
                    prose::comment_anchors_v3(doc, comments_v3.as_ref().expect("prose comments"));
                Some(prose::project(doc, &output, &anchors)?)
            } else {
                None
            };
            let module_prose_doc = if call.name == "module.read_prose" {
                resolve::prose_doc_from_module_args(&call.arguments)
            } else {
                None
            };
            let mut turns = self.turns.lock().expect("tool observations");
            if lease.load(Ordering::SeqCst) {
                return Err(Error::Invalid("the tool session ended".into()));
            }
            let turn = turns.entry(key.clone()).or_default();
            turn.templates
                .extend(template_revisions(&call.name, &output));
            for (id, seen) in modules_shown(&call.name, &output) {
                // A list after a get of the same, unchanged module keeps
                // what the get showed of it.
                match turn.modules.get_mut(&id) {
                    Some(old) if seen.value.is_none() && old.updated_at == seen.updated_at => {}
                    Some(old) => *old = seen,
                    None => {
                        turn.modules.insert(id, seen);
                    }
                }
            }
            let paragraphs = |read: &mut ReadState| {
                for block in output["paragraphs"].as_array().into_iter().flatten() {
                    if let (Some(id), Some(text)) =
                        (block["block_id"].as_str(), block["text"].as_str())
                    {
                        read.blocks.insert(id.into(), text.into());
                    }
                }
            };
            for (doc, version) in bracket.iter().zip(&before) {
                if *doc == book_doc {
                    continue;
                }
                let read = turn.reads.entry(doc.clone()).or_default();
                if read.version != *version {
                    *read = ReadState {
                        version: version.clone(),
                        ..Default::default()
                    };
                }
                read.subjects.extend(
                    subjects
                        .iter()
                        .filter(|subject| {
                            subject.strip_prefix("prose:") == Some(doc.as_str())
                                || subject.starts_with("history:")
                        })
                        .cloned(),
                );
                if let Some(projection) = &projection
                    && projection.doc == *doc
                    && projection.version == *version
                {
                    paragraphs(read);
                    read.full_prose |= output["paragraphs"].as_array().is_some_and(|blocks| {
                        Some(blocks.len() as u64) == output["total"].as_u64()
                    });
                    read.projection = Some(projection.clone());
                }
                if module_prose_doc.as_ref() == Some(doc)
                    && output["version"].as_str() == Some(version.as_str())
                {
                    paragraphs(read);
                    read.full_prose = true;
                }
            }
            let book_version = bracket
                .iter()
                .zip(&before)
                .find(|(doc, _)| **doc == book_doc)
                .map(|(_, version)| version.as_str())
                .expect("the book is bracketed");
            for (subject, backing) in &backed {
                match backing {
                    // A prose document that is not stored yet has no version
                    // to hold; a write to it needs its owner's record instead.
                    Backing::Outside => {
                        let stored = subject
                            .strip_prefix("prose:")
                            .is_some_and(|doc| bracket.iter().any(|d| d == doc));
                        if !stored {
                            turn.book.read_records(subject, &[]);
                        }
                    }
                    Backing::Records(read) => {
                        let read: Vec<RecordObservation> = read
                            .iter()
                            .filter_map(|key| observed.get(key).copied().cloned())
                            .collect();
                        turn.book.read_records(subject, &read);
                    }
                    Backing::Document => turn.book.read_whole(subject, book_version),
                }
            }
            if call.name == "timeline_view.list" {
                // Completeness is judged against what is stored, at the same
                // state the list was read at.
                let stored = observed
                    .get(&RecordKey::collection("timeline_views"))
                    .map(|o| o.value.clone())
                    .unwrap_or(Value::Null);
                turn.book.timeline_views = Some(timeline::Coverage::from_read(
                    &json!({"timeline_views": stored}),
                    &output,
                )?);
            }
            if let Some(projection) = projection {
                // The paragraphs are in the result already: a second copy of
                // them only for who edits that copy.
                value["output"]["projection"] = if call.arguments["projection"] == true {
                    serde_json::to_value(projection).map_err(|e| Error::Invalid(e.to_string()))?
                } else {
                    json!({"doc":projection.doc,"version":projection.version,"comments":projection.comments})
                };
            }
            return Ok(value);
        }
        Err(Error::Conflict(
            "the target changed while reading; read again".into(),
        ))
    }

    fn write(
        &self,
        ws: &Workspace,
        actor: &Actor,
        key: &TurnKey,
        call: ResolvedCall,
    ) -> Result<Value> {
        if call.name == "project_template.save" {
            return self.save_project_template(ws, actor, key, call);
        }
        if call.name.starts_with("custom_module.") {
            return self.save_custom_module(ws, actor, key, call);
        }
        let placed = custom_modules_placed(&call);
        if placed.is_empty() {
            return self.write_with_checkpoint(ws, actor, key, call, || {});
        }
        // An entry template that names a module of mine the book has no
        // copy of yet takes a copy in the same write (`custom-modules.md`
        // §13), which the holder refuses unless this call says what it
        // expects there. The Agent never reads the book's copies: what it
        // read is the template; the copies are observed here, and the write
        // is refused if one appears before it lands (another write put the
        // same module in first). Only where the write replaces them.
        let book_doc = format!("book:{}", key.book);
        let keys: Vec<RecordKey> = placed
            .iter()
            .map(|(id, _)| RecordKey::record("modules", id))
            .collect();
        let copies: Vec<RecordPrecondition> = ws
            .observe_records(&book_doc, &keys)?
            .into_iter()
            .map(|o| RecordPrecondition::from(o).if_replaced())
            .collect();
        let template = placed[0].1.clone();
        let before = custom_modules_of(ws, &key.book, &template)?;
        let opens = self.catalog.opens_custom_modules();
        if !opens && placed.iter().any(|(id, _)| !before.contains(id)) {
            return Err(Error::Invalid(
                "a module of kind custom stays where it is; it cannot be added to an entry template"
                    .into(),
            ));
        }
        let mut value = self.write_with_checkpoint_and(ws, actor, key, call, copies, || {})?;
        if !opens {
            return Ok(value);
        }
        // What it put into the template that was not there before, named
        // for the conversation's 「打开工作台」 card (CM3).
        let names = copy_names(ws, &key.book)?;
        let made: Vec<Value> = placed
            .iter()
            .filter(|(id, _)| !before.contains(id))
            .map(|(id, template)| {
                json!({"id": id, "name": names.get(id).cloned().unwrap_or_default(), "templates": [template]})
            })
            .collect();
        value["custom_modules"] = Value::Array(made);
        Ok(value)
    }

    /// The writes to my modules the Agent makes (`custom-modules.md` §5,
    /// §13): make one, replace one whole, rename one, save one this project
    /// uses as a new one. They write a library document, which
    /// [`Workspace::call_guarded`] does not hold, so each is held here to
    /// what this turn read, just before the write, as `project_template.save`
    /// is: a change to a module needs it read in this turn (`update` with
    /// `custom_module.get`, which shows it whole; `rename` with that or
    /// `custom_module.list`) and unchanged since; `save_as` needs this
    /// project's entry templates it re-points read and unchanged. Nothing of
    /// any entry changes, so no checkpoint is taken; a change's inverse is in
    /// its result's `undo`.
    fn save_custom_module(
        &self,
        ws: &Workspace,
        actor: &Actor,
        key: &TurnKey,
        call: ResolvedCall,
    ) -> Result<Value> {
        let changed = match call.name.as_str() {
            "custom_module.update" | "custom_module.rename" => {
                let id = call.arguments["id"]
                    .as_str()
                    .ok_or_else(|| Error::Invalid("which module: id".into()))?
                    .to_owned();
                self.hold_module(ws, actor, key, &call.name, &id)?;
                Some(id)
            }
            "custom_module.save_as" => {
                self.hold_templates_using(ws, key, &call)?;
                None
            }
            _ => None,
        };
        let result = ws
            .call(actor, &call.name, call.arguments.clone())
            .map_err(Error::from);
        let output = result
            .as_ref()
            .map(|value| value["output"].clone())
            .unwrap_or(Value::Null);
        // The module written, its list and, where the book's copy of it or
        // the entry templates using it changed, what was read of those, have
        // to be read again.
        let made = output["id"]
            .as_str()
            .or_else(|| output["module"]["id"].as_str())
            .map(str::to_owned);
        let repointed: Vec<String> = output["templates"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        {
            let mut turns = self.turns.lock().expect("tool observations");
            let turn = turns.entry(key.clone()).or_default();
            turn.book.forget("custom_module:*");
            for id in changed.iter().chain(&made) {
                turn.modules.remove(id);
                turn.book.forget(&format!("custom_module:{id}"));
            }
            if result.is_ok() {
                if let Some(id) = &changed {
                    turn.book.forget_backed_by(|record| {
                        record.collection == "modules" && record.path.first() == Some(id)
                    });
                }
                for template in &repointed {
                    turn.book.forget(&format!("entry_template:{template}"));
                }
                if !repointed.is_empty() {
                    turn.book.forget("entry_template:*");
                }
            }
        }
        let mut value = result?;
        let module = if output["module"].is_object() {
            &output["module"]
        } else {
            &output
        };
        value["custom_modules"] = json!([{
            "id": module["id"],
            "name": module["name"],
            "templates": repointed,
        }]);
        Ok(value)
    }

    /// A change to module `id` of mine is held to what this turn read of it:
    /// read (`update`: whole, with `custom_module.get`), and still as read.
    /// A second refusal stops the turn, as a conflict on a document does.
    fn hold_module(
        &self,
        ws: &Workspace,
        actor: &Actor,
        key: &TurnKey,
        name: &str,
        id: &str,
    ) -> Result<()> {
        let subject = format!("custom_module:{id}");
        let seen = {
            let turns = self.turns.lock().expect("tool observations");
            let turn = turns.get(key);
            if turn
                .and_then(|turn| turn.conflicts.get(&subject))
                .is_some_and(|count| *count >= 2)
            {
                return Err(Error::ConflictLimit(subject));
            }
            turn.and_then(|turn| turn.modules.get(id)).cloned()
        }
        .filter(|seen| name != "custom_module.update" || seen.value.is_some())
        .ok_or_else(|| Error::ReadRequired(subject.clone()))?;
        let now = ws.call(actor, "custom_module.get", json!({"id": id}))?;
        if seen.still(&ModuleSeen::of_detail(&now["output"])) {
            return Ok(());
        }
        let mut turns = self.turns.lock().expect("tool observations");
        let turn = turns.entry(key.clone()).or_default();
        turn.modules.remove(id);
        turn.book.forget(&subject);
        let count = turn.conflicts.entry(subject.clone()).or_default();
        *count += 1;
        Err(if *count >= 2 {
            Error::ConflictLimit(subject)
        } else {
            Error::Conflict(subject)
        })
    }

    /// 「另存一份」 points this project's entry templates that use the module
    /// at the new one: each of them has to be read in this turn and still be
    /// as it was read.
    fn hold_templates_using(
        &self,
        ws: &Workspace,
        key: &TurnKey,
        call: &ResolvedCall,
    ) -> Result<()> {
        let module = call.arguments["module"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let book = BookId::parse(&key.book).map_err(|e| Error::Invalid(e.to_string()))?;
        let users: Vec<String> = ws.read_book_v3(&key.book, move |doc, _| {
            let borrowed = dr_doc::v3::BorrowedBookV3::new(doc, &book)?;
            let view = borrowed.view();
            Ok(view
                .templates()
                .into_iter()
                .filter(|t| !t.is_trashed())
                .filter(|t| {
                    t.modules.iter().any(|m| {
                        m.kind == dr_model::v3::ModuleKind::Custom
                            && m.config.module.as_ref().map(|id| id.as_str())
                                == Some(module.as_str())
                    })
                })
                .map(|t| t.id.to_string())
                .collect())
        })?;
        let book_doc = format!("book:{}", key.book);
        let mut held: Vec<RecordPrecondition> = Vec::new();
        {
            let turns = self.turns.lock().expect("tool observations");
            let turn = turns.get(key);
            for template in &users {
                let subject = format!("entry_template:{template}");
                let read = [subject.clone(), "entry_template:*".to_owned()]
                    .into_iter()
                    .find(|s| turn.is_some_and(|turn| turn.has(s)))
                    .ok_or_else(|| Error::ReadRequired(subject.clone()))?;
                let turn = turn.expect("a read was found");
                held.extend(turn.book.records_of(&read).into_iter().filter(|r| {
                    r.key.collection == "templates"
                        && r.key
                            .path
                            .first()
                            .is_none_or(|id| id.as_str() == template.as_str())
                }));
            }
        }
        if held.is_empty() {
            return Ok(());
        }
        let keys: Vec<RecordKey> = held.iter().map(|r| r.key.clone()).collect();
        let now: HashMap<RecordKey, String> = ws
            .observe_records(&book_doc, &keys)?
            .into_iter()
            .map(|o| (o.key, o.digest))
            .collect();
        for expected in &held {
            let same = matches!(
                &expected.expected,
                dr_workspace::Expected::Digest(d) if now.get(&expected.key) == Some(d)
            );
            if !same {
                let subject = expected.subject();
                let mut turns = self.turns.lock().expect("tool observations");
                let turn = turns.entry(key.clone()).or_default();
                turn.book.forget("entry_template:*");
                for template in &users {
                    turn.book.forget(&format!("entry_template:{template}"));
                }
                let count = turn.conflicts.entry(subject.clone()).or_default();
                *count += 1;
                return Err(if *count >= 2 {
                    Error::ConflictLimit(subject)
                } else {
                    Error::Conflict(subject)
                });
            }
        }
        Ok(())
    }

    /// `project_template.save` writes the library's template document; the
    /// book is only read. [`Workspace::call_guarded`] holds no library
    /// write, so the save is held here to what this turn read of the
    /// template it replaces (`replace`, or the one a working copy edits):
    /// read in this turn, and still at that revision just before the write.
    /// A new template replaces nothing and needs no read. Nothing of the
    /// book changes, so no checkpoint is taken.
    fn save_project_template(
        &self,
        ws: &Workspace,
        actor: &Actor,
        key: &TurnKey,
        call: ResolvedCall,
    ) -> Result<Value> {
        let replaced = match call.arguments["replace"].as_str() {
            Some(id) => Some(id.to_owned()),
            None => ws.working_copy_template(&key.book)?,
        };
        if let Some(id) = &replaced {
            let subject = format!("project_template:{id}");
            let seen = {
                let turns = self.turns.lock().expect("tool observations");
                let turn = turns.get(key);
                if turn
                    .and_then(|turn| turn.conflicts.get(&subject))
                    .is_some_and(|count| *count >= 2)
                {
                    return Err(Error::ConflictLimit(subject));
                }
                turn.and_then(|turn| turn.templates.get(id)).copied()
            }
            .ok_or_else(|| Error::ReadRequired(subject.clone()))?;
            let now = ws.call(actor, "project_template.get", json!({"id": id}))?;
            if now["output"]["summary"]["revision"].as_i64() != Some(seen) {
                let mut turns = self.turns.lock().expect("tool observations");
                let turn = turns.entry(key.clone()).or_default();
                turn.templates.remove(id);
                turn.book.forget(&subject);
                let count = turn.conflicts.entry(subject.clone()).or_default();
                *count += 1;
                return Err(if *count >= 2 {
                    Error::ConflictLimit(subject)
                } else {
                    Error::Conflict(subject)
                });
            }
        }
        let result = ws
            .call(actor, &call.name, call.arguments.clone())
            .map_err(Error::from);
        // What the save replaced, and the list it is in, are read again.
        let mut turns = self.turns.lock().expect("tool observations");
        let turn = turns.entry(key.clone()).or_default();
        let saved = result
            .as_ref()
            .ok()
            .and_then(|value| value["output"]["id"].as_str())
            .map(str::to_owned);
        for id in replaced.iter().chain(&saved) {
            turn.templates.remove(id);
            turn.book.forget(&format!("project_template:{id}"));
        }
        turn.book.forget("project_template:*");
        result
    }

    /// A replacement inside one paragraph is held to that paragraph: what
    /// was written elsewhere in the document since it was read, the author
    /// typing on, does not refuse it. The version to write at, when the
    /// document has moved on and the paragraph is as it was shown.
    fn follow_paragraph(
        &self,
        ws: &Workspace,
        actor: &Actor,
        key: &TurnKey,
        call: &ResolvedCall,
    ) -> Result<Option<(String, String)>> {
        let doc = match call.name.as_str() {
            "prose.replace" => call.arguments["doc"].as_str().map(str::to_owned),
            "module.replace_prose" => resolve::prose_doc_from_module_args(&call.arguments),
            _ => None,
        };
        let (Some(doc), Some(block)) = (doc, call.arguments["block_id"].as_str()) else {
            return Ok(None);
        };
        let shown = {
            let turns = self.turns.lock().expect("tool observations");
            let read = turns.get(key).and_then(|turn| turn.reads.get(&doc));
            read.and_then(|read| Some((read.version.clone(), read.blocks.get(block)?.clone())))
        };
        let Some((version, text)) = shown else {
            return Ok(None);
        };
        if ws.version(&doc)? == version {
            return Ok(None);
        }
        let now = ws.call(actor, "prose.read", json!({"doc":doc,"limit":usize::MAX}))?;
        let same = now["output"]["paragraphs"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|p| p["block_id"] == block && p["text"] == text.as_str());
        Ok(now["output"]["version"]
            .as_str()
            .filter(|_| same)
            .map(|version| (doc, version.to_owned())))
    }

    fn write_with_checkpoint(
        &self,
        ws: &Workspace,
        actor: &Actor,
        key: &TurnKey,
        call: ResolvedCall,
        after_checkpoint: impl FnOnce(),
    ) -> Result<Value> {
        self.write_with_checkpoint_and(ws, actor, key, call, Vec::new(), after_checkpoint)
    }

    /// [`Self::write_with_checkpoint`], also held to `extra`: records the
    /// executor observed for this call itself (never content the model was
    /// shown).
    fn write_with_checkpoint_and(
        &self,
        ws: &Workspace,
        actor: &Actor,
        key: &TurnKey,
        call: ResolvedCall,
        extra: Vec<RecordPrecondition>,
        after_checkpoint: impl FnOnce(),
    ) -> Result<Value> {
        let canonical = call.arguments["doc"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| resolve::prose_doc_from_module_args(&call.arguments))
            .or_else(|| {
                call.arguments["id"]
                    .as_str()
                    .map(|id| format!("{}:{id}", call.name.split('.').next().unwrap_or_default()))
            })
            .or_else(|| {
                call.subjects
                    .iter()
                    .find(|subject| !subject.ends_with(":*"))
                    .cloned()
            })
            .or_else(|| call.targets.first().cloned())
            .ok_or_else(|| Error::Invalid("write has no guarded target".into()))?;
        let book_id = BookId::parse(&key.book).map_err(|e| Error::Invalid(e.to_string()))?;
        let is_v3 = is_v3_book(ws, &book_id)?;
        let book_doc = format!("book:{}", key.book);
        let task_block = if is_v3
            && call.name == "comment.update"
            && call.targets.iter().any(|d| !d.starts_with("book:"))
            && let Some(cid) = call.arguments["id"].as_str()
        {
            let cid = cid.to_owned();
            let bid = book_id.clone();
            ws.read_book_v3(&key.book, move |doc, _| {
                let b = dr_doc::v3::BorrowedBookV3::new(doc, &bid)?;
                Ok(b.view()
                    .comments()
                    .into_iter()
                    .find(|c| c.id.as_str() == cid)
                    .and_then(|c| c.projection.map(|p| p.block.to_string())))
            })?
        } else {
            None
        };
        let followed = self.follow_paragraph(ws, actor, key, &call)?;
        // What this write has to have read: the subjects of the call, each as
        // the read that covers it. Those reads are forgotten once it ran.
        let mut used: Vec<String> = Vec::new();
        let mut guards = {
            let turns = self.turns.lock().expect("tool observations");
            let turn = turns
                .get(key)
                .ok_or_else(|| Error::ReadRequired(canonical.clone()))?;
            if let Some(doc) = call
                .targets
                .iter()
                .find(|doc| turn.conflicts.get(*doc).copied().unwrap_or(0) >= 2)
            {
                return Err(Error::ConflictLimit(doc.clone()));
            }
            for subject in needed(&call) {
                let read = covering(turn, &call, &subject).ok_or(Error::ReadRequired(subject))?;
                used.push(read);
            }
            used.extend(
                offered(&call)
                    .iter()
                    .filter_map(|subject| covering(turn, &call, subject)),
            );
            // A prose document is held to the version it was read at. The
            // book is held to the records behind the subjects above, so a
            // change elsewhere in it neither refuses this write nor stops the
            // turn; only a subject with no records of its own (history) still
            // asks for the whole book to be as it was.
            let mut versions = HashMap::new();
            for doc in call.targets.iter().filter(|doc| **doc != book_doc) {
                let read = turn
                    .reads
                    .get(doc)
                    .ok_or_else(|| Error::ReadRequired(doc.clone()))?;
                let version = match &followed {
                    Some((followed, version)) if followed == doc => version,
                    _ => &read.version,
                };
                versions.insert(doc.clone(), version.clone());
            }
            let mut records: Vec<RecordPrecondition> = Vec::new();
            for subject in &used {
                if let Some(version) = turn.book.version_of(subject) {
                    versions.insert(book_doc.clone(), version.to_owned());
                }
                for record in turn.book.records_of(subject) {
                    if !records.contains(&record) {
                        records.push(record);
                    }
                }
            }
            if let Some(record) = records
                .iter()
                .map(RecordPrecondition::subject)
                .find(|record| turn.conflicts.get(record).copied().unwrap_or(0) >= 2)
            {
                return Err(Error::ConflictLimit(record));
            }
            if matches!(
                call.name.as_str(),
                "membership.remove" | "timeline_view.remove"
            ) {
                turn.book
                    .timeline_views
                    .as_ref()
                    .ok_or_else(|| Error::ReadRequired("timeline_view:*".into()))?
                    .require_membership_removal()?;
            }
            if matches!(
                call.name.as_str(),
                "timeline_view.put" | "timeline_view.put_pin" | "timeline_view.remove_pin"
            ) {
                let coverage = turn
                    .book
                    .timeline_views
                    .as_ref()
                    .ok_or_else(|| Error::ReadRequired("timeline_view:*".into()))?;
                if call.name == "timeline_view.put" {
                    let id = call.arguments["view"]["id"]
                        .as_str()
                        .ok_or_else(|| Error::Invalid("timeline view needs id".into()))?;
                    coverage.require_complete(id)?;
                } else {
                    let view = call.arguments["view"]
                        .as_str()
                        .ok_or_else(|| Error::Invalid("timeline view needs id".into()))?;
                    let pin = if call.name == "timeline_view.put_pin" {
                        &call.arguments["pin"]["id"]
                    } else {
                        &call.arguments["pin"]
                    };
                    coverage.require_pin(
                        view,
                        pin.as_str()
                            .ok_or_else(|| Error::Invalid("timeline pin needs id".into()))?,
                    )?;
                }
            }
            if call.name == "prose.replace" {
                let doc = call.arguments["doc"]
                    .as_str()
                    .ok_or_else(|| Error::Invalid("missing prose document".into()))?;
                let read = turn
                    .reads
                    .get(doc)
                    .ok_or_else(|| Error::ReadRequired(doc.into()))?;
                let find = call.arguments["find"].as_str().unwrap_or_default();
                let covered = if let Some(id) = call.arguments["block_id"].as_str() {
                    read.blocks.get(id).is_some_and(|text| text.contains(find))
                } else {
                    read.full_prose && read.blocks.values().any(|text| text.contains(find))
                };
                if !covered {
                    return Err(Error::ReadRequired(format!("paragraph in {doc}")));
                }
            } else if call.name == "module.replace_prose" {
                let doc = resolve::prose_doc_from_module_args(&call.arguments)
                    .ok_or_else(|| Error::Invalid("missing prose document".into()))?;
                let read = turn
                    .reads
                    .get(&doc)
                    .ok_or_else(|| Error::ReadRequired(doc.clone()))?;
                let find = call.arguments["find"].as_str().unwrap_or_default();
                let block_id = call.arguments["block_id"].as_str().unwrap_or_default();
                let covered = read
                    .blocks
                    .get(block_id)
                    .is_some_and(|text| text.contains(find));
                if !covered {
                    return Err(Error::ReadRequired(format!("paragraph in {doc}")));
                }
            } else if call.name.starts_with("prose.") || call.name == "module.set_prose" {
                // Link/restore/set_prose operations can touch unshown ranges or whole
                // documents. A partial prose window is insufficient evidence.
                for doc in &call.targets {
                    if !doc.starts_with("book:")
                        && !turn.reads.get(doc).is_some_and(|read| read.full_prose)
                    {
                        return Err(Error::ReadRequired(doc.clone()));
                    }
                }
            }
            if is_v3 && matches!(call.name.as_str(), "comment.create" | "comment.reanchor") {
                for doc in call.targets.iter().filter(|d| !d.starts_with("book:")) {
                    let read = turn
                        .reads
                        .get(doc)
                        .ok_or_else(|| Error::ReadRequired(doc.clone()))?;
                    let whole = ["range", "anchor"]
                        .iter()
                        .any(|k| call.arguments.get(*k).is_some_and(|v| !v.is_null()))
                        || call.arguments["part"]["kind"].as_str() == Some("embed");
                    let block = call.arguments["block_id"].as_str();
                    if (whole && !read.full_prose)
                        || block.is_some_and(|b| !read.blocks.contains_key(b))
                    {
                        return Err(Error::ReadRequired(format!("source prose in {doc}")));
                    }
                }
            }
            if is_v3 && call.name == "comment.update" {
                for doc in call.targets.iter().filter(|d| !d.starts_with("book:")) {
                    let read = turn
                        .reads
                        .get(doc)
                        .ok_or_else(|| Error::ReadRequired(doc.clone()))?;
                    let covered = read.full_prose
                        || task_block
                            .as_deref()
                            .is_some_and(|b| read.blocks.contains_key(b));
                    if !covered {
                        return Err(Error::ReadRequired(format!("source prose in {doc}")));
                    }
                }
            }
            records.extend(extra);
            WritePreconditions {
                versions,
                records,
                require_all: true,
            }
        };
        let mut captured = Vec::new();
        let skip_checkpoint = is_v3
            && matches!(call.name.as_str(), "comment.create" | "comment.reanchor")
            && !comment_input_valid_for_checkpoint(ws, &call, &guards)?;
        let mut result = if skip_checkpoint {
            after_checkpoint();
            ws.call_guarded(actor, &call.name, call.arguments.clone(), guards)
                .map_err(Error::from)
        } else {
            self.checkpoint_before_write(ws, actor, key, &call, &mut guards, &mut captured)
                .and_then(|()| {
                    after_checkpoint();
                    Ok(ws.call_guarded(actor, &call.name, call.arguments.clone(), guards)?)
                })
        };
        let mut projected_subjects = Vec::new();
        if is_v3 && let Ok(ref mut value) = result {
            projected_subjects =
                project_prose_comments_after_write(ws, actor, &key.book, &call, value)?;
        }
        // A later observation could contain unseen concurrent author changes;
        // never refresh an observation implicitly after a write. What this
        // write was made from has to be read again; what the turn read of
        // other records still stands. (A checkpoint changes the book too, but
        // none of the records a read is held to.)
        let mut turns = self.turns.lock().expect("tool observations");
        let turn = turns.entry(key.clone()).or_default();
        for target in call.targets.iter().filter(|doc| **doc != book_doc) {
            turn.reads.remove(target);
        }
        for subject in call.subjects.iter().chain(&used).chain(&projected_subjects) {
            turn.book.forget(subject);
            // The list a written record belongs to was read with it in it.
            if let Some((domain, id)) = subject.split_once(':')
                && !matches!(id, "*" | "all")
            {
                turn.book.forget(&format!("{domain}:*"));
                turn.book.forget(&format!("{domain}:all"));
            }
        }
        match result {
            Ok(value) => {
                if call.name == "entry.set_level"
                    && let Some(trashed) = value["output"]["trashed"].as_array()
                    && !trashed.is_empty()
                {
                    turn.book.forget("entry:roots");
                    turn.book.forget("entry:*");
                    turn.book.forget("entry:all");
                    for child in trashed.iter().filter_map(Value::as_str) {
                        turn.book.forget(&format!("entry:{child}"));
                        turn.book.forget(&format!("level:{child}"));
                    }
                }
                turn.checkpointed.extend(captured);
                Ok(value)
            }
            Err(Error::Workspace(WsError::Conflict(message)))
                if message.starts_with("stale observation:") =>
            {
                // Count by what the holder refused: the prose document, or
                // the record of the book, including the later document of a
                // multi-document call. Changing tool names or input shapes
                // must not reset the same target's CAS budget.
                let target = message
                    .trim_start_matches("stale observation:")
                    .trim()
                    .to_owned();
                let count = turn.conflicts.entry(target.clone()).or_default();
                *count += 1;
                // No automatic retry: a multi-document call may have receipts
                // before a later document's guard fails. M27 reconciles them.
                if *count >= 2 {
                    Err(Error::ConflictLimit(target))
                } else {
                    Err(Error::Conflict(target))
                }
            }
            Err(Error::Workspace(WsError::Conflict(message)))
                if message.starts_with("read required:") =>
            {
                Err(Error::ReadRequired(message))
            }
            Err(error) => Err(error),
        }
    }
}

/// The saved project templates a read showed, by id, at their revisions.
fn template_revisions(name: &str, output: &Value) -> Vec<(String, i64)> {
    let row = |row: &Value| Some((row["id"].as_str()?.to_owned(), row["revision"].as_i64()?));
    match name {
        "project_template.list" => output
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(row)
            .collect(),
        "project_template.get" => row(&output["summary"]).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// The modules of mine entry template `template` of `book` uses now.
fn custom_modules_of(ws: &Workspace, book: &str, template: &str) -> Result<Vec<String>> {
    let book_id = BookId::parse(book).map_err(|e| Error::Invalid(e.to_string()))?;
    let template = template.to_owned();
    Ok(ws.read_book_v3(book, move |doc, _| {
        let borrowed = dr_doc::v3::BorrowedBookV3::new(doc, &book_id)?;
        let view = borrowed.view();
        Ok(view
            .templates()
            .into_iter()
            .filter(|t| t.id.as_str() == template)
            .flat_map(|t| t.modules)
            .filter(|m| m.kind == dr_model::v3::ModuleKind::Custom)
            .filter_map(|m| m.config.module.map(|id| id.to_string()))
            .collect())
    })?)
}

/// The names of the book's copies of modules, by module id (a broken copy:
/// what its JSON still says).
fn copy_names(ws: &Workspace, book: &str) -> Result<HashMap<String, String>> {
    let book_id = BookId::parse(book).map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(ws.read_book_v3(book, move |doc, _| {
        let borrowed = dr_doc::v3::BorrowedBookV3::new(doc, &book_id)?;
        Ok(borrowed
            .view()
            .module_copies()
            .into_iter()
            .map(|(id, copy)| (id.to_string(), copy.name().unwrap_or_default()))
            .collect())
    })?)
}

/// The modules of mine a read showed, by id, as it showed them.
fn modules_shown(name: &str, output: &Value) -> Vec<(String, ModuleSeen)> {
    match name {
        "custom_module.list" => output
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| Some((row["id"].as_str()?.to_owned(), ModuleSeen::of_row(row))))
            .collect(),
        "custom_module.get" => output["summary"]["id"]
            .as_str()
            .map(|id| (id.to_owned(), ModuleSeen::of_detail(output)))
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// The modules of mine a call's entry template names (custom modules'
/// `config.module`), by the entry template they go into.
fn custom_modules_placed(call: &ResolvedCall) -> Vec<(String, String)> {
    let custom = |module: &Value| {
        (module["kind"] == "custom")
            .then(|| module["config"]["module"].as_str().map(str::to_owned))
            .flatten()
    };
    match call.name.as_str() {
        "entry_template.put_module" => call.arguments["template"]
            .as_str()
            .and_then(|template| {
                custom(&call.arguments["module"]).map(|id| (id, template.to_owned()))
            })
            .into_iter()
            .collect(),
        "entry_template.put" => {
            let template = &call.arguments["template"];
            let Some(tid) = template["id"].as_str() else {
                return Vec::new();
            };
            let mut out: Vec<(String, String)> = Vec::new();
            for id in template["modules"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(custom)
            {
                if !out.iter().any(|(seen, _)| *seen == id) {
                    out.push((id, tid.to_owned()));
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

/// The subjects a write needs read, beyond those its resolution names.
fn needed(call: &ResolvedCall) -> Vec<String> {
    let mut subjects = call.subjects.clone();
    let removed = match call.name.as_str() {
        "membership.remove" => Some(("host", "member")),
        "timeline_view.remove" => Some(("lane", "entry")),
        _ => None,
    };
    if let Some((host, member)) = removed {
        // The membership it removes has to have been read (in a list of
        // memberships, or among the members of its level).
        if let (Some(host), Some(member)) = (
            call.arguments[host].as_str(),
            call.arguments[member].as_str(),
        ) {
            subjects.push(format!("membership:{host}|{member}"));
        }
        // The removal is only allowed while every stored view was shown
        // whole: that evidence is the read of the views, and has to be
        // current.
        if !subjects.iter().any(|subject| subject == "timeline_view:*") {
            subjects.push("timeline_view:*".into());
        }
    }
    subjects
}

/// Reads a write is held to when the turn has them. Whether it needs them
/// depends on what is stored, which the command decides: adding a membership
/// replaces nothing, ordering one that exists replaces its order, and
/// without a read of it the workspace refuses that replacement.
fn offered(call: &ResolvedCall) -> Vec<String> {
    match call.name.as_str() {
        "membership.add" => match (
            call.arguments["host"].as_str(),
            call.arguments["member"].as_str(),
        ) {
            (Some(host), Some(member)) => vec![format!("membership:{host}|{member}")],
            _ => Vec::new(),
        },
        "entry.set_level" if call.arguments["level"] == false => call.arguments["id"]
            .as_str()
            .map(|id| vec![format!("level:{id}")])
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// The read of this turn that covers `subject` for `call`, by its subject.
fn covering(turn: &TurnState, call: &ResolvedCall, subject: &str) -> Option<String> {
    let has = |candidate: String| turn.has(&candidate).then_some(candidate);
    // A replacement that names an existing record is held to that record,
    // not to every record of its list.
    let named = match (call.name.as_str(), subject) {
        ("timeline_view.put", "timeline_view:*") => call.arguments["view"]["id"].as_str(),
        ("entry_template.put", "entry_template:*") => call.arguments["template"]["id"].as_str(),
        ("tab.put", "tab:*") => call.arguments["id"].as_str(),
        _ => None,
    };
    if let Some(id) = named
        && let Some(read) = has(format!("{}{id}", subject.trim_end_matches('*')))
    {
        return Some(read);
    }
    if let Some(read) = has(subject.to_owned()) {
        return Some(read);
    }
    if let Some(id) = subject.strip_prefix("entry:")
        && id != "*"
        && id != "all"
    {
        return has(format!("level:{id}"))
            .or_else(|| has("entry:*".into()))
            .or_else(|| has("entry:all".into()));
    }
    if let Some(rest) = subject.strip_prefix("module_inline:") {
        if let Some(read) = has(format!("module:{rest}")) {
            return Some(read);
        }
        if let Some((entry, _)) = rest.split_once(':') {
            return has(format!("module:{entry}:*"));
        }
    }
    for prefix in [
        "entry_template:",
        "timeline_view:",
        "relation_type:",
        "membership:",
        "tab:",
    ] {
        if let Some(id) = subject.strip_prefix(prefix)
            && id != "*"
        {
            return has(format!("{prefix}*"));
        }
    }
    if call.name == "entry_history.restore" {
        for prefix in ["fact:", "comment:"] {
            if let Some(id) = subject.strip_prefix(prefix)
                && !matches!(id, "*" | "all")
            {
                return has(format!("{prefix}*"));
            }
        }
        for prefix in ["asset:", "asset_folder:", "memory:"] {
            if let Some(id) = subject.strip_prefix(prefix)
                && !matches!(id, "*" | "all")
            {
                return has(format!("{prefix}all"));
            }
        }
        if let Some(rest) = subject.strip_prefix("plot_grid:")
            && let Some((entry, module)) = rest.split_once('/')
        {
            return has(format!("module:{entry}:{module}"));
        }
    }
    None
}

fn decode_valid_anchor(
    bytes: &dr_workspace::dto::AnchorBytes,
    vv: &loro::VersionVector,
) -> Option<dr_doc::anchor::Anchor> {
    let raw = bytes.bytes()?;
    let anchor = dr_doc::anchor::Anchor::decode(&raw)?;
    let body = loro::ContainerID::new_root(dr_doc::schema::prose::BODY, loro::ContainerType::Text);
    for c in [&anchor.start, &anchor.end] {
        if c.container != body {
            return None;
        }
        if let Some(id) = c.id
            && !vv.includes_id(id)
        {
            return None;
        }
    }
    Some(anchor)
}

fn comment_input_valid_for_checkpoint(
    ws: &Workspace,
    call: &ResolvedCall,
    guards: &WritePreconditions,
) -> Result<bool> {
    // If a guarded document is already stale, let checkpoint_before_write run
    // so its reservation fails with the canonical stale-observation conflict.
    for (doc, expected) in &guards.versions {
        if ws.version(doc)? != *expected {
            return Ok(true);
        }
    }
    match call.name.as_str() {
        "comment.create" => {
            if let Some(o) = call.arguments["origin"].as_str() {
                let parsed = dr_model::kind::CommentOrigin::parse(o);
                if !parsed.is_known()
                    || matches!(
                        parsed,
                        dr_model::kind::CommentOrigin::Marker | dr_model::kind::CommentOrigin::Task
                    )
                {
                    return Ok(false);
                }
            }
            let has_range = call.arguments.get("range").is_some_and(|v| !v.is_null());
            let has_anchor = call.arguments.get("anchor").is_some_and(|v| !v.is_null());
            let has_part = call.arguments.get("part").is_some_and(|v| !v.is_null());
            if (has_range && has_anchor) || (has_part && (has_range || has_anchor)) {
                return Ok(false);
            }
            for doc in call.targets.iter().filter(|d| !d.starts_with("book:")) {
                if ws.library().doc_info(doc)?.is_none() {
                    return Ok(false);
                }
                let Ok(doc_id) = dr_model::DocId::parse(doc) else {
                    return Ok(false);
                };
                let copy = ws.library().load_copy(doc)?;
                let Ok(prose) = dr_doc::prose::BorrowedProse::new(&copy, &doc_id) else {
                    return Ok(false);
                };
                let view = prose.view();
                if let Some(b) = call.arguments["block_id"].as_str()
                    && !view
                        .blocks()
                        .iter()
                        .any(|blk| blk.id.as_ref().map(|x| x.as_str()) == Some(b))
                {
                    return Ok(false);
                }
                if has_range {
                    let Some(arr) = call.arguments["range"].as_array() else {
                        return Ok(false);
                    };
                    let (Some(s), Some(e)) = (
                        arr.first().and_then(Value::as_u64),
                        arr.get(1).and_then(Value::as_u64),
                    ) else {
                        return Ok(false);
                    };
                    let (s, e) = (s as usize, e as usize);
                    if s >= e || e > view.len().saturating_sub(1) || view.anchor(s..e).is_none() {
                        return Ok(false);
                    }
                }
                if has_anchor {
                    let Ok(bytes) = serde_json::from_value::<dr_workspace::dto::AnchorBytes>(
                        call.arguments["anchor"].clone(),
                    ) else {
                        return Ok(false);
                    };
                    let Some(a) = decode_valid_anchor(&bytes, &copy.oplog_vv()) else {
                        return Ok(false);
                    };
                    if view.resolve(&a).is_none() {
                        return Ok(false);
                    }
                }
                if call.arguments["part"]["kind"].as_str() == Some("embed") {
                    let Some(eid_str) = call.arguments["part"]["embed"].as_str() else {
                        return Ok(false);
                    };
                    let Ok(eid) = dr_model::id::EmbedId::parse(eid_str) else {
                        return Ok(false);
                    };
                    if !view.embed_refs().into_iter().any(|(_, e)| e == eid)
                        || !matches!(
                            view.embed(&eid),
                            Some(dr_doc::prose::EmbedView::Asset { asset: Some(_), .. })
                        )
                    {
                        return Ok(false);
                    }
                }
            }
            Ok(true)
        }
        "comment.reanchor" => {
            if call.arguments.get("anchor").is_none() {
                return Ok(false);
            }
            if call.arguments.get("anchor").is_some_and(|v| !v.is_null()) {
                let prose_docs: Vec<&String> = call
                    .targets
                    .iter()
                    .filter(|d| !d.starts_with("book:"))
                    .collect();
                if prose_docs.is_empty() {
                    return Ok(false);
                }
                for doc in prose_docs {
                    if ws.library().doc_info(doc)?.is_none() {
                        return Ok(false);
                    }
                    let copy = ws.library().load_copy(doc)?;
                    let Ok(bytes) = serde_json::from_value::<dr_workspace::dto::AnchorBytes>(
                        call.arguments["anchor"].clone(),
                    ) else {
                        return Ok(false);
                    };
                    if decode_valid_anchor(&bytes, &copy.oplog_vv()).is_none() {
                        return Ok(false);
                    }
                }
            }
            Ok(true)
        }
        _ => Ok(true),
    }
}

fn parse_todo_marker(text: &str) -> Option<String> {
    let lead = text.chars().take_while(|c| c.is_whitespace()).count();
    let rest: String = text.chars().skip(lead).collect();
    let word =
        if rest.len() >= 4 && rest.is_char_boundary(4) && rest[..4].eq_ignore_ascii_case("todo") {
            4
        } else if rest.starts_with("待办") {
            2
        } else {
            return None;
        };
    let after: Vec<char> = rest.chars().skip(word).collect();
    let sep = after
        .iter()
        .take_while(|c| c.is_whitespace() || **c == ':' || **c == '：')
        .count();
    if sep == 0 {
        return None;
    }
    let task: String = after[sep..].iter().collect();
    Some(task.trim().to_owned())
}

fn project_prose_comments_after_write(
    ws: &Workspace,
    actor: &Actor,
    book: &str,
    call: &ResolvedCall,
    value: &mut Value,
) -> Result<Vec<String>> {
    let docs: Vec<String> = match call.name.as_str() {
        "prose.replace" | "prose.restore" => call.arguments["doc"]
            .as_str()
            .map(str::to_owned)
            .into_iter()
            .collect(),
        "module.replace_prose" | "module.set_prose"
            if call.arguments["template"] != Value::Bool(true) =>
        {
            resolve::prose_doc_from_module_args(&call.arguments)
                .into_iter()
                .collect()
        }
        "entry.create" => {
            if let Some(eid) = value["output"]["id"].as_str() {
                ws.library()
                    .docs(Some(book), None)?
                    .into_iter()
                    .filter(|info| {
                        matches!(
                            dr_model::DocId::parse(&info.doc_id),
                            Ok(dr_model::DocId::Body(b)) if b.entry().as_str() == eid
                        )
                    })
                    .map(|info| info.doc_id)
                    .collect()
            } else {
                Vec::new()
            }
        }
        _ => return Ok(Vec::new()),
    };
    if docs.is_empty() {
        return Ok(Vec::new());
    }
    let book_id = BookId::parse(book).map_err(|e| Error::Invalid(e.to_string()))?;
    let mut forgotten = Vec::new();
    for doc_str in docs {
        let Ok(dr_model::DocId::Body(body_id)) = dr_model::DocId::parse(&doc_str) else {
            continue;
        };
        let doc_id = dr_model::DocId::Body(body_id.clone());
        if ws.library().doc_info(&doc_str)?.is_none() {
            continue;
        }
        let copy = ws.library().load_copy(&doc_str)?;
        let Ok(prose) = dr_doc::prose::BorrowedProse::new(&copy, &doc_id) else {
            continue;
        };
        let view = prose.view();
        let mut markers: Vec<(String, String)> = Vec::new();
        let mut has_tasks = false;
        for p in view.paragraphs() {
            let Some(block) = p.id.as_ref().map(ToString::to_string) else {
                continue;
            };
            if p.attrs.list == Some(dr_model::kind::ListKind::Task) {
                has_tasks = true;
            }
            if let Some(task) = parse_todo_marker(&p.text())
                && !markers.iter().any(|(b, _)| b == &block)
            {
                markers.push((block, task));
            }
        }
        if markers.is_empty() && !has_tasks {
            let entry_str = body_id.entry().to_string();
            let mod_id = body_id.module().clone();
            let bid = book_id.clone();
            let has_existing = ws.read_book_v3(book, move |bdoc, _| {
                let b = dr_doc::v3::BorrowedBookV3::new(bdoc, &bid)?;
                Ok(b.view().comments().into_iter().any(|c| {
                    c.projection.is_some()
                        && c.target.as_ref().is_some_and(|t| {
                            t.kind == dr_model::kind::EntityKind::Entry && t.id == entry_str
                        })
                        && c.target_module.as_ref() == Some(&mod_id)
                }))
            })?;
            if !has_existing {
                continue;
            }
        }
        let markers_json: Vec<Value> = markers
            .into_iter()
            .map(|(block, task)| json!({"block": block, "task": task}))
            .collect();
        let proj = ws.call(
            actor,
            "comment.project",
            json!({
                "doc": doc_str,
                "markers": markers_json,
                "tasks": [],
            }),
        )?;
        if let Some(proj_effects) = proj["effects"].as_array()
            && !proj_effects.is_empty()
        {
            for effect in proj_effects {
                if let (Some(domain), Some(id)) = (effect["domain"].as_str(), effect["id"].as_str())
                {
                    forgotten.push(format!("{domain}:{id}"));
                }
            }
            if let Some(effects) = value.get_mut("effects").and_then(Value::as_array_mut) {
                effects.extend(proj_effects.iter().cloned());
            }
        }
    }
    Ok(forgotten)
}

impl ToolExecutor for AgentTools {
    fn descriptors(&self) -> Vec<ToolDescriptor> {
        vec![search_descriptor(), call_descriptor()]
    }
    fn describe(&self, call: &ToolCall) -> Option<ToolDescriptor> {
        match call.name.as_str() {
            "tool_search" => Some(search_descriptor()),
            "call_tool" => call.arguments["name"]
                .as_str()
                .and_then(|name| self.catalog.descriptor(name)),
            _ => None,
        }
    }
    fn describe_in_book(
        &self,
        workspace: &Workspace,
        book: &BookId,
        call: &ToolCall,
    ) -> Option<ToolDescriptor> {
        match call.name.as_str() {
            "tool_search" => Some(search_descriptor()),
            "call_tool" => {
                let request: CallRequest = serde_json::from_value(call.arguments.clone()).ok()?;
                let catalog = self.catalog_for_book(workspace, book).ok()?;
                match request.descriptor_in(&catalog, book) {
                    Ok(Some(descriptor)) => Some(descriptor),
                    Ok(None) => None,
                    Err(_) => request.is_action().then(|| ToolDescriptor {
                        name: request.name,
                        revision: String::new(),
                        description: String::new(),
                        input_schema: json!({}),
                        access: ToolAccess::Write,
                        policy: ToolPolicy::Local,
                    }),
                }
            }
            _ => None,
        }
    }
    fn finish_session(&self, session: &str) {
        self.forget_session(session);
    }
    fn context(
        &self,
        workspace: &Workspace,
        book: &BookId,
        session: &str,
    ) -> dr_agent::Result<Vec<dr_agent::context::Contribution>> {
        let focus = self.focus.lock().expect("tool focus").get(session).cloned();
        let Some(structure) = self
            .structure_context(workspace, book, focus.as_ref())
            .map_err(|e| dr_agent::Error::Protocol(e.to_string()))?
        else {
            return Ok(Vec::new());
        };
        let contribution = structure
            .to_contribution()
            .map_err(|e| dr_agent::Error::Protocol(e.to_string()))?;
        Ok(vec![contribution])
    }
    fn execute(
        &self,
        context: ToolContext,
        call: ToolCall,
    ) -> BoxFuture<'static, dr_agent::Result<ToolOutput>> {
        let facade = self.clone();
        let key = turn_key(&context.book, &context.actor);
        let lease = self.lease(&key.session);
        let (external, turns) = (context.is_external(), self.turns.clone());
        async move {
            let (tx, rx) = oneshot::channel();
            std::thread::Builder::new()
                .name("dr-agent-facade".into())
                .spawn(move || {
                    let result = (|| -> Result<Value> {
                        if context.cancellation.is_cancelled() {
                            return Err(Error::Invalid("cancelled before tool entry".into()));
                        }
                        let catalog =
                            facade.catalog_for_book(context.workspace(), &context.book)?;
                        match call.name.as_str() {
                            "tool_search" => {
                                let search: Search = serde_json::from_value(call.arguments)
                                    .map_err(|e| Error::Invalid(e.to_string()))?;
                                search.validate()?;
                                Ok(catalog.search(search))
                            }
                            "call_tool" => {
                                let request: CallRequest =
                                    serde_json::from_value(call.arguments)
                                        .map_err(|e| Error::Invalid(e.to_string()))?;
                                if !context.descriptor.revision.is_empty()
                                    && request.descriptor_in(&catalog, &context.book)?.as_ref()
                                        != Some(&context.descriptor)
                                {
                                    return Err(Error::Invalid(
                                        "tool definition changed; search again".into(),
                                    ));
                                }
                                let (value, resolved) = facade.invoke_leased_with_resolved(
                                    context.workspace(),
                                    &context.book,
                                    &context.actor,
                                    request,
                                    &lease,
                                )?;
                                evidence::capture(&context, &resolved, &value)?;
                                Ok(bound_tool_output(&resolved.name, value))
                            }
                            _ => Err(Error::Invalid("unknown tool envelope".into())),
                        }
                    })();
                    let _ = tx.send(result);
                })
                .map_err(|e| dr_agent::Error::Tool(e.to_string()))?;
            let result = rx
                .await
                .map_err(|_| dr_agent::Error::Tool("tool facade worker panicked".into()))?;
            Ok(match result {
                Ok(value) => ToolOutput::Value(value),
                // A client outside has no turn to stop, only its connection.
                // It reads again and goes on, as often as it likes.
                Err(Error::ConflictLimit(target)) if external => {
                    let mut turns = turns.lock().expect("tool observations");
                    if let Some(turn) = turns.get_mut(&key) {
                        turn.conflicts.remove(&target);
                    }
                    ToolOutput::Error(error_value(Error::Conflict(target)))
                }
                Err(error @ Error::ConflictLimit(_)) => ToolOutput::Stop(error_value(error)),
                Err(error) => ToolOutput::Error(error_value(error)),
            })
        }
        .boxed()
    }
}

/// Cap oversized non-prose tool results so a single unbounded list/read cannot
/// saturate the model's context window while keeping `effects` intact.
fn bound_tool_output(name: &str, value: Value) -> Value {
    const MAX_BYTES: usize = 256 * 1024;
    const PREVIEW_BYTES: usize = 240 * 1024;
    if matches!(name, "prose.read" | "module.read_prose") {
        return value;
    }
    let Ok(serialized) = serde_json::to_string(&value) else {
        return value;
    };
    if serialized.len() <= MAX_BYTES {
        return value;
    }
    let mut cut = PREVIEW_BYTES.min(serialized.len());
    while cut > 0 && !serialized.is_char_boundary(cut) {
        cut -= 1;
    }
    let effects = value.get("effects").cloned().unwrap_or_else(|| json!([]));
    json!({
        "output": {
            "truncated": true,
            "original_bytes": serialized.len(),
            "preview": &serialized[..cut],
            "hint": "Tool output exceeded the size budget; use filters, narrower queries, or pagination parameters (offset/limit) to read specific items."
        },
        "effects": effects
    })
}

fn turn_key(book: &BookId, actor: &Actor) -> TurnKey {
    match actor {
        Actor::Agent { session, turn, .. } => TurnKey {
            book: book.to_string(),
            session: session.clone(),
            turn: *turn,
        },
        _ => TurnKey {
            book: book.to_string(),
            session: actor.journal_key(),
            turn: 0,
        },
    }
}
fn error_value(error: Error) -> Value {
    let code = match &error {
        Error::ReadRequired(_) => "read_required".into(),
        Error::Conflict(_) => "conflict".into(),
        Error::ConflictLimit(_) => "conflict_limit".into(),
        Error::Workspace(error) => error.code(),
        _ => "invalid".into(),
    };
    let mut message = error.to_string();
    if let Error::ReadRequired(subject) = &error
        && let Some(read) = resolve::read_of(subject)
    {
        message = format!("{message}; {read} reads it");
    }
    json!({"error":{"code":code,"message":message}})
}
fn search_descriptor() -> ToolDescriptor {
    ToolDescriptor{name:"tool_search".into(),revision:"m29-search-v2".into(),description:"Find book tools by a few words, English or Chinese. Search before calling an unfamiliar tool.".into(),input_schema:json!({"type":"object","properties":{"query":{"type":"string"},"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":50}},"additionalProperties":false}),access:ToolAccess::Read,policy:ToolPolicy::Local}
}
fn call_descriptor() -> ToolDescriptor {
    ToolDescriptor{name:"call_tool".into(),revision:"m29-call-v2".into(),description:"Call a discovered book tool or template action. Read a target before editing it; reread after any conflict. For prose.replace, edited_text may be the edited text of prose.read with `projection: true`. Structural prose edits are not available.".into(),input_schema:json!({"type":"object","properties":{"name":{"type":"string"},"action":{"type":"object","properties":{"level":{"type":"string"},"path":{"type":"array","items":{"type":"string"},"minItems":1},"verb":{"type":"string"}},"required":["verb"],"additionalProperties":false},"arguments":{"type":"object"},"revision":{"type":"string"},"edited_text":{"type":"string"}},"required":["arguments"],"oneOf":[{"required":["name"]},{"required":["action"]}],"additionalProperties":false}),access:ToolAccess::Write,policy:ToolPolicy::Local}
}

#[cfg(test)]
mod tests {
    use super::*;
    use dr_testkit::seed::{self, Preset};

    #[test]
    fn a_write_refused_unread_names_the_tool_that_reads_it() {
        for (subject, read) in [
            ("prose:body/x", "prose.read"),
            ("entry:x", "entry.get"),
            ("entry:*", "entry.list"),
            ("timeline_view:x", "timeline_view.list"),
            ("paragraph in prose:body/x", "prose.read"),
        ] {
            let said = error_value(Error::ReadRequired(subject.into()));
            assert_eq!(said["error"]["code"], "read_required");
            let said = said["error"]["message"].as_str().unwrap();
            assert!(said.contains(read), "{subject}: {said}");
        }
    }

    #[test]
    fn read_finishing_after_session_end_cannot_publish_write_authority() {
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::open_dir(dir.path(), "m29-late-read").unwrap();
        let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
        seeded.write_to(ws.library()).unwrap();
        let book = seeded.books[0].book_id().clone();
        let tools = AgentTools::new();
        let actor = Actor::agent("late-read", 1, "read");
        let key = turn_key(&book, &actor);
        let lease = tools.lease(&key.session);
        let resolved = resolve::resolve(&ws, &book, "entry.list", json!({"all":true})).unwrap();

        // This read passed its entry gate before the run ended. Its underlying
        // F3 read may still finish after cancellation dropped the async waiter.
        tools.forget_session(&key.session);
        assert!(matches!(
            tools.read(&ws, &actor, &key, &resolved, &lease),
            Err(Error::Invalid(_))
        ));
        let chapters = json!({"output":dr_testkit::seed::acceptance::entries_by_template(&ws,&book,"tpl-chapter")});
        let result = tools.invoke(&ws, &book, &actor, CallRequest {
            name: "entry.update".into(),
            arguments: json!({"id":chapters["output"][0]["id"],"title":chapters["output"][0]["title"]}),
            revision: None,
            edited_text: None,
        });
        assert!(matches!(result, Err(Error::ReadRequired(_))), "{result:?}");
        assert!(
            ws.library()
                .settlements(Some("late-read"), None)
                .unwrap()
                .is_empty()
        );
        ws.close();
    }
}

#[cfg(test)]
#[path = "checkpoint_tests.rs"]
mod checkpoint_tests;
