//! Read-only review of format-5 books. Grouping is by entry (or standalone
//! asset); neither grouping nor navigation passes through the legacy NavTarget.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dr_doc::prose::{BorrowedProse, EmbedView};
use dr_doc::v3::BorrowedBookV3;
use dr_editor::decor::Original;
use dr_model::{
    DocId,
    id::{BodyDocId, BookId, CommentId},
    kind::EntityKind,
    shared::BlockSnapshot,
    v3::{self as m, CommentV3, FieldType, FieldValue},
};
use dr_store::OpenDoc;
use dr_workspace::{Result, Workspace, WsError};

use crate::{Filter, OriginFilter, SortOrder};

/// The host maps this directly to the shell's versioned Target.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Entry { id: String, module: Option<String> },
    Material(String),
}

impl Target {
    /// An entry without a module means all of that entry's comments.
    fn contains(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Entry { id, module },
                Self::Entry {
                    id: other,
                    module: other_module,
                },
            ) => id == other && (module.is_none() || module == other_module),
            _ => self == other,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    On(Target),
    Gone,
    Floating,
}

/// Sub-target descriptor formatted with the panel's active [`dr_i18n::I18n`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PartWhere {
    #[default]
    Floating,
    /// Whole entry (`module: None`, `part: None`): no `where` label, no quote.
    WholeEntry,
    /// Whole module (`module: Some`, `part: None`, unanchored): `module_name` only.
    WholeModule,
    /// Prose selection or `TODO:` marker: `module_name`.
    Prose,
    /// Structured sub-part (`field`, `kv_row`, `plot_cell`, `patch`): `"{module_name} · {part}"`.
    NamedPart(String),
    /// Media-module item or prose file embed: `module_name`, optional asset name, optional region.
    EntryAsset {
        asset_title: Option<String>,
        region: Option<Option<u32>>,
    },
    /// Standalone asset in the asset library: whole file (`None`) or region (`Some(page)`).
    StandaloneAsset { region: Option<Option<u32>> },
}

#[derive(Clone, Debug)]
pub struct Item {
    pub comment: CommentV3,
    /// Display rich body resolved against live entry titles and `ws.auto_links()`.
    pub rich_body: m::RichText,
    /// Navigation target for the `→` jump button (`Entry` fallback when `target_missing`).
    pub target: Option<Target>,
    /// Exact scope targets matched when `当前` (`current_only`) is active.
    pub scope_targets: Vec<Target>,
    pub title: String,
    pub module_name: Option<String>,
    /// The module is no longer declared on the entry's template, but stored prose remains.
    pub retained: bool,
    /// The sub-part, embed or unretained module on a live entry is gone (`找不到原处`).
    pub target_missing: bool,
    pub part_where: PartWhere,
    pub part_quote: Option<String>,
    pub place: Place,
    /// Paragraph ordinal inside the target prose document (for `SortOrder::Position`).
    pub prose_order: Option<usize>,
}

impl Item {
    /// When the comment last changed: `updated_at`, or its creation for one
    /// written before comments kept the time (`SortOrder::Updated`).
    fn modified(&self) -> Option<dr_model::Timestamp> {
        self.comment.updated_at.or(self.comment.created_at)
    }

    /// Shared visual card data; source identity remains in `target`/`place`.
    pub fn card(&self) -> dr_workspace::dto::CommentInfo {
        let c = &self.comment;
        let quote = if c.origin == dr_model::kind::CommentOrigin::Marker {
            None
        } else {
            self.part_quote.clone().or_else(|| c.quote.clone())
        };
        dr_workspace::dto::CommentInfo {
            id: c.id.to_string(),
            target: c.target.as_ref().map(dr_workspace::dto::Target::from),
            module: c.target_module.as_ref().map(ToString::to_string),
            part: c.part.as_ref().map(dr_workspace::dto::CommentPartDto::from),
            unlocated: self.place == Place::Gone || self.target_missing,
            target_block: c.target_block.as_ref().map(ToString::to_string),
            anchored: c.anchor.is_some(),
            quote,
            body: c.body.clone(),
            status: c.status.as_str().into(),
            origin: c.origin.as_str().into(),
            author_kind: c.author_kind.as_str().into(),
            author_name: c.author_name.clone(),
            source: c.source.as_str().into(),
            agent_conversation: c.agent_conversation.clone(),
            projection: c.projection.as_ref().map(|p| p.kind.as_str().into()),
            created_at: c.created_at.map(|t| t.0),
            updated_at: c.updated_at.map(|t| t.0),
        }
    }

    pub fn matches_scope(&self, scope: &Target) -> bool {
        self.scope_targets.iter().any(|t| scope.contains(t))
    }
}

#[derive(Clone, Debug)]
pub struct Group {
    pub place: Place,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub open: Vec<Group>,
    pub resolved: Vec<Group>,
    pub resolved_count: usize,
}

/// What the cards were last listed by, and as what.
type Listed = (
    (OriginFilter, Filter, Option<Target>, SortOrder),
    Arc<crate::Listing>,
);

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub book_name: String,
    pub items: Vec<Item>,
    /// [`Self::cards_sorted`] is asked for in every frame, and with 1800
    /// comments listing them took most of it (X-r5b-3).
    listed: RefCell<Option<Listed>>,
    /// Live entries `(id, title)` in this book, for retargeting comments.
    pub live_entries: Vec<(String, String)>,
    preconditions: HashMap<String, dr_workspace::RecordPrecondition>,
    by_id: HashMap<String, usize>,
    by_place: HashMap<Target, usize>,
}

fn invalid(e: impl ToString) -> WsError {
    WsError::Invalid(e.to_string())
}

fn format_field_value(
    val: &FieldValue,
    field_type: Option<FieldType>,
    entries: &std::collections::BTreeMap<m::EntryId, m::Entry>,
) -> Option<String> {
    match val {
        FieldValue::Null => None,
        FieldValue::Bool(b) => Some(if *b { "true".into() } else { "false".into() }),
        FieldValue::Number(n) => {
            if n.fract() == 0.0 && n.is_finite() {
                Some(format!("{}", *n as i64))
            } else {
                Some(n.to_string())
            }
        }
        FieldValue::Text(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return None;
            }
            if field_type == Some(FieldType::EntityRef)
                && let Ok(eid) = m::EntryId::parse(trimmed)
                && let Some(e) = entries.get(&eid)
                && !e.title.trim().is_empty()
            {
                return Some(e.title.clone());
            }
            Some(trimmed.to_owned())
        }
        FieldValue::List(items) => {
            let parts: Vec<&str> = items
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            (!parts.is_empty()).then(|| parts.join("、"))
        }
    }
}

