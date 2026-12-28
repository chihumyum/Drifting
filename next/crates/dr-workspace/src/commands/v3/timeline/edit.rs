//! Field-scoped timeline edits. All planning reads run in the same holder job
//! as the guarded write, before the first mutation. Filtered DTOs are never
//! used as replacement documents, including when an edit is undone.
use super::*;
use dr_doc::v3::TimelineFieldV3;

pub(super) fn register(r: &mut Registry) {
    r.add::<ViewRename>()
        .add::<ViewSetLevel>()
        .add::<ViewSetLayerName>()
        .add::<ViewSetLaneHidden>()
        .add::<ViewRestoreHiddenLanes>()
        .add::<RestoreFields>();
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum Field {
    Name,
    /// The level the view binds (「泳道来自」).
    Level,
    Placement {
        entry: String,
    },
    LayerName {
        layer: u32,
    },
    HiddenLane {
        lane: String,
    },
}
impl Field {
    fn key(&self) -> Result<TimelineFieldV3> {
        Ok(match self {
            Self::Name => TimelineFieldV3::Name,
            Self::Level => TimelineFieldV3::Level,
            Self::Placement { entry } => TimelineFieldV3::Placement(pid("entry", entry)?),
            Self::LayerName { layer } => TimelineFieldV3::LayerName(*layer),
            Self::HiddenLane { lane } => TimelineFieldV3::HiddenLane(pid("lane", lane)?),
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct RenameIn {
    pub book: String,
    pub view: String,
    pub name: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LayerNameIn {
    pub book: String,
    pub view: String,
    pub layer: u32,
    /// Custom name for `layer`, or `None`/blank to restore the default label.
    #[serde(default)]
    pub name: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LaneHiddenIn {
    pub book: String,
    pub view: String,
    /// The lane entry in this view's bound level to hide or restore.
    pub lane: String,
    /// `true` hides the lane from this view alone; `false` restores it.
    pub hidden: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct RestoreHiddenLanesIn {
    pub book: String,
    pub view: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LevelIn {
    pub book: String,
    pub view: String,
    /// The level whose entries become the view's lanes (「泳道来自」): a live
    /// entry with its level switch on.
    pub level: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct RestoreFieldsIn {
    pub book: String,
    pub view: String,
    /// Stored book frontier, used by the field-scoped undo/redo receipt.
    pub at: String,
    /// State after the recorded write; selected values must still match.
    pub expected: String,
    pub fields: Vec<Field>,
    /// `(host, member)` pairs whose `pos` was written back when `host` left its
    /// last live view (`VIEW-LANE-EXIT-RESTORES-ORDER`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub membership_pos: Vec<(String, String)>,
}

#[derive(Default)]
struct UndoExtra {
    membership_pos: Vec<(String, String)>,
}

/// After a view's lanes changed: the cards that run into each other make way
/// (`VIEW-LANE-CARDS-APART`), then `unplaced` goes to the scale's end
/// (`VIEW-LANE-MEMBERS-PLACED`). Names in `fields` each card that moved.
fn settle(
    tx: &mut dr_doc::v3::BookTxnV3<'_>,
    scales: &Scales,
    id: &TimelineViewId,
    unplaced: &[EntryId],
    fields: &mut Vec<Field>,
) -> Result<()> {
    for (_, entry) in scales.settle(tx, None)? {
        fields.push(Field::Placement {
            entry: entry.to_string(),
        });
    }
    if unplaced.is_empty() {
        return Ok(());
    }
    let end = scale_end(&tx.view(), id)?;
    let w = tx.timeline_view(id)?;
    for (i, entry) in unplaced.iter().enumerate() {
        w.put_placement(entry, end + m::PLACEMENT_STEP * (i as f64), None)?;
    }
    Ok(())
}

fn finish(
    cx: &Cx<'_>,
    slot: &BookSlot,
    view: String,
    fields: Vec<Field>,
    extra: UndoExtra,
    before: loro::Frontiers,
    expected: String,
) -> Result<Done> {
    if fields.is_empty() && extra.membership_pos.is_empty() {
        cx.undo_nothing();
    } else {
        cx.undo_with(Invocation::new(
            "timeline_view.restore_fields",
            RestoreFieldsIn {
                book: slot.book.to_string(),
                view: view.clone(),
                at: frontiers_hex(&before),
                expected,
                fields,
                membership_pos: extra.membership_pos,
            },
        ));
        cx.effect(EffectAction::Updated, "timeline_view", &view, None);
    }
    Ok(Done { id: view })
}

op! {
    ViewRename = "timeline_view.rename", Write, Book,
    "Rename a timeline view without changing the level it binds, its positions or pins.",
    fn(cx, input: RenameIn) -> Done {
        let slot = cx.book_v3(&input.book)?;
        name_ok(&input.name)?;
        let id: TimelineViewId = pid("timeline view", &input.view)?;
        let name = input.name.trim().to_owned();
        let replaced = rec(CollectionV3::TimelineViews, &id).at(["name"]);
        let ((fields, expected), before) = cx.write_book_v3(&slot, Replaces::records([replaced]), move |tx| {
            let tv = view(&tx.view(), id.as_str())?;
            tx.view().timeline_field_restore_state(&id, &TimelineFieldV3::Name)?;
            if tv.name == name { return Ok((vec![], frontiers_hex(&tx.view().state_frontiers()))); }
            tx.timeline_view(&id)?.name(&name)?;
            Ok((vec![Field::Name], frontiers_hex(&tx.view().state_frontiers())))
        })?;
        finish(cx, &slot, input.view, fields, UndoExtra::default(), before, expected)
    }
}
op! {
    ViewSetLayerName = "timeline_view.set_layer_name", Write, Book,
    "Set or clear the custom label of one 0-based ruler layer in a timeline view without replacing sibling fields.",
    fn(cx, input: LayerNameIn) -> Done {
        let slot = cx.book_v3(&input.book)?;
        let id: TimelineViewId = pid("timeline view", &input.view)?;
        let layer = input.layer;
        let layer_key = layer.to_string();
        let next = input
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        // A name beyond the ruler's layers may still be taken away.
        layer_ok(layer, next.is_none())?;
        let replaced = rec(CollectionV3::TimelineViews, &id).at(["layer_names", layer_key.as_str()]);
        let ((fields, expected), before) = cx.write_book_v3(&slot, Replaces::records([replaced]), move |tx| {
            let tv = view(&tx.view(), id.as_str())?;
            tx.view().timeline_field_restore_state(&id, &TimelineFieldV3::LayerName(layer))?;
            if tv.layer_names.get(&layer).cloned() == next {
                return Ok((vec![], frontiers_hex(&tx.view().state_frontiers())));
            }
            tx.timeline_view(&id)?.set_layer_name(layer, next.as_deref())?;
            Ok((vec![Field::LayerName { layer }], frontiers_hex(&tx.view().state_frontiers())))
        })?;
        finish(cx, &slot, input.view, fields, UndoExtra::default(), before, expected)
    }
}
op! {
    ViewSetLaneHidden = "timeline_view.set_lane_hidden", Write, Book,
    "Hide or restore one lane in this timeline view alone without affecting the entry or other views. Hiding takes off places only this lane gave and saves the scale order of what is hung on it back to the memberships' manual order when it leaves its last live view; restoring places its unplaced members at the scale's end. One undo takes it all back.",
    fn(cx, input: LaneHiddenIn) -> Done {
        let slot = cx.book_v3(&input.book)?;
        let id: TimelineViewId = pid("timeline view", &input.view)?;
        let lane: EntryId = pid("lane", &input.lane)?;
        let hidden = input.hidden;
        let replaced = rec(CollectionV3::TimelineViews, &id).at(["hidden_lanes", lane.as_str()]);
        let ((fields, extra, expected), before) = cx.write_book_v3(&slot, Replaces::records([replaced]), move |tx| {
            let v = tx.view();
            let tv = view(&v, id.as_str())?;
            v.timeline_field_restore_state(&id, &TimelineFieldV3::HiddenLane(lane.clone()))?;
            let already_hidden = tv.hidden_lanes.contains(&lane);
            if already_hidden == hidden {
                return Ok((vec![], UndoExtra::default(), frontiers_hex(&tx.view().state_frontiers())));
            }
            let entries = v.entries_map();
            let templates = v.templates_map();
            let ms = v.memberships_raw();
            let snapshot = v.structure_snapshot();
            let mut bound = tv.clone();
            if hidden {
                m::check_timeline_lane(&tv, &lane, &entries)?;
                bound.hidden_lanes.insert(lane.clone());
                // A place only this lane gave goes with it
                // (`V3-TIMELINE-PLACEMENT-IN-LANE`); one another stored lane of
                // this view still gives stays.
                let prune: Vec<EntryId> =
                    m::effective_timeline_placements(&tv, &ms, &entries, &templates)
                        .into_iter()
                        .map(|p| p.entry)
                        .filter(|entry| !m::is_on_stored_view_lane(&bound, entry, &ms, &entries))
                        .collect();
                let writebacks = super::exit_writebacks(
                    &snapshot,
                    &tv,
                    std::iter::once(lane.clone()),
                    &super::lanes_elsewhere(&v, &id, &entries),
                )?;
                let mut fields = vec![Field::HiddenLane {
                    lane: lane.to_string(),
                }];
                fields.extend(prune.iter().map(|entry| Field::Placement {
                    entry: entry.to_string(),
                }));
                for field in &fields {
                    v.timeline_field_restore_state(&id, &field.key()?)?;
                }
                for (host, wb) in &writebacks {
                    for (member, _) in &wb.member_pos {
                        v.membership_pos_restore_state(host, member)?;
                    }
                }
                {
                    let w = tx.timeline_view(&id)?;
                    w.set_lane_hidden(&lane, true)?;
                    for entry in &prune {
                        w.remove_placement(entry)?;
                    }
                }
                let mut membership_pos = Vec::new();
                for (host, wb) in writebacks {
                    for (member, pos) in wb.member_pos {
                        tx.restore_membership_pos(
                            &host,
                            &member,
                            Some(&loro::LoroValue::from(pos.as_str())),
                        )?;
                        membership_pos.push((host.to_string(), member.to_string()));
                    }
                }
                Ok((
                    fields,
                    UndoExtra { membership_pos },
                    frontiers_hex(&tx.view().state_frontiers()),
                ))
            } else {
                bound.hidden_lanes.remove(&lane);
                // If the lane is live in this view's bound level again, place
                // any member not yet on the scale at its end
                // (`VIEW-LANE-MEMBERS-PLACED`).
                let mut unplaced = Vec::new();
                if m::is_view_lane(&bound, &lane, &entries) {
                    let mut seen = BTreeSet::new();
                    for item in snapshot.lane_members_order(&lane) {
                        if seen.insert(item.id.clone())
                            && v.timeline_field_snapshot(
                                &id,
                                &TimelineFieldV3::Placement(item.id.clone()),
                            )?
                            .is_none()
                        {
                            unplaced.push(item.id.clone());
                        }
                    }
                }
                let mut fields = vec![Field::HiddenLane {
                    lane: lane.to_string(),
                }];
                fields.extend(unplaced.iter().map(|entry| Field::Placement {
                    entry: entry.to_string(),
                }));
                for field in &fields {
                    v.timeline_field_restore_state(&id, &field.key()?)?;
                }
                let scales = Scales::read(&v);
                tx.timeline_view(&id)?.set_lane_hidden(&lane, false)?;
                settle(tx, &scales, &id, &unplaced, &mut fields)?;
                Ok((
                    fields,
                    UndoExtra::default(),
                    frontiers_hex(&tx.view().state_frontiers()),
                ))
            }
        })?;
        finish(cx, &slot, input.view, fields, extra, before, expected)
    }
}
op! {
    ViewRestoreHiddenLanes = "timeline_view.restore_hidden_lanes", Write, Book,
    "Unhide every hidden lane in a timeline view and place any unplaced live members at the scale's end in one undo step.",
    fn(cx, input: RestoreHiddenLanesIn) -> Done {
        let slot = cx.book_v3(&input.book)?;
        let id: TimelineViewId = pid("timeline view", &input.view)?;
        let replaced = rec(CollectionV3::TimelineViews, &id).at(["hidden_lanes"]);
        let ((fields, expected), before) =
            cx.write_book_v3(&slot, Replaces::records([replaced]), move |tx| {
                let v = tx.view();
                let tv = view(&v, id.as_str())?;
                if tv.hidden_lanes.is_empty() {
                    return Ok((vec![], frontiers_hex(&tx.view().state_frontiers())));
                }
                let lanes: Vec<EntryId> = tv.hidden_lanes.iter().cloned().collect();
                let snapshot = v.structure_snapshot();
                let mut bound = tv.clone();
                bound.hidden_lanes.clear();
                let restored_live_lanes: Vec<EntryId> = v
                    .timeline_view_lanes(&bound)
                    .into_iter()
                    .filter(|lane| tv.hidden_lanes.contains(lane))
                    .collect();
                let mut unplaced = Vec::new();
                let mut seen = BTreeSet::new();
                for lane in &restored_live_lanes {
                    for item in snapshot.lane_members_order(lane) {
                        if seen.insert(item.id.clone())
                            && v.timeline_field_snapshot(
                                &id,
                                &TimelineFieldV3::Placement(item.id.clone()),
                            )?
                            .is_none()
                        {
                            unplaced.push(item.id.clone());
                        }
                    }
                }
                let mut fields: Vec<Field> = lanes
                    .iter()
                    .map(|lane| Field::HiddenLane {
                        lane: lane.to_string(),
                    })
                    .collect();
                fields.extend(unplaced.iter().map(|entry| Field::Placement {
                    entry: entry.to_string(),
                }));
                for field in &fields {
                    v.timeline_field_restore_state(&id, &field.key()?)?;
                }
                let scales = Scales::read(&v);
                {
                    let w = tx.timeline_view(&id)?;
                    for lane in &lanes {
                        w.set_lane_hidden(lane, false)?;
                    }
                }
                settle(tx, &scales, &id, &unplaced, &mut fields)?;
                Ok((fields, frontiers_hex(&tx.view().state_frontiers())))
            })?;
        finish(
            cx,
            &slot,
            input.view,
            fields,
            UndoExtra::default(),
            before,
            expected,
        )
    }
}
op! {
    ViewSetLevel = "timeline_view.set_level", Write, Book,
    "Bind a view to a level (「泳道来自」): its lanes become the entries living in that level, in the left column's order, whether or not they take entries from elsewhere. What is hung on the new lanes and not yet on this view's scale is placed at its end; places only the old lanes gave are taken off; a lane leaving its last live view saves the scale order of what is hung on it back to the memberships' manual order. One undo takes it all back.",
    fn(cx, input: LevelIn) -> Done {
        let slot = cx.book_v3(&input.book)?;
        let id: TimelineViewId = pid("timeline view", &input.view)?;
        let level: EntryId = pid("level", &input.level)?;
        // The binding; the places it adds or takes off and the order the
        // old lanes write back are planned below, in the same job.
        let replaced = rec(CollectionV3::TimelineViews, &id).at(["level"]);
        let ((fields, extra, expected), before) = cx.write_book_v3(&slot, Replaces::records([replaced]), move |tx| {
            let v = tx.view();
            let tv = view(&v, id.as_str())?;
            v.timeline_field_restore_state(&id, &TimelineFieldV3::Level)?;
            if tv.level.as_ref() == Some(&level) {
                return Ok((vec![], UndoExtra::default(), frontiers_hex(&tx.view().state_frontiers())));
            }
            let entries = v.entries_map();
            let templates = v.templates_map();
            let ms = v.memberships_raw();
            m::check_view_level(&level, &entries)?;
            let mut bound = tv.clone();
            bound.level = Some(level.clone());
            let cleared_hidden: Vec<EntryId> = bound.hidden_lanes.iter().cloned().collect();
            bound.hidden_lanes.clear();
            let new_lanes = v.timeline_view_lanes(&bound);
            let new_set: BTreeSet<EntryId> = new_lanes.iter().cloned().collect();
            let snapshot = v.structure_snapshot();
            // What is hung on the new lanes and has no place here yet goes
            // to the scale's end, lane by lane (`VIEW-LANE-MEMBERS-PLACED`).
            let mut unplaced = Vec::new();
            let mut seen = BTreeSet::new();
            for lane in &new_lanes {
                for item in snapshot.lane_members_order(lane) {
                    if seen.insert(item.id.clone())
                        && v.timeline_field_snapshot(&id, &TimelineFieldV3::Placement(item.id.clone()))?.is_none()
                    {
                        unplaced.push(item.id.clone());
                    }
                }
            }
            // A place only the old lanes gave goes with them
            // (`V3-TIMELINE-PLACEMENT-IN-LANE`); one a lane of the new level
            // still gives, in Recently Deleted or not, stays.
            let prune: Vec<EntryId> = m::effective_timeline_placements(&tv, &ms, &entries, &templates)
                .into_iter()
                .map(|p| p.entry)
                .filter(|entry| !m::is_on_stored_view_lane(&bound, entry, &ms, &entries))
                .collect();
            let writebacks = super::exit_writebacks(
                &snapshot,
                &tv,
                m::view_lane_ids(&tv, &entries).into_iter().filter(|l| !new_set.contains(l)),
                &super::lanes_elsewhere(&v, &id, &entries),
            )?;
            let mut fields = vec![Field::Level];
            fields.extend(
                cleared_hidden
                    .iter()
                    .map(|lane| Field::HiddenLane {
                        lane: lane.to_string(),
                    }),
            );
            fields.extend(unplaced.iter().chain(&prune).map(|entry| Field::Placement { entry: entry.to_string() }));
            for field in &fields {
                v.timeline_field_restore_state(&id, &field.key()?)?;
            }
            for (lane, wb) in &writebacks {
                for (member, _) in &wb.member_pos {
                    v.membership_pos_restore_state(lane, member)?;
                }
            }
            let scales = Scales::read(&v);
            {
                let w = tx.timeline_view(&id)?;
                w.level(Some(&level))?;
                for lane in &cleared_hidden {
                    w.set_lane_hidden(lane, false)?;
                }
                for entry in &prune {
                    w.remove_placement(entry)?;
                }
            }
            settle(tx, &scales, &id, &unplaced, &mut fields)?;
            let mut membership_pos = Vec::new();
            for (lane, wb) in writebacks {
                for (member, pos) in wb.member_pos {
                    tx.restore_membership_pos(
                        &lane,
                        &member,
                        Some(&loro::LoroValue::from(pos.as_str())),
                    )?;
                    membership_pos.push((lane.to_string(), member.to_string()));
                }
            }
            Ok((
                fields,
                UndoExtra { membership_pos },
                frontiers_hex(&tx.view().state_frontiers()),
            ))
        })?;
        finish(cx, &slot, input.view, fields, extra, before, expected)
    }
}
op! {
    RestoreFields = "timeline_view.restore_fields", Write, Book,
    "Restore selected stored timeline fields for undo or redo without replacing the rest of a view.",
    fn(cx, input: RestoreFieldsIn) -> Done {
        let slot = cx.book_v3(&input.book)?;
        let id: TimelineViewId = pid("timeline view", &input.view)?;
        if !input.at.bytes().all(|b| b.is_ascii_hexdigit()) || !input.expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(WsError::invalid("frontiers: not hex"));
        }
        let at = frontiers_from_hex(&input.at)?;
        let expected = frontiers_from_hex(&input.expected)?;
        let keys: Vec<_> = input.fields.iter().map(Field::key).collect::<Result<_>>()?;
        let unique: BTreeSet<_> = keys.iter().cloned().collect();
        if unique.len() != keys.len() {
            return Err(WsError::invalid("duplicate timeline fields"));
        }
        let copy = cx.workspace().library().load_copy_at(&format!("book:{}", slot.book), &at)?;
        let old = dr_doc::v3::BorrowedBookV3::new(&copy, &slot.book)?;
        let old = old.view();
        let expected_copy = cx.workspace().library().load_copy_at(&format!("book:{}", slot.book), &expected)?;
        let expected = dr_doc::v3::BorrowedBookV3::new(&expected_copy, &slot.book)?;
        let expected = expected.view();
        let mut pairs = Vec::new();
        for (field, key) in input.fields.into_iter().zip(keys) {
            // What a place taken off the scale held, for the step before.
            let (_, there, held) = old.timeline_field_restore_state(&id, &key)?;
            let value = old.timeline_field_snapshot(&id, &key)?;
            let want = expected.timeline_field_restore_state(&id, &key)?;
            pairs.push((field, key, value, held.filter(|_| !there), want));
        }
        let mut mpos_pairs = Vec::new();
        for (host_s, member_s) in &input.membership_pos {
            let host_id: EntryId = pid("host", host_s)?;
            let member_id: EntryId = pid("member", member_s)?;
            let old_pos = old.membership_pos_restore_state(&host_id, &member_id)?;
            let exp_pos = expected.membership_pos_restore_state(&host_id, &member_id)?;
            mpos_pairs.push((host_id, member_id, old_pos, exp_pos));
        }
        // An inverse compares every selected field itself, below.
        let ((fields, mpos_receipt, kept, expected), before) = cx.write_book_v3(&slot, Replaces::nothing(), move |tx| {
            let v = tx.view();
            // A field written again since stays; the others go back.
            let (all, all_mpos) = (pairs.len(), mpos_pairs.len());
            let mut same = Vec::new();
            for pair in pairs {
                if v.timeline_field_restore_state(&id, &pair.1)? == pair.4 {
                    same.push(pair);
                }
            }
            let pairs = same;
            let mut same = Vec::new();
            for pair in mpos_pairs {
                if v.membership_pos_restore_state(&pair.0, &pair.1)? == pair.3 {
                    same.push(pair);
                }
            }
            let mpos_pairs = same;
            let kept = pairs.len() < all || mpos_pairs.len() < all_mpos;
            // All historical/current paths and retained state pass before
            // any write. Independent fields remain outside this inverse.
            {
                let w = tx.timeline_view(&id)?;
                for (_, key, value, held, _) in &pairs {
                    if let Some(held) = held {
                        w.restore_hidden(key, held)?;
                    }
                    w.restore_field(key, value.as_ref())?;
                }
            }
            for (host_id, member_id, old_pos, _) in &mpos_pairs {
                if old_pos.0 {
                    tx.restore_membership_pos(host_id, member_id, old_pos.1.as_ref())?;
                }
            }
            let mpos: Vec<_> = mpos_pairs
                .into_iter()
                .map(|(host, member, _, _)| (host.to_string(), member.to_string()))
                .collect();
            Ok((pairs.into_iter().map(|(field, ..)| field).collect::<Vec<_>>(), mpos, kept, frontiers_hex(&tx.view().state_frontiers())))
        })?;
        if kept {
            cx.undo_kept();
        }
        finish(
            cx,
            &slot,
            input.view,
            fields,
            UndoExtra {
                membership_pos: mpos_receipt,
            },
            before,
            expected,
        )
    }
}
