//! Automatic entity links (自动链接, `kernel-v5.md` §16): in text other
//! writers put in, and in the links of comments and relation descriptions.
//!
//! **Which names.** Every live entry whose own 「自动链接」 is on
//! ([`dr_model::v3::Entry::auto_link`], off unless someone turned it on: a
//! new entry takes the default of the level it starts living in), its title
//! and its aliases. Where it lives, what it belongs to and its template do
//! not count; a name two of them claim is the earlier one's
//! (`V3-AUTOLINK-NAME-UNIQUE`).
//!
//! **The rule** is dr-text's matcher (`dr_text::autolink`) with the editor's
//! choices (`dr-editor`'s `entity_links.rs`), and [`plan`] is the one place
//! it is written down, for the editor too: those names, matched verbatim,
//! leftmost-longest, never a document's own entry.
//!
//! - A name already linked to its target all the way is left alone; one
//!   linked part of the way is linked whole (a split link heals).
//! - A shorter link of someone else lying inside the name gives way to the
//!   longer name.
//! - Someone else's link reaching outside the name, or covering exactly the
//!   name, is left alone with the name: the second is an old name another
//!   entity has taken since, and the text still means the one it links to.
//! - A link picked with @ (its value says `manual`) is never changed: the
//!   v3 writers ([`link_written_v3`], the editor's `protect_v3`) leave every
//!   link that is not a bare automatic one alone.
//!
//! **What a link shows as** is not this module's: the switches never touch
//! the text. An automatic link whose entry's switch is off, or any while the
//! author's setting is off, reads as ordinary text and shows again when it
//! is turned back on; a link picked with @ shows either way
//! ([`dr_model::v3::link_show`], the one rule every reader follows).
//!
//! **Turning a switch on links what is already written** ([`backfill`],
//! the author 2026-11-24): an entry's own 「自动链接」 going from off to on
//! (by itself, with its level's, by an undo or a restore), or the author's
//! setting going on (every entry whose switch is on). Whoever turned it on,
//! on this device; another device's switch arrives by sync and its links
//! with the text it linked. In the background, one write per prose document
//! and one for the book's comments and relation descriptions, never on the
//! author's undo, never in a document whose input method is composing.
//! The rule is [`plan_backfill`]: [`plan`]'s names and leftmost-longest
//! matching, only the names of the entries turned on, only where no link of
//! any kind covers a character yet, so every link already written stays as
//! it is, byte for byte. Turning a switch off rewrites nothing.
//!
//! **Text other writers put in.** A command links only names lying wholly
//! inside the text it wrote ([`link_written`]), in the same commit, so
//! undoing the command takes the links with the text. The editor links
//! whole paragraphs the author typed in because they are the author's; a
//! command's writer (an Agent, an import) has no business linking the
//! author's text around it (f4e-editor.md 「自动链接只链作者打的字」). A name
//! split across the written text and the text around it stays unlinked.
//! Whose writes get links: an Agent's, the Markdown mirror's and an
//! import's ([`links_for`]). Not the author's own commands (the author's
//! text is linked by the editor as they type), and not sync (the other
//! device linked its text already).
//!
//! The author's setting `editor.auto_entity_links` (on by default) governs
//! all of it: the shell passes it on with [`crate::Workspace::set_auto_links`].

use std::ops::Range;
use std::sync::Arc;

use dr_doc::prose::{Paragraph, ProseTxn};
use dr_model::DocId;
use dr_model::kind::EntityKind;
use dr_model::prose::EntityLink;
pub use dr_text::autolink::is_word_char;
use dr_text::autolink::{LinkMatcher, LinkName, LinkTarget};

use crate::Actor;
use crate::workspace::BookSlot;

pub mod backfill;

/// Whether text `actor` writes gets automatic links.
pub fn links_for(actor: &Actor) -> bool {
    matches!(actor, Actor::Agent { .. } | Actor::Mirror | Actor::Import)
}