/// Read comments and source names in one book snapshot, without opening or
/// creating unreferenced prose documents. Ancestor trash hides navigation, not comments.
pub fn load(ws: &Workspace, book: &str) -> Result<Snapshot> {
    let id = BookId::parse(book).map_err(invalid)?;
    let embedded: Vec<(m::EntryId, m::ModuleId)> = ws.read_book_v3(book, {
        let id = id.clone();
        move |doc, _| {
            let b = BorrowedBookV3::new(doc, &id).map_err(invalid)?;
            Ok(b.view()
                .comments()
                .into_iter()
                .filter_map(|c| match (&c.target, &c.target_module, &c.part) {
                    (Some(t), Some(module), Some(m::CommentPart::Embed { .. }))
                        if t.kind == EntityKind::Entry =>
                    {
                        Some((m::EntryId::parse(&t.id).ok()?, module.clone()))
                    }
                    _ => None,
                })
                .collect::<HashSet<_>>()
                .into_iter()
                .collect())
        }
    })?;
    let mut embeds: HashMap<(m::EntryId, m::ModuleId), Option<HashSet<m::EmbedId>>> =
        HashMap::with_capacity(embedded.len());
    let mut embed_assets: HashMap<(m::EntryId, m::ModuleId, m::EmbedId), m::AssetId> =
        HashMap::new();
    for (e, module) in embedded {
        let set = ws.prose_file_embeds(&e, &module);
        if let Some(ids) = set.clone() {
            let doc_id = DocId::Body(BodyDocId::new(e.clone(), module.clone()));
            if let Ok(handle) = ws
                .library()
                .open_doc(&doc_id.to_string(), OpenDoc::Existing)
                && let Ok(pairs) = handle.read(move |doc| {
                    let mut out = Vec::new();
                    if let Ok(prose) = BorrowedProse::new(doc, &doc_id) {
                        let pv = prose.view();
                        for eid in ids {
                            if let Some(EmbedView::Asset {
                                asset: Some(asset), ..
                            }) = pv.embed(&eid)
                            {
                                out.push((eid, asset));
                            }
                        }
                    }
                    out
                })
            {
                for (eid, asset) in pairs {
                    embed_assets.insert((e.clone(), module.clone(), eid), asset);
                }
            }
        }
        embeds.insert((e, module), set);
    }

    let allow_auto_links = ws.auto_links();
    let book_doc = format!("book:{book}");
    let book_doc_for_obs = book_doc.clone();
    let (book_name, live_entries, mut items, pending_retained, preconditions) = ws
        .library()
        .open_doc(&book_doc, OpenDoc::Existing)?
        .read(move |doc| {
            if !dr_doc::v3::is_book_doc(doc) {
                return Err(invalid("v3 review requires a v3 book"));
            }
            let b = BorrowedBookV3::new(doc, &id).map_err(invalid)?;
            let v = b.view();
            let meta = v.meta();
            if meta.deleted_at.is_some() {
                return Err(invalid("book is in the trash"));
            }
            let book_name = meta.name.clone();
            let templates = v.templates_map();
            let entries = v.entry_headers_with(&templates);
            let mut node_live = HashSet::with_capacity(entries.len());
            let mut node_all = HashSet::with_capacity(entries.len());
            for (eid, e) in &entries {
                node_all.insert(eid.to_string());
                if !e.is_trashed() {
                    node_live.insert(eid.to_string());
                }
            }
            let live_ids: HashSet<String> = entries
                .values()
                .filter(|e| {
                    !e.is_trashed()
                        && m::effective_ancestors(&entries, &e.id)
                            .iter()
                            .all(|a| entries.get(a).is_some_and(|a| !a.is_trashed()))
                })
                .map(|e| e.id.to_string())
                .collect();
            let mut live_entries: Vec<(String, String)> = entries
                .values()
                .filter(|e| live_ids.contains(e.id.as_str()))
                .map(|e| (e.id.to_string(), e.title.clone()))
                .collect();
            live_entries.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
            let entry_sets = (node_live, node_all);
            let comments = v.comments_with_embeds(Some(&entry_sets), &mut |e, module| {
                embeds.get(&(e.clone(), module.clone())).cloned().flatten()
            });
            if comments.is_empty() {
                return Ok((
                    book_name,
                    live_entries,
                    Vec::new(),
                    Vec::new(),
                    HashMap::new(),
                ));
            }
            let obs_keys: Vec<dr_workspace::RecordKey> = comments
                .iter()
                .map(|c| dr_workspace::RecordKey::record("comments", c.id.as_str()))
                .collect();
            let preconditions: HashMap<String, dr_workspace::RecordPrecondition> =
                dr_workspace::observe_records_in(&book_doc_for_obs, doc, &id, &obs_keys)?
                    .into_iter()
                    .filter_map(|obs| {
                        let cid = obs.key.path.first()?.clone();
                        Some((cid, dr_workspace::RecordPrecondition::from(obs)))
                    })
                    .collect();

            let mut full_entries: HashMap<m::EntryId, Option<m::Entry>> = HashMap::new();
            let mut patches_cache: HashMap<(m::EntryId, m::ModuleId), Vec<m::PatchV3>> =
                HashMap::new();
            let mut grids_cache: HashMap<(m::EntryId, m::ModuleId), Option<m::PlotGridV3>> =
                HashMap::new();
            let mut assets_cache: HashMap<m::AssetId, Option<dr_model::shared::Asset>> =
                HashMap::new();
            let mut pending_retained: Vec<(usize, String, String, String)> = Vec::new();

            let items: Vec<Item> = comments
                .into_iter()
                .enumerate()
                .map(|(idx, comment)| {
                    let rich_body = v
                        .read_comment_rich_body(&comment.id, &entries, allow_auto_links)
                        .unwrap_or_else(|| {
                            let mut linked = comment.body.clone();
                            if !allow_auto_links {
                                linked.links.retain(|l| l.manual);
                            }
                            m::RichText::from_linked(&linked)
                        });
                    let Some(target_ref) = &comment.target else {
                        return Item {
                            comment,
                            rich_body,
                            target: None,
                            scope_targets: Vec::new(),
                            title: String::new(),
                            module_name: None,
                            retained: false,
                            target_missing: false,
                            part_where: PartWhere::Floating,
                            part_quote: None,
                            place: Place::Floating,
                            prose_order: None,
                        };
                    };

                    match target_ref.kind {
                        EntityKind::Asset => {
                            let Ok(aid) = m::AssetId::parse(&target_ref.id) else {
                                return gone_item(comment, rich_body);
                            };
                            let asset = assets_cache
                                .entry(aid.clone())
                                .or_insert_with(|| v.asset(&aid))
                                .clone();
                            let Some(asset) = asset else {
                                return gone_item(comment, rich_body);
                            };
                            let title = if asset.name.trim().is_empty() {
                                aid.to_string()
                            } else {
                                asset.name.clone()
                            };
                            let region = match &comment.part {
                                Some(m::CommentPart::Region { region }) => Some(region.page),
                                _ => None,
                            };
                            let mat_target = Target::Material(aid.to_string());
                            Item {
                                comment,
                                rich_body,
                                target: Some(mat_target.clone()),
                                scope_targets: vec![mat_target.clone()],
                                title,
                                module_name: None,
                                retained: false,
                                target_missing: false,
                                part_where: PartWhere::StandaloneAsset { region },
                                part_quote: None,
                                place: Place::On(mat_target),
                                prose_order: None,
                            }
                        }
                        EntityKind::Entry => {
                            let Ok(eid) = m::EntryId::parse(&target_ref.id) else {
                                return gone_item(comment, rich_body);
                            };
                            if !live_ids.contains(eid.as_str()) {
                                return gone_item(comment, rich_body);
                            }
                            let Some(header) = entries.get(&eid) else {
                                return gone_item(comment, rich_body);
                            };
                            let title = header.title.clone();
                            let entry_only = Target::Entry {
                                id: eid.to_string(),
                                module: None,
                            };
                            let place = Place::On(entry_only.clone());

                            let Some(mod_id) = comment.target_module.clone() else {
                                return Item {
                                    comment,
                                    rich_body,
                                    target: Some(entry_only.clone()),
                                    scope_targets: vec![entry_only],
                                    title,
                                    module_name: None,
                                    retained: false,
                                    target_missing: false,
                                    part_where: PartWhere::WholeEntry,
                                    part_quote: None,
                                    place,
                                    prose_order: None,
                                };
                            };

                            let mod_str = mod_id.to_string();
                            let definition = header
                                .effective_template(&templates)
                                .and_then(|t| t.modules.iter().find(|m| m.id == mod_id));
                            // Its entry has another template now, without
                            // the module: it goes by the name it has in the
                            // one it came from, never by its id. Which one
                            // that was is not kept; templates share ids, so
                            // only the field's own or a name they agree on
                            // is told.
                            let known = definition.or_else(|| {
                                let mut of = templates
                                    .values()
                                    .filter_map(|t| t.modules.iter().find(|m| m.id == mod_id));
                                if let Some(m::CommentPart::Field { field }) = &comment.part {
                                    let has = |m: &&m::ModuleSpec| {
                                        m.config.defs.iter().any(|d| d.id == field.as_str())
                                    };
                                    return of.find(has);
                                }
                                let first = of.next()?;
                                of.all(|m| m.name == first.name).then_some(first)
                            });
                            let module_name = known.map(|m| m.name.clone());
                            let entry_mod = Target::Entry {
                                id: eid.to_string(),
                                module: Some(mod_str.clone()),
                            };

                            if comment.part.is_none() {
                                let is_whole_module = comment.anchor.is_none()
                                    && comment.target_block.is_none()
                                    && comment.quote.as_deref().is_none_or(|q| q.trim().is_empty())
                                    && comment.origin != dr_model::kind::CommentOrigin::Marker
                                    && comment.origin != dr_model::kind::CommentOrigin::Task;
                                let part_where = if is_whole_module {
                                    PartWhere::WholeModule
                                } else {
                                    PartWhere::Prose
                                };
                                if definition.is_some() {
                                    let missing = comment.target_missing;
                                    return Item {
                                        comment,
                                        rich_body,
                                        target: Some(if missing {
                                            entry_only
                                        } else {
                                            entry_mod.clone()
                                        }),
                                        scope_targets: vec![entry_mod],
                                        title,
                                        module_name: definition.map(|m| m.name.clone()),
                                        retained: false,
                                        target_missing: missing,
                                        part_where,
                                        part_quote: None,
                                        place,
                                        prose_order: None,
                                    };
                                }
                                pending_retained.push((
                                    idx,
                                    format!("body:{eid}/{mod_str}"),
                                    eid.to_string(),
                                    mod_str,
                                ));
                                return Item {
                                    comment,
                                    rich_body,
                                    target: Some(entry_only),
                                    scope_targets: vec![entry_mod],
                                    title,
                                    module_name,
                                    retained: false,
                                    target_missing: true,
                                    part_where,
                                    part_quote: None,
                                    place,
                                    prose_order: None,
                                };
                            }

                            let full = full_entries
                                .entry(eid.clone())
                                .or_insert_with(|| v.entry(&eid))
                                .clone();
                            let missing = comment.target_missing || definition.is_none();

                            match comment.part.as_ref().expect("checked part.is_some()") {
                                m::CommentPart::Field { field } => {
                                    let def = known.and_then(|m| {
                                        m.config.defs.iter().find(|d| d.id == field.as_str())
                                    });
                                    let label = def.map(|d| d.name.clone()).unwrap_or_default();
                                    let val = full
                                        .as_ref()
                                        .and_then(|e| e.fields.get(&mod_id))
                                        .and_then(|f| f.get(field.as_str()))
                                        .and_then(|fv| {
                                            format_field_value(
                                                fv,
                                                def.map(|d| d.field_type.clone()),
                                                &entries,
                                            )
                                        });
                                    Item {
                                        comment,
                                        rich_body,
                                        target: Some(if missing {
                                            entry_only
                                        } else {
                                            entry_mod.clone()
                                        }),
                                        scope_targets: vec![entry_mod],
                                        title,
                                        module_name,
                                        retained: false,
                                        target_missing: missing,
                                        part_where: PartWhere::NamedPart(label),
                                        part_quote: val,
                                        place,
                                        prose_order: None,
                                    }
                                }
                                m::CommentPart::KvRow { row } => {
                                    let kv_row = full
                                        .as_ref()
                                        .and_then(|e| e.kv.get(&mod_id))
                                        .and_then(|rows| rows.iter().find(|r| &r.id == row));
                                    let label =
                                        kv_row.map(|r| r.key.trim().to_owned()).unwrap_or_default();
                                    let val = kv_row
                                        .map(|r| r.value.trim().to_owned())
                                        .filter(|s| !s.is_empty());
                                    Item {
                                        comment,
                                        rich_body,
                                        target: Some(if missing {
                                            entry_only
                                        } else {
                                            entry_mod.clone()
                                        }),
                                        scope_targets: vec![entry_mod],
                                        title,
                                        module_name,
                                        retained: false,
                                        target_missing: missing,
                                        part_where: PartWhere::NamedPart(label),
                                        part_quote: val,
                                        place,
                                        prose_order: None,
                                    }
                                }
                                m::CommentPart::PlotCell { row, col } => {
                                    let grid = grids_cache
                                        .entry((eid.clone(), mod_id.clone()))
                                        .or_insert_with(|| v.plot_grid(&eid, &mod_id))
                                        .as_ref();
                                    let row_label = grid
                                        .and_then(|g| g.rows.iter().find(|r| &r.id == row))
                                        .map(|r| r.label.trim());
                                    let col_label = grid
                                        .and_then(|g| g.cols.iter().find(|c| &c.id == col))
                                        .map(|c| c.label.trim());
                                    let label: Vec<&str> = [row_label, col_label]
                                        .into_iter()
                                        .flatten()
                                        .filter(|s| !s.is_empty())
                                        .collect();
                                    let label = label.join(" × ");
                                    let val = grid
                                        .and_then(|g| g.cells.get(&(row.clone(), col.clone())))
                                        .map(|s| s.trim().to_owned())
                                        .filter(|s| !s.is_empty());
                                    Item {
                                        comment,
                                        rich_body,
                                        target: Some(if missing {
                                            entry_only
                                        } else {
                                            entry_mod.clone()
                                        }),
                                        scope_targets: vec![entry_mod],
                                        title,
                                        module_name,
                                        retained: false,
                                        target_missing: missing,
                                        part_where: PartWhere::NamedPart(label),
                                        part_quote: val,
                                        place,
                                        prose_order: None,
                                    }
                                }
                                m::CommentPart::Patch { patch } => {
                                    let pa = patches_cache
                                        .entry((eid.clone(), mod_id.clone()))
                                        .or_insert_with(|| v.patches_of(&eid, &mod_id))
                                        .iter()
                                        .find(|p| &p.id == patch)
                                        .cloned();
                                    let label = pa
                                        .as_ref()
                                        .and_then(|p| p.title.as_deref())
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty())
                                        .map(str::to_owned)
                                        .unwrap_or_default();
                                    let val = pa
                                        .as_ref()
                                        .map(|p| p.body.trim().to_owned())
                                        .filter(|s| !s.is_empty());
                                    Item {
                                        comment,
                                        rich_body,
                                        target: Some(if missing {
                                            entry_only
                                        } else {
                                            entry_mod.clone()
                                        }),
                                        scope_targets: vec![entry_mod],
                                        title,
                                        module_name,
                                        retained: false,
                                        target_missing: missing,
                                        part_where: PartWhere::NamedPart(label),
                                        part_quote: val,
                                        place,
                                        prose_order: None,
                                    }
                                }
                                m::CommentPart::Media { asset, region } => {
                                    let region_page = region.as_ref().map(|r| r.page);
                                    let media_item = full
                                        .as_ref()
                                        .and_then(|e| e.media.get(&mod_id))
                                        .and_then(|items| items.iter().find(|i| &i.asset == asset))
                                        .map(|i| i.id.to_string());
                                    let asset_rec = assets_cache
                                        .entry(asset.clone())
                                        .or_insert_with(|| v.asset(asset))
                                        .clone();
                                    let asset_title = asset_rec
                                        .as_ref()
                                        .map(|a| a.name.trim().to_owned())
                                        .filter(|s| !s.is_empty());
                                    // The file's own page, as a gallery and
                                    // the library open it: under the item's
                                    // id it would be a second tab of it.
                                    let file = Target::Material(asset.to_string());
                                    let jump = if missing { entry_only } else { file.clone() };
                                    let item = media_item.map(Target::Material);
                                    Item {
                                        comment,
                                        rich_body,
                                        target: Some(jump),
                                        scope_targets: [entry_mod, file]
                                            .into_iter()
                                            .chain(item)
                                            .collect(),
                                        title,
                                        module_name,
                                        retained: false,
                                        target_missing: missing,
                                        part_where: PartWhere::EntryAsset {
                                            asset_title,
                                            region: region_page,
                                        },
                                        part_quote: None,
                                        place,
                                        prose_order: None,
                                    }
                                }
                                m::CommentPart::Embed { embed, region } => {
                                    let region_page = region.as_ref().map(|r| r.page);
                                    let asset_title = embed_assets
                                        .get(&(eid.clone(), mod_id.clone(), embed.clone()))
                                        .and_then(|aid| {
                                            assets_cache
                                                .entry(aid.clone())
                                                .or_insert_with(|| v.asset(aid))
                                                .as_ref()
                                                .map(|a| a.name.trim().to_owned())
                                                .filter(|s| !s.is_empty())
                                        });
                                    Item {
                                        comment,
                                        rich_body,
                                        target: Some(if missing {
                                            entry_only
                                        } else {
                                            entry_mod.clone()
                                        }),
                                        scope_targets: vec![entry_mod],
                                        title,
                                        module_name,
                                        retained: false,
                                        target_missing: missing,
                                        part_where: PartWhere::EntryAsset {
                                            asset_title,
                                            region: region_page,
                                        },
                                        part_quote: None,
                                        place,
                                        prose_order: None,
                                    }
                                }
                                m::CommentPart::Region { region } => {
                                    let region_page = region.page;
                                    Item {
                                        comment,
                                        rich_body,
                                        target: Some(entry_only),
                                        scope_targets: vec![entry_mod],
                                        title,
                                        module_name,
                                        retained: false,
                                        target_missing: true,
                                        part_where: PartWhere::StandaloneAsset {
                                            region: Some(region_page),
                                        },
                                        part_quote: None,
                                        place,
                                        prose_order: None,
                                    }
                                }
                            }
                        }
                        EntityKind::Material => {
                            let mat = Target::Material(target_ref.id.clone());
                            if let Ok(aid) = m::AssetId::parse(&target_ref.id)
                                && let Some(asset) = assets_cache
                                    .entry(aid.clone())
                                    .or_insert_with(|| v.asset(&aid))
                                    .clone()
                            {
                                let title = if asset.name.trim().is_empty() {
                                    aid.to_string()
                                } else {
                                    asset.name
                                };
                                Item {
                                    comment,
                                    rich_body,
                                    target: Some(mat.clone()),
                                    scope_targets: vec![mat.clone()],
                                    title,
                                    module_name: None,
                                    retained: false,
                                    target_missing: false,
                                    part_where: PartWhere::StandaloneAsset { region: None },
                                    part_quote: None,
                                    place: Place::On(mat),
                                    prose_order: None,
                                }
                            } else {
                                gone_item(comment, rich_body)
                            }
                        }
                        _ => gone_item(comment, rich_body),
                    }
                })
                .collect();
            Ok((
                book_name,
                live_entries,
                items,
                pending_retained,
                preconditions,
            ))
        })??;

    // A conversation that was deleted is no comment's: there is nothing to
    // open, and the next hand-over begins another.
    for item in &mut items {
        let conversation = &mut item.comment.agent_conversation;
        *conversation = conversation.take().filter(|id| {
            !matches!(
                ws.library().purged(&format!("conversation:{id}")),
                Ok(Some(_))
            )
        });
    }

    // Resolve prose paragraph order per referenced body doc for `SortOrder::Position`.
    let mut prose_docs: HashMap<DocId, Vec<usize>> = HashMap::new();
    for (idx, item) in items.iter().enumerate() {
        if (item.comment.target_block.is_some() || item.comment.anchor.is_some())
            && let Some(doc) = prose_doc(&item.comment)
        {
            prose_docs.entry(doc).or_default().push(idx);
        }
    }
    for (doc_id, idxs) in prose_docs {
        let Ok(handle) = ws
            .library()
            .open_doc(&doc_id.to_string(), OpenDoc::Existing)
        else {
            continue;
        };
        let doc_for_read = doc_id.clone();
        let queries: Vec<_> = idxs
            .iter()
            .map(|&idx| {
                let c = &items[idx].comment;
                (idx, c.target_block.clone(), c.anchor.clone())
            })
            .collect();
        if let Ok(resolved) = handle.read(move |doc| {
            let mut out = Vec::with_capacity(queries.len());
            if let Ok(prose) = BorrowedProse::new(doc, &doc_for_read) {
                let pv = prose.view();
                let mut block_ord: HashMap<String, usize> = HashMap::new();
                let mut para_starts: Vec<(usize, usize)> = Vec::new();
                for (ord, p) in pv.paragraphs().enumerate() {
                    if let Some(bid) = &p.id {
                        block_ord.insert(bid.to_string(), ord);
                    }
                    para_starts.push((p.range.start, ord));
                }
                for (idx, block, anchor) in queries {
                    let pos = anchor
                        .as_ref()
                        .and_then(dr_editor::anchors::decode)
                        .and_then(|a| a.resolve(doc))
                        .map(|r| {
                            para_starts
                                .iter()
                                .rev()
                                .find(|(start, _)| *start <= r.range.start)
                                .map_or(0, |(_, ord)| *ord)
                        })
                        .or_else(|| {
                            block
                                .as_ref()
                                .and_then(|b| block_ord.get(b.as_str()).copied())
                        });
                    out.push((idx, pos));
                }
            }
            out
        }) {
            for (idx, ord) in resolved {
                if let Some(item) = items.get_mut(idx) {
                    item.prose_order = ord;
                }
            }
        }
    }

    if !pending_retained.is_empty() {
        let stored: HashSet<String> = ws
            .library()
            .docs(Some(book), None)?
            .into_iter()
            .map(|d| d.doc_id)
            .collect();
        for (idx, doc_id, eid, mod_str) in pending_retained {
            if stored.contains(&doc_id)
                && let Some(item) = items.get_mut(idx)
            {
                item.retained = true;
                item.target_missing = false;
                item.module_name = None;
                item.target = Some(Target::Entry {
                    id: eid,
                    module: Some(mod_str),
                });
            }
        }
    }

    // While the author's setting is off, an automatic link reads as text
    // and only those picked with @ stay links (`kernel-v5.md` §16); the
    // book gave the rest under their entries' own switches.
    if !ws.auto_links() {
        for item in &mut items {
            item.comment.body.links.retain(|l| l.manual);
        }
    }
    let mut by_id = HashMap::with_capacity(items.len());
    let mut by_place = HashMap::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        by_id.entry(item.comment.id.to_string()).or_insert(idx);
        if let Place::On(place_target) = &item.place {
            by_place.entry(place_target.clone()).or_insert(idx);
        }
        if let Some(target) = &item.target {
            by_place.entry(target.clone()).or_insert(idx);
        }
    }
    Ok(Snapshot {
        listed: RefCell::default(),
        book_name,
        items,
        live_entries,
        preconditions,
        by_id,
        by_place,
    })
}

