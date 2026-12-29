//! The workspace event bus.
//!
//! Durable changes come from dr-store's library bus, which delivers every persisted Loro
//! change of every open document and every committed local-table change
//! (dr-store's own and the workspace journal's, announced through
//! `Library::notify_local`). The workspace turns them into fine-grained
//! events — which book, which entities; which prose document, which ranges
//! and paragraphs — and hands them to subscribers. View models consume these
//! events only: there is no optimistic update and no rollback, because a
//! command returns after its commit is durable and its events delivered.
//!
//! SaveFailed reports an editor error while its append is awaiting retry.
//! Change events arrive on the thread that persisted the change (a document holder
//! thread for Loro changes). A subscriber must not block on a document
//! holder; hand work to another thread if it needs one.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::{Arc, Mutex, Weak};

use dr_doc::v3::CollectionV3 as Collection;
use dr_model::DocId;
use dr_model::id::{BlockId, BookId};
use dr_store::{ContainerChange, LocalChange, Origin};
use loro::event::Diff;
use loro::{ContainerID, Index, TextDelta};

use crate::holder::lock;
use crate::nav::NavTarget;

/// One changed thing in a book document: a whole collection (`id: None`,
/// e.g. a tree move or a meta field) or one entity (its key in the
/// collection).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntityChange {
    pub collection: Collection,
    pub id: Option<String>,
    /// The entity's fields that changed, when known (`None`: the entity was
    /// created or removed, or the change could not be narrowed).
    pub fields: Option<Vec<String>>,
}

/// A persisted change to a book document. Also sent when a commit to a
/// template document makes it start or stop holding a template: then the
/// one change names the owner (a storyline with field `chapter_template`,
/// a category with `element_template`), since its `has_chapter_template` /
/// `has_element_template` in the lists changed, and `seq` and `origin` are
/// the template document's.
///
/// Every change to a book document is a change to the book's content: the
/// writing days and the checkpoint manifests live beside it, in
/// `stats:<book>` and `checkpoints:<book>`, and have events of their own
/// ([`StatsChanged`], [`CheckpointsChanged`]).
#[derive(Clone, Debug)]
pub struct BookChanged {
    pub book: BookId,
    /// The update row that made it durable.
    pub seq: i64,
    pub origin: Origin,
    pub changes: Vec<EntityChange>,
}

/// A persisted change to a book's `stats:<book>` document: some device's
/// words for some day. Recorded about once a minute while the author writes.
#[derive(Clone, Debug)]
pub struct StatsChanged {
    pub book: BookId,
    pub seq: i64,
    pub origin: Origin,
    /// The `"<device>|<day>"` keys the change wrote; empty when it could not
    /// be narrowed.
    pub days: Vec<String>,
}

/// A persisted change to a book's `checkpoints:<book>` document: a
/// checkpoint manifest saved or thinned.
#[derive(Clone, Debug)]
pub struct CheckpointsChanged {
    pub book: BookId,
    pub seq: i64,
    pub origin: Origin,
    /// The checkpoint ids added or removed; empty when it could not be
    /// narrowed.
    pub points: Vec<String>,
}

/// A persisted change to a book's `layout:<book>` document: free-canvas
/// coordinates updated or cleared, or another left-sidebar tab chosen.
#[derive(Clone, Debug)]
pub struct LayoutChanged {
    pub book: BookId,
    pub seq: i64,
    pub origin: Origin,
    /// The `"<scope>/<mode>"` keys the change touched; empty when it touched
    /// no canvas or could not be narrowed.
    pub scopes: Vec<String>,
    /// Whether the change may have chosen another tab (`tab.select` here or
    /// on another device); also `true` when it could not be narrowed.
    pub tab: bool,
}

/// The keys of root map `root` that a persisted change to one of the
/// documents beside a book wrote, sorted and without repeats.
pub(crate) fn side_keys(changes: &[ContainerChange], root: &str) -> Vec<String> {
    let mut keys = BTreeSet::new();
    for c in changes {
        // The root map itself; a container nested under it is not one of its
        // keys.
        let at_root = root_name(&c.target) == Some(root);
        if let (true, Diff::Map(m)) = (at_root, &c.diff) {
            keys.extend(m.updated.keys().map(|k| k.to_string()));
        }
    }
    keys.into_iter().collect()
}

