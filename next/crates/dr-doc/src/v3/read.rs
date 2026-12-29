//! Read-tolerant views of a book document (`kernel-v4.md`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use dr_model::id::*;
use dr_model::kind::*;
use dr_model::pos::cmp_pos;
use dr_model::shared::*;
use dr_model::v3::*;
use dr_model::{DocId, Timestamp};
use loro::{LoroDoc, LoroMap, LoroTree, LoroValue, TreeID, TreeParentId, VersionVector};

use crate::catalog::EntitySnapshot;
use crate::catalog::fields::{F, kv_entries, media_items};
use crate::catalog::read::{
    ForestNode, forest, forest_entry_headers, forest_entry_status, forest_ids, forest_node,
};
use crate::schema::book_v3;
use crate::v3::CollectionV3;
use crate::{DocError, Result};

type CommentPartLookup = (
    BTreeMap<EntryTemplateId, EntryTemplate>,
    HashMap<String, Entry>,
);

/// Stored metadata of a v3 [`Entry`] at a history point (`BookReaderV3::load_at`),
/// for restoring per-entry metadata (`BookTxnV3::restore_entry`).
#[derive(Clone, Debug, PartialEq)]
pub struct EntrySnapshotV3 {
    pub(crate) value: LoroValue,
}

/// The only paths changed by a timeline's local edits and their inverses:
/// the view's name, the level it binds (its lanes are what lives there,
/// 2026-12-04), one entry's place on the scale, a ruler layer's name, and
/// whether a lane is hidden from this view.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TimelineFieldV3 {
    Name,
    Level,
    Placement(EntryId),
    LayerName(u32),
    HiddenLane(EntryId),
}
impl TimelineFieldV3 {
    pub(crate) fn path(&self) -> Vec<String> {
        match self {
            Self::Name => vec!["name".into()],
            Self::Level => vec!["level".into()],
            Self::Placement(id) => vec!["placements".into(), id.to_string()],
            Self::LayerName(layer) => vec!["layer_names".into(), layer.to_string()],
            Self::HiddenLane(id) => vec!["hidden_lanes".into(), id.to_string()],
        }
    }
}

impl EntrySnapshotV3 {
    pub fn field(&self, key: &str) -> Option<&LoroValue> {
        F(&self.value).get(key)
    }

    pub fn keys(&self) -> Vec<String> {
        match &self.value {
            LoroValue::Map(m) => {
                let mut v: Vec<String> = m.keys().cloned().collect();
                v.sort();
                v
            }
            _ => Vec::new(),
        }
    }

    pub fn diff(
        &self,
        after: &EntrySnapshotV3,
    ) -> Vec<(String, Option<LoroValue>, Option<LoroValue>)> {
        let mut keys = self.keys();
        keys.extend(after.keys());
        keys.sort();
        keys.dedup();
        keys.into_iter()
            .filter_map(|k| {
                let (a, b) = (self.field(&k), after.field(&k));
                (a != b).then(|| (k, a.cloned(), b.cloned()))
            })
            .collect()
    }
}

/// Deterministic background repair plan for a v3 book document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepairPlanV3 {
    pub rescued: Vec<RescuedEntry>,
    pub gone: Vec<GoneEntry>,
}

impl RepairPlanV3 {
    pub fn is_empty(&self) -> bool {
        self.rescued.is_empty() && self.gone.is_empty()
    }
}

/// An entry another device put into an entry while this one deleted that for
/// good: it lives on, one level up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RescuedEntry {
    pub(crate) node: TreeID,
    pub id: EntryId,
    pub title: String,
    /// The title of the entry deleted for good.
    pub from: String,
    /// Where it lives from now on: the nearest live level the deleted entry
    /// lived in (`None`: the outermost).
    pub home: Option<EntryId>,
}

/// An entry another device only moved about in one while this one deleted
/// both for good: its bodies are gone, so it goes with that one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoneEntry {
    pub(crate) node: TreeID,
    pub id: EntryId,
    pub title: String,
}

fn entities(doc: &LoroDoc, root: &str) -> Vec<(String, LoroValue)> {
    match doc.get_map(root).get_deep_value() {
        LoroValue::Map(m) => {
            let mut v: Vec<(String, LoroValue)> =
                m.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            v.sort_by(|a, b| a.0.cmp(&b.0));
            v
        }
        _ => Vec::new(),
    }
}

fn entity(doc: &LoroDoc, root: &str, id: &str) -> Option<LoroValue> {
    match doc.get_map(root).get(id)? {
        loro::ValueOrContainer::Container(loro::Container::Map(m)) => Some(m.get_deep_value()),
        _ => None,
    }
}

pub(crate) fn decode_level_settings_override(f: F<'_>) -> LevelSettingsOverride {
    // The v2 field codec treats null as absent. In a v3 override it means
    // explicitly clear, so inspect these two keys without that normalization.
    let raw = |key: &str| match f.0 {
        LoroValue::Map(map) => map.get(key),
        _ => None,
    };
    let default_template = match raw("default_template") {
        Some(LoroValue::Null) => Some(None),
        Some(LoroValue::String(s)) => EntryTemplateId::parse(s).ok().map(Some),
        _ => None,
    };
    let home = match raw("home") {
        Some(LoroValue::Null) => Some(None),
        Some(LoroValue::String(s)) => EntryId::parse(s).ok().map(Some),
        _ => None,
    };
    LevelSettingsOverride {
        default_template,
        display: f.kind("display"),
        auto_link: f.bool("auto_link"),
        accept: f.bool("accept"),
        home,
        format_shortcuts: f.kind("format_shortcuts"),
    }
}