/// Reads a single comment's precondition and projected rich body in one book read.
pub(crate) fn read_comment_state(
    ws: &Workspace,
    book: &str,
    comment_id: &str,
) -> (
    Option<dr_workspace::RecordPrecondition>,
    Option<m::RichText>,
) {
    let Ok(book_id) = BookId::parse(book) else {
        return (None, None);
    };
    let Ok(cid) = CommentId::parse(comment_id) else {
        return (None, None);
    };
    let allow_auto_links = ws.auto_links();
    let book_doc = format!("book:{book}");
    let book_doc_obs = book_doc.clone();
    let Ok(handle) = ws.library().open_doc(&book_doc, OpenDoc::Existing) else {
        return (None, None);
    };
    handle
        .read(move |doc| {
            let prec = dr_workspace::observe_records_in(
                &book_doc_obs,
                doc,
                &book_id,
                &[dr_workspace::RecordKey::record("comments", cid.as_str())],
            )
            .ok()
            .and_then(|mut v| v.pop())
            .map(dr_workspace::RecordPrecondition::from);
            let rich = BorrowedBookV3::new(doc, &book_id).ok().and_then(|b| {
                let v = b.view();
                let templates = v.templates_map();
                let entries = v.entry_headers_with(&templates);
                v.read_comment_rich_body(&cid, &entries, allow_auto_links)
                    .map(|r| r.normalized())
            });
            (prec, rich)
        })
        .unwrap_or((None, None))
}