/// The `<scope>/<mode>` keys under root map `root` touched by a change to
/// `layout:<book>` (either directly on `positions` or inside a nested
/// `<scope>/<mode>` mergeable map).
pub(crate) fn layout_scopes(changes: &[ContainerChange], root: &str) -> Vec<String> {
    let mut keys = BTreeSet::new();
    for c in changes {
        let is_root = c
            .path
            .first()
            .and_then(|(id, _)| root_name(id))
            .or_else(|| root_name(&c.target))
            == Some(root);
        if !is_root {
            continue;
        }
        if let Some((_, Index::Key(k))) = c.path.get(1) {
            keys.insert(k.to_string());
        } else if c.path.len() <= 1
            && let Diff::Map(m) = &c.diff
        {
            keys.extend(m.updated.keys().map(|k| k.to_string()));
        }
    }
    keys.into_iter().collect()
}

/// A persisted change to a prose document.
#[derive(Clone, Debug)]
pub struct ProseChanged {
    pub doc: DocId,
    pub book: Option<BookId>,
    pub seq: i64,
    pub origin: Origin,
    /// Changed ranges of the body, in characters after the change (an
    /// insertion's range covers the new text; a deletion is an empty range
    /// where the text was). Merged and sorted.
    pub ranges: Vec<Range<usize>>,
    /// Paragraphs (block ids) the ranges touch, when the workspace has the
    /// document open; empty otherwise.
    pub blocks: Vec<BlockId>,
    /// Tables or embeds changed.
    pub embeds: bool,
}

