use super::*;
mod apart;
mod edit;
pub(super) use apart::{Scales, add_view_keys, scale_end};
pub use edit::{
    Field, LaneHiddenIn, LayerNameIn, LevelIn, RenameIn, RestoreFields, RestoreFieldsIn,
    RestoreHiddenLanesIn, ViewRename, ViewRestoreHiddenLanes, ViewSetLaneHidden, ViewSetLayerName,
    ViewSetLevel,
};

pub(crate) fn register(r: &mut Registry) {
    edit::register(r);
    r.add::<ViewList>()
        .add::<ViewPut>()
        .add::<ViewCreateFromLevel>()
        .add::<ViewDelete>()
        .add::<Place>()
        .add::<Remove>()
        .add::<PinPut>()
        .add::<PinRemove>();
}
use dr_model::pos::PosKey;

pub(super) fn pos_chain(len: usize) -> Vec<PosKey> {
    let mut out = Vec::with_capacity(len);
    let mut cur = PosKey::first();
    for _ in 0..len {
        out.push(cur.clone());
        cur = cur.after();
    }
    out
}

/// What a lane leaving its last live view writes back
/// (`VIEW-LANE-EXIT-RESTORES-ORDER`): the order of what is hung on it, along
/// the scale, into the memberships' `pos`. What lives under it keeps its
/// manual order all along (DV, 2026-11-16: a lane holds only what is hung on
/// it, so no folder order is written back).
#[derive(Default)]
pub(super) struct LaneExitWriteback {
    pub member_pos: Vec<(EntryId, PosKey)>,
}

impl LaneExitWriteback {
    pub(super) fn is_empty(&self) -> bool {
        self.member_pos.is_empty()
    }
}

/// The lanes of every live view but `except` (`V3-TIMELINE-LANES-FROM-LEVEL`).
pub(super) fn lanes_elsewhere(
    v: &BookViewV3<'_>,
    except: &TimelineViewId,
    entries: &BTreeMap<EntryId, m::Entry>,
) -> BTreeSet<EntryId> {
    let others: Vec<m::TimelineView> = v
        .timeline_views_raw()
        .into_iter()
        .filter(|t| &t.id != except)
        .collect();
    m::active_lane_ids(&others, entries)
}

/// What the lanes in `leaving` write back as they leave `tv`
/// (`VIEW-LANE-EXIT-RESTORES-ORDER`): only those in no other live view
/// (`elsewhere`), only those with something hung on them.
pub(super) fn exit_writebacks(
    snapshot: &dr_doc::v3::BookStructureV3,
    tv: &m::TimelineView,
    leaving: impl IntoIterator<Item = EntryId>,
    elsewhere: &BTreeSet<EntryId>,
) -> Result<Vec<(EntryId, LaneExitWriteback)>> {
    let mut out = Vec::new();
    for lane in leaving {
        if elsewhere.contains(&lane) {
            continue;
        }
        let wb = plan_lane_exit_writeback(snapshot, tv, &lane)?;
        if !wb.is_empty() {
            out.push((lane, wb));
        }
    }
    Ok(out)
}

pub(super) fn plan_lane_exit_writeback(
    snapshot: &dr_doc::v3::BookStructureV3,
    tv: &m::TimelineView,
    lane: &EntryId,
) -> Result<LaneExitWriteback> {
    let Some(lane_entry) = snapshot.entry(lane).filter(|e| !e.is_trashed()) else {
        return Ok(LaneExitWriteback::default());
    };
    let member_pos = if lane_entry.accepts_members(snapshot.templates_map()) {
        let members = snapshot.members_along_view(tv, lane);
        let chain = pos_chain(members.len());
        members
            .into_iter()
            .zip(chain)
            .map(|(m, pos)| (m.id.clone(), pos))
            .collect()
    } else {
        Vec::new()
    };
    Ok(LaneExitWriteback { member_pos })
}