fn gone_item(comment: CommentV3, rich_body: m::RichText) -> Item {
    let scope_targets = match &comment.target {
        Some(t) if t.kind == EntityKind::Entry => vec![Target::Entry {
            id: t.id.clone(),
            module: comment.target_module.as_ref().map(ToString::to_string),
        }],
        Some(t) if matches!(t.kind, EntityKind::Asset | EntityKind::Material) => {
            vec![Target::Material(t.id.clone())]
        }
        _ => Vec::new(),
    };
    Item {
        comment,
        rich_body,
        target: None,
        scope_targets,
        title: String::new(),
        module_name: None,
        retained: false,
        target_missing: true,
        part_where: PartWhere::Floating,
        part_quote: None,
        place: Place::Gone,
        prose_order: None,
    }
}

impl Snapshot {
    pub(crate) fn item(&self, id: &str) -> Option<&Item> {
        self.by_id.get(id).and_then(|&idx| self.items.get(idx))
    }

    /// Display rich body for comment `id` (reflecting `auto_links` gating and live titles).
    pub fn rich_body(&self, id: &str) -> Option<&m::RichText> {
        self.item(id).map(|item| &item.rich_body)
    }

    /// Guarded record precondition captured alongside this snapshot for comment `id`.
    pub fn precondition(&self, id: &str) -> Option<&dr_workspace::RecordPrecondition> {
        self.preconditions.get(id)
    }