pub fn matcher(book: &dr_doc::v3::BookViewV3<'_>, doc: &DocId) -> LinkMatcher<LinkTarget> {
    let own = match doc {
        DocId::Body(body) => body.entry().as_str(),
        _ => doc.entity_id(),
    };
    LinkMatcher::new(
        book_link_names_v3(book)
            .into_iter()
            .filter(|n| n.target.id != own),
    )
}
fn book_link_names_v3(v: &dr_doc::v3::BookViewV3<'_>) -> Vec<LinkName<LinkTarget>> {
    let ordered = v.entries();
    let entries: std::collections::BTreeMap<_, _> =
        ordered.iter().map(|e| (e.id.clone(), e.clone())).collect();
    let templates = v.templates_map();
    let names = dr_model::v3::AutolinkNames::of(&entries, &templates);
    let mut out = Vec::new();
    for e in ordered {
        if e.name_conflict.is_some() || !names.is_linked(&e.id) {
            continue;
        }
        let target = LinkTarget::new(EntityKind::Entry, e.id.as_str());
        for name in std::iter::once(e.title.clone()).chain(e.aliases(&templates)) {
            if !name.trim().is_empty() {
                out.push(LinkName::new(name, target.clone()));
            }
        }
    }
    out
}

/// Whether an index reference to entry `entry` counts as a link now
/// (`kernel-v5.md` §16, [`dr_model::v3::link_show`]): one picked with @
/// (`RefKind::Mention`) whatever the switches say, an automatic one
/// (`RefKind::Link`) while the author's setting `auto_links` and its entry's
/// own 「自动链接」 are on; neither when the entry is gone or not in the book
/// (`None`). Embeds are not links.
pub fn reference_counts(
    kind: dr_store::index::RefKind,
    entry: Option<dr_model::v3::LinkEntry>,
    auto_links: bool,
) -> bool {
    use dr_store::index::RefKind;
    let manual = match kind {
        RefKind::Link => false,
        RefKind::Mention => true,
        RefKind::Embed => return false,
    };
    dr_model::v3::link_show(manual, entry, auto_links) == dr_model::v3::LinkShow::Live
}

/// Every live entry's title and aliases, whatever its 「自动链接」: what the
/// prose @ picker lists (`kernel-v5.md` §16, as the pickers of comments and
/// relations do), the document's own entry left out by the caller.
pub fn book_mention_names_v3(v: &dr_doc::v3::BookViewV3<'_>) -> Vec<LinkName<LinkTarget>> {
    let graph = v.graph();
    let mut out = Vec::new();
    for e in graph.entries.values() {
        if e.is_trashed() {
            continue;
        }
        let target = LinkTarget::new(EntityKind::Entry, e.id.as_str());
        for name in std::iter::once(e.title.clone()).chain(e.aliases(&graph.templates)) {
            if !name.trim().is_empty() {
                out.push(LinkName::new(name, target.clone()));
            }
        }
    }
    out
}

impl crate::Workspace {
    /// [`book_mention_names_v3`] of `book`, read now.
    pub fn book_mention_names(&self, book: &str) -> crate::Result<Vec<LinkName<LinkTarget>>> {
        let book_id = dr_model::id::BookId::parse(book)
            .map_err(|e| crate::WsError::Invalid(e.to_string()))?;
        let slot = self.book_slot(&book_id)?;
        let id = slot.book.clone();
        Ok(slot
            .handle
            .read(move |d| {
                dr_doc::v3::BorrowedBookV3::new(d, &id)
                    .map(|b| book_mention_names_v3(&b.view()))
                    .unwrap_or_default()
            })
            .unwrap_or_else(|_| book_mention_names_v3(&slot.reader_v3.view())))
    }
}

pub type CachedLinkNames = Arc<Vec<LinkName<LinkTarget>>>;
pub type CachedLinkMatcher = Arc<LinkMatcher<LinkTarget>>;
pub(crate) type SlotLinkCache = (loro::Frontiers, CachedLinkNames, CachedLinkMatcher);