fn view(v: &BookViewV3<'_>, id: &str) -> Result<m::TimelineView> {
    v.timeline_views_raw()
        .into_iter()
        .find(|t| t.id.as_str() == id && !t.is_trashed())
        .ok_or_else(|| WsError::not_found("timeline view", id))
}
op! {
    ViewList="timeline_view.list",Read,Shared,"List timeline views with the level each binds, its lanes (the entries living in that level, in the left column's order), placements and scale pins.",fn(cx,input:BookIn)->Vec<types::TimelineView> {
        let s = cx.book_v3(&input.book)?;
        let v = s.reader_v3.view();
        let views = v.timeline_views();
        let lanes: Vec<Vec<String>> = views
            .iter()
            .map(|tv| v.timeline_view_lanes(tv).iter().map(ToString::to_string).collect())
            .collect();
        let mut out: Vec<types::TimelineView> = convert(views)?;
        for (view, lanes) in out.iter_mut().zip(lanes) {
            view.lanes = lanes;
        }
        Ok(out)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PutIn {
    pub book: String,
    pub view: types::TimelineView,
}
op! {
    ViewPut="timeline_view.put",Write,Book,"Create or edit a timeline view: its name, the level it binds (its lanes are the entries living in that level, in the left column's order; `lanes` is read only), placements and scale pins.",fn(cx,input:PutIn)->Done {
        let s = cx.book_v3(&input.book)?;
        let v = s.reader_v3.view();
        let mut tv: m::TimelineView = convert(input.view)?;
        name_ok(&tv.name)?;
        if tv.deleted_at.is_some() {
            return Err(WsError::invalid("use timeline_view.delete"));
        }
        let entries = v.entries_map();
        let templates = v.templates_map();
        let ms = v.memberships_raw();
        let all_raw_views = v.timeline_views_raw();
        let old = all_raw_views.iter().find(|t| t.id == tv.id).cloned();
        // Only a binding this write makes is checked (`kernel-v5.md` §11: the
        // command layer refuses only what this write newly breaks): a view
        // that keeps binding a level gone since stays as it is, without lanes.
        let stored_level = old
            .as_ref()
            .filter(|o| !o.is_trashed())
            .and_then(|o| o.level.clone());
        if let Some(level) = tv.level.as_ref().filter(|l| stored_level.as_ref() != Some(*l)) {
            m::check_view_level(level, &entries)?;
        }
        let mut placements = BTreeSet::new();
        for p in &tv.placements {
            finite(p.at, p.span)?;
            m::check_timeline_placement_in_lane(&tv, &p.entry, &ms, &entries, &templates)?;
            if !placements.insert(&p.entry) {
                return Err(WsError::invalid("duplicate placement"));
            }
        }
        let mut pins = BTreeSet::new();
        for pin in &mut tv.pins {
            pin_ok(&v, pin, old.as_ref())?;
            keep_unseen_binding(&v, pin, old.as_ref());
            if !pins.insert(&pin.id) {
                return Err(WsError::invalid("duplicate pin"));
            }
        }
        for layer in tv.layer_names.keys() {
            let kept = old
                .as_ref()
                .is_some_and(|old| old.layer_names.contains_key(layer));
            layer_ok(*layer, kept)?;
        }
        let snapshot = v.structure_snapshot();
        let lanes = v.timeline_view_lanes(&tv);
        // The cards named may stand on each other: they land apart
        // (`VIEW-LANE-CARDS-APART`).
        tv.placements = m::settled_timeline_placements(&tv, &ms, &entries, &templates);
        let mut placed_ids: BTreeSet<EntryId> =
            tv.placements.iter().map(|p| p.entry.clone()).collect();
        let mut next_at = m::timeline_scale_end(&tv.placements);
        for lane in &lanes {
            for item in snapshot.lane_members_order(lane) {
                if placed_ids.insert(item.id.clone()) {
                    tv.placements.push(m::TimelinePlacement {
                        entry: item.id.clone(),
                        at: next_at,
                        span: None,
                    });
                    next_at += m::PLACEMENT_STEP;
                }
            }
        }
        let new_lanes: BTreeSet<EntryId> = lanes.into_iter().collect();
        let exit_writebacks = match old.as_ref().filter(|o| !o.is_trashed()) {
            Some(old_tv) => exit_writebacks(
                &snapshot,
                old_tv,
                m::view_lane_ids(old_tv, &entries)
                    .into_iter()
                    .filter(|l| !new_lanes.contains(l)),
                &lanes_elsewhere(&v, &tv.id, &entries),
            )?,
            None => Vec::new(),
        };
        let id = tv.id.clone();
        let mut keys = vec![key("timeline_views", &id)];
        for (lane_id, wb) in &exit_writebacks {
            for (member_id, _) in &wb.member_pos {
                keys.push(key("memberships", m::Membership::key(lane_id, member_id)));
            }
        }
        let replaced = Replaces::record(CollectionV3::TimelineViews, &id);
        let (_, at) = cx.write_book_v3(&s, replaced, move |tx| {
            let w = tx.timeline_view(&tv.id)?;
            w.name(&tv.name)?
                .pos(tv.pos.as_ref())?
                .level(tv.level.as_ref())?
                .deleted_at(None)?;
            if let Some(old) = old {
                for p in old.placements {
                    if !tv.placements.iter().any(|x| x.entry == p.entry) {
                        w.remove_placement(&p.entry)?;
                    }
                }
                for p in old.pins {
                    if !tv.pins.iter().any(|x| x.id == p.id) {
                        w.remove_pin(&p.id)?;
                    }
                }
                for layer in old.layer_names.keys() {
                    if !tv.layer_names.contains_key(layer) {
                        w.set_layer_name(*layer, None)?;
                    }
                }
                for lane in &old.hidden_lanes {
                    if !tv.hidden_lanes.contains(lane) {
                        w.set_lane_hidden(lane, false)?;
                    }
                }
            }
            for p in tv.placements {
                w.put_placement(&p.entry, p.at, p.span)?;
            }
            for p in tv.pins {
                w.put_pin(&p)?;
            }
            for (layer, name) in tv.layer_names {
                w.set_layer_name(layer, Some(&name))?;
            }
            for lane in &tv.hidden_lanes {
                w.set_lane_hidden(lane, true)?;
            }
            for (lane_id, wb) in &exit_writebacks {
                for (member_id, pos) in &wb.member_pos {
                    tx.restore_membership_pos(
                        lane_id,
                        member_id,
                        Some(&loro::LoroValue::from(pos.as_str())),
                    )?;
                }
            }
            Ok(())
        })?;
        undo(cx, &s, &at, keys);
        cx.effect(EffectAction::Updated, "timeline_view", id.as_str(), None);
        Ok(Done { id: id.to_string() })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct CreateFromLevelIn {
    pub book: String,
    /// The level whose direct dwellers become the new view's lanes.
    pub level: String,
    /// Optional view name; defaults to the level's title.
    #[serde(default)]
    pub name: Option<String>,
}
op! {
    ViewCreateFromLevel="timeline_view.create_from_level",Write,Book,"Create a new timeline view bound to `level`, hanging each lane's direct subordinate entries onto that lane and placing every lane's entries on the new view in one undoable commit.",fn(cx,input:CreateFromLevelIn)->Done {
        let s = cx.book_v3(&input.book)?;
        let v = s.reader_v3.view();
        let level: EntryId = pid("level", &input.level)?;
        let before = v.graph();
        let mut graph = before.clone();
        m::check_view_level(&level, &graph.entries)?;
        let view_name = input
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| graph.entries[&level].title.clone());
        name_ok(&view_name)?;

        let snapshot = v.structure_snapshot();
        let lanes: Vec<EntryId> = snapshot
            .children_of(Some(&level))
            .into_iter()
            .map(|e| e.id.clone())
            .collect();
        let mut ms = graph.memberships.clone();
        let mut accept_lanes: Vec<EntryId> = Vec::new();
        let mut new_memberships: Vec<(EntryId, EntryId)> = Vec::new();
        let mut other_views: Vec<(TimelineViewId, EntryId, f64)> = Vec::new();
        let mut other_view_ends: BTreeMap<TimelineViewId, f64> = BTreeMap::new();
        let mut new_placements: Vec<m::TimelinePlacement> = Vec::new();
        let mut placed_ids: BTreeSet<EntryId> = BTreeSet::new();
        let mut next_at: f64 = 0.0;

        for lane in &lanes {
            let direct_dwellers: Vec<EntryId> = if graph
                .entries
                .get(lane)
                .is_some_and(|e| e.is_level())
            {
                snapshot
                    .children_of(Some(lane))
                    .into_iter()
                    .map(|e| e.id.clone())
                    .collect()
            } else {
                Vec::new()
            };
            let existing_members: Vec<EntryId> = snapshot
                .lane_members_order(lane)
                .into_iter()
                .map(|e| e.id.clone())
                .collect();

            let mut subordinates: Vec<EntryId> = Vec::new();
            let mut lane_seen: BTreeSet<EntryId> = BTreeSet::new();
            for dweller in &direct_dwellers {
                if lane_seen.insert(dweller.clone()) {
                    subordinates.push(dweller.clone());
                }
            }
            for member in existing_members {
                if lane_seen.insert(member.clone()) {
                    subordinates.push(member);
                }
            }

            for dweller in &direct_dwellers {
                if !ms.iter().any(|m| &m.host == lane && &m.member == dweller) {
                    if graph
                        .entries
                        .get(lane)
                        .is_some_and(|e| !e.accepts_members(&graph.templates))
                    {
                        membership::turn_accept_on(&mut graph.entries, lane);
                        accept_lanes.push(lane.clone());
                    }
                    m::check_membership(lane, dweller, &graph.entries, &graph.templates)?;
                    ms.push(m::Membership {
                        host: lane.clone(),
                        member: dweller.clone(),
                        pos: None,
                        created_at: Some(now()),
                    });
                    new_memberships.push((lane.clone(), dweller.clone()));
                    for other_tv in membership::live_views_with_lane(&v, lane) {
                        if v.timeline_placement_snapshot(&other_tv.id, dweller)?.is_none()
                            && !other_views
                                .iter()
                                .any(|(vid, eid, _)| vid == &other_tv.id && eid == dweller)
                        {
                            let end = other_view_ends.entry(other_tv.id.clone()).or_insert_with(|| {
                                m::timeline_scale_end(&m::settled_timeline_placements(
                                    &other_tv,
                                    &before.memberships,
                                    &graph.entries,
                                    &graph.templates,
                                ))
                            });
                            let at = *end;
                            *end += m::PLACEMENT_STEP;
                            other_views.push((other_tv.id, dweller.clone(), at));
                        }
                    }
                }
            }

            for entry_id in subordinates {
                if placed_ids.insert(entry_id.clone()) {
                    new_placements.push(m::TimelinePlacement {
                        entry: entry_id,
                        at: next_at,
                        span: None,
                    });
                    next_at += m::PLACEMENT_STEP;
                }
            }
        }

        let after = BookGraphV3 {
            memberships: ms,
            ..graph.clone()
        };
        changes_ok(&before, &after)?;

        let new_id = TimelineViewId::new_v7();
        let pos = v
            .timeline_views()
            .last()
            .and_then(|t| t.pos.as_ref())
            .map(PosKey::after)
            .unwrap_or_else(PosKey::first);

        let mut keys = vec![key("timeline_views", &new_id)];
        let mut replaced_records = vec![rec(CollectionV3::TimelineViews, &new_id)];
        for lane in &accept_lanes {
            keys.push(key("entries", lane));
            replaced_records.push(rec(CollectionV3::Entries, lane).at(["overrides", "accept"]));
        }
        for (lane, member) in &new_memberships {
            keys.push(key("memberships", m::Membership::key(lane, member)));
        }
        let mut touched_other_views: BTreeSet<TimelineViewId> = BTreeSet::new();
        for (vid, entry_id, _) in &other_views {
            if touched_other_views.insert(vid.clone()) {
                keys.push(key("timeline_views", vid));
            }
            replaced_records.push(
                rec(CollectionV3::TimelineViews, vid).at(["placements", entry_id.as_str()]),
            );
        }

        let id_w = new_id.clone();
        let level_w = level.clone();
        let name_w = view_name.clone();
        let accept_w = accept_lanes.clone();
        let (made_way, at) = cx.write_book_v3(&s, Replaces::records(replaced_records), move |tx| {
            let scales = Scales::read(&tx.view());
            for lane in &accept_w {
                tx.entries().entry(lane)?.accept(Some(true))?;
            }
            for (lane, member) in &new_memberships {
                tx.put_membership(lane, member, None, Some(now()))?;
            }
            {
                let w = tx.timeline_view(&id_w)?;
                w.name(&name_w)?
                    .pos(Some(&pos))?
                    .level(Some(&level_w))?
                    .deleted_at(None)?;
                for p in &new_placements {
                    w.put_placement(&p.entry, p.at, p.span)?;
                }
            }
            for (vid, entry_id, place_at) in &other_views {
                tx.timeline_view(vid)?.put_placement(entry_id, *place_at, None)?;
            }
            // An entry hung on one more lane may stand in the way there, in
            // a view it has its place in already.
            let mut written = scales.settle(tx, None)?;
            for lane in &accept_w {
                written.extend(membership::place_unplaced_lane_members(tx, lane)?);
            }
            Ok(written)
        })?;
        add_view_keys(&mut keys, &made_way);
        undo(cx, &s, &at, keys);
        cx.effect(EffectAction::Created, "timeline_view", new_id.as_str(), None);
        Ok(Done { id: new_id.to_string() })
    }
}
op! {
    ViewDelete="timeline_view.delete",Write,Book,"Delete a timeline view while retaining lane entries and memberships; lanes leaving their last live view save the scale order of what is hung on them back to the memberships' manual order in the same commit.",fn(cx,input:EntityIn)->Done {
        let s = cx.book_v3(&input.book)?;
        let v = s.reader_v3.view();
        let tv = view(&v, &input.id)?;
        let entries = v.entries_map();
        let snapshot = v.structure_snapshot();
        let exit_writebacks = exit_writebacks(
            &snapshot,
            &tv,
            m::view_lane_ids(&tv, &entries),
            &lanes_elsewhere(&v, &tv.id, &entries),
        )?;
        let id = tv.id.clone();
        let mut keys = vec![key("timeline_views", &id)];
        for (lane_id, wb) in &exit_writebacks {
            for (member_id, _) in &wb.member_pos {
                keys.push(key("memberships", m::Membership::key(lane_id, member_id)));
            }
        }
        let trashed = rec(CollectionV3::TimelineViews, &id).at(["deleted_at"]);
        let name = tv.name.clone();
        let (_, at) = cx.write_book_v3(&s, Replaces::records([trashed]), move |t| {
            t.timeline_view(&tv.id)?.deleted_at(Some(now()))?;
            for (lane_id, wb) in &exit_writebacks {
                for (member_id, pos) in &wb.member_pos {
                    t.restore_membership_pos(
                        lane_id,
                        member_id,
                        Some(&loro::LoroValue::from(pos.as_str())),
                    )?;
                }
            }
            Ok(())
        })?;
        undo(cx, &s, &at, keys);
        cx.effect(EffectAction::Trashed, "timeline_view", id.as_str(), Some(&name));
        Ok(Done { id: input.id })
    }
}
pub(super) fn finite(at: f64, span: Option<f64>) -> Result<()> {
    if !at.is_finite() || span.is_some_and(|n| !n.is_finite() || n < 0.) {
        Err(WsError::invalid(
            "timeline coordinates must be finite and span nonnegative",
        ))
    } else {
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PlaceIn {
    pub book: String,
    pub view: String,
    pub entry: String,
    /// When supplied, join this lane in the same commit; omitted, keep memberships.
    #[serde(default)]
    pub lane: Option<String>,
    /// Move the membership from this host when joining the target lane.
    #[serde(default)]
    #[schemars(skip)]
    pub from_host: Option<String>,
    pub at: f64,
    #[serde(default)]
    pub span: Option<f64>,
}
op! {
    Place="timeline_view.place",Write,Book,"Place or move an entry in a timeline, optionally joining a lane in the same commit. Cards of one lane never overlap (one without a span is 4 wide): those it lands on make way to the right, so to put several in an order, start each where the one before it ends or later. A lane that takes nothing from elsewhere yet has its 「收别处的条目」 turned on by the entry joining it.",fn(cx,input:PlaceIn)->Done {
        // `from_host` is the workspace UI's drag (T9), hidden from the
        // Agent's and MCP's schema and refused for any other caller.
        if input.from_host.is_some() && !matches!(cx.actor(), crate::Actor::User) {
            return Err(WsError::invalid("membership transfer is a workspace UI operation"));
        }
        let s = cx.book_v3(&input.book)?;
        let v = s.reader_v3.view();
        let tv = view(&v, &input.view)?;
        let e = live(&v, &input.entry)?;
        let before = v.graph();
        let mut graph = before.clone();
        finite(input.at, input.span)?;
        let lane: Option<EntryId> = input.lane.as_deref().map(|s| pid("lane", s)).transpose()?;
        let mut join = false;
        // A lane is drawn whether or not it takes entries from elsewhere;
        // hanging the first card on one turns its 「收别处的条目」 on, in the
        // same commit (2026-12-04 作者定：视图绑一个层级).
        let mut accept_on = false;
        if let Some(lane) = &lane {
            if !m::is_view_lane(&tv, lane, &graph.entries) {
                return Err(WsError::invalid("lane is not in this view"));
            }
            if membership::lane_takes_nothing_yet(&v, lane, &graph.entries, &graph.templates) {
                membership::turn_accept_on(&mut graph.entries, lane);
                accept_on = true;
            }
        }
        let (entries, templates) = (&graph.entries, &graph.templates);
        let mut ms = graph.memberships.clone();
        if let Some(lane) = &lane {
            // A lane holds what is hung on it: placing an entry on a lane
            // hangs it there, wherever it lives (DV, 2026-11-16).
            m::check_membership(lane, &e.id, entries, templates)?;
            if !ms.iter().any(|m| &m.host == lane && m.member == e.id) {
                ms.push(m::Membership {
                    host: lane.clone(),
                    member: e.id.clone(),
                    pos: None,
                    created_at: Some(now()),
                });
                join = true;
            }
        }
        let transfer = if let Some(from) = input.from_host.as_deref() {
            let to = lane.as_ref().ok_or_else(|| WsError::invalid("a membership transfer needs a target lane"))?;
            let transfer = membership::Transfer::plan(&v, from, to, &e.id)?;
            transfer.remove_from(&mut ms);
            Some(transfer)
        } else {
            None
        };
        m::check_timeline_placement_in_lane(&tv, &e.id, &ms, entries, templates)?;
        let after = BookGraphV3 {
            memberships: ms,
            ..graph.clone()
        };
        changes_ok(&before, &after)?;
        let mut other_views = Vec::new();
        if let Some(lane) = lane.as_ref().filter(|_| join) {
            for other_tv in membership::live_views_with_lane(&v, lane) {
                if other_tv.id != tv.id
                    && v.timeline_placement_snapshot(&other_tv.id, &e.id)?.is_none()
                {
                    let end = m::timeline_scale_end(&m::settled_timeline_placements(
                        &other_tv,
                        &before.memberships,
                        entries,
                        templates,
                    ));
                    other_views.push((other_tv.id, end));
                }
            }
        }
        let mut keys = vec![key("timeline_views", &tv.id)];
        if let Some(lane) = lane.as_ref().filter(|_| join) {
            keys.push(key("memberships", m::Membership::key(lane, &e.id)));
        }
        if let Some(lane) = lane.as_ref().filter(|_| accept_on) {
            keys.push(key("entries", lane));
        }
        for (vid, _) in &other_views {
            keys.push(key("timeline_views", vid));
        }
        let id = e.id.clone();
        // The entry's position in this view. A membership it joins is new.
        let placed = rec(CollectionV3::TimelineViews, &tv.id).at(["placements", id.as_str()]);
        let replaced = std::iter::once(placed).chain(transfer.iter().flat_map(|plan| plan.replaced()));
        let from_host = input.from_host.clone();
        let book = s.book.clone();
        let replaced: Vec<_> = replaced
            .chain(
                lane.iter()
                    .filter(|_| accept_on)
                    .map(|l| rec(CollectionV3::Entries, l).at(["overrides", "accept"])),
            )
            .collect();
        let ((receipt, also_placed), at) = cx.write_book_v3(&s, Replaces::records(replaced), move |t| {
            let scales = Scales::read(&t.view()).place(&tv.id, &e.id);
            // A re-hang is planned again against the live document (a
            // source membership gone since the read refuses the whole
            // write), and undoes as narrowly as `membership.add`/`remove`:
            // the two memberships, the primary it cleared and this entry's
            // placements, never the whole entry or view (T9 review).
            let transfer = match (transfer, from_host.as_deref(), lane.as_ref()) {
                (Some(_), Some(from), Some(to)) => {
                    let v = t.view();
                    let plan = membership::Transfer::plan(&v, from, to, &e.id)?;
                    v.check_timeline_placement_restore(&tv.id, &e.id)?;
                    if join {
                        v.check_membership_snapshot_restore(to, &e.id)?;
                    }
                    Some(plan)
                }
                _ => None,
            };
            let receipt = match (&transfer, lane.as_ref()) {
                (Some(plan), Some(to)) => Some(plan.receipt(
                    &book,
                    to,
                    join,
                    std::iter::once(tv.id.clone())
                        .chain(other_views.iter().map(|(vid, _)| vid.clone())),
                    String::new(),
                )),
                _ => None,
            };
            if let Some(lane) = lane.as_ref().filter(|_| accept_on) {
                t.entries().entry(lane)?.accept(Some(true))?;
            }
            if let Some(lane) = lane.as_ref().filter(|_| join) {
                t.put_membership(lane, &e.id, None, Some(now()))?;
            }
            t.timeline_view(&tv.id)?
                .put_placement(&e.id, input.at, input.span)?;
            for (vid, end) in &other_views {
                t.timeline_view(vid)?.put_placement(&e.id, *end, None)?;
            }
            if let Some(transfer) = transfer {
                transfer.apply(t)?;
            }
            // The cards it lands on make way, here and in the other views
            // where joining the lane puts it beside new ones.
            let mut also_placed = scales.settle(t, Some(m::MovedCard::Dropped(&e.id)))?;
            // What was hung on the lane before its switch was off comes back
            // onto it, each at the scale's end (`VIEW-LANE-MEMBERS-PLACED`).
            if let Some(lane) = lane.as_ref().filter(|_| accept_on) {
                also_placed.extend(membership::place_unplaced_lane_members(t, lane)?);
            }
            let receipt = receipt.map(|mut receipt| {
                receipt.add_placements(&also_placed);
                if let Some(lane) = lane.as_ref().filter(|_| accept_on) {
                    receipt.accept.push(lane.to_string());
                }
                membership::RestoreIn {
                    expected: frontiers_hex(&t.view().state_frontiers()),
                    ..receipt
                }
            });
            Ok((receipt, also_placed))
        })?;
        add_view_keys(&mut keys, &also_placed);
        match receipt {
            Some(mut receipt) => {
                receipt.at = frontiers_hex(&at);
                cx.undo_with(Invocation::new("membership.restore", receipt));
            }
            None => undo(cx, &s, &at, keys),
        }
        cx.effect(EffectAction::Moved, "entry", id.as_str(), None);
        Ok(Done { id: id.to_string() })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct RemoveIn {
    pub book: String,
    pub view: String,
    pub entry: String,
    pub lane: String,
}
op! {
    Remove="timeline_view.remove",Write,Book,"Remove an entry from a timeline lane and prune positions where it has no remaining lane.",fn(cx,input:RemoveIn)->Done {
        let s = cx.book_v3(&input.book)?;
        let v = s.reader_v3.view();
        let tv = view(&v, &input.view)?;
        let lane: EntryId = pid("lane", &input.lane)?;
        if !m::is_view_lane(&tv, &lane, &v.entries_map()) {
            return Err(WsError::invalid("lane is not in this view"));
        }
        live(&v, &input.entry)?;
        <membership::MembershipRemove as crate::registry::Op>::run(
            cx,
            membership::In {
                book: input.book,
                host: input.lane,
                member: input.entry,
            },
        )
    }
}
/// A layer the ruler has. One stored beyond them (another build's, another
/// device's) is drawn on the last, and may be kept as it is (`kept`).
pub(super) fn layer_ok(layer: u32, kept: bool) -> Result<()> {
    if layer < m::MAX_RULER_LAYERS || kept {
        return Ok(());
    }
    Err(WsError::invalid(format!(
        "a timeline's ruler has the layers 0 to {}",
        m::MAX_RULER_LAYERS - 1
    )))
}

fn pin_ok(v: &BookViewV3<'_>, pin: &m::TimelinePin, view: Option<&m::TimelineView>) -> Result<()> {
    finite(pin.at, pin.span)?;
    if let Some(row) = pin.row {
        let stored = view.and_then(|view| view.pins.iter().find(|p| p.id == pin.id));
        layer_ok(row, stored.is_some_and(|stored| stored.row == pin.row))?;
    }
    if let Some(e) = &pin.entry {
        live(v, e.as_str())?;
    }
    Ok(())
}
/// A binding to an entry in Recently Deleted reads as none, so whoever writes
/// the pin back does not name it: it stays, and is back with its entry.
fn keep_unseen_binding(
    v: &BookViewV3<'_>,
    pin: &mut m::TimelinePin,
    view: Option<&m::TimelineView>,
) {
    if pin.entry.is_some() {
        return;
    }
    pin.entry = view
        .and_then(|view| view.pins.iter().find(|p| p.id == pin.id))
        .and_then(|stored| stored.entry.clone())
        .filter(|entry| v.entry_raw(entry).is_some_and(|e| e.is_trashed()));
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PinIn {
    pub book: String,
    pub view: String,
    pub pin: types::TimelinePin,
}
op! {
    PinPut="timeline_view.put_pin",Write,Book,"Add or edit a scale pin (标尺钉), optionally bound to any live entry. With a `span` it marks a stretch of the scale from `at` (an act, say) instead of one point.",fn(cx,input:PinIn)->Done {
        let s = cx.book_v3(&input.book)?;
        let v = s.reader_v3.view();
        let tv = view(&v, &input.view)?;
        let mut p: m::TimelinePin = convert(input.pin)?;
        pin_ok(&v, &p, Some(&tv))?;
        keep_unseen_binding(&v, &mut p, Some(&tv));
        let id = p.id.clone();
        let vid = tv.id.clone();
        let replaced = rec(CollectionV3::TimelineViews, &vid).at(["pins", id.as_str()]);
        let (_, at) = cx.write_book_v3(&s, Replaces::records([replaced]), move |t| {
            t.timeline_view(&tv.id)?.put_pin(&p)?;
            Ok(())
        })?;
        undo(cx, &s, &at, vec![key("timeline_views", &vid)]);
        cx.effect(EffectAction::Updated, "time_pin", id.as_str(), None);
        Ok(Done { id: id.to_string() })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PinRemoveIn {
    pub book: String,
    pub view: String,
    pub pin: String,
}
op! {
    PinRemove="timeline_view.remove_pin",Write,Book,"Remove a scale pin (标尺钉) from a timeline view.",fn(cx,input:PinRemoveIn)->Done {
        let s = cx.book_v3(&input.book)?;
        let tv = view(&s.reader_v3.view(), &input.view)?;
        let pin: TimePinId = pid("pin", &input.pin)?;
        let vid = tv.id.clone();
        let removed = rec(CollectionV3::TimelineViews, &vid).at(["pins", pin.as_str()]);
        let (_, at) = cx.write_book_v3(&s, Replaces::records([removed]), move |t| {
            t.timeline_view(&tv.id)?.remove_pin(&pin)?;
            Ok(())
        })?;
        undo(cx, &s, &at, vec![key("timeline_views", &vid)]);
        cx.effect(EffectAction::Purged, "time_pin", &input.pin, None);
        Ok(Done { id: input.pin })
    }
}