    pub(crate) fn item_for_target(&self, target: &Target) -> Option<&Item> {
        self.by_place
            .get(target)
            .and_then(|&idx| self.items.get(idx))
    }

    pub(crate) fn cards_sorted(
        &self,
        origin_filter: OriginFilter,
        legacy_filter: Filter,
        scope: Option<&Target>,
        sort: SortOrder,
    ) -> Arc<crate::Listing> {
        let by = (origin_filter, legacy_filter, scope.cloned(), sort);
        if let Some((was, cards)) = &*self.listed.borrow()
            && *was == by
        {
            return cards.clone();
        }
        let listing = self.listing_sorted(origin_filter, legacy_filter, scope, sort);
        let groups = |groups: Vec<Group>| {
            groups
                .into_iter()
                .map(|g| crate::Group {
                    place: match g.place {
                        Place::On(target) => crate::Place::V3(target),
                        Place::Gone => crate::Place::Gone,
                        Place::Floating => crate::Place::Floating,
                    },
                    items: g.items.iter().map(|i| Arc::new(i.card())).collect(),
                })
                .collect()
        };
        let cards = Arc::new(crate::Listing {
            open: groups(listing.open),
            resolved: groups(listing.resolved),
            resolved_count: listing.resolved_count,
        });
        *self.listed.borrow_mut() = Some((by, cards.clone()));
        cards
    }