pub(crate) fn book_cache(slot: &BookSlot) -> SlotLinkCache {
    let now = slot.handle.doc().oplog_frontiers();
    let epoch = {
        let guard = crate::holder::lock(&slot.link_names);
        if let Some((cached_at, names, matcher)) = &guard.1
            && *cached_at == now
        {
            return (cached_at.clone(), names.clone(), matcher.clone());
        }
        guard.0
    };
    let book = slot.book.clone();
    let computed = slot
        .handle
        .read(move |d| {
            let frontiers = d.oplog_frontiers();
            let names = dr_doc::v3::BorrowedBookV3::new(d, &book)
                .map(|b| book_link_names_v3(&b.view()))
                .unwrap_or_default();
            let matcher = Arc::new(LinkMatcher::new(names.iter().cloned()));
            (frontiers, Arc::new(names), matcher)
        })
        .ok();
    if let Some((frontiers, names, matcher)) = computed {
        let mut guard = crate::holder::lock(&slot.link_names);
        if guard.0 == epoch {
            // The same epoch: no write that touches a name was delivered
            // since this read began (reads run between the holder's writes),
            // so a table another reader stored meanwhile (the backfill
            // worker, an editor) has these very names. Keep its `Arc`s, which
            // callers compare by pointer to skip work, and move it to what
            // was read; replacing it would make an unchanged table look new.
            if let Some((cached_at, kept_names, kept_matcher)) = &mut guard.1 {
                *cached_at = frontiers.clone();
                return (frontiers, kept_names.clone(), kept_matcher.clone());
            }
            guard.1 = Some((frontiers.clone(), names.clone(), matcher.clone()));
        }
        (frontiers, names, matcher)
    } else {
        let names = book_link_names_v3(&slot.reader_v3.view());
        let matcher = Arc::new(LinkMatcher::new(names.iter().cloned()));
        (now, Arc::new(names), matcher)
    }
}

/// Every name of `slot`'s book (dr-text's `book_link_names`), read once
/// until an element or a node changes.
pub(crate) fn book_names(slot: &BookSlot) -> Arc<Vec<LinkName<LinkTarget>>> {
    book_cache(slot).1
}

/// [`matcher`] excluding `self_id`, reusing the book's compiled automaton
/// whenever `self_id` is not itself an auto-linked entry.
pub(crate) fn book_matcher_for_owner(
    slot: &BookSlot,
    self_id: &str,
) -> Arc<LinkMatcher<LinkTarget>> {
    let (_, names, full) = book_cache(slot);
    if self_id.is_empty() || !names.iter().any(|n| n.target.id == self_id) {
        return full;
    }
    Arc::new(LinkMatcher::new(
        names.iter().filter(|n| n.target.id != self_id).cloned(),
    ))
}

/// [`matcher`] for `doc` in `slot`'s book, from the book's cache.
pub(crate) fn book_matcher(slot: &BookSlot, doc: &DocId) -> Arc<LinkMatcher<LinkTarget>> {
    let self_id = match doc {
        DocId::Body(b) => b.entry().as_str(),
        _ => doc.entity_id(),
    };
    book_matcher_for_owner(slot, self_id)
}

/// A run of one entity link on a paragraph (adjacent spans of one target
/// joined), in characters of the paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkRun {
    pub range: Range<usize>,
    /// The target id.
    pub target: String,
}

/// One change to a paragraph's links, in characters of the paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkEdit {
    Link {
        range: Range<usize>,
        target: LinkTarget,
    },
    Unlink {
        range: Range<usize>,
        /// The target id.
        target: String,
    },
}

/// The link runs of dr-doc paragraph `p`, in characters of the paragraph,
/// sorted by position.
pub fn link_runs(p: &Paragraph) -> Vec<LinkRun> {
    let mut runs: Vec<LinkRun> = Vec::new();
    let mut at = 0;
    for r in &p.runs {
        let span = at..at + r.text.chars().count();
        for l in &r.marks.entities {
            match runs
                .iter_mut()
                .rev()
                .find(|o| o.target == l.target && o.range.end == span.start)
            {
                Some(o) => o.range.end = span.end,
                None => runs.push(LinkRun {
                    range: span.clone(),
                    target: l.target.clone(),
                }),
            }
        }
        at = span.end;
    }
    runs.sort_by_key(|r| (r.range.start, r.range.end));
    runs
}