/// Things that left a book's view in one persisted change: moved to the
/// trash or deleted for good, by anyone (the author, an Agent, another
/// device). Follows the [`BookChanged`] of the same change. The shell closes
/// their tabs (`Navigator::forget`).
#[derive(Clone, Debug)]
pub struct Removed {
    pub book: BookId,
    pub seq: i64,
    pub origin: Origin,
    pub entities: Vec<RemovedEntity>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovedEntity {
    pub target: NavTarget,
    /// Deleted for good (otherwise in the trash). Entry removal names the
    /// entry without a module; every page of that entry becomes unavailable.
    pub purged: bool,
}

#[derive(Clone, Debug)]
pub enum WsEvent {
    /// The editor has live changes awaiting a successful append.
    SaveFailed(BookId),
    /// The editor has live changes that wait for another program, which has
    /// the library: they are stored once it lets go
    /// ([`Workspace::waits_to_save`](crate::Workspace::waits_to_save)).
    SaveWaits(BookId),
    Book(BookChanged),
    /// A book's writing days changed (`stats:<book>`).
    Stats(StatsChanged),
    /// A book's checkpoint manifests changed (`checkpoints:<book>`).
    Checkpoints(CheckpointsChanged),
    /// A book's canvas positions changed (`layout:<book>`).
    Layout(LayoutChanged),
    /// After a `Book` event whose change trashed or purged something a tab
    /// can show.
    Removed(Removed),
    Prose(ProseChanged),
    /// Entries of a book were saved from an entry another device deleted for
    /// good ([`Workspace::take_rescued`](crate::Workspace::take_rescued)), or
    /// went with it
    /// ([`Workspace::take_lost`](crate::Workspace::take_lost)).
    Rescued(BookId),
    /// A local-only table changed (dr-store's assets, settlements, derived
    /// index, sync state, and the workspace journal).
    Local(LocalChange),
}

/// Whether a local-table change says that the derived index of a document
/// with text was written: its words, outline, references or search rows may
/// be different now.
///
/// The index also keeps a row for every document that holds none of the
/// book's text (the book document, a body template, a conversation, the
/// documents beside a book). That
/// row is always empty: it only records that the document was looked at, so
/// it does not count as behind, and it is written again after every commit
/// to the document. A listener for words or search results has nothing to
/// read again for it; without this, each commit to one of those documents
/// would reach those listeners a second time through its index row, a
/// writing day and a saved checkpoint included. A key that names no document of ours
/// counts as text.
pub fn is_text_index(change: &LocalChange) -> bool {
    change.table == "index"
        && match DocId::parse(&change.key) {
            Ok(doc) => doc.kind().is_book_text(),
            Err(_) => true,
        }
}

/// The book whose documents dr-store's background catch-up has just indexed
/// ([`dr_store::index::INDEX_CAUGHT_UP`], r1206 IX): documents written
/// while nobody held them open (the samples, an imported project, a
/// restore, a Markdown file written back) now count in the book's words,
/// search, mentions and shared paragraphs. Each document's own index change
/// ([`is_text_index`]) came before it; this comes once a run, for a reader
/// that reads a whole book and would rather read it once. `Some("")` for
/// documents of no book.
pub fn caught_up_book(change: &LocalChange) -> Option<&str> {
    (change.table == dr_store::index::INDEX_CAUGHT_UP).then_some(change.key.as_str())
}

fn root_name(id: &ContainerID) -> Option<&str> {
    match id {
        ContainerID::Root { name, .. } => Some(name.as_str()),
        ContainerID::Normal { .. } => None,
    }
}

/// Which entities of a book document a persisted change touched. The same
/// rule as dr-doc's `BookEvent` (path[0] is the root collection, path[1] the
/// entity key), applied to dr-store's owned diffs.
pub(crate) fn book_changes(
    changes: &[ContainerChange],
    doc: Option<&loro::LoroDoc>,
) -> Vec<EntityChange> {
    // (collection, entity) -> changed fields; `None` once it is whole.
    let mut out: BTreeMap<(Collection, Option<String>), Option<BTreeSet<String>>> = BTreeMap::new();
    let mut add = |c: Collection, id: Option<String>, fields: Option<Vec<String>>| {
        let e = out.entry((c, id)).or_insert_with(|| Some(BTreeSet::new()));
        match (e.as_mut(), fields) {
            (Some(set), Some(f)) => set.extend(f),
            _ => *e = None,
        }
    };
    for c in changes {
        let root = c
            .path
            .first()
            .and_then(|(id, _)| root_name(id))
            .or_else(|| root_name(&c.target));
        let Some(collection) = root.and_then(Collection::from_root) else {
            continue;
        };
        let key = |i: usize| {
            c.path.get(i).and_then(|(_, idx)| match idx {
                Index::Key(k) => Some(k.to_string()),
                Index::Node(node) if collection.is_tree() => {
                    let meta = doc?.get_tree(collection.root()).get_meta(*node).ok()?;
                    match meta.get("id")? {
                        loro::ValueOrContainer::Value(loro::LoroValue::String(id)) => {
                            Some(id.to_string())
                        }
                        _ => None,
                    }
                }
                _ => None,
            })
        };
        if let Some(id) = key(1) {
            // The entity's own map changed (fields), or one of its child
            // containers (a set, a list, a text) under field `path[2]`.
            let fields = match (key(2), &c.diff) {
                (Some(f), _) => Some(vec![f]),
                (None, Diff::Map(m)) if c.path.len() == 2 => {
                    Some(m.updated.keys().map(|k| k.to_string()).collect())
                }
                _ => None,
            };
            add(collection, Some(id), fields);
            continue;
        }
        match &c.diff {
            Diff::Tree(tree) if collection.is_tree() => {
                for change in tree.iter() {
                    let id = doc
                        .and_then(|doc| {
                            doc.get_tree(collection.root()).get_meta(change.target).ok()
                        })
                        .and_then(|meta| match meta.get("id") {
                            Some(loro::ValueOrContainer::Value(loro::LoroValue::String(id))) => {
                                Some(id.to_string())
                            }
                            _ => None,
                        });
                    add(collection, id, None);
                }
            }
            Diff::Map(m) if collection != Collection::Meta && !collection.is_tree() => {
                for k in m.updated.keys() {
                    add(collection, Some(k.to_string()), None);
                }
            }
            Diff::Map(m) if collection == Collection::Meta => {
                add(
                    collection,
                    None,
                    Some(m.updated.keys().map(|k| k.to_string()).collect()),
                );
            }
            _ => add(collection, None, None),
        }
    }
    out.into_iter()
        .map(|((collection, id), fields)| EntityChange {
            collection,
            id,
            fields: fields.map(|f| f.into_iter().collect()),
        })
        .collect()
}

/// Whether a persisted book-document change can affect automatic-link names
/// (`kernel-v5.md` §16: the names are the title and aliases of the live
/// entries whose own 「自动链接」 is on, so an entry's `auto_link`, title,
/// alias fields, template (which fields are aliases) and `deleted_at`, the
/// tree and the templates count; memberships, `primary`, the `level`
/// switch and every override, a level's own 「自动链接」 included, never
/// invalidate the cached name table or matcher).
pub(crate) fn touches_autolink_names(changes: &[ContainerChange]) -> bool {
    for c in changes {
        let root = c
            .path
            .first()
            .and_then(|(id, _)| root_name(id))
            .or_else(|| root_name(&c.target));
        match root {
            Some("templates") => return true,
            Some("entries") => {
                if matches!(c.diff, Diff::Tree(_)) {
                    return true;
                }
                match c.path.get(2) {
                    Some((_, Index::Key(k))) if k.as_ref() == "fields" => return true,
                    Some(_) => {}
                    None => match &c.diff {
                        Diff::Map(m) => {
                            if m.updated.keys().any(|k| {
                                matches!(
                                    k.as_ref(),
                                    "title" | "template" | "auto_link" | "deleted_at" | "fields"
                                )
                            }) {
                                return true;
                            }
                        }
                        _ => return true,
                    },
                }
            }
            _ => {}
        }
    }
    false
}

/// Where position `p` of a text is after `delta`. Text inserted right there
/// comes before it (`after`) or not.
fn moved(p: usize, delta: &[TextDelta], after: bool) -> usize {
    let (mut old, mut new) = (0, 0);
    for d in delta {
        match d {
            TextDelta::Retain { retain, .. } if p < old + retain => break,
            TextDelta::Retain { retain, .. } => {
                old += retain;
                new += retain;
            }
            TextDelta::Insert { insert, .. } => {
                if p == old && !after {
                    return new;
                }
                new += insert.chars().count();
            }
            TextDelta::Delete { delete } if p < old + delete => return new,
            TextDelta::Delete { delete } => old += delete,
        }
    }
    new + (p - old)
}

/// Sorted, the overlapping and touching ones joined.
fn merged(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in ranges {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

/// Changed body ranges (after the change) and whether embeds changed. One
/// event may hold several deltas of the body, each on the text the one
/// before it left (a batch of remote updates is one event): the ranges of
/// the earlier ones follow the later.
pub(crate) fn prose_ranges(changes: &[ContainerChange]) -> (Vec<Range<usize>>, bool) {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut embeds = false;
    for c in changes {
        let root = c
            .path
            .first()
            .and_then(|(id, _)| root_name(id))
            .or_else(|| root_name(&c.target));
        match root {
            Some(r) if r == dr_doc::schema::prose::BODY => {
                if let Diff::Text(delta) = &c.diff {
                    for r in &mut ranges {
                        *r = moved(r.start, delta, false)..moved(r.end, delta, true);
                    }
                    let mut pos = 0usize;
                    for d in delta {
                        match d {
                            TextDelta::Retain { retain, attributes } => {
                                if attributes.is_some() {
                                    ranges.push(pos..pos + retain);
                                }
                                pos += retain;
                            }
                            TextDelta::Insert { insert, .. } => {
                                let n = insert.chars().count();
                                ranges.push(pos..pos + n);
                                pos += n;
                            }
                            TextDelta::Delete { .. } => ranges.push(pos..pos),
                        }
                    }
                    ranges = merged(ranges);
                }
            }
            Some(r) if r == dr_doc::schema::prose::EMBEDS => embeds = true,
            _ => {}
        }
    }
    (ranges, embeds)
}

/// The stored block ids of the paragraphs `ranges` (sorted, merged, as
/// [`prose_ranges`] gives them) touch, read around the ranges only: back to
/// the start of the first paragraph, forward newline by newline, one
/// attribute lookup per paragraph. Each commit's event runs this on the
/// holder thread, so it must not read the whole body (it used to read every
/// paragraph's newline and style with `ProseView::blocks`, most of a
/// keystroke's time on the holder in a long chapter: F4's measurement).
/// Same answer as [`touched_blocks`] over `view.blocks()`.
pub(crate) fn touched_blocks_near(
    view: &dr_doc::prose::ProseView<'_>,
    ranges: &[Range<usize>],
) -> Vec<BlockId> {
    let len = view.len();
    let mut out = BTreeSet::new();
    // The last newline read; ranges come sorted.
    let mut read_to: Option<usize> = None;
    for r in ranges {
        if r.start >= len {
            continue;
        }
        let mut pos = match read_to {
            Some(nl) if r.start <= nl => {
                if r.end <= nl {
                    continue;
                }
                nl + 1
            }
            _ => view.paragraph_start(r.start),
        };
        while pos < len {
            let Some(nl) = view.next_newline(pos) else {
                break;
            };
            if let Some(id) = view.newline_block(nl).0 {
                out.insert(id);
            }
            read_to = Some(nl);
            if nl >= r.end {
                break;
            }
            pos = nl + 1;
        }
    }
    out.into_iter().collect()
}

/// The block ids of the paragraphs `ranges` touch, from the paragraph ends
/// (newline positions, sorted) and their ids.
#[cfg(test)]
pub(crate) fn touched_blocks(
    blocks: &[dr_doc::prose::BlockRef],
    ranges: &[Range<usize>],
) -> Vec<BlockId> {
    let mut out = BTreeSet::new();
    for r in ranges {
        // The first paragraph whose newline is at or after the start.
        let first = blocks.partition_point(|b| b.newline < r.start);
        for b in &blocks[first.min(blocks.len())..] {
            if let Some(id) = &b.id {
                out.insert(id.clone());
            }
            if b.newline >= r.end {
                break;
            }
        }
    }
    out.into_iter().collect()
}

type Listener = Arc<dyn Fn(&WsEvent) + Send + Sync>;

#[derive(Default)]
pub(crate) struct BusInner {
    next: u64,
    listeners: Vec<(u64, Listener)>,
}

pub(crate) type Bus = Arc<Mutex<BusInner>>;

/// Unsubscribes when dropped.
pub struct Subscription {
    bus: Weak<Mutex<BusInner>>,
    id: u64,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(bus) = self.bus.upgrade() {
            lock(&bus).listeners.retain(|(id, _)| *id != self.id);
        }
    }
}

pub(crate) fn subscribe(bus: &Bus, f: Listener) -> Subscription {
    let mut b = lock(bus);
    b.next += 1;
    let id = b.next;
    b.listeners.push((id, f));
    Subscription {
        bus: Arc::downgrade(bus),
        id,
    }
}

pub(crate) fn publish(bus: &Bus, event: &WsEvent) {
    let listeners: Vec<Listener> = lock(bus).listeners.iter().map(|(_, l)| l.clone()).collect();
    for l in listeners {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| l(event))).is_err() {
            log::error!("a workspace event listener panicked");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dr_doc::prose::BlockRef;

    fn b(id: &str, nl: usize) -> BlockRef {
        BlockRef {
            id: Some(BlockId::parse(id).unwrap()),
            newline: nl,
        }
    }

    #[test]
    fn only_the_index_of_a_document_with_text_is_news_for_words_and_search() {
        use dr_store::LocalChangeKind::Update;
        let index = |key: &str| is_text_index(&LocalChange::new("index", key, Update));
        // The book's text: entry prose modules.
        for key in ["body:e1/mod-prose", "body:e1/about"] {
            assert!(index(key), "{key}");
        }
        // The always-empty rows.
        for key in [
            "book:b1",
            "template:b1/tpl-chapter/mod-prose",
            "conversation:c1",
        ] {
            assert!(!index(key), "{key}");
        }
        // A document this build cannot name is not ruled out.
        assert!(index("synthetic-future:x"));
        // And only the index table is the index.
        assert!(!is_text_index(&LocalChange::new(
            "recent",
            "body:e1/mod-prose",
            Update
        )));
    }

    #[test]
    fn ranges_of_earlier_deltas_follow_the_later_ones() {
        let doc = loro::LoroDoc::new();
        let text = doc.get_text("body");
        text.insert(0, "0123456789").unwrap();
        doc.commit();
        let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let _sub = doc.subscribe_root(std::sync::Arc::new(move |e| {
            for c in &e.events {
                if let Diff::Text(delta) = &c.diff {
                    lock(&sink).push(ContainerChange {
                        target: c.target.clone(),
                        path: c.path.to_vec(),
                        diff: Diff::Text(delta.clone()),
                    });
                }
            }
        }));
        let edit = |f: &dyn Fn()| {
            f();
            doc.commit();
        };
        edit(&|| text.insert(8, "ab").unwrap());
        edit(&|| text.insert(0, "xyz").unwrap());
        assert_eq!(text.to_string(), "xyz01234567ab89");
        assert_eq!(prose_ranges(&lock(&seen)).0, [0..3, 11..13]);
        // Deleting around a change leaves the place; text put right before
        // one joins it.
        edit(&|| text.delete(10, 4).unwrap());
        edit(&|| text.insert(0, "w").unwrap());
        assert_eq!(text.to_string(), "wxyz01234569");
        assert_eq!(prose_ranges(&lock(&seen)).0, [0..4, 11..11]);
    }

    #[test]
    fn ranges_map_to_paragraphs() {
        // "ab\ncd\nef\n": newlines at 2, 5, 8.
        let blocks = [b("p1", 2), b("p2", 5), b("p3", 8)];
        let ids = |r: Range<usize>| {
            touched_blocks(&blocks, &[r])
                .into_iter()
                .map(|b| b.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(0..1), ["p1"]);
        assert_eq!(ids(3..3), ["p2"]);
        assert_eq!(ids(1..4), ["p1", "p2"]);
        assert_eq!(ids(6..8), ["p3"]);
        assert_eq!(ids(2..3), ["p1", "p2"]);
    }

    proptest::proptest! {
        /// Reading near the changes finds what reading every paragraph
        /// finds, for any body and any changed ranges.
        #[test]
        fn reading_near_the_changes_is_reading_everything(
            paras in proptest::collection::vec(0usize..700, 1..12),
            cuts in proptest::collection::vec((0usize..8000, 0usize..40), 0..6),
        ) {
            use dr_doc::prose::ProseDoc;
            use dr_model::DocId;
            let id = DocId::parse("node:n1").unwrap();
            let mut d = ProseDoc::create(id, 7).unwrap();
            let text: String = paras.iter().enumerate()
                .map(|(i, n)| "字".repeat(*n) + if i + 1 < paras.len() { "\n" } else { "" })
                .collect();
            d.edit(dr_model::Origin::User, |t| t.insert_paragraphs(0, &text).map(|_| ())).0.unwrap();
            let view = d.view();
            let len = view.len();
            let mut ranges: Vec<Range<usize>> = cuts.iter()
                .map(|(a, n)| { let a = a % (len + 1); a..(a + n).min(len) })
                .collect();
            ranges.sort_by_key(|r| (r.start, r.end));
            let mut merged: Vec<Range<usize>> = Vec::new();
            for r in ranges {
                match merged.last_mut() {
                    Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
                    _ => merged.push(r),
                }
            }
            proptest::prop_assert_eq!(
                touched_blocks_near(&view, &merged),
                touched_blocks(&view.blocks(), &merged)
            );
        }
    }
}