    /// Filter comments by their direct target and module.
    pub fn listing(&self, filter: Filter, scope: Option<&Target>) -> Listing {
        self.listing_filtered(OriginFilter::All, filter, scope)
    }

    pub fn listing_filtered(
        &self,
        origin_filter: OriginFilter,
        legacy_filter: Filter,
        scope: Option<&Target>,
    ) -> Listing {
        self.listing_sorted(origin_filter, legacy_filter, scope, SortOrder::Newest)
    }

    pub fn listing_sorted(
        &self,
        origin_filter: OriginFilter,
        legacy_filter: Filter,
        scope: Option<&Target>,
        sort: SortOrder,
    ) -> Listing {
        let mut chosen: Vec<_> = self
            .items
            .iter()
            .filter(|item| {
                let is_projected = matches!(
                    item.comment.origin,
                    dr_model::kind::CommentOrigin::Marker | dr_model::kind::CommentOrigin::Task
                );
                let matches_legacy = match legacy_filter {
                    Filter::All => true,
                    Filter::Comments => !is_projected,
                    Filter::Todos => is_projected,
                };
                let matches_origin = origin_filter.matches(item.comment.origin.as_str());
                matches_legacy
                    && matches_origin
                    && scope.is_none_or(|scope| item.matches_scope(scope))
            })
            .cloned()
            .collect();
        chosen.sort_by(|a, b| match sort {
            SortOrder::Position => a
                .prose_order
                .unwrap_or(usize::MAX)
                .cmp(&b.prose_order.unwrap_or(usize::MAX))
                .then_with(|| b.comment.created_at.cmp(&a.comment.created_at))
                .then_with(|| b.comment.id.cmp(&a.comment.id)),
            SortOrder::Newest => b
                .comment
                .created_at
                .cmp(&a.comment.created_at)
                .then(b.comment.id.cmp(&a.comment.id)),
            SortOrder::Oldest => a
                .comment
                .created_at
                .cmp(&b.comment.created_at)
                .then(a.comment.id.cmp(&b.comment.id)),
            SortOrder::Updated => b
                .modified()
                .cmp(&a.modified())
                .then(b.comment.id.cmp(&a.comment.id)),
        });
        let group = |done| {
            let mut groups: Vec<Group> = Vec::new();
            for item in chosen.iter().filter(|i| i.comment.is_done() == done) {
                if let Some(group) = groups.iter_mut().find(|g| g.place == item.place) {
                    group.items.push(item.clone());
                } else {
                    groups.push(Group {
                        place: item.place.clone(),
                        items: vec![item.clone()],
                    });
                }
            }
            groups.sort_by_key(|g| match g.place {
                Place::On(_) => 0,
                Place::Gone => 1,
                Place::Floating => 2,
            });
            groups
        };
        let resolved: Vec<Group> = group(true);
        Listing {
            open: group(false),
            resolved_count: resolved.iter().map(|g| g.items.len()).sum(),
            resolved,
        }
    }
}

/// The precise body a comment anchors. No default module is substituted.
pub fn prose_doc(comment: &CommentV3) -> Option<DocId> {
    let target = comment.target.as_ref()?;
    match target.kind {
        EntityKind::Entry => Some(DocId::Body(BodyDocId::new(
            target.id.parse().ok()?,
            comment.target_module.clone()?,
        ))),
        _ => None,
    }
}