/// The links one paragraph gains (the rule in the module documentation),
/// computing only: `text` is the paragraph's text, `runs` its links
/// ([`link_runs`]), and only names lying wholly inside `within` count
/// (characters of the paragraph; `0..len` for all of it). Each link comes
/// right after the shorter links of others it replaces.
pub fn plan(
    text: &str,
    runs: &[LinkRun],
    names: &LinkMatcher<LinkTarget>,
    within: Range<usize>,
) -> Vec<LinkEdit> {
    let mut edits = Vec::new();
    for m in names.find(text) {
        let r = m.range.clone();
        if r.start < within.start || r.end > within.end {
            continue;
        }
        let target = names.target(&m);
        let over: Vec<&LinkRun> = runs
            .iter()
            .filter(|o| o.range.start < r.end && r.start < o.range.end)
            .collect();
        // Linked to its target all the way already.
        let covered = |i: usize| {
            over.iter()
                .any(|o| o.target == target.id && o.range.contains(&i))
        };
        if r.clone().all(covered) {
            continue;
        }
        // Someone else's link reaching outside the name, or covering
        // exactly the name: leave both alone.
        if over.iter().any(|o| {
            o.target != target.id
                && (o.range.start < r.start || o.range.end > r.end || o.range == r)
        }) {
            continue;
        }
        for o in over.iter().filter(|o| o.target != target.id) {
            edits.push(LinkEdit::Unlink {
                range: o.range.clone(),
                target: o.target.clone(),
            });
        }
        edits.push(LinkEdit::Link {
            range: r,
            target: target.clone(),
        });
    }
    edits
}

/// The links a switch turned on adds to one text (`kernel-v5.md` §16): the
/// names `names` finds in `text` (leftmost-longest, as [`plan`] finds them)
/// whose entry `added` says, each lying on characters no link covers yet;
/// `taken` are the character ranges of every link the text already has, of
/// any kind (picked with @, automatic, deep, shown or not). Only
/// [`LinkEdit::Link`]s: a link already written is never changed, so a name
/// any link covers even part of the way, or one inside a longer name that
/// is not turned on, is left as it is.
pub fn plan_backfill(
    text: &str,
    taken: &[Range<usize>],
    names: &LinkMatcher<LinkTarget>,
    added: &dyn Fn(&str) -> bool,
) -> Vec<LinkEdit> {
    let mut edits = Vec::new();
    for m in names.find(text) {
        let target = names.target(&m);
        let r = m.range.clone();
        if !added(&target.id)
            || taken
                .iter()
                .any(|t| t.start < r.end && r.start < t.end && !t.is_empty())
        {
            continue;
        }
        edits.push(LinkEdit::Link {
            range: r,
            target: target.clone(),
        });
    }
    edits
}

/// [`plan_backfill`] for every paragraph of a prose document: the start of
/// each paragraph that gains links, with its links (characters of the
/// paragraph). Table cells get no automatic links (the editor links none
/// as the author types), so they get none here either.
pub fn plan_backfill_prose(
    view: &dr_doc::prose::ProseView<'_>,
    names: &LinkMatcher<LinkTarget>,
    added: &dyn Fn(&str) -> bool,
) -> dr_doc::Result<Vec<(usize, Vec<LinkEdit>)>> {
    let mut out = Vec::new();
    if names.is_empty() {
        return Ok(out);
    }
    // Every link mark of the body, read once (positions in the document).
    let raw = view.copy_entity_links_v3(0..view.len())?;
    let mut taken: Vec<Range<usize>> = raw.marks().iter().map(|(r, _, _)| r.clone()).collect();
    taken.sort_by_key(|r| (r.start, r.end));
    for p in view.paragraphs() {
        let text = p.text();
        if text.is_empty() {
            continue;
        }
        let here: Vec<Range<usize>> = taken
            .iter()
            .skip_while(|t| t.end <= p.range.start)
            .take_while(|t| t.start < p.range.end)
            .filter(|t| t.end > p.range.start)
            .map(|t| t.start.saturating_sub(p.range.start)..t.end.min(p.range.end) - p.range.start)
            .collect();
        let edits = plan_backfill(&text, &here, names, added);
        if !edits.is_empty() {
            out.push((p.range.start, edits));
        }
    }
    Ok(out)
}

