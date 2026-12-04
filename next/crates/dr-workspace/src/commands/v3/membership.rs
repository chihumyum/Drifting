use super::*;
mod restore;
pub use restore::{MembershipRestore, RestoreIn};
pub(crate) fn register(r: &mut Registry) {
    r.add::<MembershipList>()
        .add::<MembershipAdd>()
        .add::<MembershipRemove>()
        .add::<MembershipPrimary>()
        .add::<MembershipRestore>();
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct In {
    pub book: String,
    pub host: String,
    pub member: String,
}
op! {
    MembershipList="membership.list",Read,Shared,"List valid memberships in a book.",fn(cx,input:BookIn)->Vec<types::Membership> {
        let s = cx.book_v3(&input.book)?;
        convert(s.reader_v3.view().memberships())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct AddIn {
    #[serde(flatten)]
    pub target: In,
    #[serde(default)]
    pub pos: Option<String>,
    /// Move an existing membership from this host in the same commit.
    #[serde(default)]
    #[schemars(skip)]
    pub from_host: Option<String>,
    /// Reorder this existing membership beside another one on the same host.
    #[serde(default)]
    #[schemars(skip)]
    pub order: Option<MembershipOrder>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MembershipOrder {
    pub anchor: String,
    #[serde(default)]
    pub after: bool,
}
op! {
    MembershipAdd="membership.add",Write,Book,"Add or order a membership without moving its residence.",fn(cx,input:AddIn)->Done {
        add(cx, input)
    }
}
/// The live views `host` is a lane of: it lives in the level each binds
/// (`V3-TIMELINE-LANES-FROM-LEVEL`).
pub(super) fn live_views_with_lane(v: &BookViewV3<'_>, host: &EntryId) -> Vec<m::TimelineView> {
    let entries = v.entries_map();
    v.timeline_views_raw()
        .into_iter()
        .filter(|tv| !tv.is_trashed() && m::is_view_lane(tv, host, &entries))
        .collect()
}

/// Whether hanging an entry on `lane` from the bottom panel turns the lane's
/// own 「收别处的条目」 on: it is a lane of a live view and takes nothing
/// from elsewhere yet. A lane is drawn whatever its switch; hanging the first
/// card on it turns the switch on (2026-12-04 作者定：视图绑一个层级).
pub(super) fn lane_takes_nothing_yet(
    v: &BookViewV3<'_>,
    lane: &EntryId,
    entries: &BTreeMap<EntryId, m::Entry>,
    templates: &BTreeMap<EntryTemplateId, m::EntryTemplate>,
) -> bool {
    entries
        .get(lane)
        .is_some_and(|e| !e.accepts_members(templates))
        && !live_views_with_lane(v, lane).is_empty()
}

/// [`lane_takes_nothing_yet`]'s switch, turned on in a planned graph: the
/// lane's own override, its other overrides as they are.
pub(super) fn turn_accept_on(entries: &mut BTreeMap<EntryId, m::Entry>, lane: &EntryId) {
    if let Some(e) = entries.get_mut(lane) {
        e.overrides.get_or_insert_with(Default::default).accept = Some(true);
    }
}

/// Gives every entry hung on `lane` (while it takes entries from elsewhere)
/// a position at the end of the scale of each live view `lane` is in, where
/// it has none yet (`VIEW-LANE-MEMBERS-PLACED`), in the memberships' manual
/// order. What only lives under `lane` is not on it (DV, 2026-11-16). Reads
/// the document as it is inside the write `t`. Returns the views written.
pub(super) fn place_unplaced_lane_entries(
    t: &mut dr_doc::v3::BookTxnV3<'_>,
    lane: &EntryId,
) -> Result<Vec<TimelineViewId>> {
    let placed = place_unplaced_lane_members(t, lane)?;
    let mut views: Vec<TimelineViewId> = Vec::new();
    for (view, _) in placed {
        if !views.contains(&view) {
            views.push(view);
        }
    }
    Ok(views)
}

/// [`place_unplaced_lane_entries`], returning each `(view, entry)` written.
pub(super) fn place_unplaced_lane_members(
    t: &mut dr_doc::v3::BookTxnV3<'_>,
    lane: &EntryId,
) -> Result<Vec<(TimelineViewId, EntryId)>> {
    let v = t.view();
    let graph = v.graph();
    let Some(entry) = graph
        .entries
        .get(lane)
        .filter(|_| m::is_entry_live(lane, &graph.entries))
    else {
        return Ok(Vec::new());
    };
    let mut items: Vec<EntryId> = Vec::new();
    if entry.accepts_members(&graph.templates) {
        let mut members: Vec<m::Membership> = graph
            .memberships
            .iter()
            .filter(|ms| &ms.host == lane && m::is_entry_live(&ms.member, &graph.entries))
            .cloned()
            .collect();
        m::sort_memberships_by_member(&mut members);
        items.extend(members.into_iter().map(|ms| ms.member));
    }
    let mut seen = BTreeSet::new();
    items.retain(|id| seen.insert(id.clone()));
    let mut written = Vec::new();
    for tv in live_views_with_lane(&v, lane) {
        let mut at = m::timeline_scale_end(&m::effective_timeline_placements(
            &tv,
            &graph.memberships,
            &graph.entries,
            &graph.templates,
        ));
        for item in &items {
            if v.timeline_placement_snapshot(&tv.id, item)?.is_none() {
                t.timeline_view(&tv.id)?.put_placement(item, at, None)?;
                at += m::PLACEMENT_STEP;
                written.push((tv.id.clone(), item.clone()));
            }
        }
    }
    Ok(written)
}

fn add(cx: &Cx<'_>, input: AddIn) -> Result<Done> {
    // `from_host` and `order` are the workspace UI's drag (T9): hidden from
    // the Agent's and MCP's schema and refused for any other caller before
    // anything is read, so their contract stays what it was.
    if (input.order.is_some() || input.from_host.is_some())
        && !matches!(cx.actor(), crate::Actor::User)
    {
        return Err(WsError::invalid(
            "drag order and transfer are workspace UI operations",
        ));
    }
    let s = cx.book_v3(&input.target.book)?;
    let v = s.reader_v3.view();
    let host = live(&v, &input.target.host)?.id;
    let member = live(&v, &input.target.member)?.id;
    let before = v.graph();
    m::check_membership(&host, &member, &before.entries, &before.templates)?;
    if let Some(order) = input.order {
        if input.pos.is_some() || input.from_host.is_some() {
            return Err(WsError::invalid(
                "ordering beside a membership cannot set a position or transfer it",
            ));
        }
        return reorder(cx, &s, &v, &host, &member, order);
    }
    if let Some(from) = input.from_host.as_deref() {
        return transfer(cx, &s, &v, from, &host, &member);
    }
    let k = m::Membership::key(&host, &member);
    if !live_views_with_lane(&v, &host).is_empty() {
        // When `host` is in at least one live view, `pos` is neither read nor
        // written, and `member` is placed at scale end in every live view
        // containing `host` where it has no stored placement yet
        // (`VIEW-LANE-MEMBERS-PLACED`, `kernel-v5.md` §4).
        let book_id = input.target.book;
        let (receipt, at) = cx.write_book_v3(&s, Replaces::nothing(), move |t| {
            let v = t.view();
            let host = live(&v, &input.target.host)?.id;
            let member = live(&v, &input.target.member)?.id;
            let before = v.graph();
            m::check_membership(&host, &member, &before.entries, &before.templates)?;
            let key = m::Membership::key(&host, &member);
            let had_membership = v.map_snapshot(CollectionV3::Memberships, &key).is_some();
            let mut auto_views = Vec::new();
            for tv in live_views_with_lane(&v, &host) {
                if v.timeline_placement_snapshot(&tv.id, &member)?.is_none() {
                    let end = m::timeline_scale_end(&m::effective_timeline_placements(
                        &tv,
                        &before.memberships,
                        &before.entries,
                        &before.templates,
                    ));
                    auto_views.push((tv.id, end));
                }
            }
            if had_membership && auto_views.is_empty() {
                return Ok(None);
            }
            if !had_membership {
                v.check_membership_snapshot_restore(&host, &member)?;
                let mut ms = before.memberships.clone();
                ms.retain(|m| m.host != host || m.member != member);
                ms.push(m::Membership {
                    host: host.clone(),
                    member: member.clone(),
                    pos: None,
                    created_at: Some(now()),
                });
                changes_ok(
                    &before,
                    &BookGraphV3 {
                        memberships: ms,
                        ..before.clone()
                    },
                )?;
            }
            for (vid, _) in &auto_views {
                v.check_timeline_placement_restore(vid, &member)?;
            }
            if !had_membership {
                t.put_membership(&host, &member, None, Some(now()))?;
            }
            for (vid, end) in &auto_views {
                t.timeline_view(vid)?.put_placement(&member, *end, None)?;
            }
            Ok(Some(RestoreIn {
                book: book_id,
                host: host.to_string(),
                member: member.to_string(),
                at: String::new(),
                expected: frontiers_hex(&t.view().state_frontiers()),
                membership: !had_membership,
                primary: false,
                views: auto_views
                    .into_iter()
                    .map(|(vid, _)| vid.to_string())
                    .collect(),
                memberships: Vec::new(),
                placements: Vec::new(),
                accept: Vec::new(),
            }))
        })?;
        if let Some(mut receipt) = receipt {
            receipt.at = frontiers_hex(&at);
            cx.undo_with(Invocation::new("membership.restore", receipt));
            cx.effect(EffectAction::Updated, "membership", &k, None);
        } else {
            cx.undo_nothing();
        }
        return Ok(Done { id: k });
    }
    let mut ms = before.memberships.clone();
    let existing = ms
        .iter()
        .find(|m| m.host == host && m.member == member)
        .cloned();
    if existing.is_some() && input.pos.is_none() {
        cx.undo_nothing();
        return Ok(Done { id: k });
    }
    let pos = input.pos.map(convert).transpose()?;
    // An existing membership has its order replaced; a new one replaces
    // nothing.
    let replaced = Replaces::records(existing.iter().map(|_| rec(CollectionV3::Memberships, &k)));
    let created = existing.and_then(|m| m.created_at).or_else(|| Some(now()));
    ms.retain(|m| m.host != host || m.member != member);
    ms.push(m::Membership {
        host: host.clone(),
        member: member.clone(),
        pos: pos.clone(),
        created_at: created,
    });
    let after = BookGraphV3 {
        memberships: ms,
        ..before.clone()
    };
    changes_ok(&before, &after)?;
    let (_, at) = cx.write_book_v3(&s, replaced, move |t| {
        t.put_membership(&host, &member, pos.as_ref(), created)?;
        Ok(())
    })?;
    undo(cx, &s, &at, vec![key("memberships", &k)]);
    cx.effect(EffectAction::Updated, "membership", &k, None);
    Ok(Done { id: k })
}
/// A drag order beside `order.anchor` among what is hung on `host` (T9):
/// along the scale of the first view `host` is a lane in, otherwise in the
/// memberships' manual order. Its undo (`membership.restore`) brings back
/// only the placements or membership records this write changed.
fn reorder(
    cx: &Cx<'_>,
    slot: &BookSlot,
    v: &BookViewV3<'_>,
    host: &EntryId,
    member: &EntryId,
    order: MembershipOrder,
) -> Result<Done> {
    use dr_model::pos::PosKey;

    let anchor: EntryId = pid("order.anchor", &order.anchor)?;
    let current = v.memberships_of_host(host);
    let member_key = m::Membership::key(host, member);
    if anchor == *member
        || !current.iter().any(|m| &m.member == member)
        || !current.iter().any(|m| m.member == anchor)
    {
        return Err(WsError::invalid(
            "two different existing memberships are needed to reorder",
        ));
    }
    let receipt = |at: &loro::Frontiers, expected: String| RestoreIn {
        book: slot.book.to_string(),
        host: host.to_string(),
        member: member.to_string(),
        at: frontiers_hex(at),
        expected,
        membership: false,
        primary: false,
        views: Vec::new(),
        memberships: Vec::new(),
        placements: Vec::new(),
        accept: Vec::new(),
    };
    if let Some(view) = live_views_with_lane(v, host).into_iter().next() {
        let Some(writes) = scale_order(&view, &current, member, &anchor, order.after)? else {
            cx.undo_nothing();
            return Ok(Done { id: member_key });
        };
        for (entry, _, _) in &writes {
            v.check_timeline_placement_restore(&view.id, entry)?;
        }
        let replaced = Replaces::records(writes.iter().map(|(entry, _, _)| {
            rec(CollectionV3::TimelineViews, &view.id).at(["placements", entry.as_str()])
        }));
        let moved: Vec<EntryId> = writes.iter().map(|(entry, _, _)| entry.clone()).collect();
        let view_id = view.id.clone();
        let (expected, at) = cx.write_book_v3(slot, replaced, move |t| {
            {
                let w = t.timeline_view(&view_id)?;
                for (entry, at, span) in &writes {
                    w.put_placement(entry, *at, *span)?;
                }
            }
            Ok(frontiers_hex(&t.view().state_frontiers()))
        })?;
        cx.undo_with(Invocation::new(
            "membership.restore",
            RestoreIn {
                views: vec![view.id.to_string()],
                placements: moved
                    .iter()
                    .filter(|entry| *entry != member)
                    .map(|entry| (view.id.to_string(), entry.to_string()))
                    .collect(),
                ..receipt(&at, expected)
            },
        ));
        for entry in &moved {
            cx.effect(EffectAction::Moved, "entry", entry.as_str(), None);
        }
        return Ok(Done { id: member_key });
    }

    let mut ordered = current;
    let from = ordered
        .iter()
        .position(|m| &m.member == member)
        .expect("checked");
    let moved = ordered.remove(from);
    let at = ordered
        .iter()
        .position(|m| m.member == anchor)
        .expect("checked")
        + usize::from(order.after);
    if from == at {
        cx.undo_nothing();
        return Ok(Done { id: member_key });
    }
    let left = at.checked_sub(1).map(|i| &ordered[i]);
    let right = ordered.get(at);
    let between = left
        .is_none_or(|m| m.pos.is_some())
        .then(|| {
            PosKey::between(
                left.and_then(|m| m.pos.as_ref()),
                right.and_then(|m| m.pos.as_ref()),
            )
            .ok()
        })
        .flatten();
    let edits = if let Some(pos) = between {
        vec![m::Membership {
            pos: Some(pos),
            ..moved
        }]
    } else {
        // Tied or missing keys leave no gap. Give the host's list explicit
        // positions while keeping the relative order of the other members.
        ordered.insert(at, moved);
        let mut pos = PosKey::first();
        ordered
            .into_iter()
            .filter_map(|mut membership| {
                let next = pos.clone();
                pos = pos.after();
                if membership.pos.as_ref() == Some(&next) {
                    return None;
                }
                membership.pos = Some(next);
                Some(membership)
            })
            .collect()
    };
    for edit in &edits {
        v.check_membership_snapshot_restore(&edit.host, &edit.member)?;
    }
    let own = edits.iter().any(|m| &m.member == member);
    let others: Vec<(String, String)> = edits
        .iter()
        .filter(|m| &m.member != member)
        .map(|m| (m.host.to_string(), m.member.to_string()))
        .collect();
    let replaced = Replaces::records(edits.iter().map(|m| {
        rec(
            CollectionV3::Memberships,
            m::Membership::key(&m.host, &m.member),
        )
    }));
    let (expected, at) = cx.write_book_v3(slot, replaced, move |txn| {
        for m in edits {
            txn.put_membership(&m.host, &m.member, m.pos.as_ref(), m.created_at)?;
        }
        Ok(frontiers_hex(&txn.view().state_frontiers()))
    })?;
    cx.undo_with(Invocation::new(
        "membership.restore",
        RestoreIn {
            membership: own,
            memberships: others,
            ..receipt(&at, expected)
        },
    ));
    cx.effect(EffectAction::Moved, "membership", &member_key, None);
    Ok(Done { id: member_key })
}

/// An entry, where it is on a view's scale, and its span.
type ScalePosition = (EntryId, f64, Option<f64>);

/// What an order beside `anchor` writes on `view`'s scale: `member`'s new
/// position and anything it moves, each with its span; `None` when `member`
/// is there already. Between the two neighbours it goes to their midpoint;
/// after the last one (or before the first) it goes a card's drawn width and
/// [`m::PLACEMENT_GAP`] clear of it, so the two do not overlap as drawn.
/// When they are tied (or no number lies between them) it goes just after
/// the left one and what is tied after it moves up by the smallest steps
/// there are, in its order, so nothing shifts visibly (T9 review).
fn scale_order(
    view: &m::TimelineView,
    current: &[m::Membership],
    member: &EntryId,
    anchor: &EntryId,
    after: bool,
) -> Result<Option<Vec<ScalePosition>>> {
    let mut positions: Vec<ScalePosition> = current
        .iter()
        .filter_map(|entry| {
            let placement = view
                .placements
                .iter()
                .find(|p| p.entry == entry.member && p.at.is_finite())?;
            Some((entry.member.clone(), placement.at, placement.span))
        })
        .collect();
    // The order the lists read (`sort_ids_along_view`): ties by entry id.
    positions.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let old = positions.iter().position(|(entry, _, _)| entry == member);
    let span = old.and_then(|i| positions[i].2);
    positions.retain(|(entry, _, _)| entry != member);
    let slot = positions
        .iter()
        .position(|(entry, _, _)| entry == anchor)
        .ok_or_else(|| WsError::invalid("the anchor has no timeline placement"))?
        + usize::from(after);
    if old == Some(slot) {
        return Ok(None);
    }
    // How wide the view draws a card: its span, or the default one.
    let drawn = |span: Option<f64>| {
        span.filter(|s| s.is_finite() && *s >= 0.0)
            .unwrap_or(m::DEFAULT_PLACEMENT_SPAN)
    };
    let left = slot
        .checked_sub(1)
        .map(|i| (positions[i].1, positions[i].2));
    let right = positions.get(slot).map(|p| p.1);
    let mut writes = Vec::new();
    match (left, right) {
        (Some((a, _)), Some(b)) if a < b && a.midpoint(b) > a && a.midpoint(b) < b => {
            writes.push((member.clone(), a.midpoint(b), span));
        }
        (Some((a, _)), Some(_)) => {
            let mut last = a.next_up();
            writes.push((member.clone(), last, span));
            for (entry, at, span) in &positions[slot..] {
                if *at > last {
                    break;
                }
                last = last.next_up();
                writes.push((entry.clone(), last, *span));
            }
        }
        // Past either end the card stands clear of its neighbour as drawn,
        // with the same air as an entry placed at the end of the scale.
        (Some((a, a_span)), None) => {
            let at = a + drawn(a_span) + m::PLACEMENT_GAP;
            writes.push((member.clone(), at.max(a.next_up()), span));
        }
        (None, Some(b)) => {
            let at = b - drawn(span) - m::PLACEMENT_GAP;
            writes.push((member.clone(), at.min(b.next_down()), span));
        }
        (None, None) => unreachable!("there is an anchor"),
    }
    if writes.iter().any(|(_, at, _)| !at.is_finite()) {
        return Err(WsError::invalid("the scale has no room for this order"));
    }
    Ok(Some(writes))
}

/// The part of a transfer that leaves its old host. The destination is
/// already validated by the command. Preserve a scale position in every
/// view where the resulting membership still has a lane.
pub(super) struct Transfer {
    from: EntryId,
    member: EntryId,
    views: Vec<TimelineViewId>,
    clear_primary: bool,
}

impl Transfer {
    pub fn plan(v: &BookViewV3<'_>, source: &str, to: &EntryId, member: &EntryId) -> Result<Self> {
        let from = live(v, source)?.id;
        if &from == to
            || !v
                .memberships()
                .iter()
                .any(|m| m.host == from && &m.member == member)
        {
            return Err(WsError::invalid(
                "the old membership is no longer available",
            ));
        }
        v.check_membership_snapshot_restore(&from, member)?;
        let target_views = live_views_with_lane(v, to);
        let mut views = removals(v, &from, member);
        views.retain(|id| !target_views.iter().any(|tv| &tv.id == id));
        for view in &views {
            v.check_timeline_placement_restore(view, member)?;
        }
        let clear_primary = v
            .entry(member)
            .is_some_and(|entry| entry.primary.as_ref() == Some(&from));
        if clear_primary {
            v.check_primary_restore(member)?;
        }
        Ok(Self {
            from,
            member: member.clone(),
            views,
            clear_primary,
        })
    }

    pub fn remove_from(&self, memberships: &mut Vec<m::Membership>) {
        memberships.retain(|m| m.host != self.from || m.member != self.member);
    }

    pub fn replaced(&self) -> Vec<dr_doc::v3::RecordKeyV3> {
        let mut records = vec![rec(
            CollectionV3::Memberships,
            m::Membership::key(&self.from, &self.member),
        )];
        records.extend(self.views.iter().map(|view| {
            rec(CollectionV3::TimelineViews, view).at(["placements", self.member.as_str()])
        }));
        if self.clear_primary {
            records.push(rec(CollectionV3::Entries, &self.member).at(["primary"]));
        }
        records
    }

    /// The undo of the whole re-hang onto `to` (`joined`: the write added
    /// that membership; `placed`: other views where it wrote the member's
    /// position), as narrow as `membership.add`/`remove`'s: the old
    /// membership, the primary it cleared, the new membership and the
    /// member's placement in each view the write touched, nothing else of
    /// the entry or the views. `at` is filled in after the commit.
    pub fn receipt(
        &self,
        book: &BookId,
        to: &EntryId,
        joined: bool,
        placed: impl IntoIterator<Item = TimelineViewId>,
        expected: String,
    ) -> RestoreIn {
        let mut views: Vec<String> = Vec::new();
        for view in placed.into_iter().chain(self.views.iter().cloned()) {
            let view = view.to_string();
            if !views.contains(&view) {
                views.push(view);
            }
        }
        RestoreIn {
            book: book.to_string(),
            host: self.from.to_string(),
            member: self.member.to_string(),
            at: String::new(),
            expected,
            membership: true,
            primary: self.clear_primary,
            views,
            memberships: if joined {
                vec![(to.to_string(), self.member.to_string())]
            } else {
                Vec::new()
            },
            placements: Vec::new(),
            accept: Vec::new(),
        }
    }

    pub fn apply(self, t: &mut dr_doc::v3::BookTxnV3<'_>) -> Result<()> {
        t.remove_membership(&self.from, &self.member)?;
        if self.clear_primary {
            t.entries().entry(&self.member)?.primary(None)?;
        }
        for view in &self.views {
            t.timeline_view(view)?
                .restore_placement(&self.member, None)?;
        }
        Ok(())
    }
}

/// `membership.add { from_host }`: move `member`'s hang from `source` to
/// `host` in one commit. Planned once on the read (to name what it replaces)
/// and again against the live document in the write job, so a source
/// membership gone by then refuses the whole write.
fn transfer(
    cx: &Cx<'_>,
    s: &BookSlot,
    v: &BookViewV3<'_>,
    source: &str,
    host: &EntryId,
    member: &EntryId,
) -> Result<Done> {
    let replaced = Replaces::records(Transfer::plan(v, source, host, member)?.replaced());
    let name = m::Membership::key(host, member);
    let book = s.book.clone();
    let (source, host, member) = (source.to_owned(), host.clone(), member.clone());
    let (mut receipt, at) = cx.write_book_v3(s, replaced, move |t| {
        let v = t.view();
        let before = v.graph();
        m::check_membership(&host, &member, &before.entries, &before.templates)?;
        let transfer = Transfer::plan(&v, &source, &host, &member)?;
        let mut memberships = before.memberships.clone();
        transfer.remove_from(&mut memberships);
        let join = !memberships
            .iter()
            .any(|m| m.host == host && m.member == member);
        if join {
            v.check_membership_snapshot_restore(&host, &member)?;
            memberships.push(m::Membership {
                host: host.clone(),
                member: member.clone(),
                pos: None,
                created_at: Some(now()),
            });
        }
        changes_ok(
            &before,
            &BookGraphV3 {
                memberships,
                ..before.clone()
            },
        )?;
        let mut placed = Vec::new();
        for view in live_views_with_lane(&v, &host) {
            if v.timeline_placement_snapshot(&view.id, &member)?.is_none() {
                v.check_timeline_placement_restore(&view.id, &member)?;
                let at = m::timeline_scale_end(&m::effective_timeline_placements(
                    &view,
                    &before.memberships,
                    &before.entries,
                    &before.templates,
                ));
                placed.push((view.id, at));
            }
        }
        let receipt = transfer.receipt(
            &book,
            &host,
            join,
            placed.iter().map(|(id, _)| id.clone()),
            String::new(),
        );
        if join {
            t.put_membership(&host, &member, None, Some(now()))?;
        }
        for (view, at) in &placed {
            t.timeline_view(view)?.put_placement(&member, *at, None)?;
        }
        transfer.apply(t)?;
        Ok(RestoreIn {
            expected: frontiers_hex(&t.view().state_frontiers()),
            ..receipt
        })
    })?;
    receipt.at = frontiers_hex(&at);
    cx.undo_with(Invocation::new("membership.restore", receipt));
    cx.effect(EffectAction::Moved, "membership", &name, None);
    Ok(Done { id: name })
}

// Only remove a position this cancellation actually orphans. Read-side filters
// hide retained data; they must never become a global cleanup instruction.
pub(super) fn removals(
    v: &BookViewV3<'_>,
    host: &EntryId,
    member: &EntryId,
) -> Vec<TimelineViewId> {
    let ms = v.memberships_raw();
    if !ms.iter().any(|m| &m.host == host && &m.member == member) {
        return Vec::new();
    }
    let entries = v.entries_map();
    let templates = v.templates_map();
    // Living under a lane does not keep an entry on it (DV, 2026-11-16).
    v.timeline_views_raw()
        .into_iter()
        .filter(|tv| {
            !tv.is_trashed()
                && m::is_stored_view_lane(tv, host, &entries)
                && m::effective_timeline_placements(tv, &ms, &entries, &templates)
                    .iter()
                    .any(|p| &p.entry == member)
                && !ms.iter().any(|m| {
                    &m.member == member
                        && &m.host != host
                        && m::is_stored_view_lane(tv, &m.host, &entries)
                })
        })
        .map(|tv| tv.id)
        .collect()
}
op! {
    MembershipRemove="membership.remove",Write,Book,"Remove a membership and any timeline placements left without a lane.",fn(cx,input:In)->Done {
        let s = cx.book_v3(&input.book)?;
        let host: EntryId = pid("host", &input.host)?;
        let k = m::Membership::key(&host, &pid("member", &input.member)?);
        // The cancelled membership; what follows from it is planned below,
        // against the live document, in the same job.
        let removed = Replaces::record(CollectionV3::Memberships, &k);
        let (receipt, at) = cx.write_book_v3(&s, removed, move |t| {
            let v = t.view();
            let member = live(&v, &input.member)?;
            let views = removals(&v, &host, &member.id);
            // Inspect the actual root key before interpreting a filtered
            // snapshot as absent, including the primary-only/no-op cases.
            v.check_membership_snapshot_restore(&host, &member.id)?;
            let membership = v.map_snapshot(CollectionV3::Memberships, &m::Membership::key(&host, &member.id)).is_some();
            let primary = member.primary.as_ref() == Some(&host);
            if !membership && !primary { return Ok(None); }
            if primary { v.check_primary_restore(&member.id)?; }
            for view in &views { v.check_timeline_placement_restore(view, &member.id)?; }
            if membership { t.remove_membership(&host, &member.id)?; }
            if primary {
                t.entries().entry(&member.id)?.primary(None)?;
            }
            for view in &views {
                t.timeline_view(view)?.restore_placement(&member.id, None)?;
            }
            Ok(Some(RestoreIn {
                book: input.book, host: host.to_string(), member: member.id.to_string(),
                at: String::new(), expected: frontiers_hex(&t.view().state_frontiers()), membership, primary,
                views: views.into_iter().map(|v| v.to_string()).collect(),
                memberships: Vec::new(), placements: Vec::new(), accept: Vec::new(),
            }))
        })?;
        if let Some(mut receipt) = receipt {
            receipt.at = frontiers_hex(&at);
            cx.undo_with(Invocation::new("membership.restore", receipt));
            cx.effect(EffectAction::Detached, "membership", &k, None);
        } else {
            cx.undo_nothing();
        }
        Ok(Done { id: k })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PrimaryIn {
    pub book: String,
    pub member: String,
    pub host: Option<String>,
}
op! {
    MembershipPrimary="membership.primary",Write,Book,"Choose an existing membership as primary, or clear the primary membership.",fn(cx,input:PrimaryIn)->Done {
        let s = cx.book_v3(&input.book)?;
        let v = s.reader_v3.view();
        let member = live(&v, &input.member)?.id;
        let host: Option<EntryId> = input.host.as_deref().map(|s| pid("host", s)).transpose()?;
        if let Some(h) = &host
            && !v
                .memberships()
                .iter()
                .any(|m| &m.host == h && m.member == member)
        {
            return Err(WsError::invalid(
                "primary must name an existing valid membership",
            ));
        }
        let id = member.clone();
        let primary = rec(CollectionV3::Entries, &id).at(["primary"]);
        let (_, at) = cx.write_book_v3(&s, Replaces::records([primary]), move |t| {
            t.entries().entry(&member)?.primary(host.as_ref())?;
            Ok(())
        })?;
        undo(cx, &s, &at, vec![key("entries", &id)]);
        cx.effect(EffectAction::Updated, "entry", id.as_str(), None);
        Ok(Done { id: input.member })
    }
}