/// Comment `comment` of book `book`, as the book document holds it.
fn stored(ws: &Workspace, book: &str, comment: &str) -> Result<Option<CommentV3>> {
    let id = CommentId::parse(comment).map_err(invalid)?;
    let book_id = BookId::parse(book).map_err(invalid)?;
    ws.library()
        .open_doc(&format!("book:{book}"), OpenDoc::Existing)?
        .read(move |doc| {
            if !dr_doc::v3::is_book_doc(doc) {
                return Err(invalid("v3 review requires a v3 book"));
            }
            let b = BorrowedBookV3::new(doc, &book_id).map_err(invalid)?;
            if b.view().meta().deleted_at.is_some() {
                return Err(invalid("book is in the trash"));
            }
            Ok(b.view().comment(&id))
        })?
}

/// A comment's words in the prose as it is now, with what is written before
/// and after them (the phone's one-comment pages): their paragraph and the
/// ones around it, as far as a page could show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Passage {
    pub before: String,
    pub quote: String,
    pub after: String,
}

/// The passage comment `comment` sits on. Where its words are gone from the
/// prose, or it sits on no prose, the words it kept, alone; `None` when it
/// kept none.
pub fn passage(ws: &Workspace, book: &str, comment: &str) -> Result<Option<Passage>> {
    let live = in_prose(ws, book, comment, |text, at| {
        around(text, Some(at).filter(|r| !r.collapsed)?.range)
    })?;
    if live.is_some() {
        return Ok(live);
    }
    Ok(original(ws, book, comment)?.map(|o| Passage {
        quote: o.text,
        ..Passage::default()
    }))
}

/// What `read` finds in the prose comment `comment` is on, given its text and
/// where the comment stands in it now; `None` where there is no such prose or
/// place.
fn in_prose<T: Send + 'static>(
    ws: &Workspace,
    book: &str,
    comment: &str,
    read: impl FnOnce(&[char], gpui_prose::text::Resolved) -> Option<T> + Send + 'static,
) -> Result<Option<T>> {
    let Some(c) = stored(ws, book, comment)? else {
        return Ok(None);
    };
    let (Some(anchor), Some(doc)) = (c.anchor.clone(), prose_doc(&c)) else {
        return Ok(None);
    };
    let doc = doc.to_string();
    let docs = ws.library().docs(Some(book), None)?;
    if !docs.iter().any(|d| d.doc_id == doc) {
        return Ok(None);
    }
    ws.library()
        .open_doc(&doc, OpenDoc::Existing)?
        .read(move |doc| {
            let at = dr_editor::anchors::decode(&anchor)?.resolve(doc)?;
            let text = doc.get_text(dr_doc::schema::prose::BODY).to_string();
            read(&text.chars().collect::<Vec<_>>(), at)
        })
        .map_err(Into::into)
}

/// What the words comment `comment` was written on read in the prose now,
/// where that is something else. Once none of them is left (an author selects
/// them and writes others over them), the sentence written there instead, or
/// the one they were part of; empty when there is neither. `None` while they
/// are as they were, and for a comment that is not on prose.
pub fn words_now(ws: &Workspace, book: &str, comment: &str) -> Result<Option<String>> {
    let Some(was) = original(ws, book, comment)?.filter(|o| o.changed == Some(true)) else {
        return Ok(None);
    };
    // Gone, [`passage`] gives back the words it kept.
    let now = passage(ws, book, comment)?
        .map(|p| p.quote)
        .filter(|now| *now != was.text);
    let now = match now {
        Some(now) => Some(now),
        None => {
            let c = stored(ws, book, comment)?;
            let then = c.map(|c| (c.quote.unwrap_or_default(), c.snapshots));
            in_prose(ws, book, comment, move |text, at| {
                let (quote, blocks) = then?;
                in_their_place(text, at.range.start, &quote, &blocks)
            })?
        }
    };
    Ok(Some(now.unwrap_or_default()))
}

/// What is in the place of `quote` once all of it is gone: `at`, where it was
/// in `text`, is right after anything written over it. `blocks`, its
/// paragraphs as they were, tell what before `at` is new.
fn in_their_place(
    text: &[char],
    at: usize,
    quote: &str,
    blocks: &[BlockSnapshot],
) -> Option<String> {
    use gpui_prose::text::segment::sentence_range;
    let (before, after) = text.split_at_checked(at)?;
    let breaks = |c: &char| *c == '\n';
    let from = before.iter().rposition(breaks).map_or(0, |i| i + 1);
    let to = at + after.iter().position(breaks).unwrap_or(after.len());
    let paragraph: String = text[from..to].iter().collect();
    let (left, right) =
        paragraph.split_at(text[from..at].iter().map(|c| c.len_utf8()).sum::<usize>());

    // Its first paragraph as it was, with where it began there. Words that
    // stand there more than once: the place that reads as before up to `at`.
    let quote = quote.trim_end();
    let head = quote.split('\n').next()?;
    let first = blocks.first().map_or("", |b| b.text.as_str());
    let end = blocks.last().map_or("", |b| b.text.as_str());
    let places: Vec<usize> = match blocks.len() {
        1 => first.match_indices(head).map(|(i, _)| i).collect(),
        _ => first.strip_suffix(head).map(str::len).into_iter().collect(),
    };
    let as_before = places.iter().filter(|i| left.starts_with(&first[..**i]));
    let Some(&then) = as_before.max().or(places.first()) else {
        let around = sentence_range(&paragraph, left.len());
        let inside = around.start < left.len() && left.len() < around.end;
        return inside.then(|| paragraph[around].to_owned());
    };

    // The sentence it began, from its start: where that is now.
    let (was, began) = (&first[..then], sentence_range(first, then).start.min(then));
    let last = |s: &str| sentence_range(s, s.len());
    let start = if left.starts_with(was) {
        began
    } else if began == then && alike(&left[last(left)], &was[last(was)]) {
        // Only the sentence before it was changed.
        left.len()
    } else {
        last(left).start
    };
    // The sentence it ended goes on where the rest of it is still there.
    let tail = match blocks.len() {
        1 => then + quote.len(),
        _ => quote.rsplit('\n').next()?.len(),
    };
    let ended = end.get(..tail)?.char_indices().next_back()?.0;
    let rest = end.get(tail..sentence_range(end, ended).end);
    let goes_on = rest
        .and_then(|rest| rest.chars().next())
        .is_some_and(|c| right.starts_with(c));
    let stop = if goes_on {
        sentence_range(&paragraph, left.len()).end.max(left.len())
    } else {
        left.len()
    };
    Some(paragraph[start..stop].trim().to_owned())
}