/// Write [`plan_backfill_prose`]'s links into the document `txn` writes,
/// as automatic links. Returns how many links were written.
pub fn backfill_prose(
    txn: &mut ProseTxn<'_>,
    names: &LinkMatcher<LinkTarget>,
    added: &dyn Fn(&str) -> bool,
) -> dr_doc::Result<usize> {
    let todo = plan_backfill_prose(&txn.view(), names, added)?;
    let mut linked = 0;
    for (start, edits) in todo {
        linked += apply(txn, start, &edits)?;
    }
    Ok(linked)
}

/// A comment's or a relation description's text, as stored, with the
/// links [`plan_backfill`] adds, automatic; `None` when it adds none. A
/// comment never links the entry it is on (`owner`), as
/// [`plan_book_text`] does not: with `owner`'s names in the text, they are
/// matched without them.
pub fn backfill_linked_text(
    stored: &dr_model::v3::LinkedText,
    owner: Option<&dr_model::id::EntryId>,
    names: &LinkMatcher<LinkTarget>,
    added: &dyn Fn(&str) -> bool,
) -> Option<dr_model::v3::LinkedText> {
    use dr_model::id::EntryId;
    use dr_model::v3::EntryTextLink;
    if stored.text.is_empty() || names.is_empty() {
        return None;
    }
    let own;
    let names = match owner {
        Some(owner)
            if names
                .find(&stored.text)
                .iter()
                .any(|m| names.target(m).id == owner.as_str()) =>
        {
            own = LinkMatcher::new(
                names
                    .names()
                    .iter()
                    .filter(|n| n.target.id != owner.as_str())
                    .cloned(),
            );
            &own
        }
        _ => names,
    };
    let taken: Vec<Range<usize>> = stored.links.iter().map(|l| l.range()).collect();
    let mut links = stored.links.clone();
    for edit in plan_backfill(&stored.text, &taken, names, added) {
        if let LinkEdit::Link { range, target } = edit
            && let Ok(entry) = EntryId::parse(&target.id)
        {
            links.push(EntryTextLink {
                start: range.start,
                end: range.end,
                entry,
                manual: false,
            });
        }
    }
    if links.len() == stored.links.len() {
        return None;
    }
    links.sort_by_key(|l| (l.start, l.end));
    let out = dr_model::v3::LinkedText {
        text: stored.text.clone(),
        links,
    };
    out.validate().ok()?;
    Some(out)
}

/// Write `edits` of the paragraph starting at `start`. Returns how many
/// links were written.
pub fn apply(txn: &mut ProseTxn<'_>, start: usize, edits: &[LinkEdit]) -> dr_doc::Result<usize> {
    let mut linked = 0;
    for e in edits {
        match e {
            LinkEdit::Unlink { range, target } => {
                txn.unlink_entity(start + range.start..start + range.end, target)?
            }
            LinkEdit::Link { range, target } => {
                txn.link_entity(
                    start + range.start..start + range.end,
                    &EntityLink {
                        target: target.id.clone(),
                        kind: target.kind.clone(),
                        block: None,
                        end_block: None,
                        manual: false,
                    },
                )?;
                linked += 1;
            }
        }
    }
    Ok(linked)
}

/// Link every name lying wholly inside `written` (character positions in
/// `txn`'s document, the text the caller has just written in this
/// transaction). Returns how many links were written. Nothing outside
/// `written` changes, except a shorter link of someone else lying wholly
/// inside a name that is linked now.
pub fn link_written(
    txn: &mut ProseTxn<'_>,
    names: &LinkMatcher<LinkTarget>,
    written: Range<usize>,
) -> dr_doc::Result<usize> {
    link_written_with_v3(txn, names, written, false)
}

/// v3 written text: preserve explicit module/range/material/opaque links.
/// Bare entry-name links retain the normal healing/longest-name rule.
/// Call this inside the same guarded prose write as the inserted text.
pub fn link_written_v3(
    txn: &mut ProseTxn<'_>,
    names: &LinkMatcher<LinkTarget>,
    written: Range<usize>,
) -> dr_doc::Result<usize> {
    link_written_with_v3(txn, names, written, true)
}

