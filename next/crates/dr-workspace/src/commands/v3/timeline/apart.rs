//! The cards of a lane never overlap (`VIEW-LANE-CARDS-APART`,
//! `kernel-v5.md` §4 「视图：刻度」): whatever a write puts on a scale, the
//! cards it runs into make way in the same commit, so one undo takes all of
//! it back. The rule itself is [`m::settle_timeline_cards`].
use super::*;

/// The cards of every live view before a write.
pub(in crate::commands::v3) struct Scales(BTreeMap<TimelineViewId, Scale>);

struct Scale {
    /// As stored.
    stored: Vec<m::TimelineCard<EntryId>>,
    /// Where the author sees each of them: apart, also where the book has
    /// stored an overlap.
    seen: BTreeMap<EntryId, f64>,
    /// Cards the write gives a place of its own.
    placed: BTreeSet<EntryId>,
}

impl Scales {
    pub fn read(v: &BookViewV3<'_>) -> Self {
        Self(
            cards(v)
                .into_iter()
                .map(|(view, stored)| {
                    let mut apart = stored.clone();
                    m::settle_timeline_cards(&mut apart, None);
                    let seen = apart.into_iter().map(|c| (c.id, c.at)).collect();
                    let placed = BTreeSet::new();
                    (
                        view,
                        Scale {
                            stored,
                            seen,
                            placed,
                        },
                    )
                })
                .collect(),
        )
    }

    /// `entry` goes where the write puts it in `view`, also when that is the
    /// number its record holds already.
    pub fn place(mut self, view: &TimelineViewId, entry: &EntryId) -> Self {
        if let Some(scale) = self.0.get_mut(view) {
            scale.placed.insert(entry.clone());
        }
        self
    }

    /// After the write: in every view whose cards it changed, let those that
    /// now run into each other make way, from where the author saw them.
    /// Returns each `(view, entry)` this moved, for the write's undo.
    pub fn settle(
        &self,
        t: &mut dr_doc::v3::BookTxnV3<'_>,
        moved: Option<m::MovedCard<'_, EntryId>>,
    ) -> Result<Vec<(TimelineViewId, EntryId)>> {
        let mut written = Vec::new();
        for (view, stored) in cards(&t.view()) {
            let before = self.0.get(&view);
            if before.is_some_and(|b| b.placed.is_empty() && b.stored == stored) {
                continue;
            }
            let mut apart = stored.clone();
            for card in &mut apart {
                let Some(before) = before.filter(|b| !b.placed.contains(&card.id)) else {
                    continue;
                };
                if let Some(seen) = before.seen.get(&card.id)
                    && before
                        .stored
                        .iter()
                        .any(|c| c.id == card.id && c.at == card.at)
                {
                    card.at = *seen;
                }
            }
            m::settle_timeline_cards(&mut apart, moved);
            for (card, was) in apart.iter().zip(&stored) {
                // A place kept in a form this version cannot bring back stays
                // as it is; the view draws it apart all the same.
                if card.at == was.at
                    || t.view()
                        .check_timeline_placement_restore(&view, &card.id)
                        .is_err()
                {
                    continue;
                }
                t.timeline_view(&view)?.move_placement(&card.id, card.at)?;
                written.push((view.clone(), card.id.clone()));
            }
        }
        Ok(written)
    }
}

fn cards(v: &BookViewV3<'_>) -> Vec<(TimelineViewId, Vec<m::TimelineCard<EntryId>>)> {
    let views: Vec<m::TimelineView> = v
        .timeline_views_raw()
        .into_iter()
        .filter(|tv| !tv.is_trashed())
        .collect();
    if views.is_empty() {
        return Vec::new();
    }
    let graph = v.graph();
    views
        .into_iter()
        .map(|tv| {
            let cards =
                m::timeline_view_cards(&tv, &graph.memberships, &graph.entries, &graph.templates);
            (tv.id, cards)
        })
        .collect()
}

/// The end of `view`'s scale as it is now, where the next card goes
/// (`VIEW-LANE-MEMBERS-PLACED`).
pub(in crate::commands::v3) fn scale_end(v: &BookViewV3<'_>, view: &TimelineViewId) -> Result<f64> {
    let tv = super::view(v, view.as_str())?;
    let graph = v.graph();
    Ok(m::timeline_scale_end(&m::settled_timeline_placements(
        &tv,
        &graph.memberships,
        &graph.entries,
        &graph.templates,
    )))
}

/// The restore keys of the views in `placed`, each once and none of `keys`
/// again.
pub(in crate::commands::v3) fn add_view_keys<'a>(
    keys: &mut Vec<history::Key>,
    placed: impl IntoIterator<Item = &'a (TimelineViewId, EntryId)>,
) {
    for (view, _) in placed {
        let k = key("timeline_views", view);
        if !keys
            .iter()
            .any(|x| x.collection == k.collection && x.id == k.id)
        {
            keys.push(k);
        }
    }
}