pub(crate) fn decode_field_value(v: &LoroValue) -> Option<FieldValue> {
    match v {
        LoroValue::Null => Some(FieldValue::Null),
        LoroValue::Bool(b) => Some(FieldValue::Bool(*b)),
        LoroValue::Double(d) if d.is_finite() => Some(FieldValue::Number(*d)),
        LoroValue::I64(i) => Some(FieldValue::Number(*i as f64)),
        LoroValue::String(s) => Some(FieldValue::Text(s.to_string())),
        LoroValue::List(l) => Some(FieldValue::List(
            l.iter()
                .filter_map(|x| match x {
                    LoroValue::String(s) => Some(s.to_string()),
                    _ => None,
                })
                .collect(),
        )),
        LoroValue::Map(m) => {
            // Also tolerate a `{ "t": ..., "v": ... }` wrapper if present.
            if let Some(val) = m.get("v") {
                decode_field_value(val)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// One structural read of a book ([`BookViewV3::graph`]): entry headers,
/// templates and stored memberships. Clone it, apply a planned write, and
/// compare with [`dr_model::v3::check_new_violations`].
#[derive(Clone, Debug, PartialEq)]
pub struct BookGraphV3 {
    pub entries: BTreeMap<EntryId, Entry>,
    pub templates: BTreeMap<EntryTemplateId, EntryTemplate>,
    pub memberships: Vec<Membership>,
}

impl BookGraphV3 {
    pub fn as_graph(&self) -> BookGraph<'_> {
        BookGraph {
            entries: &self.entries,
            templates: &self.templates,
        }
    }

    /// Refuse `self` (the book after a planned write) only for a violation
    /// `before` did not have.
    pub fn check_against(
        &self,
        before: &BookGraphV3,
    ) -> std::result::Result<(), dr_model::check::Violation> {
        check_new_violations(before.as_graph(), self.as_graph())
    }
}

/// Read-only view of a v3 book document.
#[derive(Clone, Copy)]
pub struct BookViewV3<'a> {
    pub(crate) doc: &'a LoroDoc,
    pub(crate) book: &'a BookId,
}

impl<'a> BookViewV3<'a> {
    /// A selected native field, preflighted without decoding the whole view.
    /// Records must be mergeable maps; scalars preserve absence/null/string.
    pub fn timeline_field_snapshot(
        &self,
        id: &TimelineViewId,
        field: &TimelineFieldV3,
    ) -> Result<Option<LoroValue>> {
        use loro::{Container, ValueOrContainer};
        let (parent, key) = self.timeline_field_parent(id, field)?;
        let Some(parent) = parent else {
            return Ok(None);
        };
        let value = parent.get(&key);
        match field {
            TimelineFieldV3::Name | TimelineFieldV3::Level | TimelineFieldV3::LayerName(_) => {
                match &value {
                    None
                    | Some(ValueOrContainer::Value(LoroValue::Null | LoroValue::String(_))) => {}
                    _ => {
                        return Err(DocError::NotInProfile(
                            "timeline scalar uses an unsupported representation",
                        ));
                    }
                }
            }
            TimelineFieldV3::HiddenLane(_) => match &value {
                None | Some(ValueOrContainer::Value(LoroValue::Null | LoroValue::Bool(_))) => {}
                _ => {
                    return Err(DocError::NotInProfile(
                        "timeline hidden_lanes flag uses an unsupported representation",
                    ));
                }
            },
            TimelineFieldV3::Placement(_) => match &value {
                None => {}
                Some(ValueOrContainer::Container(Container::Map(_))) => {
                    check_restorable_field(&parent, &key)?
                }
                _ => {
                    return Err(DocError::NotInProfile(
                        "timeline record is not a restorable map",
                    ));
                }
            },
        }
        Ok(value.map(|v| match v {
            ValueOrContainer::Value(v) => v,
            ValueOrContainer::Container(Container::Map(m)) => m.get_deep_value(),
            _ => unreachable!("preflighted field"),
        }))
    }

    /// Selected-field CAS state: parent presence, key presence, and value.
    /// For whole records the value includes their retained native map even
    /// after deletion, so offline peer writes cannot be erased by undo.
    pub fn timeline_field_restore_state(
        &self,
        id: &TimelineViewId,
        field: &TimelineFieldV3,
    ) -> Result<(bool, bool, Option<LoroValue>)> {
        let value = self.timeline_field_snapshot(id, field)?;
        let (parent, key) = self.timeline_field_parent(id, field)?;
        let Some(parent) = parent else {
            if matches!(
                field,
                TimelineFieldV3::LayerName(_) | TimelineFieldV3::HiddenLane(_)
            ) {
                return Ok((false, false, None));
            }
            // An absent empty parent can still retain this deleted child's
            // map. Inspect it before a first add could resurrect unknown data.
            use loro::{Container, ContainerID, ContainerTrait, ContainerType};
            let parent_key = match field {
                TimelineFieldV3::Placement(_) => "placements",
                _ => unreachable!("required scalar parent"),
            };
            let root = self.doc.get_map(book_v3::TIMELINE_VIEWS);
            let view = ContainerID::new_mergeable(&root.id(), id.as_str(), ContainerType::Map);
            let parent_id = ContainerID::new_mergeable(&view, parent_key, ContainerType::Map);
            let retained = match self.doc.get_container(parent_id) {
                Some(Container::Map(parent)) => retained_record_state(self.doc, &parent, &key)?.1,
                _ => None,
            };
            return Ok((false, false, retained));
        };
        match field {
            TimelineFieldV3::Placement(_) => {
                let (present, retained) = retained_record_state(self.doc, &parent, &key)?;
                Ok((true, present, retained))
            }
            _ => Ok((true, value.is_some(), value)),
        }
    }

    fn timeline_field_parent(
        &self,
        id: &TimelineViewId,
        field: &TimelineFieldV3,
    ) -> Result<(Option<LoroMap>, String)> {
        let root = self.doc.get_map(book_v3::TIMELINE_VIEWS);
        let view =
            selected_timeline_map(self.doc, &root, id.as_str(), false)?.expect("required view");
        match field {
            TimelineFieldV3::Name => Ok((Some(view), "name".into())),
            TimelineFieldV3::Level => Ok((Some(view), "level".into())),
            TimelineFieldV3::Placement(entry) => Ok((
                selected_timeline_map(self.doc, &view, "placements", true)?,
                entry.to_string(),
            )),
            TimelineFieldV3::LayerName(layer) => Ok((
                selected_timeline_map(self.doc, &view, "layer_names", true)?,
                layer.to_string(),
            )),
            TimelineFieldV3::HiddenLane(lane) => Ok((
                selected_timeline_map(self.doc, &view, "hidden_lanes", true)?,
                lane.to_string(),
            )),
        }
    }

    pub fn book_id(&self) -> &BookId {
        self.book
    }

    /// Current applied frontier, including pending operations. Read on the
    /// holder thread when capturing a command's expected post-write state;
    /// this does not commit or claim authority over a later read.
    pub fn state_frontiers(&self) -> loro::Frontiers {
        self.doc.state_frontiers()
    }

    /// Whether a membership snapshot can be restored without flattening an
    /// unknown CRDT container. This is a read-only preflight, not a decoder.
    pub fn check_membership_snapshot_restore(
        &self,
        host: &EntryId,
        member: &EntryId,
    ) -> Result<()> {
        use loro::{Container, ValueOrContainer};
        let root = self.doc.get_map(book_v3::MEMBERSHIPS);
        let key = Membership::key(host, member);
        match root.get(&key) {
            None => Ok(()),
            Some(ValueOrContainer::Container(Container::Map(_))) => {
                check_restorable_field(&root, &key)
            }
            // map_snapshot intentionally filters these out. Never use its
            // absence as proof that a raw key is absent or safe to delete.
            Some(_) => Err(DocError::NotInProfile(
                "membership record is not a restorable map",
            )),
        }
    }

    /// CAS state for a selected membership, including its retained map after
    /// deletion. A peer can edit that map concurrently before receiving the
    /// cancellation; sync keeps those operations even while its key is absent.
    pub fn membership_restore_state(
        &self,
        host: &EntryId,
        member: &EntryId,
    ) -> Result<(bool, Option<LoroValue>)> {
        self.check_membership_snapshot_restore(host, member)?;
        retained_record_state(
            self.doc,
            &self.doc.get_map(book_v3::MEMBERSHIPS),
            &Membership::key(host, member),
        )
    }

    /// CAS state for a membership's `pos` scalar (`None | Null | String`),
    /// leaving all other fields of the membership map untouched.
    pub fn membership_pos_restore_state(
        &self,
        host: &EntryId,
        member: &EntryId,
    ) -> Result<(bool, Option<LoroValue>)> {
        use loro::{Container, ValueOrContainer};
        self.check_membership_snapshot_restore(host, member)?;
        let root = self.doc.get_map(book_v3::MEMBERSHIPS);
        let key = Membership::key(host, member);
        let Some(ValueOrContainer::Container(Container::Map(record))) = root.get(&key) else {
            return Ok((false, None));
        };
        match record.get("pos") {
            None => Ok((true, None)),
            Some(ValueOrContainer::Value(v @ (LoroValue::Null | LoroValue::String(_)))) => {
                Ok((true, Some(v)))
            }
            _ => Err(DocError::NotInProfile(
                "membership pos uses an unsupported representation",
            )),
        }
    }

    /// Raw stored direct children of `parent` (`None` = root) in `LoroTree`
    /// fractional-index sibling order, trashed entries included.
    pub fn direct_child_ids(&self, parent: Option<&EntryId>) -> Vec<EntryId> {
        self.entries_raw()
            .into_iter()
            .filter(|e| e.parent.as_ref() == parent)
            .map(|e| e.id)
            .collect()
    }

    /// Only the selected primary field is inspected, never other entry data.
    /// The inverse preserves absence/null/string; future representations must
    /// be handled explicitly before a cancellation may overwrite them.
    pub fn check_primary_restore(&self, member: &EntryId) -> Result<()> {
        use loro::ValueOrContainer;
        let tree = self.tree(book_v3::ENTRIES);
        let node = forest(&tree)
            .into_iter()
            .find(|n| n.id == member.as_str())
            .ok_or_else(|| DocError::Missing {
                collection: book_v3::ENTRIES,
                id: member.to_string(),
            })?;
        for node in node.tree_ids {
            match tree.get_meta(node)?.get("primary") {
                None | Some(ValueOrContainer::Value(LoroValue::Null | LoroValue::String(_))) => {}
                _ => {
                    return Err(DocError::NotInProfile(
                        "primary uses an unsupported representation",
                    ));
                }
            }
        }
        Ok(())
    }

    /// Inspect just this member's placement. Other positions, pins, hidden
    /// entries and future view fields do not constrain a scoped cancellation.
    pub fn check_timeline_placement_restore(
        &self,
        view: &TimelineViewId,
        member: &EntryId,
    ) -> Result<()> {
        use loro::{Container, ContainerID, ContainerTrait, ContainerType, ValueOrContainer};
        self.check_timeline_placement_write(view)?;
        let Some(ValueOrContainer::Container(Container::Map(record))) =
            self.doc.get_map(book_v3::TIMELINE_VIEWS).get(view.as_str())
        else {
            unreachable!("preflighted view")
        };
        let expected_id =
            ContainerID::new_mergeable(&record.id(), "placements", ContainerType::Map);
        match record.get("placements") {
            None => match self.doc.get_container(expected_id) {
                Some(Container::Map(placements)) => {
                    check_restorable_field(&placements, member.as_str())
                }
                _ => Ok(()),
            },
            Some(ValueOrContainer::Container(Container::Map(placements))) => {
                if placements.id() != expected_id {
                    return Err(DocError::NotInProfile(
                        "selected placements parent is not mergeable",
                    ));
                }
                check_restorable_field(&placements, member.as_str())
            }
            Some(_) => Err(DocError::NotInProfile(
                "timeline placements are not a writable map",
            )),
        }
    }

    /// CAS state for just this placement's live/retained record. The selected
    /// parent path must keep its known identity; never resurrect a replaced
    /// parent map and with it other entries that the inverse did not select.
    pub fn timeline_placement_restore_state(
        &self,
        view: &TimelineViewId,
        member: &EntryId,
    ) -> Result<(bool, Option<LoroValue>)> {
        use loro::{Container, ContainerID, ContainerTrait, ContainerType, ValueOrContainer};
        self.check_timeline_placement_restore(view, member)?;
        let Some(ValueOrContainer::Container(Container::Map(record))) =
            self.doc.get_map(book_v3::TIMELINE_VIEWS).get(view.as_str())
        else {
            unreachable!("preflighted view")
        };
        let Some(ValueOrContainer::Container(Container::Map(placements))) =
            record.get("placements")
        else {
            let parent_id =
                ContainerID::new_mergeable(&record.id(), "placements", ContainerType::Map);
            let retained = match self.doc.get_container(parent_id) {
                Some(Container::Map(placements)) => {
                    retained_record_state(self.doc, &placements, member.as_str())?.1
                }
                _ => None,
            };
            return Ok((false, retained));
        };
        retained_record_state(self.doc, &placements, member.as_str())
    }

    /// Capture one consistent deep value under Loro's state lock, then resolve
    /// the structure once. Unlike a live view this explicit snapshot never changes.
    /// This read neither commits pending writes nor caches across a transaction.
    pub fn structure_snapshot(&self) -> super::BookStructureV3 {
        super::BookStructureV3::from_doc(self.book.clone(), self.doc)
    }

    pub fn meta(&self) -> BookMetaV3 {
        let v = self.doc.get_map(book_v3::META).get_deep_value();
        let f = F(&v);
        BookMetaV3 {
            id: self.book.clone(),
            schema_version: f.i64("v").unwrap_or(0),
            name: f.string("name"),
            summary: f.string("summary"),
            deleted_at: f.ts("deleted_at"),
            created_at: f.ts("created_at"),
        }
    }

    pub(super) fn read_tab_mount(f: F<'_>) -> Option<TabMount> {
        match f.string("kind").as_str() {
            "root" => Some(TabMount::Root),
            "entry" => Some(TabMount::Entry {
                entry: f.id("entry")?,
            }),
            "view" => Some(TabMount::View {
                view: f.id("view")?,
            }),
            "book" => Some(TabMount::Book),
            _ => None,
        }
    }

    pub(super) fn read_project(v: Option<&LoroValue>) -> ProjectDefinition {
        let Some(v) = v else {
            return ProjectDefinition::default();
        };
        let f = F(v);
        let source = f.sub("source").and_then(|pt| {
            let id = pt.string("id");
            if id.is_empty() {
                None
            } else {
                let origin = pt
                    .opt_string("origin")
                    .map(|s| ProjectTemplateOrigin::parse(&s));
                let name = pt.opt_string("name").filter(|s| !s.is_empty());
                // Only the author's name: an older `homepage` or
                // `derived_from` stored here is not read.
                let credit = pt.sub("credit").and_then(|cf| {
                    let c = ProjectTemplateCredit {
                        author: cf.string("author"),
                    };
                    (!c.is_empty()).then_some(c)
                });
                Some(ProjectTemplateRef {
                    id,
                    version: pt.i64("version").unwrap_or(1),
                    origin,
                    name,
                    credit,
                })
            }
        });
        let agent = f.sub("agent").and_then(|a| {
            let cfg = TemplateAgentConfig {
                name: a.string("name"),
                description: a.string("description"),
                instructions: a.string("instructions"),
            };
            if cfg.name.is_empty() && cfg.description.is_empty() && cfg.instructions.is_empty() {
                None
            } else {
                Some(cfg)
            }
        });
        // A book turned off keeps its targets: it reads as no book.
        let book = Self::read_project_book(f.sub("book"))
            .filter(|(on, _)| *on)
            .map(|(_, book)| book);
        ProjectDefinition {
            source,
            agent,
            book,
            tabs: shown_project_tabs(Self::read_stored_tabs(f.get("tabs"))),
        }
    }

    /// The tab records stored under `project.tabs`, sorted by `(pos, id)`.
    /// An old `name` key is not read: a tab is called what it mounts.
    pub(super) fn read_stored_tabs(v: Option<&LoroValue>) -> Vec<ProjectTab> {
        let mut tabs: Vec<ProjectTab> = match v {
            Some(LoroValue::Map(m)) => m
                .iter()
                .filter_map(|(id, tv)| {
                    let tf = F(tv);
                    Some(ProjectTab {
                        id: TabId::parse(id).ok()?,
                        pos: tf.pos("pos"),
                        mount: Self::read_tab_mount(tf.sub("mount")?)?,
                        gone_title: tf.opt_string("gone_title").filter(|t| !t.is_empty()),
                    })
                })
                .collect(),
            _ => Vec::new(),
        };
        sort_project_tabs(&mut tabs);
        tabs
    }

    /// The project definition. Its tabs are the ones the project shows
    /// ([`shown_project_tabs`]): one per mount, with 「全部」 first when no
    /// stored tab is mounted at the root.
    pub fn project(&self) -> ProjectDefinition {
        let v = self.doc.get_map(book_v3::PROJECT).get_deep_value();
        Self::read_project(Some(&v))
    }

    /// The imported Skills this book turned off (`project.skills_off`,
    /// `skills.md` §3): every other Skill is on here.
    pub fn skills_off(&self) -> BTreeSet<SkillId> {
        let v = self.doc.get_map(book_v3::PROJECT).get_deep_value();
        match F(&v).get(book_v3::SKILLS_OFF) {
            Some(LoroValue::Map(m)) => m
                .iter()
                .filter(|(_, v)| matches!(v, LoroValue::Bool(true)))
                .filter_map(|(k, _)| SkillId::parse(k).ok())
                .collect(),
            _ => BTreeSet::new(),
        }
    }

    /// The book record `project.book` stores, on or off: its switch and
    /// its two targets (`None`: the book was never turned on). For the
    /// write that turns it on again; [`Self::project`] reads a book turned
    /// off as none.
    pub fn project_book_record(&self) -> Option<(bool, ProjectBook)> {
        let v = self.doc.get_map(book_v3::PROJECT).get_deep_value();
        Self::read_project_book(F(&v).sub("book"))
    }

    /// `project.book`: the switch `on` and the two targets (`kernel-v5.md`
    /// §2). A record without `on` is on. An older book may still store a
    /// `root` (the book's start, gone 2026-11-15): it is not read; the book
    /// reads from the root.
    fn read_project_book(f: Option<F<'_>>) -> Option<(bool, ProjectBook)> {
        let f = f?;
        Some((
            f.bool("on").unwrap_or(true),
            ProjectBook {
                word_target_set: f.i64("word_target"),
                daily_word_target_set: f.i64("daily_word_target"),
            },
        ))
    }

    /// Every tab record stored under `project.tabs`, sorted by `(pos, id)`:
    /// a repeated mount included, 「全部」 only when it is stored. For the
    /// writes that must see what [`Self::project`] leaves out.
    pub fn stored_tabs(&self) -> Vec<ProjectTab> {
        let v = self.doc.get_map(book_v3::PROJECT).get_deep_value();
        Self::read_stored_tabs(F(&v).get("tabs"))
    }

    pub fn trashed_at(&self) -> Option<Timestamp> {
        self.meta().deleted_at
    }

    // ---- templates -------------------------------------------------------

    pub(super) fn read_template(id: &str, v: &LoroValue) -> Option<EntryTemplate> {
        let f = F(v);
        let tid = EntryTemplateId::parse(id).ok()?;
        let agent = f.sub("agent").and_then(|a| {
            let cfg = TemplateAgentConfig {
                name: a.string("name"),
                description: a.string("description"),
                instructions: a.string("instructions"),
            };
            if cfg.name.is_empty() && cfg.description.is_empty() && cfg.instructions.is_empty() {
                None
            } else {
                Some(cfg)
            }
        });
        let mut modules: Vec<ModuleSpec> = match f.get("modules") {
            Some(LoroValue::Map(m)) => m
                .iter()
                .filter_map(|(mid, mv)| {
                    let mf = F(mv);
                    let module_id = ModuleId::parse(mid).ok()?;
                    let mkind = mf.kind::<ModuleKind>("kind")?;
                    let magent = mf.sub("agent").and_then(|a| {
                        let writable = a.bool("writable").unwrap_or(true);
                        let read_tier = a.opt_string("read_tier");
                        let instructions = a
                            .opt_string("instructions")
                            .or_else(|| a.opt_string("description"))
                            .unwrap_or_default();
                        if writable && read_tier.is_none() && instructions.is_empty() {
                            None
                        } else {
                            Some(ModuleAgentConfig {
                                writable,
                                read_tier,
                                instructions,
                            })
                        }
                    });
                    let cfg_f = mf.sub("config");
                    let raw_defs = cfg_f.and_then(|c| c.get("defs").or_else(|| c.get("fields")));
                    let mut defs: Vec<FieldDef> = match raw_defs {
                        Some(LoroValue::List(list)) => list
                            .iter()
                            .filter_map(|fv| {
                                let ff = F(fv);
                                let fid = ff.string("id");
                                if fid.is_empty() {
                                    return None;
                                }
                                let options = match ff.get("options") {
                                    Some(LoroValue::List(ol)) => ol
                                        .iter()
                                        .filter_map(|ov| match ov {
                                            LoroValue::String(s) => Some(s.to_string()),
                                            _ => None,
                                        })
                                        .collect(),
                                    _ => Vec::new(),
                                };
                                let default_value = ff
                                    .get("default_value")
                                    .and_then(decode_field_value)
                                    .filter(|v| !matches!(v, FieldValue::Null));
                                Some(FieldDef {
                                    id: fid,
                                    name: ff.string("name"),
                                    field_type: ff.kind("field_type").unwrap_or(FieldType::Text),
                                    options,
                                    target_template: ff.id("target_template"),
                                    default_value,
                                    pos: ff.pos("pos"),
                                })
                            })
                            .collect(),
                        Some(LoroValue::Map(fmap)) => fmap
                            .iter()
                            .filter_map(|(fid, fv)| {
                                if fid.is_empty() {
                                    return None;
                                }
                                let ff = F(fv);
                                let options = match ff.get("options") {
                                    Some(LoroValue::List(ol)) => ol
                                        .iter()
                                        .filter_map(|ov| match ov {
                                            LoroValue::String(s) => Some(s.to_string()),
                                            _ => None,
                                        })
                                        .collect(),
                                    _ => Vec::new(),
                                };
                                let default_value = ff
                                    .get("default_value")
                                    .and_then(decode_field_value)
                                    .filter(|v| !matches!(v, FieldValue::Null));
                                Some(FieldDef {
                                    id: fid.clone(),
                                    name: ff.string("name"),
                                    field_type: ff.kind("field_type").unwrap_or(FieldType::Text),
                                    options,
                                    target_template: ff.id("target_template"),
                                    default_value,
                                    pos: ff.pos("pos"),
                                })
                            })
                            .collect(),
                        _ => Vec::new(),
                    };
                    sort_field_defs(&mut defs);
                    let default_cfg = ModuleConfig::default();
                    let config = match cfg_f {
                        Some(c) => ModuleConfig {
                            show_outline: c
                                .bool("show_outline")
                                .unwrap_or(default_cfg.show_outline),
                            task_todos: c.bool("task_todos").unwrap_or(default_cfg.task_todos),
                            in_book: c.bool("in_book").unwrap_or(default_cfg.in_book),
                            defs,
                            aliases_field: c.opt_string("aliases_field"),
                            color_field: c.opt_string("color_field"),
                            status_field: c.opt_string("status_field"),
                            summary_field: c.opt_string("summary_field"),
                            portrait_field: c.opt_string("portrait_field"),
                            initial_kv: c.kv("initial_kv"),
                            default_rows: c
                                .i64("default_rows")
                                .map(plot_lines)
                                .unwrap_or(default_cfg.default_rows),
                            default_cols: c
                                .i64("default_cols")
                                .map(plot_lines)
                                .unwrap_or(default_cfg.default_cols),
                            arrangement: c.kind("arrangement"),
                            module: c.id("module"),
                        },
                        None => ModuleConfig {
                            defs,
                            ..default_cfg
                        },
                    };
                    Some(ModuleSpec {
                        id: module_id,
                        kind: mkind,
                        name: mf.string("name"),
                        pos: mf.pos("pos"),
                        config,
                        agent: magent,
                    })
                })
                .collect(),
            _ => Vec::new(),
        };
        sort_modules(&mut modules);

        // Settings and actions are kept whatever the default switch says:
        // they apply to entries of this template whose switch is on.
        let settings = f
            .sub("settings")
            .map(decode_level_settings_override)
            .unwrap_or_default();
        let mut verbs: Vec<TemplateVerb> = match f.get("verbs") {
            Some(LoroValue::Map(vm)) => vm
                .iter()
                .filter_map(|(vid, vv)| {
                    if vid.is_empty() {
                        return None;
                    }
                    let vf = F(vv);
                    Some(TemplateVerb {
                        id: vid.clone(),
                        name: vf.string("name"),
                        description: vf.string("description"),
                        target_template: vf.id("target_template"),
                        pos: vf.pos("pos"),
                    })
                })
                .collect(),
            _ => Vec::new(),
        };
        sort_verbs(&mut verbs);

        Some(EntryTemplate {
            id: tid,
            name: f.string("name"),
            mark: f.opt_string("mark"),
            color: f.opt_string("color"),
            agent,
            modules,
            level: f.bool("level").unwrap_or(false),
            linkable: f.bool("linkable").unwrap_or(true),
            settings,
            verbs,
            deleted_at: f.ts("deleted_at"),
        })
    }

    /// All templates (including trashed ones), sorted by id.
    pub fn templates(&self) -> Vec<EntryTemplate> {
        entities(self.doc, book_v3::TEMPLATES)
            .iter()
            .filter_map(|(id, v)| Self::read_template(id, v))
            .collect()
    }

    pub fn templates_map(&self) -> BTreeMap<EntryTemplateId, EntryTemplate> {
        self.templates()
            .into_iter()
            .map(|t| (t.id.clone(), t))
            .collect()
    }

    pub fn template(&self, id: &EntryTemplateId) -> Option<EntryTemplate> {
        let v = entity(self.doc, book_v3::TEMPLATES, id.as_str())?;
        Self::read_template(id.as_str(), &v)
    }

    // ---- entries (LoroTree) ----------------------------------------------

    pub(crate) fn tree(&self, root: &str) -> LoroTree {
        self.doc.get_tree(root)
    }

    /// Every reachable domain id of the tree at `root` with its tree nodes
    /// (the kept one first), reading only each node's `id`.
    pub(crate) fn tree_index(&self, root: &str) -> HashMap<String, Vec<TreeID>> {
        forest_ids(&self.tree(root))
    }

    pub(super) fn read_entry_node(n: &ForestNode) -> Option<Entry> {
        let id = EntryId::parse(&n.id).ok()?;
        let parent = n.parent.as_deref().and_then(|p| EntryId::parse(p).ok());
        let pos = n.pos.clone();
        let f = F(&n.meta);
        let overrides = f
            .sub("overrides")
            .map(decode_level_settings_override)
            .filter(|o| !o.is_empty());

        let mut fields: BTreeMap<ModuleId, BTreeMap<String, FieldValue>> = BTreeMap::new();
        if let Some(LoroValue::Map(fmods)) = f.get("fields") {
            for (mid, mv) in fmods.iter() {
                let Ok(module_id) = ModuleId::parse(mid) else {
                    continue;
                };
                let LoroValue::Map(fmap) = mv else {
                    continue;
                };
                let mut mvals = BTreeMap::new();
                for (fk, fv) in fmap.iter() {
                    if let Some(val) = decode_field_value(fv) {
                        mvals.insert(fk.clone(), val);
                    }
                }
                if !mvals.is_empty() {
                    fields.insert(module_id, mvals);
                }
            }
        }

        let mut kv: BTreeMap<ModuleId, Vec<KvEntry>> = BTreeMap::new();
        let mut media: BTreeMap<ModuleId, Vec<MediaItem>> = BTreeMap::new();
        let mut arrangements: BTreeMap<ModuleId, MediaArrangement> = BTreeMap::new();
        if let LoroValue::Map(meta_map) = &n.meta {
            for (k, v) in meta_map.iter() {
                if let Some(mid) = k.strip_prefix("kv:")
                    && let Ok(module_id) = ModuleId::parse(mid)
                {
                    let rows = kv_entries(v);
                    if !rows.is_empty() {
                        kv.insert(module_id, rows);
                    }
                } else if let Some(mid) = k.strip_prefix("media:")
                    && let Ok(module_id) = ModuleId::parse(mid)
                {
                    let items = media_items(v);
                    if !items.is_empty() {
                        media.insert(module_id, items);
                    }
                } else if let Some(mid) = k.strip_prefix("arrangement:")
                    && let Ok(module_id) = ModuleId::parse(mid)
                    && let LoroValue::String(a) = v
                {
                    arrangements.insert(module_id, MediaArrangement::parse(a));
                }
            }
        }

        Some(Entry {
            id,
            parent,
            pos,
            title: f.string("title"),
            mark: f.opt_string("mark"),
            template: f.id("template"),
            level: f.bool("level").unwrap_or(false),
            auto_link: f.bool("auto_link").unwrap_or(false),
            overrides,
            fields,
            kv,
            media,
            arrangements,
            primary: f.id("primary"),
            created_at: f.ts("created_at"),
            updated_at: f.ts("updated_at"),
            deleted_at: f.ts("deleted_at"),
            name_conflict: None,
        })
    }

    /// Entries in depth-first tree order (parents before children, siblings in
    /// fractional-index manuscript order), without computing auto-link name conflicts.
    pub fn entries_raw(&self) -> Vec<Entry> {
        let tree = self.tree(book_v3::ENTRIES);
        forest(&tree)
            .iter()
            .filter_map(Self::read_entry_node)
            .collect()
    }

    /// Entries in depth-first tree order, with `V3-AUTOLINK-NAME-UNIQUE`
    /// conflicts resolved on live auto-linked entries.
    pub fn entries(&self) -> Vec<Entry> {
        let raw = self.entries_raw();
        let templates = self.templates_map();
        let mut by_id: BTreeMap<EntryId, Entry> =
            raw.iter().map(|e| (e.id.clone(), e.clone())).collect();
        resolve_autolink_name_conflicts(&mut by_id, &templates);
        raw.into_iter()
            .map(|mut e| {
                if let Some(resolved) = by_id.get(&e.id) {
                    e.name_conflict = resolved.name_conflict.clone();
                }
                e
            })
            .collect()
    }

    pub fn entries_map(&self) -> BTreeMap<EntryId, Entry> {
        self.entries()
            .into_iter()
            .map(|e| (e.id.clone(), e))
            .collect()
    }

    /// One entry with its auto-link name conflict, without reading every
    /// entry in full: the conflict comes from the book's name table over the
    /// structural [`Self::graph`].
    pub fn entry(&self, id: &EntryId) -> Option<Entry> {
        let mut e = self.entry_raw(id)?;
        let mut g = self.graph();
        resolve_autolink_name_conflicts(&mut g.entries, &g.templates);
        e.name_conflict = g.entries.get(id).and_then(|h| h.name_conflict.clone());
        Some(e)
    }

    /// Single-entry lookup without computing book-wide auto-link name conflicts.
    pub fn entry_raw(&self, id: &EntryId) -> Option<Entry> {
        forest_node(&self.tree(book_v3::ENTRIES), id.as_str())
            .as_ref()
            .and_then(Self::read_entry_node)
    }

    /// Structural entry headers keyed by `EntryId`: `id`, `parent`, `title`,
    /// `template`, `level`, `auto_link`, `overrides`, `created_at`, `deleted_at`, and the
    /// alias fields `templates` declare (the only `fields` values decoded);
    /// no `kv:*` or `layout`. Exact for the switch, settings inheritance,
    /// memberships, auto-linking and name keys (`entry_autolink_keys`).
    pub fn entry_headers_with(
        &self,
        templates: &BTreeMap<EntryTemplateId, EntryTemplate>,
    ) -> BTreeMap<EntryId, Entry> {
        let mut alias_fields: BTreeSet<(String, String)> = BTreeSet::new();
        for t in templates.values() {
            for m in t.modules.iter().filter(|m| m.kind == ModuleKind::Fields) {
                if let Some(f) = &m.config.aliases_field {
                    alias_fields.insert((m.id.to_string(), f.clone()));
                }
                for d in m
                    .config
                    .defs
                    .iter()
                    .filter(|d| d.field_type == FieldType::Aliases)
                {
                    alias_fields.insert((m.id.to_string(), d.id.clone()));
                }
            }
        }
        let alias_fields: Vec<_> = alias_fields.into_iter().collect();
        let headers = forest_entry_headers(&self.tree(book_v3::ENTRIES), &alias_fields);
        let valid_ids: HashSet<&str> = headers
            .iter()
            .filter(|h| EntryId::parse(&h.id).is_ok())
            .map(|h| h.id.as_str())
            .collect();
        let mut out = BTreeMap::new();
        for h in &headers {
            let Ok(id) = EntryId::parse(&h.id) else {
                continue;
            };
            let parent = h
                .parent
                .as_deref()
                .filter(|p| valid_ids.contains(*p))
                .and_then(|p| EntryId::parse(p).ok());
            let template = h
                .template
                .as_deref()
                .and_then(|t| EntryTemplateId::parse(t).ok());
            let overrides = h
                .overrides
                .as_ref()
                .map(|v| decode_level_settings_override(F(v)))
                .filter(|o| !o.is_empty());
            let mut fields: BTreeMap<ModuleId, BTreeMap<String, FieldValue>> = BTreeMap::new();
            for (module, field, value) in &h.fields {
                if let (Ok(module), Some(value)) =
                    (ModuleId::parse(module), decode_field_value(value))
                {
                    fields
                        .entry(module)
                        .or_default()
                        .insert(field.clone(), value);
                }
            }
            out.insert(
                id.clone(),
                Entry {
                    id,
                    parent,
                    pos: String::new(),
                    title: h.title.clone(),
                    mark: None,
                    template,
                    level: h.level,
                    auto_link: h.auto_link,
                    overrides,
                    fields,
                    kv: BTreeMap::new(),
                    media: BTreeMap::new(),
                    arrangements: BTreeMap::new(),
                    primary: None,
                    created_at: h.created_at,
                    updated_at: None,
                    deleted_at: h.deleted_at,
                    name_conflict: None,
                },
            );
        }
        out
    }

    /// [`Self::entry_headers_with`] this book's own templates.
    pub fn entry_headers(&self) -> BTreeMap<EntryId, Entry> {
        self.entry_headers_with(&self.templates_map())
    }

    /// Every entry's own 「自动链接」 and whether it is out of Recently
    /// Deleted, `(auto_link, live)`, read from the entry tree's node
    /// metadata alone (no entry is decoded): what a workspace compares
    /// between two commits to see which switches went on (`kernel-v5.md`
    /// §16). A node a concurrent creation copied counts once, as the copy
    /// [`Self::entries_raw`] keeps.
    pub fn auto_link_switches(&self) -> BTreeMap<EntryId, (bool, bool)> {
        let tree = self.tree(book_v3::ENTRIES);
        let mut nodes = tree.get_nodes(false);
        nodes.sort_by_key(|n| n.id);
        let mut out = BTreeMap::new();
        for n in nodes {
            let Ok(meta) = tree.get_meta(n.id) else {
                continue;
            };
            let Some(loro::ValueOrContainer::Value(LoroValue::String(id))) = meta.get("id") else {
                continue;
            };
            let Ok(id) = EntryId::parse(id.as_str()) else {
                continue;
            };
            out.entry(id).or_insert_with(|| {
                let on = matches!(
                    meta.get("auto_link"),
                    Some(loro::ValueOrContainer::Value(LoroValue::Bool(true)))
                );
                let trashed = matches!(
                    meta.get("deleted_at"),
                    Some(loro::ValueOrContainer::Value(
                        LoroValue::I64(_) | LoroValue::Double(_)
                    ))
                );
                (on, !trashed)
            });
        }
        out
    }

    /// Snapshot of every entry's auto-link switch, liveness, title, and aliases.
    /// Used by the workspace to detect switches turned on as well as newly
    /// created, restored, renamed, or newly aliased auto-linked entries.
    pub fn auto_link_tracks(&self) -> BTreeMap<EntryId, (bool, bool, String, Vec<String>)> {
        let templates = self.templates_map();
        let mut out = BTreeMap::new();
        for e in self.entries_raw() {
            let aliases: Vec<String> = e.aliases(&templates).into_iter().collect();
            out.insert(
                e.id.clone(),
                (e.auto_link, !e.is_trashed(), e.title.clone(), aliases),
            );
        }
        out
    }

    /// What the structural invariants look at, in one read: the entry
    /// headers ([`Self::entry_headers_with`]), every template and every stored
    /// membership. Compare two with [`dr_model::v3::check_new_violations`].
    pub fn graph(&self) -> BookGraphV3 {
        let templates = self.templates_map();
        BookGraphV3 {
            entries: self.entry_headers_with(&templates),
            templates,
            memberships: self.memberships_raw(),
        }
    }

    /// Effective parent of `id` after applying `V3-LEAF-NO-CHILDREN` tolerance
    /// (children placed under a leaf by a concurrent merge are lifted to the
    /// nearest non-leaf ancestor).
    pub fn effective_parent(&self, id: &EntryId) -> Option<EntryId> {
        let entries = self.entry_headers_with(&BTreeMap::new());
        let e = entries.get(id)?;
        effective_parent_id(e, &entries)
    }

    /// Live child entries whose effective parent is `parent`, in its manual
    /// folder order (also while it is a lane in a view: a lane holds what is
    /// hung on it, DV 2026-11-16).
    pub fn children_of(&self, parent: Option<&EntryId>) -> Vec<Entry> {
        self.structure_snapshot()
            .children_of(parent)
            .into_iter()
            .cloned()
            .collect()
    }

    /// Whether `id` is currently an effective swimlane in at least one
    /// non-trashed [`TimelineView`].
    pub fn is_in_any_view(&self, id: &EntryId) -> bool {
        self.structure_snapshot().is_in_any_view(id)
    }

    /// Resolved level settings for `level_id` (`entry.overrides > template.settings > nearest ancestor > default`).
    pub fn level_settings(&self, level_id: Option<&EntryId>) -> LevelSettings {
        let templates = self.templates_map();
        let entries = self.entry_headers_with(&templates);
        resolve_level_settings(level_id, &entries, &templates)
    }

    /// Auto-linked entries whose title or alias collides with an earlier
    /// auto-linked entry: `(colliding_entry, winner_entry)`.
    pub fn autolink_name_conflicts(&self) -> Vec<(EntryId, EntryId)> {
        let mut g = self.graph();
        resolve_autolink_name_conflicts(&mut g.entries, &g.templates)
            .into_iter()
            .collect()
    }

    /// Find the first live root entry (`parent == None && !is_trashed()`) in
    /// manuscript order whose `template` equals `template_id`.
    pub fn root_entry_by_template(&self, template_id: &EntryTemplateId) -> Option<Entry> {
        self.children_of(None)
            .into_iter()
            .find(|e| e.template.as_ref() == Some(template_id))
    }

    // ---- memberships -----------------------------------------------------

    /// Every stored membership, unfiltered, sorted by `(host, pos, member)`.
    pub fn memberships_raw(&self) -> Vec<Membership> {
        Self::read_memberships(Some(
            &self.doc.get_map(book_v3::MEMBERSHIPS).get_deep_value(),
        ))
    }

    pub(super) fn read_memberships(value: Option<&LoroValue>) -> Vec<Membership> {
        let Some(LoroValue::Map(records)) = value else {
            return Vec::new();
        };
        let mut out: Vec<Membership> = records
            .iter()
            .filter_map(|(k, v)| {
                let (host, member) = Membership::parse_key(k)?;
                let f = F(v);
                Some(Membership {
                    host,
                    member,
                    pos: f.pos("pos"),
                    created_at: f.ts("created_at"),
                })
            })
            .collect();
        out.sort_by(|a, b| {
            a.host
                .cmp(&b.host)
                .then_with(|| cmp_pos((a.pos.as_ref(), &a.member), (b.pos.as_ref(), &b.member)))
        });
        out
    }

    /// Valid memberships (`V3-MEMBERSHIP-RULES`: both ends live, the host's
    /// switch on and its `accept` resolved on).
    pub fn memberships(&self) -> Vec<Membership> {
        let g = self.graph();
        filter_valid_memberships(&g.memberships, &g.entries, &g.templates)
    }

    pub fn memberships_of_host(&self, host: &EntryId) -> Vec<Membership> {
        let mut v: Vec<Membership> = self
            .memberships()
            .into_iter()
            .filter(|m| &m.host == host)
            .collect();
        sort_memberships_by_member(&mut v);
        v
    }

    pub fn memberships_of_member(&self, member: &EntryId) -> Vec<Membership> {
        let mut v: Vec<Membership> = self
            .memberships()
            .into_iter()
            .filter(|m| &m.member == member)
            .collect();
        sort_memberships_by_host(&mut v);
        v
    }

    // ---- timeline views --------------------------------------------------

    pub(super) fn read_timeline_view_raw(id: &str, v: &LoroValue) -> Option<TimelineView> {
        let f = F(v);
        let vid = TimelineViewId::parse(id).ok()?;
        // An older list of lanes (`lanes`) and its act-track marks are not
        // read: a view's lanes are what lives in the level it binds.

        let mut placements: Vec<TimelinePlacement> = match f.get("placements") {
            Some(LoroValue::Map(m)) => m
                .iter()
                .filter_map(|(eid, pv)| {
                    let pf = F(pv);
                    Some(TimelinePlacement {
                        entry: EntryId::parse(eid).ok()?,
                        at: pf.f64("at")?,
                        span: pf.f64("span").filter(|s| *s >= 0.0),
                    })
                })
                .collect(),
            _ => Vec::new(),
        };
        sort_timeline_placements(&mut placements);

        let mut pins: Vec<TimelinePin> = match f.get("pins") {
            Some(LoroValue::Map(m)) => m
                .iter()
                .filter_map(|(pid, pv)| {
                    let pf = F(pv);
                    Some(TimelinePin {
                        id: TimePinId::parse(pid).ok()?,
                        at: pf.f64("at")?,
                        span: pf.f64("span").filter(|s| s.is_finite() && *s > 0.0),
                        label: pf.string("label"),
                        color: pf.opt_string("color"),
                        row: pf
                            .i64("row")
                            .and_then(|r| u32::try_from(r).ok())
                            .filter(|&r| r > 0),
                        entry: pf.id("entry"),
                    })
                })
                .collect(),
            _ => Vec::new(),
        };
        sort_timeline_pins(&mut pins);

        let layer_names: BTreeMap<u32, String> = match f.get("layer_names") {
            Some(LoroValue::Map(m)) => m
                .iter()
                .filter_map(|(k, lv)| {
                    let layer = k.parse::<u32>().ok()?;
                    let LoroValue::String(name) = lv else {
                        return None;
                    };
                    let trimmed = name.trim();
                    (!trimmed.is_empty()).then(|| (layer, trimmed.to_owned()))
                })
                .collect(),
            _ => BTreeMap::new(),
        };

        let hidden_lanes: BTreeSet<EntryId> = match f.get("hidden_lanes") {
            Some(LoroValue::Map(m)) => m
                .iter()
                .filter_map(|(k, lv)| match lv {
                    LoroValue::Bool(true) => EntryId::parse(k).ok(),
                    _ => None,
                })
                .collect(),
            _ => BTreeSet::new(),
        };

        Some(TimelineView {
            id: vid,
            name: f.string("name"),
            pos: f.pos("pos"),
            level: f.id("level"),
            placements,
            pins,
            layer_names,
            hidden_lanes,
            deleted_at: f.ts("deleted_at"),
        })
    }

    /// Raw timeline views (trashed included), sorted by `(pos, id)`.
    pub fn timeline_views_raw(&self) -> Vec<TimelineView> {
        let mut out: Vec<TimelineView> = entities(self.doc, book_v3::TIMELINE_VIEWS)
            .iter()
            .filter_map(|(id, v)| Self::read_timeline_view_raw(id, v))
            .collect();
        sort_timeline_views(&mut out);
        out
    }

    /// Read-tolerant timeline views (their lanes come from the level each
    /// binds, [`Self::timeline_view_lanes`]):
    /// - `placements` filtered by `V3-TIMELINE-PLACEMENT-IN-LANE` and `V3-TIMELINE-TARGETS-LIVE`;
    /// - `pins` filtered by `V3-TIMELINE-TARGETS-LIVE`.
    pub fn timeline_views(&self) -> Vec<TimelineView> {
        let entries: BTreeMap<EntryId, Entry> = self
            .entries_raw()
            .into_iter()
            .map(|e| (e.id.clone(), e))
            .collect();
        let templates = self.templates_map();
        let memberships = self.memberships_raw();
        self.timeline_views_with(&entries, &templates, &memberships)
    }

    /// Read-tolerant timeline views resolved against already-loaded `entries`,
    /// `templates` and `memberships` from the same book snapshot.
    pub fn timeline_views_with(
        &self,
        entries: &BTreeMap<EntryId, Entry>,
        templates: &BTreeMap<EntryTemplateId, EntryTemplate>,
        memberships: &[Membership],
    ) -> Vec<TimelineView> {
        let mut out: Vec<TimelineView> = self
            .timeline_views_raw()
            .into_iter()
            .map(|mut v| {
                let placements = effective_timeline_placements(&v, memberships, entries, templates);
                let pins = effective_timeline_pins(&v.pins, entries);
                v.placements = placements;
                v.pins = pins;
                v
            })
            .collect();
        sort_timeline_views(&mut out);
        out
    }

    pub fn timeline_view(&self, id: &TimelineViewId) -> Option<TimelineView> {
        self.timeline_views().into_iter().find(|v| &v.id == id)
    }

    /// The lanes of `view` in order (`V3-TIMELINE-LANES-FROM-LEVEL`): the
    /// live entries living directly in the level it binds, in that level's
    /// manual order. Empty when it binds nothing, or what it binds is gone
    /// or has its level switch off.
    pub fn timeline_view_lanes(&self, view: &TimelineView) -> Vec<EntryId> {
        let raw = self.entries_raw();
        let entries: BTreeMap<EntryId, Entry> =
            raw.iter().map(|e| (e.id.clone(), e.clone())).collect();
        view_lanes_in_order(view, raw.iter().map(|e| &e.id), &entries)
    }

    /// One stored placement, including unknown fields and values hidden by
    /// the effective view. Used by field-scoped history, never a view replacement.
    pub fn timeline_placement_snapshot(
        &self,
        view: &TimelineViewId,
        entry: &EntryId,
    ) -> Result<Option<LoroValue>> {
        let value = entity(self.doc, book_v3::TIMELINE_VIEWS, view.as_str()).ok_or_else(|| {
            DocError::Missing {
                collection: book_v3::TIMELINE_VIEWS,
                id: view.to_string(),
            }
        })?;
        let LoroValue::Map(record) = value else {
            return Err(DocError::NotInProfile("timeline view is not a map"));
        };
        match record.get("placements") {
            None => Ok(None),
            Some(LoroValue::Map(placements)) => Ok(placements.get(entry.as_str()).cloned()),
            _ => Err(DocError::NotInProfile("timeline placements are not a map")),
        }
    }

    /// Preflight a placement write without creating a missing container.
    /// Call for all affected views before changing a membership or primary.
    pub fn check_timeline_placement_write(&self, view: &TimelineViewId) -> Result<()> {
        use loro::{Container, ContainerID, ContainerTrait, ContainerType, ValueOrContainer};
        let root = self.doc.get_map(book_v3::TIMELINE_VIEWS);
        let expected = ContainerID::new_mergeable(&root.id(), view.as_str(), ContainerType::Map);
        let Some(ValueOrContainer::Container(Container::Map(record))) = root.get(view.as_str())
        else {
            return Err(DocError::NotInProfile(
                "timeline view is not a writable map",
            ));
        };
        if record.id() != expected {
            return Err(DocError::NotInProfile(
                "timeline view is not a mergeable map",
            ));
        }
        match record.get("placements") {
            None | Some(ValueOrContainer::Container(Container::Map(_))) => Ok(()),
            _ => Err(DocError::NotInProfile(
                "timeline placements are not a writable map",
            )),
        }
    }

    // ---- patches and plot grids ------------------------------------------

    /// Patches of entries that exist, sorted by `(entry, module, pos, id)`.
    pub fn patches(&self) -> Vec<PatchV3> {
        let (_, entry_ids) = forest_entry_status(&self.tree(book_v3::ENTRIES));
        let mut v: Vec<PatchV3> = entities(self.doc, book_v3::PATCHES)
            .iter()
            .filter_map(|(id, v)| {
                let f = F(v);
                let entry: EntryId = f.id("entry")?;
                let module: ModuleId = f.id("module")?;
                if !entry_ids.contains(entry.as_str()) {
                    return None;
                }
                let source_entry = f
                    .id::<EntryId>("source_entry")
                    .filter(|n| entry_ids.contains(n.as_str()));
                let source_module = source_entry.as_ref().and_then(|_| f.id("source_module"));
                let source_block = source_entry.as_ref().and_then(|_| f.id("source_block"));
                Some(PatchV3 {
                    id: PatchId::parse(id).ok()?,
                    entry,
                    module,
                    source_entry,
                    source_module,
                    source_block,
                    source_text: f.opt_string("source_text"),
                    anchor: f.anchor("anchor"),
                    invalidated_at: f.ts("invalidated_at"),
                    title: f.opt_string("title"),
                    body: f.string("body"),
                    pos: f.pos("pos"),
                })
            })
            .collect();
        sort_patches_v3(&mut v);
        v
    }

    pub fn patches_of(&self, entry: &EntryId, module: &ModuleId) -> Vec<PatchV3> {
        self.patches()
            .into_iter()
            .filter(|p| &p.entry == entry && &p.module == module)
            .collect()
    }

    fn read_plot_grid(entry: EntryId, module: ModuleId, v: &LoroValue) -> PlotGridV3 {
        let f = F(v);
        fn lines<I: for<'s> TryFrom<&'s str> + Ord + Clone>(
            f: F<'_>,
            key: &str,
        ) -> Vec<PlotLine<I>> {
            let Some(LoroValue::Map(m)) = f.get(key) else {
                return Vec::new();
            };
            let mut v: Vec<PlotLine<I>> = m
                .iter()
                .filter_map(|(id, e)| {
                    let e = F(e);
                    Some(PlotLine {
                        id: I::try_from(id.as_str()).ok()?,
                        pos: e.pos("pos"),
                        label: e.string("label"),
                    })
                })
                .collect();
            v.sort_by(|a, b| cmp_pos((a.pos.as_ref(), &a.id), (b.pos.as_ref(), &b.id)));
            v
        }
        let rows: Vec<PlotLine<PlotRowId>> = lines(f, "rows");
        let cols: Vec<PlotLine<PlotColId>> = lines(f, "cols");
        let row_ids: HashSet<&PlotRowId> = rows.iter().map(|r| &r.id).collect();
        let col_ids: HashSet<&PlotColId> = cols.iter().map(|c| &c.id).collect();
        let mut cells = BTreeMap::new();
        if let Some(LoroValue::Map(m)) = f.get("cells") {
            for (k, v) in m.iter() {
                let Some((r, c)) = k.split_once('/') else {
                    continue;
                };
                let (Ok(r), Ok(c)) = (PlotRowId::parse(r), PlotColId::parse(c)) else {
                    continue;
                };
                if !row_ids.contains(&r) || !col_ids.contains(&c) {
                    continue;
                }
                if let LoroValue::String(s) = v {
                    cells.insert((r, c), s.to_string());
                }
            }
        }
        let clamp = |v: Option<f64>, r: &std::ops::RangeInclusive<f64>, d: f64| {
            v.unwrap_or(d).clamp(*r.start(), *r.end())
        };
        PlotGridV3 {
            entry,
            module,
            cell_w: clamp(f.f64("cell_w"), &PLOT_CELL_W, PLOT_DEFAULT_CELL.0),
            cell_h: clamp(f.f64("cell_h"), &PLOT_CELL_H, PLOT_DEFAULT_CELL.1),
            rows,
            cols,
            cells,
        }
    }

    pub fn plot_grid(&self, entry: &EntryId, module: &ModuleId) -> Option<PlotGridV3> {
        let key = PlotGridV3::key(entry, module);
        let v = entity(self.doc, book_v3::PLOT_GRIDS, &key)?;
        Some(Self::read_plot_grid(entry.clone(), module.clone(), &v))
    }

    pub fn plot_grids(&self) -> Vec<PlotGridV3> {
        entities(self.doc, book_v3::PLOT_GRIDS)
            .into_iter()
            .filter_map(|(k, v)| {
                let (entry, em) = PlotGridV3::parse_key(&k)?;
                Some(Self::read_plot_grid(entry, em.module, &v))
            })
            .collect()
    }

    // ---- relations and comments ------------------------------------------

    pub fn relation_types_raw(&self) -> Vec<RelationTypeV3> {
        let mut types: Vec<_> = self
            .doc
            .get_map(book_v3::RELATION_TYPES)
            .keys()
            .filter_map(|key| self.relation_type_raw(&RelationTypeId::parse(key.as_str()).ok()?))
            .collect();
        types.sort_by(|a, b| (b.created_at, &b.id).cmp(&(a.created_at, &a.id)));
        types
    }

    /// The relations a reader shows, newest first: of relations whose
    /// normalized names a merge made equal only the earliest
    /// (`RT-NAME`, [`dr_model::v3::relation_type_winners`]).
    pub fn relation_types(&self) -> Vec<RelationTypeV3> {
        let mut types = self.relation_types_raw();
        let winners = dr_model::v3::relation_type_winners(&types);
        types.retain(|relation| winners.get(&relation.id) == Some(&relation.id));
        for relation in &mut types {
            relation.description = self.resolve_linked_text(&relation.description);
        }
        types
    }

    /// Every stored relation id to the relation it reads as (`RT-NAME`).
    pub fn relation_type_winners(&self) -> BTreeMap<RelationTypeId, RelationTypeId> {
        dr_model::v3::relation_type_winners(&self.relation_types_raw())
    }

    pub fn relation_type_raw(&self, id: &RelationTypeId) -> Option<RelationTypeV3> {
        let map = self.entity_map(book_v3::RELATION_TYPES, id.as_str())?;
        let value = map.get_deep_value();
        let f = F(&value);
        let name = f.opt_string("name")?;
        let direction = match f.str("direction")? {
            "directed" => RelationDirection::Directed,
            "symmetric" => RelationDirection::Symmetric,
            _ => return None,
        };
        Some(RelationTypeV3 {
            id: id.clone(),
            normalized_name: f
                .opt_string("normalized_name")
                .unwrap_or_else(|| normalize_relation_type_name(&name)),
            name,
            description: super::linked_text::read(&map, "description").unwrap_or_default(),
            direction,
            created_at: f.ts("created_at"),
        })
    }

    pub fn relation_type(&self, id: &RelationTypeId) -> Option<RelationTypeV3> {
        let mut relation = self.relation_type_raw(id)?;
        relation.description = self.resolve_linked_text(&relation.description);
        Some(relation)
    }

    /// What a live link to `entry` reads as, saved over `words`
    /// ([`Entry::link_words`]).
    pub fn link_words(&self, entry: &Entry, words: &str) -> String {
        if words == entry.title {
            return entry.title.clone();
        }
        let template = entry.template.as_ref().and_then(|id| self.template(id));
        entry.link_words(
            words,
            &template.map(|t| (t.id.clone(), t)).into_iter().collect(),
        )
    }

    /// Linked text as readers show it: a link to a live entry as
    /// [`Self::link_words`]; a link to an entry in Recently Deleted or gone, and an
    /// automatic link to an entry whose own 「自动链接」 is off, as the text
    /// it was saved with (`kernel-v5.md` §16, §19). Whether the author's
    /// setting shows automatic links at all is the surface's
    /// ([`LinkedText`]'s `manual`).
    pub fn resolve_linked_text(&self, text: &LinkedText) -> LinkedText {
        if text.links.is_empty() {
            return text.clone();
        }
        let tree = self.tree(book_v3::ENTRIES);
        let state = |id: &EntryId| {
            let node = forest_node(&tree, id.as_str())?;
            let f = F(&node.meta);
            Some((
                f.ts("deleted_at").is_none(),
                f.bool("auto_link").unwrap_or(false),
                f.string("title"),
            ))
        };
        // Hide the automatic links whose entry's switch is off first, then
        // project the rest under what they read as.
        let mut shown = text.clone();
        shown.links.retain(|link| {
            link.manual || state(&link.entry).is_none_or(|(_, auto_link, _)| auto_link)
        });
        shown.with_titles(|id, words| {
            let (live, _, title) = state(id)?;
            if !live || words == title {
                return live.then_some(title);
            }
            self.entry_raw(id).map(|e| self.link_words(&e, words))
        })
    }

    /// All stored rows, in creation order. Includes memberships of trashed
    /// entries so edits don't accidentally reuse pairs hidden by the trash.
    pub fn relations_raw(&self) -> Vec<RelationRow> {
        let mut rows = Vec::new();
        for (id, value) in entities(self.doc, book_v3::RELATIONS) {
            let f = F(&value);
            let (Ok(id), Some(relation_type), Some(LoroValue::Map(members))) =
                (RelationId::parse(&id), f.id("type"), f.get("members"))
            else {
                continue;
            };
            let mut row = RelationRow {
                id,
                relation_type,
                left: BTreeSet::new(),
                right: BTreeSet::new(),
                created_at: f.ts("created_at"),
            };
            for (key, value) in members.iter() {
                let (Ok(entry), LoroValue::String(side)) = (EntryId::parse(key), value) else {
                    continue;
                };
                match side.as_str() {
                    "left" => row.left.insert(entry),
                    "right" => row.right.insert(entry),
                    _ => continue,
                };
            }
            rows.push(row);
        }
        rows.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        rows
    }

    fn entity_map(&self, root: &str, id: &str) -> Option<LoroMap> {
        match self.doc.get_map(root).get(id)? {
            loro::ValueOrContainer::Container(loro::Container::Map(m)) => Some(m),
            _ => None,
        }
    }

    fn entry_existence_sets(&self) -> (HashSet<String>, HashSet<String>) {
        forest_entry_status(&self.tree(book_v3::ENTRIES))
    }

    fn entity_exists_with(
        &self,
        r: &EntityRef,
        entries: Option<&(HashSet<String>, HashSet<String>)>,
    ) -> bool {
        match r.kind {
            EntityKind::Entry => match entries {
                Some((live, _)) => live.contains(&r.id),
                None => forest_node(&self.tree(book_v3::ENTRIES), &r.id)
                    .is_some_and(|n| F(&n.meta).ts("deleted_at").is_none()),
            },
            EntityKind::Patch => self.entity_map(book_v3::PATCHES, &r.id).is_some_and(|m| {
                matches!(
                    m.get("entry"),
                    Some(loro::ValueOrContainer::Value(LoroValue::String(e)))
                        if match entries {
                            Some((_, all)) => all.contains(e.as_str()),
                            None => forest_node(&self.tree(book_v3::ENTRIES), e.as_str())
                                .is_some(),
                        }
                )
            }),
            EntityKind::Comment => self.entity_map(book_v3::COMMENTS, &r.id).is_some(),
            // In Recently Deleted itself or with its folder: not there.
            EntityKind::Asset => AssetId::parse(&r.id).is_ok_and(|id| self.asset(&id).is_some()),
            _ => false,
        }
    }

    /// Whether `r` names an entity that exists and is not in the trash in v3.
    pub fn entity_exists(&self, r: &EntityRef) -> bool {
        self.entity_exists_with(r, None)
    }

    /// The rows that count, in creation order, for writes to plan against
    /// ([`dr_model::v3::kept_relation_rows`]): each under the relation it
    /// reads as, without members purged elsewhere, both sides nonempty.
    /// Members in Recently Deleted are kept.
    pub fn relations_kept(&self) -> Vec<RelationRow> {
        let rows = self.relations_raw();
        if rows.is_empty() {
            return rows;
        }
        let (_, stored) = self.entry_existence_sets();
        dr_model::v3::kept_relation_rows(rows, &self.relation_type_winners(), |entry| {
            stored.contains(entry.as_str())
        })
    }

    /// Rows a reader shows ([`dr_model::v3::visible_relation_rows`]): of a
    /// relation that exists (read as the relation it merges into), with at
    /// least one live entry on each side. Stored membership of a trashed
    /// entry is left intact.
    pub fn relations(&self) -> Vec<RelationRow> {
        let rows = self.relations_raw();
        if rows.is_empty() {
            return rows;
        }
        let (live, stored) = self.entry_existence_sets();
        let winners = self.relation_type_winners();
        let kept = dr_model::v3::kept_relation_rows(rows, &winners, |entry| {
            stored.contains(entry.as_str())
        });
        dr_model::v3::visible_relation_rows(kept, |entry| live.contains(entry.as_str()))
    }

    fn comment_part_missing(
        &self,
        target: Option<&EntityRef>,
        target_module: Option<&ModuleId>,
        part: &CommentPart,
        lookup: Option<&CommentPartLookup>,
    ) -> bool {
        if target.is_some_and(|t| t.kind == EntityKind::Asset) {
            return target_module.is_some() || !matches!(part, CommentPart::Region { .. });
        }
        let (Some(t), Some(mod_id)) = (
            target.filter(|t| t.kind == EntityKind::Entry),
            target_module,
        ) else {
            return true;
        };
        let owned_entry;
        let owned_templates;
        let (templates, entry) = match lookup {
            Some((tpls, entries)) => {
                let Some(e) = entries.get(&t.id) else {
                    return true;
                };
                (tpls, e)
            }
            None => {
                let Ok(eid) = EntryId::parse(&t.id) else {
                    return true;
                };
                let Some(e) = self.entry(&eid) else {
                    return true;
                };
                owned_entry = e;
                owned_templates = self.templates_map();
                (&owned_templates, &owned_entry)
            }
        };
        if entry.is_trashed() {
            return true;
        }
        let Some(mod_def) = entry
            .effective_template(templates)
            .and_then(|et| et.modules.iter().find(|m| &m.id == mod_id))
        else {
            return true;
        };
        if check_comment_part_kind(part, &mod_def.kind).is_err() {
            return true;
        }
        match part {
            CommentPart::Embed { .. } => false,
            CommentPart::Field { field } => {
                !mod_def.config.defs.iter().any(|d| d.id == field.as_str())
            }
            CommentPart::KvRow { row } => !entry
                .kv
                .get(mod_id)
                .is_some_and(|rows| rows.iter().any(|r| &r.id == row)),
            CommentPart::PlotCell { row, col } => {
                if let Some(g) = self.plot_grid(&entry.id, mod_id) {
                    !g.rows.iter().any(|r| &r.id == row) || !g.cols.iter().any(|c| &c.id == col)
                } else {
                    !(1..=mod_def.config.default_rows)
                        .any(|n| &PlotGridV3::default_row_id(&entry.id, mod_id, n as usize) == row)
                        || !(1..=mod_def.config.default_cols).any(|n| {
                            &PlotGridV3::default_col_id(&entry.id, mod_id, n as usize) == col
                        })
                }
            }
            CommentPart::Patch { patch } => !self
                .entity_map(book_v3::PATCHES, patch.as_str())
                .is_some_and(|m| {
                    matches!(
                        (m.get("entry"), m.get("module")),
                        (
                            Some(loro::ValueOrContainer::Value(LoroValue::String(e))),
                            Some(loro::ValueOrContainer::Value(LoroValue::String(mo))),
                        ) if e.as_str() == entry.id.as_str() && mo.as_str() == mod_id.as_str()
                    )
                }),
            CommentPart::Media { asset, .. } => !entry
                .media
                .get(mod_id)
                .is_some_and(|items| items.iter().any(|i| &i.asset == asset)),
            CommentPart::Region { .. } => true,
        }
    }

    /// Whether `module` is gone from the live entry `target`'s active
    /// template (a comment on the whole module then has no place).
    fn comment_module_missing(
        &self,
        target: &EntityRef,
        module: &ModuleId,
        lookup: Option<&CommentPartLookup>,
    ) -> bool {
        if target.kind != EntityKind::Entry {
            return true;
        }
        let has = |e: &Entry, templates: &BTreeMap<EntryTemplateId, EntryTemplate>| {
            !e.is_trashed()
                && e.effective_template(templates)
                    .is_some_and(|t| t.modules.iter().any(|m| &m.id == module))
        };
        match lookup {
            Some((templates, entries)) => {
                entries.get(&target.id).is_none_or(|e| !has(e, templates))
            }
            None => {
                let Ok(eid) = EntryId::parse(&target.id) else {
                    return true;
                };
                self.entry(&eid)
                    .is_none_or(|e| !has(&e, &self.templates_map()))
            }
        }
    }

    fn comment_part_lookup(&self) -> CommentPartLookup {
        let templates = self.templates_map();
        let entries = self
            .entries()
            .into_iter()
            .map(|e| (e.id.to_string(), e))
            .collect();
        (templates, entries)
    }

    fn read_comment_with(
        &self,
        id: &str,
        v: &LoroValue,
        entries: Option<&(HashSet<String>, HashSet<String>)>,
        lookup: Option<&CommentPartLookup>,
    ) -> Option<CommentV3> {
        let f = F(v);
        let target = f.entity_ref("target_kind", "target");
        let target_module: Option<ModuleId> = f.id("module");
        let raw_has_part = f.get("part").is_some();
        let part = f.comment_part("part");
        let mut target_missing = target
            .as_ref()
            .is_some_and(|t| !self.entity_exists_with(t, entries));
        if !target_missing {
            if (target.as_ref().is_some_and(|t| t.kind == EntityKind::Asset)
                && target_module.is_some())
                || (raw_has_part && part.is_none())
            {
                target_missing = true;
            } else if let Some(ref p) = part {
                target_missing =
                    self.comment_part_missing(target.as_ref(), target_module.as_ref(), p, lookup);
            } else if let (Some(t), Some(mod_id)) = (target.as_ref(), target_module.as_ref())
                && whole_module(&f)
            {
                // A comment on the whole module: gone with the module
                // (the template switched, the module was removed).
                target_missing = self.comment_module_missing(t, mod_id, lookup);
            }
        }
        let author_kind = f.kind("author_kind").unwrap_or(CommentAuthorKind::User);
        let projection = match (
            f.kind::<ProjectionKind>("projection"),
            f.id::<BlockId>("projection_block"),
        ) {
            (Some(kind), Some(block)) => Some(TodoProjection { kind, block }),
            _ => None,
        };
        let origin = f.kind("origin").unwrap_or(match &projection {
            Some(TodoProjection {
                kind: ProjectionKind::Marker,
                ..
            }) => CommentOrigin::Marker,
            Some(TodoProjection {
                kind: ProjectionKind::NoteTask,
                ..
            }) => CommentOrigin::Task,
            _ => match author_kind {
                CommentAuthorKind::Ai => CommentOrigin::Agent,
                CommentAuthorKind::External => CommentOrigin::Reader,
                _ => CommentOrigin::Manual,
            },
        });
        Some(CommentV3 {
            id: CommentId::parse(id).ok()?,
            target,
            target_module,
            part,
            target_missing,
            target_block: f.id("target_block"),
            anchor: f.anchor("anchor"),
            quote: f.opt_string("quote"),
            snapshots: f.snapshots("snapshots"),
            origin,
            author_kind,
            author: f.opt_string("author"),
            author_name: f.opt_string("author_name"),
            body: self.resolve_linked_text(
                &self
                    .comment_body_raw(&CommentId::parse(id).ok()?)
                    .unwrap_or_default(),
            ),
            status: f.kind("status").unwrap_or(CommentStatus::Open),
            source: f.kind("source").unwrap_or(CommentSource::Manual),
            metadata: f.opt_string("metadata"),
            agent_conversation: f.opt_string("agent_conversation"),
            projection,
            resolved_at: f.ts("resolved_at"),
            created_at: f.ts("created_at"),
            updated_at: f.ts("updated_at"),
        })
    }

    /// As written, including links whose targets are in Recently Deleted.
    pub fn comment_body_raw(&self, id: &CommentId) -> Option<LinkedText> {
        let map = self.entity_map(book_v3::COMMENTS, id.as_str())?;
        super::linked_text::read(&map, "body")
    }

    /// As written, including inline formatting marks, block styles, and links
    /// whose targets are in Recently Deleted.
    pub fn comment_body_rich_raw(&self, id: &CommentId) -> Option<RichText> {
        let map = self.entity_map(book_v3::COMMENTS, id.as_str())?;
        super::linked_text::read_rich(&map, "body")
    }

    /// Whether a TODO marker's comment still takes the words of its line: not
    /// once somebody wrote other words in it, nor one from before this was
    /// kept.
    pub fn comment_follows_line(&self, id: &CommentId) -> bool {
        entity(self.doc, book_v3::COMMENTS, id.as_str())
            .is_some_and(|v| F(&v).get("follows_line") == Some(&LoroValue::Bool(true)))
    }

    /// A comment's rich body resolved against `entries` and the workspace's
    /// `allow_auto_links` switch (`kernel-v5.md` §16, §19), matching
    /// [`Self::resolve_linked_text`].
    pub fn read_comment_rich_body(
        &self,
        id: &CommentId,
        entries: &BTreeMap<EntryId, Entry>,
        allow_auto_links: bool,
    ) -> Option<RichText> {
        let raw = self.comment_body_rich_raw(id)?;
        Some(raw.resolve_links(|id, manual, words| {
            let entry = EntryId::parse(id).ok().and_then(|eid| entries.get(&eid))?;
            let show = link_show(manual, Some(LinkEntry::from(entry)), allow_auto_links);
            (show == LinkShow::Live).then(|| self.link_words(entry, words))
        }))
    }

    pub fn comment(&self, id: &CommentId) -> Option<CommentV3> {
        let v = entity(self.doc, book_v3::COMMENTS, id.as_str())?;
        self.read_comment_with(id.as_str(), &v, None, None)
    }

    pub fn comments(&self) -> Vec<CommentV3> {
        let raw = entities(self.doc, book_v3::COMMENTS);
        if raw.is_empty() {
            return Vec::new();
        }
        let needs_entries = raw.iter().any(|(_, v)| {
            F(v).entity_ref("target_kind", "target")
                .is_some_and(|t| matches!(t.kind, EntityKind::Entry | EntityKind::Patch))
        });
        let needs_parts = raw.iter().any(|(_, v)| needs_place_lookup(v));
        let entries = needs_entries.then(|| self.entry_existence_sets());
        let lookup = needs_parts.then(|| self.comment_part_lookup());
        raw.iter()
            .filter_map(|(id, v)| self.read_comment_with(id, v, entries.as_ref(), lookup.as_ref()))
            .collect()
    }

    pub fn comments_with_entries(
        &self,
        entries: &(HashSet<String>, HashSet<String>),
    ) -> Vec<CommentV3> {
        let raw = entities(self.doc, book_v3::COMMENTS);
        if raw.is_empty() {
            return Vec::new();
        }
        let needs_parts = raw.iter().any(|(_, v)| needs_place_lookup(v));
        let lookup = needs_parts.then(|| self.comment_part_lookup());
        raw.iter()
            .filter_map(|(id, v)| self.read_comment_with(id, v, Some(entries), lookup.as_ref()))
            .collect()
    }

    /// The book's comments (with `entries`, [`Self::comments_with_entries`]),
    /// also marking a comment on a prose embed `target_missing` when that
    /// prose no longer holds the embed (`kernel-v5.md` §7: the place is gone).
    /// The book does not see inside prose: `embeds` gives the file embeds of
    /// `body:<entry>/<module>`, or `None` when that prose is not known here,
    /// and the comment then reads as the book alone says. Asked once per
    /// prose that a comment on an embed points into.
    pub fn comments_with_embeds(
        &self,
        entries: Option<&(HashSet<String>, HashSet<String>)>,
        embeds: &mut dyn FnMut(&EntryId, &ModuleId) -> Option<HashSet<EmbedId>>,
    ) -> Vec<CommentV3> {
        let mut out = match entries {
            Some(e) => self.comments_with_entries(e),
            None => self.comments(),
        };
        mark_missing_embeds(&mut out, embeds);
        out
    }

    /// `(id, target, target_module, anchor)` for every anchored comment without
    /// scanning the entry tree (`target_missing` is not needed to carry anchors).
    pub fn anchored_comments(
        &self,
    ) -> Vec<(CommentId, EntityRef, Option<ModuleId>, EncodedAnchor)> {
        entities(self.doc, book_v3::COMMENTS)
            .into_iter()
            .filter_map(|(id, v)| {
                let f = F(&v);
                let anchor = f.anchor("anchor")?;
                let target = f.entity_ref("target_kind", "target")?;
                Some((CommentId::parse(&id).ok()?, target, f.id("module"), anchor))
            })
            .collect()
    }

    pub fn todo_done(&self, id: &CommentId) -> Option<bool> {
        self.comment(id).map(|c| c.is_done())
    }

    // ---- assets, facts, memory, writing days ----------------------------

    /// Every file of the asset library, Recently Deleted included. A folder
    /// id that names no folder (the folder was purged on one device while
    /// another moved the file into it) reads as the top of the library, so
    /// the file is never out of sight.
    pub fn assets_raw(&self) -> Vec<Asset> {
        let folders = self.asset_folder_ids();
        crate::catalog::read::CatalogView { doc: self.doc }
            .assets_raw()
            .into_iter()
            .map(|mut a| {
                if a.folder.as_ref().is_some_and(|f| !folders.contains(f)) {
                    a.folder = None;
                }
                a
            })
            .collect()
    }

    /// The live files of the asset library: not in Recently Deleted
    /// themselves, nor in a folder that is (a file a merge put into a
    /// trashed folder reads as trashed with it).
    pub fn assets(&self) -> Vec<Asset> {
        let folders = self.asset_folder_map();
        self.assets_raw()
            .into_iter()
            .filter(|a| !a.is_trashed() && !folder_chain_trashed(&folders, a.folder.as_ref()))
            .collect()
    }

    /// One file as recorded (Recently Deleted included); a folder id that
    /// names no folder reads as the top, as in [`Self::assets_raw`].
    pub fn asset_raw(&self, id: &AssetId) -> Option<Asset> {
        let v = entity(self.doc, book_v3::ASSETS, id.as_str())?;
        let mut a = crate::catalog::read::decode_asset(id.as_str(), &v)?;
        if a.folder
            .as_ref()
            .is_some_and(|f| entity(self.doc, book_v3::ASSET_FOLDERS, f.as_str()).is_none())
        {
            a.folder = None;
        }
        Some(a)
    }

    pub fn asset(&self, id: &AssetId) -> Option<Asset> {
        let a = self.asset_raw(id).filter(|a| !a.is_trashed())?;
        if a.folder.is_some() && folder_chain_trashed(&self.asset_folder_map(), a.folder.as_ref()) {
            return None;
        }
        Some(a)
    }

    /// Every folder of the asset library, Recently Deleted included, in
    /// manual order within each parent. A parent id that names no folder
    /// (purged on one device while another moved this folder into it) reads
    /// as the top of the library.
    pub fn asset_folders_raw(&self) -> Vec<AssetFolder> {
        let mut out: Vec<AssetFolder> = self.asset_folder_map().into_values().collect();
        sort_asset_folders(&mut out);
        out
    }

    /// The live folders: neither trashed nor under a trashed one.
    pub fn asset_folders(&self) -> Vec<AssetFolder> {
        let map = self.asset_folder_map();
        let mut out: Vec<AssetFolder> = map
            .values()
            .filter(|f| !folder_chain_trashed(&map, Some(&f.id)))
            .cloned()
            .collect();
        sort_asset_folders(&mut out);
        out
    }

    pub fn asset_folder_raw(&self, id: &AssetFolderId) -> Option<AssetFolder> {
        let v = entity(self.doc, book_v3::ASSET_FOLDERS, id.as_str())?;
        let mut f = decode_asset_folder(id.as_str(), &v)?;
        if f.parent
            .as_ref()
            .is_some_and(|p| entity(self.doc, book_v3::ASSET_FOLDERS, p.as_str()).is_none())
        {
            f.parent = None;
        }
        Some(f)
    }

    fn asset_folder_ids(&self) -> BTreeSet<AssetFolderId> {
        entities(self.doc, book_v3::ASSET_FOLDERS)
            .iter()
            .filter_map(|(id, v)| decode_asset_folder(id, v))
            .map(|f| f.id)
            .collect()
    }

    fn asset_folder_map(&self) -> BTreeMap<AssetFolderId, AssetFolder> {
        let mut map: BTreeMap<AssetFolderId, AssetFolder> =
            entities(self.doc, book_v3::ASSET_FOLDERS)
                .iter()
                .filter_map(|(id, v)| decode_asset_folder(id, v))
                .map(|f| (f.id.clone(), f))
                .collect();
        let ids: BTreeSet<AssetFolderId> = map.keys().cloned().collect();
        for f in map.values_mut() {
            if f.parent.as_ref().is_some_and(|p| !ids.contains(p)) {
                f.parent = None;
            }
        }
        map
    }

    pub fn facts(&self) -> Vec<KvEntry> {
        kv_entries(&self.doc.get_map(book_v3::FACTS).get_deep_value())
    }

    pub fn memory(&self) -> Vec<Memory> {
        entities(self.doc, book_v3::MEMORY)
            .iter()
            .filter_map(|(id, v)| {
                let f = F(v);
                Some(Memory {
                    id: MemoryId::parse(id).ok()?,
                    kind: f.kind("kind").unwrap_or(MemoryKind::Directive),
                    body: f.string("body"),
                    target: f.entity_ref("target_kind", "target"),
                    target_block: f.id("target_block"),
                    source: f.kind("source").unwrap_or(MemorySource::Author),
                    origin_ref: f.opt_string("origin_ref"),
                    status: f.kind("status").unwrap_or(MemoryStatus::Active),
                    supersedes: f.id("supersedes"),
                    deleted_at: f.ts("deleted_at"),
                })
            })
            .collect()
    }

    // ---- prose ownership, snapshots and repairs --------------------------

    /// Whether the prose document `doc` belongs to a live or trashed owner in
    /// this book (`body:<entry>/<module>`, `template:<book>/<template>/<module>`,
    /// `conversation:<id>`, and the documents beside the book).
    ///
    /// Note that per `V3-TEMPLATE-SWITCH-KEEPS-DATA` and `V3-ENTRY-TEMPLATE-EXISTS`,
    /// any `body:<entry>/<module>` document remains owned as long as `<entry>`
    /// still exists in the `entries` tree (even if the entry switched templates
    /// or its template was deleted).
    pub fn owns_prose(&self, doc: &DocId) -> bool {
        match doc {
            DocId::Book(b) | DocId::Stats(b) | DocId::Checkpoints(b) | DocId::Layout(b) => {
                b == self.book
            }
            DocId::Conversation(_) => true,
            DocId::Body(b) => {
                forest_node(&self.tree(book_v3::ENTRIES), b.entry().as_str()).is_some()
            }
            DocId::Template(t) => match t.entry_module() {
                Some((book_id, tpl_id, _)) => {
                    &book_id == self.book
                        && self
                            .doc
                            .get_map(book_v3::TEMPLATES)
                            .get(tpl_id.as_str())
                            .is_some()
                }
                None => false,
            },
            DocId::Material(_)
            | DocId::Node(_)
            | DocId::Element(_)
            | DocId::Storyline(_)
            | DocId::Category(_)
            | DocId::ProjectTemplate(_)
            | DocId::Module(_)
            | DocId::Skill(_) => false,
        }
    }

    /// The entry a snapshot of its metadata describes, living in `parent` at
    /// `pos`.
    pub fn entry_of(
        id: &EntryId,
        parent: Option<&EntryId>,
        pos: &str,
        snapshot: &EntrySnapshotV3,
    ) -> Option<Entry> {
        Self::read_entry_node(&ForestNode {
            id: id.to_string(),
            parent: parent.map(ToString::to_string),
            meta: snapshot.value.clone(),
            tree_ids: Vec::new(),
            pos: pos.to_owned(),
        })
    }

    /// The template a snapshot of its record describes.
    pub fn template_of(id: &EntryTemplateId, snapshot: &EntrySnapshotV3) -> Option<EntryTemplate> {
        Self::read_template(id.as_str(), &snapshot.value)
    }

    /// Every entry in the book's order, with the snapshot its metadata makes
    /// ([`Self::entry_snapshot`]).
    pub fn entry_records(&self) -> Vec<(Entry, EntrySnapshotV3)> {
        forest(&self.tree(book_v3::ENTRIES))
            .into_iter()
            .filter_map(|n| {
                let entry = Self::read_entry_node(&n)?;
                Some((entry, EntrySnapshotV3 { value: n.meta }))
            })
            .collect()
    }

    /// Snapshot of an entry's metadata in `entries` at this view's frontiers,
    /// for `BookTxnV3::restore_entry`.
    pub fn entry_snapshot(&self, id: &EntryId) -> Option<EntrySnapshotV3> {
        let tree = self.tree(book_v3::ENTRIES);
        let node = forest(&tree).into_iter().find(|n| n.id == id.as_str())?;
        Some(EntrySnapshotV3 { value: node.meta })
    }

    /// Complete raw records owned by an entry, including hidden/retained data.
    /// Templates, child entries and timeline views belong to the book, not this entry.
    pub fn entry_owned_records(
        &self,
        id: &EntryId,
    ) -> BTreeMap<CollectionV3, BTreeMap<String, EntrySnapshotV3>> {
        let patches = entities(self.doc, book_v3::PATCHES)
            .into_iter()
            .filter(|(_, v)| F(v).str("entry") == Some(id.as_str()))
            .collect::<BTreeMap<_, _>>();
        let mut result = BTreeMap::new();
        for collection in [
            CollectionV3::Patches,
            CollectionV3::PlotGrids,
            CollectionV3::Memberships,
        ] {
            let rows = entities(self.doc, collection.root())
                .into_iter()
                .filter(|(key, value)| {
                    let f = F(value);
                    match collection {
                        CollectionV3::Patches => patches.contains_key(key),
                        CollectionV3::PlotGrids => key.starts_with(&format!("{id}/")),
                        CollectionV3::Memberships => {
                            f.str("member") == Some(id.as_str())
                                || f.str("host") == Some(id.as_str())
                                || key
                                    .split_once('|')
                                    .is_some_and(|(h, m)| h == id.as_str() || m == id.as_str())
                        }
                        _ => false,
                    }
                })
                .map(|(id, value)| (id, EntrySnapshotV3 { value }))
                .collect();
            result.insert(collection, rows);
        }
        result
    }

    /// Raw owned content with explicit container kinds and rich-text deltas.
    /// Unlike deep JSON, this also distinguishes a text/list/map container
    /// from a plain value and retains future nested text attributes.
    ///
    /// For previews and for checking a restoration. Its `siblings` list every
    /// entry beside this one, so it is not what decides whether the entry
    /// changed ([`Self::entry_change_state`] is), and it reads the whole
    /// book: ask for one entry, never for each in turn.
    pub fn entry_owned_raw_state(&self, id: &EntryId) -> Option<serde_json::Value> {
        use super::raw::raw_value as raw;
        use loro::{Container, ValueOrContainer};
        let e = self.entry(id)?;
        let node = *self
            .tree_index(book_v3::ENTRIES)
            .get(id.as_str())?
            .first()?;
        let metadata = raw(ValueOrContainer::Container(Container::Map(
            self.doc.get_tree(book_v3::ENTRIES).get_meta(node).ok()?,
        )));
        let records: BTreeMap<_, _> = self
            .entry_owned_records(id)
            .into_iter()
            .map(|(c, rows)| {
                let map = self.doc.get_map(c.root());
                let rows: BTreeMap<_, _> = rows
                    .into_keys()
                    .filter_map(|key| map.get(&key).map(|v| (key, raw(v))))
                    .collect();
                (c.root().to_owned(), rows)
            })
            .collect();
        let siblings: Vec<_> = self
            .entries_raw()
            .into_iter()
            .filter(|s| s.parent == e.parent)
            .map(|s| s.id)
            .collect();
        let mut value = serde_json::json!({"metadata":metadata,"records":records,"parent":e.parent,"siblings":siblings});
        value.sort_all_objects();
        Some(value)
    }

    /// What decides whether an entry changed (the automatic checkpoints'
    /// fingerprint): its raw metadata and the raw records it owns, exactly as
    /// in [`Self::entry_owned_raw_state`], where it lives (`parent`) and its
    /// own place among its siblings (`position`).
    ///
    /// It names no entry but this one and its parent. The place is the
    /// entry's own position key (the fractional index of its tree node), not
    /// the list of its siblings: moving the entry among its siblings or to
    /// another parent changes the state, and another entry created, deleted
    /// or moved beside it does not. Loro gives a neighbour a new key only
    /// when two siblings hold the same key and a third goes between them;
    /// those neighbours' own keys then did change.
    ///
    /// When two devices each made a tree node for one entry id, metadata,
    /// parent and position are those of the node every reader keeps (the
    /// first by tree id), whose key is also the one that orders the entry.
    /// Tree ids themselves are left out, so a second node arriving with the
    /// same content is no change.
    pub fn entry_change_state(&self, id: &EntryId) -> Option<serde_json::Value> {
        self.change_states(Some(id)).pop().map(|(_, state)| state)
    }

    /// [`Self::entry_change_state`] of every entry, in tree order, from one
    /// pass over the tree and the three record collections: linear in the
    /// book, where asking entry by entry reads the whole book for each.
    pub fn entry_change_states(&self) -> Vec<(EntryId, serde_json::Value)> {
        self.change_states(None)
    }

    fn change_states(&self, only: Option<&EntryId>) -> Vec<(EntryId, serde_json::Value)> {
        use super::raw::raw_value as raw;
        use loro::{Container, ValueOrContainer};
        // The collections of `entry_owned_records`, in its order.
        const OWNED: [CollectionV3; 3] = [
            CollectionV3::Patches,
            CollectionV3::PlotGrids,
            CollectionV3::Memberships,
        ];
        let tree = self.tree(book_v3::ENTRIES);
        let nodes = match only {
            Some(id) => forest_node(&tree, id.as_str()).into_iter().collect(),
            None => forest(&tree),
        };
        let entries: Vec<(EntryId, &ForestNode, TreeID)> = nodes
            .iter()
            .filter_map(|n| Some((EntryId::parse(&n.id).ok()?, n, *n.tree_ids.first()?)))
            .collect();
        let slot: HashMap<&str, usize> = entries
            .iter()
            .enumerate()
            .map(|(i, (_, n, _))| (n.id.as_str(), i))
            .collect();
        // Every record's owners, by the rules of `entry_owned_records` read
        // from the record's side.
        let mut owned: Vec<[BTreeSet<String>; 3]> = vec![Default::default(); entries.len()];
        let mut own = |collection: usize, owner: &str, key: &str| {
            if let Some(&i) = slot.get(owner) {
                owned[i][collection].insert(key.to_owned());
            }
        };
        let patches = entities(self.doc, book_v3::PATCHES);
        for (key, value) in &patches {
            if let Some(owner) = F(value).str("entry") {
                own(0, owner, key);
            }
        }
        for (key, _) in entities(self.doc, OWNED[1].root()) {
            // `<entry>/<module>`: every prefix that ends before a slash.
            for (at, _) in key.match_indices('/') {
                own(1, &key[..at], &key);
            }
        }
        for (key, value) in entities(self.doc, OWNED[2].root()) {
            let f = F(&value);
            let (host, member) = key.split_once('|').unzip();
            for owner in [f.str("member"), f.str("host"), host, member]
                .into_iter()
                .flatten()
            {
                own(2, owner, &key);
            }
        }
        let roots = OWNED.map(|c| self.doc.get_map(c.root()));
        entries
            .iter()
            .zip(owned)
            .filter_map(|((id, n, node), owned)| {
                let metadata = raw(ValueOrContainer::Container(Container::Map(
                    tree.get_meta(*node).ok()?,
                )));
                let records: BTreeMap<_, _> = OWNED
                    .iter()
                    .zip(&roots)
                    .zip(owned)
                    .map(|((c, map), keys)| {
                        let rows: BTreeMap<_, _> = keys
                            .into_iter()
                            .filter_map(|key| map.get(&key).map(|v| (key, raw(v))))
                            .collect();
                        (c.root().to_owned(), rows)
                    })
                    .collect();
                let parent = n.parent.as_deref().and_then(|p| EntryId::parse(p).ok());
                let mut value = serde_json::json!({"metadata":metadata,"records":records,"parent":parent,"position":n.pos});
                value.sort_all_objects();
                Some((id.clone(), value))
            })
            .collect()
    }

    /// Snapshot of a v3 structural map record, including nested maps.
    /// Patch text is restored through its mergeable text container by the writer.
    pub fn map_snapshot(&self, collection: CollectionV3, id: &str) -> Option<EntrySnapshotV3> {
        if collection == CollectionV3::Project
            && let Some(sub_key) = id.strip_prefix("book/")
        {
            let root = self.doc.get_map(book_v3::PROJECT);
            let Some(loro::ValueOrContainer::Container(loro::Container::Map(book_map))) =
                root.get("book")
            else {
                return None;
            };
            return book_map.get(sub_key).map(|voc| EntrySnapshotV3 {
                value: voc.get_deep_value(),
            });
        }
        if collection == CollectionV3::Project
            && let Some(tab_id) = id.strip_prefix("tabs/")
        {
            let root = self.doc.get_map(book_v3::PROJECT);
            let Some(loro::ValueOrContainer::Container(loro::Container::Map(tabs))) =
                root.get("tabs")
            else {
                return None;
            };
            return match tabs.get(tab_id)? {
                loro::ValueOrContainer::Container(loro::Container::Map(m)) => {
                    Some(EntrySnapshotV3 {
                        value: m.get_deep_value(),
                    })
                }
                _ => None,
            };
        }
        if !matches!(
            collection,
            CollectionV3::Project
                | CollectionV3::Templates
                | CollectionV3::Memberships
                | CollectionV3::TimelineViews
                | CollectionV3::Patches
                | CollectionV3::PlotGrids
                | CollectionV3::Relations
                | CollectionV3::RelationTypes
                | CollectionV3::Comments
                | CollectionV3::Assets
                | CollectionV3::AssetFolders
                | CollectionV3::Facts
                | CollectionV3::Memory
        ) {
            return None;
        }
        entity(self.doc, collection.root(), id).map(|value| EntrySnapshotV3 { value })
    }

    /// Snapshot of a map-backed entity at this view's frontiers.
    pub fn entity_snapshot(&self, collection: CollectionV3, id: &str) -> Option<EntitySnapshot> {
        if !matches!(
            collection,
            CollectionV3::RelationTypes
                | CollectionV3::Relations
                | CollectionV3::Comments
                | CollectionV3::Assets
                | CollectionV3::Memory
        ) {
            return None;
        }
        crate::catalog::read::CatalogView { doc: self.doc }.entity_snapshot(collection.root(), id)
    }

    /// The title of an entry, one deleted for good too.
    pub fn title_even_gone(&self, id: &EntryId) -> Option<String> {
        let tree = self.tree(book_v3::ENTRIES);
        let node = tree
            .nodes()
            .into_iter()
            .find(|node| node_text(&tree, *node, "id").as_deref() == Some(id.as_str()))?;
        node_text(&tree, node, "title")
    }

    /// Which of `ids` are entries of the book, in Recently Deleted or not.
    pub fn stored_among(&self, ids: BTreeSet<EntryId>) -> BTreeSet<EntryId> {
        if ids.is_empty() {
            return ids;
        }
        let (_, stored) = self.entry_existence_sets();
        ids.into_iter()
            .filter(|id| stored.contains(id.as_str()))
            .collect()
    }

    /// Whether the book needs a repair after a merge ([`Self::repair_plan`]).
    pub fn needs_repair(&self) -> bool {
        !self.stranded().is_empty()
    }

    /// The entries of [`RescuedEntry`] and [`GoneEntry`]: the same on every
    /// device that has the same history.
    pub fn repair_plan(&self) -> RepairPlanV3 {
        let mut plan = RepairPlanV3::default();
        let stranded = self.stranded();
        if stranded.is_empty() {
            return plan;
        }
        let tree = self.tree(book_v3::ENTRIES);
        let entries: BTreeMap<EntryId, Entry> = self
            .entries_raw()
            .into_iter()
            .map(|e| (e.id.clone(), e))
            .collect();
        let mut purges: HashMap<TreeID, (VersionVector, Option<LoroDoc>, Option<EntryId>)> =
            HashMap::new();
        for (top, purged) in stranded {
            let (seen, then, home) = purges.entry(purged).or_insert_with(|| {
                let deleted = tree.get_last_move_id(&purged);
                (
                    deleted
                        .and_then(|id| self.doc.frontiers_to_vv(&id.into()))
                        .unwrap_or_default(),
                    deleted.and_then(|id| self.doc.fork_at(&id.into()).ok()),
                    home_before(self.doc, purged, &entries),
                )
            });
            // Whoever deleted `purged` deleted this one for good as well.
            let deleted_too = |node: TreeID| {
                then.as_ref().is_some_and(|then| {
                    then.get_tree(book_v3::ENTRIES)
                        .is_node_deleted(&node)
                        .unwrap_or(false)
                })
            };
            // With each, whether one above it lives on and takes it along.
            let mut below = vec![(top, false)];
            while let Some((node, mut kept)) = below.pop() {
                let unseen = tree
                    .get_last_move_id(&node)
                    .is_some_and(|put| !seen.includes_id(put));
                let id = node_text(&tree, node, "id").and_then(|id| EntryId::parse(&id).ok());
                if let Some(id) = id.filter(|_| unseen) {
                    let title = node_text(&tree, node, "title").unwrap_or_default();
                    if deleted_too(node) {
                        plan.gone.push(GoneEntry { node, id, title });
                        kept = false;
                    } else if !kept {
                        plan.rescued.push(RescuedEntry {
                            node,
                            id,
                            title,
                            from: node_text(&tree, purged, "title").unwrap_or_default(),
                            home: home.clone(),
                        });
                        kept = true;
                    }
                }
                let inner = tree.children(node).unwrap_or_default();
                below.extend(inner.into_iter().rev().map(|child| (child, kept)));
            }
        }
        plan
    }

    /// What went for good with those of `ids` that did: they and what was
    /// under them, but for what whoever deleted them had not seen there
    /// ([`Self::repair_plan`] finds that a place, or tells of it).
    pub fn purged_with(&self, ids: &BTreeSet<EntryId>) -> BTreeSet<EntryId> {
        let tree = self.tree(book_v3::ENTRIES);
        let id_of = |node| node_text(&tree, node, "id").and_then(|id| EntryId::parse(&id).ok());
        let purged = tree.children(TreeParentId::Deleted).unwrap_or_default();
        let mut below: Vec<TreeID> = purged
            .into_iter()
            .filter(|node| id_of(*node).is_some_and(|id| ids.contains(&id)))
            .collect();
        let unseen: HashSet<TreeID> = self.stranded().into_iter().map(|(node, _)| node).collect();
        let mut out = BTreeSet::new();
        while let Some(node) = below.pop() {
            if unseen.contains(&node) {
                continue;
            }
            out.extend(id_of(node));
            below.extend(tree.children(node).unwrap_or_default());
        }
        // Another node may hold an entry still.
        let stored = self.stored_among(out.clone());
        out.retain(|id| !stored.contains(id));
        out
    }

    /// The nodes under one deleted for good that whoever deleted it had not
    /// seen there, with that one: the topmost of each such branch. A tree
    /// node deleted takes what is under it, whenever that came.
    fn stranded(&self) -> Vec<(TreeID, TreeID)> {
        let tree = self.tree(book_v3::ENTRIES);
        let mut out = Vec::new();
        for purged in tree.children(TreeParentId::Deleted).unwrap_or_default() {
            let mut below = tree.children(purged).unwrap_or_default();
            if below.is_empty() {
                continue;
            }
            let Some(seen) = tree
                .get_last_move_id(&purged)
                .and_then(|deleted| self.doc.frontiers_to_vv(&deleted.into()))
            else {
                continue;
            };
            below.reverse();
            while let Some(node) = below.pop() {
                match tree.get_last_move_id(&node) {
                    Some(put) if !seen.includes_id(put) => out.push((node, purged)),
                    _ => below.extend(tree.children(node).unwrap_or_default().into_iter().rev()),
                }
            }
        }
        out
    }
}

/// A text of a node of the entries, deleted ones too.
fn node_text(tree: &LoroTree, node: TreeID, key: &str) -> Option<String> {
    match tree.get_meta(node).ok()?.get(key)? {
        loro::ValueOrContainer::Value(LoroValue::String(s)) => Some(s.to_string()),
        _ => None,
    }
}

/// The nearest live level `purged` lived in when it was deleted.
fn home_before(
    doc: &LoroDoc,
    purged: TreeID,
    entries: &BTreeMap<EntryId, Entry>,
) -> Option<EntryId> {
    let deleted = doc.get_tree(book_v3::ENTRIES).get_last_move_id(&purged)?;
    let mut version = doc.frontiers_to_vv(&deleted.into())?;
    version.set_end(deleted);
    let before = doc.fork_at(&doc.vv_to_frontiers(&version)).ok()?;
    let tree = before.get_tree(book_v3::ENTRIES);
    let mut node = purged;
    loop {
        node = match tree.parent(node)? {
            TreeParentId::Node(above) => above,
            // Deleted for good before that: where that one lived, then.
            TreeParentId::Deleted => return home_before(&before, node, entries),
            _ => return None,
        };
        if let Some(id) = node_text(&tree, node, "id")
            && let Ok(id) = EntryId::parse(&id)
            && check_parent_is_level(Some(&id), entries).is_ok()
        {
            return Some(id);
        }
    }
}

// Deep values omit container type, rich-text attributes and list identities.
// The selected-record inverse supports mergeable maps and atomic leaf values
// only; reject every unsupported actual representation before removing data.
fn check_restorable_field(parent: &LoroMap, key: &str) -> Result<()> {
    use loro::{Container, ContainerID, ContainerTrait, ContainerType, ValueOrContainer};
    match parent.get(key) {
        None => Ok(()),
        Some(ValueOrContainer::Value(LoroValue::Map(_))) => {
            Err(DocError::NotInProfile("snapshot contains an atomic map"))
        }
        Some(ValueOrContainer::Value(_)) => Ok(()),
        Some(ValueOrContainer::Container(Container::Map(map))) => {
            if map.id() != ContainerID::new_mergeable(&parent.id(), key, ContainerType::Map) {
                return Err(DocError::NotInProfile(
                    "snapshot contains a non-mergeable map",
                ));
            }
            for key in map.keys() {
                check_restorable_field(&map, key.as_str())?;
            }
            Ok(())
        }
        Some(ValueOrContainer::Container(_)) => Err(DocError::NotInProfile(
            "snapshot contains an unsupported CRDT container",
        )),
    }
}

fn retained_record_state(
    doc: &LoroDoc,
    parent: &LoroMap,
    key: &str,
) -> Result<(bool, Option<LoroValue>)> {
    use loro::{Container, ContainerID, ContainerTrait, ContainerType};
    let id = ContainerID::new_mergeable(&parent.id(), key, ContainerType::Map);
    let retained = match doc.get_container(id) {
        Some(Container::Map(map)) => {
            for key in map.keys() {
                check_restorable_field(&map, key.as_str())?;
            }
            Some(map.get_deep_value())
        }
        None => None,
        Some(_) => unreachable!("map container id"),
    };
    Ok((parent.get(key).is_some(), retained))
}

fn decode_asset_folder(id: &str, v: &LoroValue) -> Option<AssetFolder> {
    let f = F(v);
    Some(AssetFolder {
        id: AssetFolderId::parse(id).ok()?,
        name: f.string("name"),
        parent: f.id("parent"),
        pos: f.pos("pos"),
        deleted_at: f.ts("deleted_at"),
        trashed_with: f.id("trashed_with"),
    })
}

/// Whether `start` or a folder above it is in Recently Deleted. A cycle a
/// merge made reads as not trashed (the walk stops).
fn folder_chain_trashed(
    folders: &BTreeMap<AssetFolderId, AssetFolder>,
    start: Option<&AssetFolderId>,
) -> bool {
    let mut at = start.cloned();
    let mut steps = 0;
    while let Some(id) = at {
        let Some(f) = folders.get(&id) else {
            return false;
        };
        if f.is_trashed() {
            return true;
        }
        steps += 1;
        if steps > folders.len() {
            return false;
        }
        at = f.parent.clone();
    }
    false
}

/// A comment on a whole module: it names a module and no place in it (no
/// part, no anchored passage, no paragraph).
fn whole_module(f: &F<'_>) -> bool {
    f.get("part").is_none()
        && f.anchor("anchor").is_none()
        && f.id::<BlockId>("target_block").is_none()
}

/// Whether reading `v` needs the entries and templates to tell whether its
/// place is still there (a module part, a region, or a whole module).
fn needs_place_lookup(v: &LoroValue) -> bool {
    let f = F(v);
    f.get("part").is_some()
        || f.get("region").is_some()
        || (f.get("module").is_some() && whole_module(&f))
}

/// Mark every located comment on a prose embed `target_missing` when its
/// prose no longer holds that embed. `embeds` gives the file embeds of
/// `body:<entry>/<module>` (`None`: not known here, left as it is); it is
/// asked once per prose document.
pub fn mark_missing_embeds(
    comments: &mut [CommentV3],
    embeds: &mut dyn FnMut(&EntryId, &ModuleId) -> Option<HashSet<EmbedId>>,
) {
    let mut known: HashMap<(EntryId, ModuleId), Option<HashSet<EmbedId>>> = HashMap::new();
    for c in comments.iter_mut().filter(|c| !c.target_missing) {
        let (Some(target), Some(module), Some(CommentPart::Embed { embed, .. })) =
            (&c.target, &c.target_module, &c.part)
        else {
            continue;
        };
        if target.kind != EntityKind::Entry {
            continue;
        }
        let Ok(entry) = EntryId::parse(&target.id) else {
            continue;
        };
        let present = known
            .entry((entry.clone(), module.clone()))
            .or_insert_with(|| embeds(&entry, module));
        if present.as_ref().is_some_and(|set| !set.contains(embed)) {
            c.target_missing = true;
        }
    }
}

// An absent empty parent can be created for a new view's first lane. Never
// resurrect a removed nonempty parent: that would restore unselected records.
fn selected_timeline_map(
    doc: &LoroDoc,
    parent: &LoroMap,
    key: &str,
    optional: bool,
) -> Result<Option<LoroMap>> {
    use loro::{Container, ContainerID, ContainerTrait, ContainerType, ValueOrContainer};
    let expected = ContainerID::new_mergeable(&parent.id(), key, ContainerType::Map);
    match parent.get(key) {
        Some(ValueOrContainer::Container(Container::Map(m))) if m.id() == expected => Ok(Some(m)),
        None if optional => {
            if let Some(Container::Map(retained)) = doc.get_container(expected)
                && retained.keys().next().is_some()
            {
                return Err(DocError::NotInProfile(
                    "timeline parent has hidden retained records",
                ));
            }
            Ok(None)
        }
        _ => Err(DocError::NotInProfile(
            "timeline parent is absent or not a mergeable map",
        )),
    }
}

/// How many rows or columns a template's plot grid starts with, as stored:
/// a book from before there was a limit opens, too.
fn plot_lines(stored: i64) -> u32 {
    stored.clamp(1, i64::from(dr_model::v3::MAX_PLOT_LINES)) as u32
}