fn link_written_with_v3(
    txn: &mut ProseTxn<'_>,
    names: &LinkMatcher<LinkTarget>,
    written: Range<usize>,
    v3: bool,
) -> dr_doc::Result<usize> {
    if names.is_empty() || written.is_empty() {
        return Ok(0);
    }
    let mut todo: Vec<(usize, Vec<LinkEdit>)> = Vec::new();
    for p in txn.view().paragraphs() {
        if p.range.end <= written.start || written.end <= p.range.start {
            continue;
        }
        let within = written.start.max(p.range.start) - p.range.start
            ..written.end.min(p.range.end) - p.range.start;
        let edits = plan(&p.text(), &link_runs(&p), names, within);
        let edits = if v3 {
            let raw = txn.view().copy_entity_links_v3(p.range.clone())?;
            let protected: Vec<_> = raw
                .marks()
                .iter()
                .filter_map(|(range, _, value)| {
                    let bare = matches!(value, loro::LoroValue::Map(m)
                    if m.len() == 1 && m.get("kind") == Some(&loro::LoroValue::from("entry")));
                    (!bare).then_some(range)
                })
                .collect();
            let mut kept = Vec::new();
            let mut pending = Vec::new();
            for edit in edits {
                let LinkEdit::Link { range, .. } = &edit else {
                    pending.push(edit);
                    continue;
                };
                if protected
                    .iter()
                    .any(|r| r.start < range.end && range.start < r.end)
                {
                    pending.clear();
                } else {
                    kept.append(&mut pending);
                    kept.push(edit);
                }
            }
            kept
        } else {
            edits
        };
        if !edits.is_empty() {
            todo.push((p.range.start, edits));
        }
    }
    let mut linked = 0;
    for (start, edits) in todo {
        linked += apply(txn, start, &edits)?;
    }
    Ok(linked)
}

/// The compiled names of `book` for [`plan_book_text`], for a writer
/// without an open book (an import): build it once for a book's revision and
/// plan every text of that revision with it. Open books use [`book_cache`].
pub fn book_text_matcher(book: &dr_doc::v3::BookViewV3<'_>) -> LinkMatcher<LinkTarget> {
    LinkMatcher::new(book_link_names_v3(book))
}

/// One link of a text being planned, and whether automatic links leave it
/// alone.
struct Planned {
    link: dr_model::v3::EntryTextLink,
    pinned: bool,
}

/// Where each character of `old` is in `new`, for the characters the edit
/// left as they were. A text so long and so changed that the diff runs out
/// of time counts as rewritten where the diff stopped looking.
fn unchanged(old: &str, new: &str) -> Vec<Option<usize>> {
    let old: Vec<char> = old.chars().collect();
    let new: Vec<char> = new.chars().collect();
    let mut at = vec![None; old.len()];
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(100);
    for op in
        similar::capture_diff_slices_deadline(similar::Algorithm::Myers, &old, &new, Some(deadline))
    {
        if let similar::DiffOp::Equal {
            old_index,
            new_index,
            len,
        } = op
        {
            for (k, slot) in at[old_index..old_index + len].iter_mut().enumerate() {
                *slot = Some(new_index + k);
            }
        }
    }
    at
}

/// `range` of the old text in the new one, when every character of it is
/// unchanged and nothing was written between them.
fn carried(at: &[Option<usize>], range: Range<usize>) -> Option<Range<usize>> {
    let start = (*at.get(range.start)?)?;
    for (k, i) in range.clone().enumerate() {
        if *at.get(i)? != Some(start + k) {
            return None;
        }
    }
    Some(start..start + range.len())
}