/// Whether most of `old` is still the start and the end of `new`.
fn alike(new: &str, old: &str) -> bool {
    let same = |a: &mut dyn Iterator<Item = (char, char)>| a.take_while(|(a, b)| a == b).count();
    let from_start = same(&mut new.chars().zip(old.chars()));
    let from_end = same(&mut new.chars().rev().zip(old.chars().rev()));
    (from_start + from_end) * 2 > old.chars().count()
}

/// More characters than a page has room for, before a comment's words and
/// after them.
const AROUND: usize = 1500;

/// `range` of `text`, with [`AROUND`] of the text before and after it.
fn around(text: &[char], range: std::ops::Range<usize>) -> Option<Passage> {
    let quoted = text.get(range.clone())?;
    if quoted.iter().all(|c| c.is_whitespace()) {
        return None;
    }
    let from = range.start.saturating_sub(AROUND);
    let to = (range.end + AROUND).min(text.len());
    Some(Passage {
        before: text[from..range.start].iter().collect(),
        quote: quoted.iter().collect(),
        after: text[range.end..to].iter().collect(),
    })
}

/// A source card's original passage, resolved against exactly its module.
/// Missing prose is reported as changed without creating an empty document.
pub fn original(ws: &Workspace, book: &str, comment: &str) -> Result<Option<Original>> {
    let Some(c) = stored(ws, book, comment)? else {
        return Ok(None);
    };
    let quote = c.quote.as_deref().map(str::trim).filter(|q| !q.is_empty());
    let text = quote.map(str::to_owned).unwrap_or_else(|| {
        c.snapshots
            .iter()
            .map(|s| s.text.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    });
    if text.is_empty() {
        return Ok(None);
    }
    let changed = match (quote, c.anchor.clone(), prose_doc(&c)) {
        (Some(quote), Some(anchor), Some(doc)) => {
            let id = doc.to_string();
            if !ws
                .library()
                .docs(Some(book), None)?
                .iter()
                .any(|d| d.doc_id == id)
            {
                Some(true)
            } else {
                let quote = quote.to_owned();
                Some(
                    ws.library()
                        .open_doc(&id, OpenDoc::Existing)?
                        .read(move |doc| {
                            let now = dr_editor::anchors::decode(&anchor)
                                .and_then(|a| a.resolve(doc))
                                .filter(|r| !r.collapsed)
                                .and_then(|r| {
                                    doc.get_text(dr_doc::schema::prose::BODY)
                                        .slice(r.range.start, r.range.end)
                                        .ok()
                                });
                            now.is_none_or(|now| now.trim() != quote)
                        })?,
                )
            }
        }
        _ => None,
    };
    Ok(Some(Original { text, changed }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The paragraphs then, with the words in brackets; the prose now, with a
    /// bar where they were; what is there instead.
    #[test]
    fn what_was_written_over_a_comments_words_is_found() {
        let cases = [
            // A whole sentence, among others: written anew, in two, or gone.
            (
                "甲句在前。[乙句在中间。]丙句在后。",
                "甲句在前。全新的一句话。|丙句在后。",
                "全新的一句话。",
            ),
            (
                "甲句在前。[乙句在中间。]丙句在后。",
                "甲句在前。一句。又一句。|丙句在后。",
                "一句。又一句。",
            ),
            (
                "甲句在前。[乙句在中间。]丙句在后。",
                "甲句在前。|丙句在后。",
                "",
            ),
            ("甲句在前。[乙句在后。]", "甲句在前。|", ""),
            ("[只有这一句。]", "换成了这一句。|", "换成了这一句。"),
            (
                "First one. [The second.] A third.",
                "First one. Another line.| A third.",
                "Another line.",
            ),
            // The end of a sentence, its full stop with it.
            (
                "庙里有个[老和尚。]他在讲故事。",
                "庙里有个小道士。|他在讲故事。",
                "庙里有个小道士。",
            ),
            // Part of a sentence that goes on.
            (
                "天黑了。[守塔人]点亮了灯。海上没有船。",
                "天黑了。灯塔看守|点亮了灯。海上没有船。",
                "灯塔看守点亮了灯。",
            ),
            (
                "天黑了。[守塔人]点亮了灯。海上没有船。",
                "天黑了。|点亮了灯。海上没有船。",
                "点亮了灯。",
            ),
            (
                "天黑了。[守塔人]点亮了灯。海上没有船。",
                "天黑了。|海上没有船。",
                "",
            ),
            ("他走了[进来]", "他走了|", "他走了"),
            // The sentence before was changed as well.
            (
                "甲句在前。[乙句在中间。]丙句在后。",
                "甲句在前面。|丙句在后。",
                "",
            ),
            (
                "甲句在前。[乙句在中间。]丙句在后。",
                "甲句在前面。全新的一句话。|丙句在后。",
                "全新的一句话。",
            ),
            // Words that stand there twice.
            (
                "一是一。二是二。[一是一。]三是三。",
                "一是一。二是二。两个一。|三是三。",
                "两个一。",
            ),
            // Paragraphs: gone with the line, and two made one.
            ("甲段。\n[乙段。]\n丙段。", "甲段。\n|丙段。", ""),
            (
                "甲段。[乙句。\n丙句。]丁句。",
                "甲段。新的一句。|丁句。",
                "新的一句。",
            ),
        ];
        for (then, now, expected) in cases {
            let (before, rest) = then.split_once('[').unwrap();
            let (quote, after) = rest.split_once(']').unwrap();
            let from = before.rfind('\n').map_or(0, |i| i + 1);
            let to = after.find('\n').unwrap_or(after.len());
            let blocks: Vec<_> = format!("{}{quote}{}", &before[from..], &after[..to])
                .split('\n')
                .map(|text| BlockSnapshot {
                    block: None,
                    text: text.into(),
                })
                .collect();
            let (left, right) = now.split_once('|').unwrap();
            let text: Vec<char> = left.chars().chain(right.chars()).collect();
            let found = in_their_place(&text, left.chars().count(), quote, &blocks);
            assert_eq!(found.as_deref(), Some(expected), "{then} -> {now}");
        }
    }
}
