use super::*;
use dr_doc::v3::EntrySnapshotV3;
pub(crate) fn register(r: &mut Registry) {
    r.add::<Restore>().add::<Version>();
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Key {
    /// entries, templates, memberships, timeline_views, patches, plot_grids, relations, relation_types, comments, assets, asset_folders, facts, memory or project.
    pub collection: String,
    pub id: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct RestoreIn {
    pub book: String,
    pub at: String,
    /// The version the step being taken back left (an undo or a redo): what
    /// was written since then stays, and only what the step itself wrote goes
    /// back. Without it the targets go back to `at` whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub to: Option<String>,
    pub targets: Vec<Key>,
}
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct VersionInfo {
    pub version: String,
}
op! {
    Version="entry_history.version",Read,Shared,"Read the current book version for per-entry snapshot restoration.",fn(cx,input:BookIn)->VersionInfo {
        let s = cx.book_v3(&input.book)?;
        let version = s.handle.read(|d| frontiers_hex(&d.oplog_frontiers()))?;
        Ok(VersionInfo { version })
    }
}
/// The entries of one version, read once: a level closed with everything in
/// it comes back in one step.
struct Entries {
    of: BTreeMap<EntryId, (m::Entry, EntrySnapshotV3)>,
    under: BTreeMap<Option<EntryId>, Vec<EntryId>>,
}
impl Entries {
    fn read(v: &BookViewV3<'_>) -> Self {
        let mut entries = Entries {
            of: BTreeMap::new(),
            under: BTreeMap::new(),
        };
        for (e, snapshot) in v.entry_records() {
            let beside = entries.under.entry(e.parent.clone()).or_default();
            beside.push(e.id.clone());
            entries.of.insert(e.id.clone(), (e, snapshot));
        }
        entries
    }
    fn parent(&self, id: &EntryId) -> Option<EntryId> {
        self.of.get(id).and_then(|(e, _)| e.parent.clone())
    }
    fn under(&self, parent: &Option<EntryId>) -> &[EntryId] {
        self.under.get(parent).map_or(&[], Vec::as_slice)
    }
}
/// Which entries stand elsewhere in `b` than in `a`: under another entry, or
/// at another place among the entries both have beside them.
struct Moves<'a> {
    a: &'a Entries,
    b: &'a Entries,
    /// By parent, those that only changed places.
    reordered: BTreeMap<Option<EntryId>, BTreeSet<EntryId>>,
}
impl Moves<'_> {
    fn moved(&mut self, id: &EntryId) -> bool {
        let parent = self.a.parent(id);
        if parent != self.b.parent(id) {
            return true;
        }
        let (a, b) = (self.a, self.b);
        self.reordered
            .entry(parent)
            .or_insert_with_key(|parent| {
                let (was, is) = (a.under(parent), b.under(parent));
                let (in_a, in_b): (BTreeSet<_>, BTreeSet<_>) =
                    (was.iter().collect(), is.iter().collect());
                was.iter()
                    .filter(|e| in_b.contains(e))
                    .zip(is.iter().filter(|e| in_a.contains(e)))
                    .filter(|(was, is)| was != is)
                    .map(|(was, _)| was.clone())
                    .collect()
            })
            .contains(id)
    }
}
/// Where an entry goes: under `parent`, among `siblings` as they stood.
struct Place {
    parent: Option<EntryId>,
    siblings: Vec<EntryId>,
}
enum Plan {
    /// Its metadata, and where it goes (`None`: it stays where it is).
    Entry(EntryId, Option<Place>, EntrySnapshotV3),
    Trash(EntryId),
    Map(CollectionV3, String, Option<EntrySnapshotV3>),
    SharedMap(CollectionV3, String),
}
op! {
    Restore="entry_history.restore",Write,Book,"Restore selected entry metadata (switch included) or structural records from a snapshot as a new undoable commit.",fn(cx,input:RestoreIn)->Vec<Done> {
        restore(cx, input)
    }
}
fn restore(cx: &Cx<'_>, input: RestoreIn) -> Result<Vec<Done>> {
    let s = cx.book_v3(&input.book)?;
    if input.targets.is_empty() {
        cx.undo_nothing();
        return Ok(Vec::new());
    }
    let at = frontiers_from_hex(&input.at)?;
    let old_doc = cx
        .workspace()
        .library()
        .load_copy_at(&format!("book:{}", s.book), &at)?;
    let old = dr_doc::v3::BorrowedBookV3::new(&old_doc, &s.book)?;
    let old = old.view();
    let current = s.reader_v3.view();
    // The version the step being taken back left: the book as it is, unless
    // something was written since.
    let left_doc = match &input.to {
        Some(to) if *to != s.handle.read(|d| frontiers_hex(&d.oplog_frontiers()))? => Some(
            cx.workspace()
                .library()
                .load_copy_at(&format!("book:{}", s.book), &frontiers_from_hex(to)?)?,
        ),
        _ => None,
    };
    let left_book = left_doc
        .as_ref()
        .map(|doc| dr_doc::v3::BorrowedBookV3::new(doc, &s.book))
        .transpose()?;
    let left = left_book.as_ref().map(|b| b.view());
    let before = current.graph();
    let mut entries = current.entries_map();
    let mut templates = current.templates_map();
    let old_ms = old.memberships_raw();
    let mut ms = current.memberships_raw();
    let (was, is) = (Entries::read(&old), Entries::read(&current));
    let after = left.as_ref().map(Entries::read);
    let after = after.as_ref().unwrap_or(&is);
    let mut moves = Moves {
        a: &was,
        b: after,
        reordered: BTreeMap::new(),
    };
    let mut plans = Vec::new();
    // What of the targets goes back, and whether something the step wrote
    // was written again since and is left as it is.
    let mut back = Vec::new();
    let mut kept = false;
    let mut seen = BTreeSet::new();
    for target in &input.targets {
        if !seen.insert((&target.collection, &target.id)) {
            return Err(WsError::invalid("duplicate restore target"));
        }
        match target.collection.as_str() {
            "entries" => {
                let id: EntryId = pid("entry", &target.id)?;
                let Some((_, snapshot)) = was.of.get(&id) else {
                    if let Some(e) = entries.get_mut(&id) {
                        e.deleted_at = Some(now());
                        plans.push(Plan::Trash(id));
                        back.push(target.clone());
                    }
                    continue;
                };
                let Some((here, present)) = is.of.get(&id) else {
                    // Only a purge takes an entry out of the book (here or
                    // on another device, `entry.purge`): its bodies are gone
                    // for good, so it is not brought back from history.
                    // Not there any more (not a refusal to try again): an
                    // undo step that would do this is retired.
                    return Err(WsError::not_found("entry", id.to_string()));
                };
                let snapshot = match after.of.get(&id) {
                    Some((_, after)) if left.is_some() => {
                        let taken = dr_doc::v3::take_back(
                            CollectionV3::Entries,
                            Some(snapshot),
                            Some(after),
                            Some(present),
                        );
                        kept |= taken.kept;
                        taken.value.expect("the entry is there before and now")
                    }
                    _ => snapshot.clone(),
                };
                let mut place = None;
                if moves.moved(&id) {
                    if after.parent(&id) == here.parent {
                        let parent = was.parent(&id);
                        place = Some(Place {
                            siblings: was.under(&parent).to_vec(),
                            parent: parent.filter(|p| {
                                entries.contains_key(p)
                                    || input
                                        .targets
                                        .iter()
                                        .any(|k| k.collection == "entries" && k.id == p.as_str())
                            }),
                        });
                    } else {
                        kept = true;
                    }
                }
                if place.is_none() && snapshot == *present {
                    continue;
                }
                let parent = place.as_ref().map_or(&here.parent, |p| &p.parent);
                let e = BookViewV3::entry_of(&id, parent.as_ref(), &here.pos, &snapshot)
                    .expect("entry metadata");
                entries.insert(id.clone(), e);
                plans.push(Plan::Entry(id, place, snapshot));
                back.push(target.clone());
            }
            "project" => {
                if !matches!(
                    target.id.as_str(),
                    "source"
                        | "agent"
                        | "book"
                        | "book/on"
                        | "book/word_target"
                        | "book/daily_word_target"
                ) && !target.id.starts_with("tabs/")
                {
                    return Err(WsError::invalid("unsupported project history key"));
                }
                if let Some(tab_id) = target.id.strip_prefix("tabs/") {
                    let _: TabId = pid("tab", tab_id)?;
                }
                let value = old.map_snapshot(CollectionV3::Project, &target.id);
                let Some(value) = taken(
                    CollectionV3::Project,
                    &target.id,
                    value,
                    left.as_ref(),
                    &current,
                    &mut kept,
                ) else {
                    continue;
                };
                plans.push(Plan::Map(CollectionV3::Project, target.id.clone(), value));
                back.push(target.clone());
            }
            "templates" | "memberships" | "timeline_views" | "patches" | "plot_grids"
            | "relations" | "relation_types" | "comments" | "assets" | "asset_folders"
            | "facts" | "memory" => {
                let c = CollectionV3::from_root(&target.collection).unwrap();
                let shared = matches!(
                    c,
                    CollectionV3::Facts
                        | CollectionV3::Memory
                        | CollectionV3::Relations
                        | CollectionV3::RelationTypes
                        | CollectionV3::Comments
                );
                let value = old.map_snapshot(c, &target.id);
                let value = if shared {
                    // One text or one link: written again, it stays whole.
                    let present = current.map_snapshot(c, &target.id);
                    if left
                        .as_ref()
                        .is_some_and(|left| left.map_snapshot(c, &target.id) != present)
                    {
                        kept |= present != value;
                        continue;
                    }
                    value
                } else {
                    let Some(value) =
                        taken(c, &target.id, value, left.as_ref(), &current, &mut kept)
                    else {
                        continue;
                    };
                    value
                };
                back.push(target.clone());
                if c == CollectionV3::RelationTypes {
                    let id = pid("relation type", &target.id)?;
                    if old.relation_type(&id).is_none()
                        && current.relations_raw().iter().any(|r| {
                            r.relation_type == id
                                && !input.targets.iter().any(|target| {
                                    target.collection == "relations"
                                        && target.id == r.id.as_str()
                                        && old
                                            .map_snapshot(CollectionV3::Relations, r.id.as_str())
                                            .is_none()
                                })
                        })
                    {
                        return Err(WsError::invalid("relation type is in use"));
                    }
                }
                if c == CollectionV3::Comments && matches!(cx.actor(), crate::Actor::Agent { .. }) {
                    // Only the author deletes comments (the Agent's catalog has
                    // no `comment.delete`); a restore to a point before a
                    // comment would delete it, so the Agent may do that only
                    // to a comment an Agent wrote.
                    let id: CommentId = pid("comment", &target.id)?;
                    if old.map_snapshot(c, id.as_str()).is_none()
                        && current.map_snapshot(c, id.as_str()).is_some()
                        && current.comment(&id).is_none_or(|now| {
                            now.author_kind != dr_model::kind::CommentAuthorKind::Ai
                        })
                    {
                        return Err(WsError::invalid(
                            "comment deletion is reserved for the author",
                        ));
                    }
                }
                if c == CollectionV3::Assets {
                    // A purged file's bytes are gone: its record is not
                    // brought back from history as an empty file.
                    let id: AssetId = pid("asset", &target.id)?;
                    if current.asset_raw(&id).is_none()
                        && let Some(was) = old.asset_raw(&id)
                    {
                        let kept = cx
                            .workspace()
                            .library()
                            .asset(id.as_str(), dr_store::asset::Variant::Source)?
                            .is_some_and(|r| {
                                r.book_id == s.book.as_str() && r.sha256 == was.sha256
                            });
                        if !kept {
                            // Not there any more (not a refusal to try
                            // again): an undo step that would do this is
                            // retired (`Workspace::run_step`).
                            return Err(WsError::not_found("asset bytes", id.to_string()));
                        }
                    }
                }
                if c == CollectionV3::Templates {
                    let id: EntryTemplateId = pid("template", &target.id)?;
                    let template = value
                        .as_ref()
                        .and_then(|value| BookViewV3::template_of(&id, value));
                    if let Some(t) = template {
                        templates.insert(id, t);
                    } else {
                        templates.remove(&id);
                    }
                }
                if c == CollectionV3::Memberships {
                    let (host, member) = m::Membership::parse_key(&target.id)
                        .ok_or_else(|| WsError::invalid("invalid membership key"))?;
                    let of = |m: &&m::Membership| m.host == host && m.member == member;
                    let row = old_ms
                        .iter()
                        .find(of)
                        .or_else(|| ms.iter().find(of))
                        .cloned();
                    ms.retain(|m| !of(&m));
                    ms.extend(row.filter(|_| value.is_some()));
                }
                plans.push(if shared {
                    Plan::SharedMap(c, target.id.clone())
                } else {
                    Plan::Map(c, target.id.clone(), value)
                });
            }
            _ => return Err(WsError::invalid("unsupported history collection")),
        }
    }
    if kept {
        // Purged since, all of it: there is nothing the author would miss, so
        // an undo passes over the step (`Workspace::run_step`).
        let gone = |target: &Key| {
            CollectionV3::from_root(&target.collection).is_some_and(|c| {
                current.map_snapshot(c, &target.id).is_none()
                    && left
                        .as_ref()
                        .is_some_and(|left| left.map_snapshot(c, &target.id).is_some())
            })
        };
        if let Some(first) = input.targets.first()
            && plans.is_empty()
            && input.targets.iter().all(gone)
        {
            return Err(WsError::not_found("record", first.id.clone()));
        }
        cx.undo_kept();
    }
    if plans.is_empty() {
        cx.undo_nothing();
        return Ok(Vec::new());
    }
    let lived_in: BTreeSet<EntryId> = entries
        .values()
        .filter(|e| !e.is_trashed())
        .filter_map(|e| e.parent.clone())
        .collect();
    for p in &plans {
        match p {
            Plan::Entry(id, place, _) => {
                let e = &entries[id];
                if place.is_some() {
                    m::check_entry_move(&entries, id, e.parent.as_ref())?;
                }
                if !e.is_trashed() {
                    m::check_parent_is_level(e.parent.as_ref(), &entries)?;
                }
                if (e.is_trashed() || !e.is_level()) && lived_in.contains(id) {
                    return Err(WsError::invalid(
                        "restoration would leave entries under a trashed or non-level entry",
                    ));
                }
            }
            Plan::Trash(id) if lived_in.contains(id) => {
                return Err(WsError::invalid(
                    "restoration would leave entries under a trashed entry",
                ));
            }
            _ => {}
        }
        if let Plan::Map(CollectionV3::Templates, id, _) = p {
            let id = pid("template", id)?;
            if templates.get(&id).is_none_or(|t| t.is_trashed()) {
                m::check_template_delete(&id, &entries)?;
            }
        }
    }
    changes_ok(
        &before,
        &BookGraphV3 {
            entries: entries.clone(),
            templates: templates.clone(),
            memberships: ms.clone(),
        },
    )?;
    // The desired final graph is acyclic. Order its ancestors before their children.
    let depth = |id: &EntryId| {
        let mut n = 0;
        let mut parent = entries.get(id).and_then(|e| e.parent.as_ref());
        let mut seen = BTreeSet::new();
        while let Some(p) = parent {
            if !seen.insert(p) {
                break;
            }
            n += 1;
            parent = entries.get(p).and_then(|e| e.parent.as_ref());
        }
        n
    };
    plans.sort_by_key(|p| match p {
        Plan::Entry(id, Some(place), _) => (
            1,
            depth(id),
            place.siblings.iter().position(|s| s == id).unwrap_or(0),
        ),
        _ => (0, 0, 0),
    });
    let book = s.book.clone();
    let restored = Replaces::records(back.iter().filter_map(|target| {
        let c = CollectionV3::from_root(&target.collection)?;
        // A project key names a value inside a record (`book/word_target`,
        // `tabs/<id>`): guard it as that path, the way the writes do.
        if c == CollectionV3::Project
            && let Some((record, inside)) = target.id.split_once('/')
        {
            return Some(rec(c, record).at([inside]));
        }
        Some(rec(c, &target.id))
    }));
    let (_, before) = cx.write_book_v3(&s, restored, move |t| {
        let shared = plans
            .iter()
            .filter_map(|p| match p {
                Plan::SharedMap(c, id) => Some((*c, id.clone())),
                _ => None,
            })
            .collect::<Vec<_>>();
        if !shared.is_empty() {
            let old = dr_doc::v3::BorrowedBookV3::new(&old_doc, &book)?;
            t.restore_shared_records_at(&shared, &old.view())?;
        }
        // Detach what moves first: a valid final graph can otherwise have a
        // transient cycle (restoring A above B while A currently lives below B).
        let tree = t.entries().indexed();
        for p in &plans {
            if let Plan::Entry(id, place, snapshot) = p {
                if place.is_some() {
                    tree.move_to(id, None)?;
                }
                tree.entry(id)?.restore(snapshot)?;
            }
        }
        let mut under = Entries::read(&t.view()).under;
        for p in plans {
            match p {
                Plan::Entry(_, None, _) => {}
                Plan::Entry(
                    id,
                    Some(Place {
                        parent,
                        siblings: historical,
                    }),
                    _,
                ) => {
                    under.entry(None).or_default().retain(|e| *e != id);
                    let siblings = under.entry(parent.clone()).or_default();
                    let old_index = historical.iter().position(|e| e == &id).unwrap_or(0);
                    let preceding = historical[..old_index]
                        .iter()
                        .rev()
                        .find_map(|e| siblings.iter().position(|s| s == e).map(|i| i + 1));
                    let following = historical
                        .iter()
                        .skip(old_index + 1)
                        .find_map(|e| siblings.iter().position(|s| s == e));
                    let index = preceding
                        .or(following)
                        .unwrap_or(old_index.min(siblings.len()));
                    tree.move_to_at(&id, parent.as_ref(), index)?;
                    siblings.insert(index, id);
                }
                Plan::Trash(id) => {
                    t.entries().entry(&id)?.deleted_at(Some(now()))?;
                }
                Plan::Map(c, id, snapshot) => {
                    t.restore_map_snapshot(c, &id, snapshot.as_ref())?;
                }
                Plan::SharedMap(_, _) => {}
            }
        }
        Ok(())
    })?;
    let out = back
        .iter()
        .map(|k| {
            cx.effect(EffectAction::Restored, &k.collection, &k.id, None);
            Done { id: k.id.clone() }
        })
        .collect();
    undo(cx, &s, &before, back);
    Ok(out)
}
/// What a record goes back to when `was` is what it was before a step and
/// `left` the book as the step left it (`None`: `was` whole). `None` when
/// nothing of it goes back.
fn taken(
    c: CollectionV3,
    id: &str,
    was: Option<EntrySnapshotV3>,
    left: Option<&BookViewV3<'_>>,
    current: &BookViewV3<'_>,
    kept: &mut bool,
) -> Option<Option<EntrySnapshotV3>> {
    let Some(left) = left else {
        return Some(was);
    };
    let now = current.map_snapshot(c, id);
    let taken = dr_doc::v3::take_back(
        c,
        was.as_ref(),
        left.map_snapshot(c, id).as_ref(),
        now.as_ref(),
    );
    *kept |= taken.kept;
    (taken.value != now).then_some(taken.value)
}