/// Plan the links of a comment's or a relation description's text without
/// writing the book (`kernel-v5.md` §19 「描述和批注里的链接」).
///
/// - `stored` is the text the draft replaces, as stored (`comment_body_raw`,
///   `relation_type_raw`). Its writer read it as readers show it
///   (`resolve_linked_text`, `kernel-v5.md` §16): live links as they read
///   now, and as plain text the links to entries in Recently
///   Deleted and the automatic links that read as text (their entry's
///   「自动链接」 off, or every one while `auto_links`, the author's setting,
///   is off). A link on a span the edit leaves unchanged (characters diffed
///   against what the writer read) is carried over when the writer could
///   not see it: it comes back with its entry or its switch. A plain-string
///   draft (a writer that sends no links: the review panel's composer, an
///   Agent) carries every link of an unchanged span. A draft with links
///   states the visible ones itself, so a visible link it leaves out comes
///   off.
/// - The links the draft adds (picked with @: not the stored link of the
///   same span) are recorded as picked with @ (`manual`), and with those
///   carried unseen and those picked before stay as they are. The rest are
///   automatic and follow the prose rule (module documentation): a shorter
///   one lying inside a longer name gives way to it.
/// - `names` is the book's compiled matcher ([`book_cache`],
///   [`book_text_matcher`]), `None` when the text gets no automatic links. A
///   comment never links the entry it is on (`owner`), as a prose document
///   never links itself.
pub fn plan_book_text(
    book: &dr_doc::v3::BookViewV3<'_>,
    owner: Option<&dr_model::id::EntryId>,
    names: Option<&LinkMatcher<LinkTarget>>,
    stored: Option<&dr_model::v3::LinkedText>,
    draft: &crate::dto::LinkedTextIn,
) -> crate::Result<dr_model::v3::LinkedText> {
    plan_book_text_shown(book, owner, names, stored, draft, true, false)
}

/// [`plan_book_text`] for a writer that read the stored text with the
/// author's setting `auto_links` (off: every automatic link read as text).
///
/// `says_manual`: the draft comes from the comment editor, which links names
/// as they are typed and says which links were picked with @. A link it adds
/// without saying so is as automatic as one put on here: it goes with the
/// switches.
pub fn plan_book_text_shown(
    book: &dr_doc::v3::BookViewV3<'_>,
    owner: Option<&dr_model::id::EntryId>,
    names: Option<&LinkMatcher<LinkTarget>>,
    stored: Option<&dr_model::v3::LinkedText>,
    draft: &crate::dto::LinkedTextIn,
    auto_links: bool,
    says_manual: bool,
) -> crate::Result<dr_model::v3::LinkedText> {
    use dr_model::id::EntryId;
    use dr_model::v3::{EntryTextLink, LinkedText};

    let plain = matches!(draft, crate::dto::LinkedTextIn::Plain(_));
    let draft = LinkedText::from(draft.clone());
    draft.validate()?;
    let not_owner = |entry: &EntryId| Some(entry) != owner;
    for link in &draft.links {
        if book.entry_raw(&link.entry).is_none() {
            return Err(crate::WsError::not_found("entry", link.entry.as_str()));
        }
    }
    let mut planned: Vec<Planned> = Vec::new();
    let mut hidden_links = Vec::new();
    let mut echoed = Vec::new();
    if let Some(stored) = stored.filter(|s| !s.links.is_empty()) {
        // What the writer read, with the hidden links still in it: an empty
        // title keeps the stored spelling. `with_titles` asks once per link,
        // in order; `hidden` follows the links it keeps.
        let mut asked = stored.links.iter();
        let mut hidden = Vec::new();
        let read = stored.with_titles(|id, words| {
            let manual = asked.next().is_some_and(|l| l.manual);
            let entry = book.entry_raw(id)?;
            let shown = dr_model::v3::link_show(
                manual,
                Some(dr_model::v3::LinkEntry::from(&entry)),
                auto_links,
            ) == dr_model::v3::LinkShow::Live;
            hidden.push(!shown);
            Some(if shown {
                book.link_words(&entry, words)
            } else {
                String::new()
            })
        });
        let at = unchanged(&read.text, &draft.text);
        for (link, hidden) in read.links.iter().zip(hidden) {
            if !not_owner(&link.entry) {
                continue;
            }
            let Some(range) = carried(&at, link.range()) else {
                continue;
            };
            let link = EntryTextLink {
                start: range.start,
                end: range.end,
                entry: link.entry.clone(),
                manual: link.manual,
            };
            if hidden {
                hidden_links.push(link);
            } else if plain {
                planned.push(Planned {
                    pinned: link.manual,
                    link,
                });
            } else {
                echoed.push(link);
            }
        }
    }
    for link in draft.links.iter().filter(|l| not_owner(&l.entry)) {
        // The stored link of the same span, echoed back: it stays what it
        // was. Any other link of the draft was picked with @, unless the
        // draft says of each.
        let echo = echoed
            .iter()
            .find(|e| e.start == link.start && e.end == link.end && e.entry == link.entry);
        let manual = link.manual || echo.map_or(!says_manual, |e| e.manual);
        planned.push(Planned {
            pinned: manual,
            link: EntryTextLink {
                manual,
                ..link.clone()
            },
        });
    }
    for link in hidden_links {
        if !planned
            .iter()
            .any(|p| p.link.start < link.end && link.start < p.link.end)
        {
            planned.push(Planned { link, pinned: true });
        }
    }
    planned.sort_by_key(|p| p.link.start);
    if let Some(full) = names.filter(|_| !draft.text.is_empty()) {
        // The book's matcher, without the owner's names only when the text
        // holds one: leftmost-longest matching finds the same names either
        // way when none of the owner's is among them.
        let own;
        let names = match owner {
            Some(owner)
                if full
                    .find(&draft.text)
                    .iter()
                    .any(|m| full.target(m).id == owner.as_str()) =>
            {
                own = LinkMatcher::new(
                    full.names()
                        .iter()
                        .filter(|n| n.target.id != owner.as_str())
                        .cloned(),
                );
                &own
            }
            _ => full,
        };
        let runs: Vec<LinkRun> = planned
            .iter()
            .map(|p| LinkRun {
                range: p.link.range(),
                target: p.link.entry.to_string(),
            })
            .collect();
        let pinned: Vec<Range<usize>> = planned
            .iter()
            .filter(|p| p.pinned)
            .map(|p| p.link.range())
            .collect();
        let mut pending = Vec::new();
        for edit in plan(&draft.text, &runs, names, 0..draft.text.chars().count()) {
            match edit {
                LinkEdit::Unlink { range, target } => pending.push((range, target)),
                LinkEdit::Link { range, target } => {
                    let gone = std::mem::take(&mut pending);
                    let Ok(entry) = EntryId::parse(&target.id) else {
                        continue;
                    };
                    if pinned
                        .iter()
                        .any(|p| p.start < range.end && range.start < p.end)
                    {
                        continue;
                    }
                    planned.retain(|p| {
                        !gone
                            .iter()
                            .any(|(r, t)| *r == p.link.range() && *t == p.link.entry.as_str())
                    });
                    // A split link of the same entry heals into one.
                    let mut whole = range;
                    planned.retain(|p| {
                        let over = p.link.start < whole.end && whole.start < p.link.end;
                        if over && p.link.entry == entry {
                            whole = whole.start.min(p.link.start)..whole.end.max(p.link.end);
                        }
                        !over
                    });
                    planned.push(Planned {
                        link: EntryTextLink {
                            start: whole.start,
                            end: whole.end,
                            entry,
                            manual: false,
                        },
                        pinned: false,
                    });
                }
            }
        }
        planned.sort_by_key(|p| p.link.start);
    }
    let result = LinkedText {
        text: draft.text,
        links: planned.into_iter().map(|p| p.link).collect(),
    };
    result.validate()?;
    Ok(result)
}

impl crate::Workspace {
    /// The author's automatic-link setting applied to a draft of linked text
    /// that replaces nothing (a new comment or description), with the book's
    /// cached matcher. The draft's links are the author's own picks.
    pub fn plan_entry_text_links(
        &self,
        book: &dr_model::id::BookId,
        owner: Option<&dr_model::id::EntryId>,
        draft: &dr_model::v3::LinkedText,
    ) -> crate::Result<dr_model::v3::LinkedText> {
        let slot = self.book_slot(book)?;
        let names = self.auto_links().then(|| book_cache(&slot).2);
        plan_book_text(
            &slot.reader_v3.view(),
            owner,
            names.as_deref(),
            None,
            &crate::dto::LinkedTextIn::Linked(draft.clone()),
        )
    }
}
