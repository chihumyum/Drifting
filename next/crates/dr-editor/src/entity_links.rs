//! Entity links the editor writes on its own (人物链接): automatic links
//! while the author types, and repairing a link the author's edit broke.
//!
//! The 0.1 client's rules (`entity-link.ts`, `entity-link-name-runs.ts`,
//! `entity-link-repair.ts`), with dr-text's matcher (`dr_text::autolink`):
//!
//! - **Automatic links** (the setting `editor.auto_entity_links`, on by
//!   default): half a second after the author stops typing, the paragraphs
//!   they typed in are matched against the title and aliases of every entry
//!   whose own 「自动链接」 is on (`kernel-v5.md` §16; verbatim, a Latin
//!   name only between word boundaries, leftmost-longest, a document never
//!   links to itself). A link picked
//!   with @ is recorded as manual ([`picked_link_value`]) and never touched
//!   by them ([`protect_v3`]). Whether a link shows is not decided here:
//!   [`crate::links::DriftingExtension::show`]. A name already linked to its target is left
//!   alone; a name partly linked to it is linked whole (a split link heals);
//!   a shorter name inside it linked to someone else gives way to the
//!   longer one. The links are part of the typing's undo step: one ⌘Z takes
//!   back the typing and its links.
//! - **Repair**: when the author's edit turns a link's text into something
//!   that is no longer a name or alias of its target (deleting 格 from
//!   约格), the link comes off the whole run; another alias of the same
//!   target keeps it. Only the link at the caret is checked, so links on
//!   text that never was a name stay. A linked Latin name the edit runs on
//!   into a word (「beth」 typed right after 「Eliza」) comes off too
//!   (2026-12-04).
//!
//! The rule itself is F3's ([`dr_workspace::autolink::plan`], which only
//! computes): the editor gives it a paragraph's text and links and writes
//! what comes back as the author, so the commands and the editor link by
//! one rule.
//!
//! Changed on purpose: the editor only links what the author typed. The
//! 0.1 client also scanned whole documents when they opened and after an
//! Agent's or a sync's write, as the author, which put links into the
//! author's undo history for text they did not type. Linking other writers'
//! text belongs to their commands, and so does linking a name the book has
//! just gained in the text already written (`element.create` / `update`,
//! `chapter.*`, `idea.*`: F3's `autolink`, with the command's origin, so
//! an editor open on the document shows the links as someone else's write,
//! outside the author's ⌘Z, and the command's own undo takes them back).

use std::collections::{HashMap, HashSet};

use dr_model::kind::EntityKind;
use dr_text::autolink::{LinkMatcher, LinkName, LinkTarget};
use dr_workspace::Workspace;
pub use dr_workspace::autolink::{LinkEdit, LinkRun};
use gpui_prose::text::{Line, ProseDoc};
use loro::LoroValue;

/// Which group of the @ picker a name is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NameGroup {
    /// Element names and aliases (要素).
    Element,
    /// Chapter titles (章节).
    Chapter,
    /// Idea titles (构想).
    Idea,
    Entry,
    /// Asset-library files (`kernel-v5.md` §6, `@` picker only; never auto-linked).
    Asset,
    Other,
}

impl NameGroup {
    /// The group's heading in the picker.
    pub fn label(self) -> &'static str {
        match self {
            NameGroup::Element => "要素",
            NameGroup::Chapter => "章节",
            NameGroup::Idea => "构想",
            NameGroup::Entry => "", // The v3 host supplies its localized heading.
            NameGroup::Asset => "", // Separated by a hairline below entries.
            NameGroup::Other => "其他",
        }
    }
}

/// Compares names as Chinese readers sort them: by pinyin (ICU's zh
/// collation), Latin letters alongside.
pub fn compare_names(a: &str, b: &str) -> std::cmp::Ordering {
    use std::sync::OnceLock;
    static COLLATOR: OnceLock<Option<icu_collator::CollatorBorrowed<'static>>> = OnceLock::new();
    let collator = COLLATOR.get_or_init(|| {
        let zh = icu_locale_core::locale!("zh");
        icu_collator::Collator::try_new((&zh).into(), Default::default()).ok()
    });
    match collator {
        Some(c) => c.compare(a, b).then_with(|| a.cmp(b)),
        None => a.cmp(b),
    }
}

/// How a name answers what is written after the `@`, the best first: Enter
/// takes the first row, so the name written out is that row (X-ent2-7: a
/// chapter called after 阿Q came before him).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Matched {
    Whole,
    Part,
    /// By its pinyin initials.
    Initials,
}

/// Matches of one kind are ordered by pinyin ([`compare_picker_matches`]).
fn picker_match(name: &str, initials: &crate::pinyin::Initials, query: &str) -> Option<Matched> {
    let name = name.trim().to_lowercase();
    if name == query {
        Some(Matched::Whole)
    } else if name.contains(query) {
        Some(Matched::Part)
    } else {
        initials.matches(query).then_some(Matched::Initials)
    }
}

fn compare_picker_matches(a: (Matched, &str), b: (Matched, &str)) -> std::cmp::Ordering {
    a.0.cmp(&b.0).then_with(|| compare_names(a.1, b.1))
}

/// Search names for entry pickers that show one row per entry. Their host
/// controls which entries are eligible; the matching name only ranks the
/// row, so selecting an alias still inserts the entry's title.
#[derive(Debug, Default)]
pub struct EntrySearch {
    names: HashMap<String, Vec<(String, crate::pinyin::Initials)>>,
}

impl EntrySearch {
    pub fn new(
        entries: impl IntoIterator<Item = (String, String, impl IntoIterator<Item = String>)>,
    ) -> Self {
        Self {
            names: entries
                .into_iter()
                .map(|(id, title, aliases)| {
                    let names = std::iter::once(title)
                        .chain(aliases)
                        .map(|name| {
                            let initials = crate::pinyin::Initials::of(&name);
                            (name, initials)
                        })
                        .collect();
                    (id, names)
                })
                .collect(),
        }
    }

    pub fn search<'a>(&self, query: &str, ids: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
        let query = query.trim().to_lowercase();
        let mut hits: Vec<_> = ids
            .into_iter()
            .filter_map(|id| {
                let names = self.names.get(id)?;
                let best = if query.is_empty() {
                    (Matched::Part, names.first()?.0.as_str())
                } else {
                    names
                        .iter()
                        .filter_map(|(name, initials)| {
                            Some((picker_match(name, initials, &query)?, name.as_str()))
                        })
                        .min_by(|a, b| compare_picker_matches(*a, *b))?
                };
                Some((id, best))
            })
            .collect();
        hits.sort_by(|a, b| compare_picker_matches(a.1, b.1));
        hits.into_iter().map(|(id, _)| id).collect()
    }
}

/// Every name a link can point at, compiled.
#[derive(Clone)]
pub struct NameIndex {
    matcher: std::sync::Arc<LinkMatcher<LinkTarget>>,
    /// The pinyin initials of each of the matcher's names, in its order.
    initials: std::sync::Arc<Vec<crate::pinyin::Initials>>,
    /// The names of each target id.
    names: std::sync::Arc<HashMap<String, HashSet<String>>>,
    /// The group of each target id that is not an element.
    groups: std::sync::Arc<HashMap<String, NameGroup>>,
}

impl NameIndex {
    pub fn new(names: Vec<LinkName<LinkTarget>>) -> NameIndex {
        let mut by_target: HashMap<String, HashSet<String>> = HashMap::new();
        for n in &names {
            by_target
                .entry(n.target.id.clone())
                .or_default()
                .insert(n.name.trim().to_owned());
        }
        let matcher = std::sync::Arc::new(LinkMatcher::new(names));
        Self::from_matcher(matcher, by_target, HashMap::new())
    }

    fn from_matcher(
        matcher: std::sync::Arc<LinkMatcher<LinkTarget>>,
        by_target: HashMap<String, HashSet<String>>,
        groups: HashMap<String, NameGroup>,
    ) -> NameIndex {
        let initials = matcher
            .names()
            .iter()
            .map(|n| crate::pinyin::Initials::of(&n.name))
            .collect();
        NameIndex {
            matcher,
            initials: std::sync::Arc::new(initials),
            names: std::sync::Arc::new(by_target),
            groups: std::sync::Arc::new(groups),
        }
    }

    /// Says which targets are chapters and which are ideas (both are nodes
    /// to the matcher).
    pub fn with_groups(mut self, groups: HashMap<String, NameGroup>) -> NameIndex {
        self.groups = std::sync::Arc::new(groups);
        self
    }

    /// The picker's group of `target`.
    pub fn group(&self, target: &LinkTarget) -> NameGroup {
        match target.kind {
            EntityKind::Element => NameGroup::Element,
            _ => self
                .groups
                .get(&target.id)
                .copied()
                .unwrap_or(NameGroup::Other),
        }
    }

    /// The names that link by themselves in `book` (the title and aliases of
    /// every entry whose own 「自动链接」 is on, `kernel-v5.md` §16), leaving
    /// out document `exclude` (`body:<entry>/<module>`, …: a document never
    /// links to itself). Read on the book document's holder thread. The @
    /// picker lists every live entry instead
    /// (`dr_workspace::Workspace::book_mention_names`).
    pub fn load(ws: &Workspace, book: &str, exclude: &[&str]) -> Result<NameIndex, String> {
        use std::sync::{Mutex, OnceLock};
        type CacheKey = (u64, String);
        type CacheEntry = (String, NameIndex);
        static FULL_CACHE: OnceLock<Mutex<HashMap<CacheKey, CacheEntry>>> = OnceLock::new();

        let (version, all, full_matcher) = ws.book_link_cache(book).map_err(|e| e.to_string())?;
        if exclude.is_empty() {
            let key = (ws.instance_id(), book.to_owned());
            let cache = FULL_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
            if let Some((ver, idx)) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key)
                && *ver == version
            {
                return Ok(idx.clone());
            }
            let mut by_target: HashMap<String, HashSet<String>> = HashMap::new();
            let mut groups = HashMap::new();
            for n in all.iter() {
                by_target
                    .entry(n.target.id.clone())
                    .or_default()
                    .insert(n.name.trim().to_owned());
                if n.target.kind == EntityKind::Entry {
                    groups
                        .entry(n.target.id.clone())
                        .or_insert(NameGroup::Entry);
                }
            }
            let idx = NameIndex::from_matcher(full_matcher, by_target, groups);
            let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
            if guard.len() >= 64 {
                guard.clear();
            }
            guard.insert(key, (version, idx.clone()));
            return Ok(idx);
        }

        let exclude: HashSet<String> = exclude
            .iter()
            .map(|d| {
                let id = d.split_once(':').map_or(*d, |(_, id)| id);
                if d.starts_with("body:") {
                    id.split('/').next().unwrap_or(id)
                } else {
                    id
                }
                .to_owned()
            })
            .collect();
        let mut names = Vec::with_capacity(all.len());
        let mut groups = HashMap::new();
        for n in all.iter() {
            if exclude.contains(&n.target.id) {
                continue;
            }
            if n.target.kind == EntityKind::Entry {
                groups
                    .entry(n.target.id.clone())
                    .or_insert(NameGroup::Entry);
            }
            names.push(n.clone());
        }
        Ok(NameIndex::new(names).with_groups(groups))
    }

    pub fn is_empty(&self) -> bool {
        self.matcher.is_empty()
    }

    /// Whether `text` is a name or alias of target `id`.
    pub fn is_name_of(&self, text: &str, id: &str) -> bool {
        self.names
            .get(id)
            .is_some_and(|names| names.contains(text.trim()))
    }

    /// Names that contain `query` (case-insensitive) or whose pinyin
    /// initials it spells ([`crate::pinyin`]: `yg` for 约格), grouped
    /// (elements, then chapters, then ideas); within a group the name that is
    /// it first, then those that contain it, then those that spell it, each by
    /// pinyin: the @ picker's rows. Each row is
    /// `(name, target, group)`; an alias is a row of its own.
    pub fn search(&self, query: &str, limit: usize) -> Vec<(String, LinkTarget, NameGroup)> {
        let q = query.to_lowercase();
        let mut rows: Vec<(Matched, String, LinkTarget, NameGroup)> = self
            .matcher
            .names()
            .iter()
            .zip(self.initials.iter())
            .filter_map(|(n, initials)| {
                Some((
                    picker_match(&n.name, initials, &q)?,
                    n.name.clone(),
                    n.target.clone(),
                    self.group(&n.target),
                ))
            })
            .collect();
        rows.sort_by(|a, b| {
            a.3.cmp(&b.3)
                .then_with(|| compare_picker_matches((a.0, &a.1), (b.0, &b.1)))
        });
        rows.truncate(limit);
        rows.into_iter().map(|(_, n, t, g)| (n, t, g)).collect()
    }

    /// Whether an element is called `name` exactly (case-insensitive), for
    /// the picker's 「创建要素」 row.
    pub fn has_element_named(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.matcher
            .names()
            .iter()
            .any(|n| n.target.kind == EntityKind::Element && n.name.to_lowercase() == name)
    }
}

/// The entity-link runs of a paragraph (adjacent spans of one target
/// joined), in characters.
pub fn link_runs(line: &Line) -> Vec<LinkRun> {
    let text = line.text.as_ref();
    let char_of = |byte: usize| text[..byte].chars().count();
    let mut runs: Vec<LinkRun> = Vec::new();
    for span in line.spans.iter() {
        let range = char_of(span.range.start)..char_of(span.range.end);
        for (target, _) in span.marks.entities() {
            match runs
                .iter_mut()
                .rev()
                .find(|r| r.target == target && r.range.end == range.start)
            {
                Some(run) => run.range.end = range.end,
                None => runs.push(LinkRun {
                    range: range.clone(),
                    target: target.to_owned(),
                }),
            }
        }
    }
    runs.sort_by_key(|r| (r.range.start, r.range.end));
    runs
}

/// The automatic links paragraph `text` gains, given its link `runs`: F3's
/// rule ([`dr_workspace::autolink::plan`]) over the whole paragraph.
pub fn autolink(text: &str, runs: &[LinkRun], index: &NameIndex) -> Vec<LinkEdit> {
    dr_workspace::autolink::plan(text, runs, &index.matcher, 0..text.chars().count())
}

/// The text of each link run of a paragraph: `(target id, text)`.
pub fn run_texts(text: &str, runs: &[LinkRun]) -> Vec<(String, String)> {
    runs.iter()
        .map(|run| {
            let t: String = text
                .chars()
                .skip(run.range.start)
                .take(run.range.len())
                .collect();
            (run.target.clone(), t)
        })
        .collect()
}

/// The links the author's edit at `caret` broke. A link run touching the
/// caret comes off when its text before the edit (`before`: the
/// paragraph's runs then, from [`run_texts`]) was a name or alias of its
/// target and its text now is not (deleting 格 from 约格). A link whose
/// text was not a current name before the edit is left alone: one on
/// pasted or arbitrary text, and one on an old name after its target was
/// renamed (the link is by id, so a rename breaks nothing; the 0.1
/// client's `repairEditedLinks`).
///
/// A link run that is still a name of its target comes off when the edit
/// made its Latin end run on into a Latin letter or digit (typing 「beth」
/// right after a linked 「Eliza」, or deleting the space between them): a
/// Latin name is a name only between word boundaries (the author,
/// 2026-12-04; `dr_text::autolink`). The run touches the caret, or ends
/// right before the character just typed after it.
pub fn repairs(
    text: &str,
    runs: &[LinkRun],
    caret: usize,
    index: &NameIndex,
    before: &[(String, String)],
) -> Vec<LinkEdit> {
    runs.iter()
        .filter(|run| run.range.start <= caret && caret <= run.range.end + 1)
        .filter(|run| {
            let now: String = text
                .chars()
                .skip(run.range.start)
                .take(run.range.len())
                .collect();
            if index.is_name_of(&now, &run.target) {
                return runs_on_into_a_word(text, run.range.clone());
            }
            if caret > run.range.end {
                return false;
            }
            // Its text before the edit: a run of the same target that the
            // edit changed, and that was a name then.
            let same: Vec<&(String, String)> =
                before.iter().filter(|(t, _)| *t == run.target).collect();
            !same.iter().any(|(_, was)| *was == now)
                && same
                    .iter()
                    .any(|(_, was)| index.is_name_of(was, &run.target))
        })
        .map(|run| LinkEdit::Unlink {
            range: run.range.clone(),
            target: run.target.clone(),
        })
        .collect()
}

/// Whether the text on `range` of `text` has a Latin letter or digit at an
/// end with another one right outside it (the matcher's word boundary,
/// [`dr_text::autolink::is_word_char`]).
fn runs_on_into_a_word(text: &str, range: std::ops::Range<usize>) -> bool {
    use dr_text::autolink::is_word_char;
    if range.is_empty() {
        return false;
    }
    let at = |i: usize| text.chars().nth(i);
    let first = at(range.start).is_some_and(is_word_char);
    let last = at(range.end - 1).is_some_and(is_word_char);
    (first && range.start > 0 && at(range.start - 1).is_some_and(is_word_char))
        || (last && at(range.end).is_some_and(is_word_char))
}

/// The value dr-doc stores on an automatic entity link to `target` (no deep
/// link).
pub fn link_value(target: &LinkTarget) -> LoroValue {
    crate::convert::entity_value(&dr_model::prose::EntityLink {
        target: target.id.clone(),
        kind: target.kind.clone(),
        block: None,
        end_block: None,
        manual: false,
    })
}

/// The value of a link to `target` the author picked with @: a link to an
/// entry is marked manual ([`dr_model::prose::LINK_MANUAL`]), so it shows
/// whatever the switches of automatic linking say and automatic linking
/// leaves it alone ([`protect_v3`], `kernel-v5.md` §16). A file link has no
/// switch and is stored as before.
pub fn picked_link_value(target: &LinkTarget) -> LoroValue {
    crate::convert::entity_value(&dr_model::prose::EntityLink {
        target: target.id.clone(),
        kind: target.kind.clone(),
        block: None,
        end_block: None,
        manual: target.kind == EntityKind::Entry,
    })
}

/// Applies `edits` on paragraph `line_ix` of `doc` as the author: one
/// commit, so however many names a paragraph has, one undo takes their links
/// back with the typing.
pub fn apply(doc: &mut ProseDoc, line_ix: usize, edits: &[LinkEdit]) {
    use gpui_prose::{schema::inline::entity_key, text::Edit};
    let start = doc.line_start(line_ix);
    let edits: Vec<_> = edits
        .iter()
        .map(|edit| match edit {
            LinkEdit::Unlink { range, target } => (range, entity_key(target), None),
            LinkEdit::Link { range, target } => {
                (range, entity_key(&target.id), Some(link_value(target)))
            }
        })
        .map(|(range, key, value)| (start + range.start..start + range.end, key, value))
        .collect();
    let edits: Vec<_> = edits
        .iter()
        .map(|(range, key, value)| {
            let range = range.clone();
            match value.clone() {
                Some(value) => Edit::Mark { range, key, value },
                None => Edit::Unmark { range, key },
            }
        })
        .collect();
    doc.edit_batch(&edits, gpui_prose::text::ORIGIN_USER);
}

/// Automatic matching and repair may only change bare v3 entry marks.
/// Preserve module/block/material/unknown representations, links picked with
/// @ (their value carries [`dr_model::prose::LINK_MANUAL`], so it is not
/// bare) and overlapping runs.
pub fn protect_v3(line: &Line, edits: Vec<LinkEdit>) -> Vec<LinkEdit> {
    let protected: Vec<_>=line.spans.iter().filter(|s|s.marks.entities().any(|(_,v)| {
        !matches!(v,LoroValue::Map(m) if m.len()==1 && m.get("kind")==Some(&LoroValue::from("entry")))
    })).map(|s|line.text[..s.range.start].chars().count()..line.text[..s.range.end].chars().count()).collect();
    edits
        .into_iter()
        .filter(|edit| {
            let range = match edit {
                LinkEdit::Link { range, .. } | LinkEdit::Unlink { range, .. } => range,
            };
            !protected
                .iter()
                .any(|p| p.start < range.end && range.start < p.end)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use super::*;

    fn index() -> NameIndex {
        let el =
            |name: &str, id: &str| LinkName::new(name, LinkTarget::new(EntityKind::Element, id));
        NameIndex::new(vec![
            el("叶青", "e1"),
            el("叶青知", "e2"),
            el("约格", "e3"),
            el("老约", "e3"),
            LinkName::new("码头", LinkTarget::new(EntityKind::Node, "c1")),
        ])
    }

    fn run(range: Range<usize>, target: &str) -> LinkRun {
        LinkRun {
            range,
            target: target.to_owned(),
        }
    }

    fn link(range: Range<usize>, kind: EntityKind, id: &str) -> LinkEdit {
        LinkEdit::Link {
            range,
            target: LinkTarget::new(kind, id),
        }
    }

    #[test]
    fn names_link_longest_first_and_once() {
        let ix = index();
        assert_eq!(
            autolink("叶青知到达码头。", &[], &ix),
            [
                link(0..3, EntityKind::Element, "e2"),
                link(5..7, EntityKind::Node, "c1")
            ]
        );
        // Already linked: nothing.
        assert_eq!(autolink("叶青知", &[run(0..3, "e2")], &ix), []);
        // Partly linked to the same target: linked whole (a split heals).
        assert_eq!(
            autolink("叶青知", &[run(0..1, "e2"), run(2..3, "e2")], &ix),
            [link(0..3, EntityKind::Element, "e2")]
        );
    }

    #[test]
    fn a_longer_name_takes_over_a_shorter_link() {
        let ix = index();
        // 叶青 was linked as typed; 知 completes 叶青知.
        assert_eq!(
            autolink("叶青知", &[run(0..2, "e1")], &ix),
            [
                LinkEdit::Unlink {
                    range: 0..2,
                    target: "e1".into()
                },
                link(0..3, EntityKind::Element, "e2")
            ]
        );
        // Someone else's link reaching past the name: left alone.
        assert_eq!(autolink("叶青知道", &[run(0..4, "e9")], &ix), []);
        // Someone else's link on exactly the name (renamed away, the name
        // taken since): the link stays.
        assert_eq!(autolink("叶青知", &[run(0..3, "e9")], &ix), []);
    }

    #[test]
    fn a_broken_name_loses_its_link() {
        let ix = index();
        let was = |t: &str| vec![("e3".to_owned(), t.to_owned())];
        // 约格 → 约 (格 deleted, caret after 约).
        assert_eq!(
            repairs("约来了", &[run(0..1, "e3")], 1, &ix, &was("约格")),
            [LinkEdit::Unlink {
                range: 0..1,
                target: "e3".into()
            }]
        );
        // Another alias of the same target keeps it.
        assert_eq!(
            repairs("老约来了", &[run(0..2, "e3")], 2, &ix, &was("约格")),
            []
        );
        // A link away from the caret is not checked.
        assert_eq!(
            repairs("约来了", &[run(0..1, "e3")], 3, &ix, &was("约格")),
            []
        );
        // A link on text that was never a name of a known target stays.
        assert_eq!(repairs("某某", &[run(0..2, "zz")], 2, &ix, &[]), []);
        // Renamed: the link's text is an old name (not a name now); typing
        // inside it does not take the link off.
        assert_eq!(
            repairs("约克先生", &[run(0..2, "e3")], 1, &ix, &was("约克")),
            []
        );
        // Nothing known about the text before: left alone.
        assert_eq!(repairs("约来了", &[run(0..1, "e3")], 1, &ix, &[]), []);
    }

    /// A Latin name stops at word boundaries (2026-12-04): typing on links
    /// nothing inside a word, and a linked name the author runs on into a
    /// word loses its link.
    #[test]
    fn a_latin_name_is_linked_and_kept_only_between_word_boundaries() {
        let el =
            |name: &str, id: &str| LinkName::new(name, LinkTarget::new(EntityKind::Element, id));
        let ix = NameIndex::new(vec![
            el("Elizabeth Bennet", "liz"),
            el("Eliza", "liz"),
            el("阿Q", "q"),
        ]);
        assert_eq!(autolink("Elizabeth came.", &[], &ix), []);
        assert_eq!(
            autolink("Eliza came, 阿Q正传", &[], &ix),
            [
                link(0..5, EntityKind::Element, "liz"),
                link(12..14, EntityKind::Element, "q")
            ]
        );
        let was = vec![("liz".to_owned(), "Eliza".to_owned())];
        let unlink = |range: Range<usize>| LinkEdit::Unlink {
            range,
            target: "liz".into(),
        };
        // 「b」 typed right after a linked 「Eliza」 (the caret after it).
        assert_eq!(
            repairs("Elizab", &[run(0..5, "liz")], 6, &ix, &was),
            [unlink(0..5)]
        );
        // The space between 「Eliza」 and 「beth」 deleted.
        assert_eq!(
            repairs("Elizabeth", &[run(0..5, "liz")], 5, &ix, &was),
            [unlink(0..5)]
        );
        // A letter typed right before it.
        assert_eq!(
            repairs("xEliza", &[run(1..6, "liz")], 1, &ix, &was),
            [unlink(1..6)]
        );
        // Punctuation or a space after it, or a Chinese character after a
        // Chinese end: kept.
        assert_eq!(repairs("Eliza's", &[run(0..5, "liz")], 6, &ix, &was), []);
        assert_eq!(repairs("Eliza ", &[run(0..5, "liz")], 6, &ix, &was), []);
        assert_eq!(repairs("老阿Q", &[run(1..3, "q")], 1, &ix, &[]), []);
        // A run on its Latin end: 「阿Q」 with 「x」 after it.
        assert_eq!(
            repairs("阿Qx", &[run(0..2, "q")], 3, &ix, &[]),
            [LinkEdit::Unlink {
                range: 0..2,
                target: "q".into()
            }]
        );
        // Away from the caret: not checked.
        assert_eq!(
            repairs("Elizabeth and more", &[run(0..5, "liz")], 18, &ix, &was),
            []
        );
    }

    #[test]
    fn the_picker_searches_names_and_aliases() {
        let ix = index();
        let rows: Vec<String> = ix.search("约", 30).into_iter().map(|r| r.0).collect();
        // Pinyin order: lǎo before yuē.
        assert_eq!(rows, ["老约", "约格"]);
        let rows: Vec<String> = ix.search("", 30).into_iter().map(|r| r.0).collect();
        assert_eq!(
            rows.last().map(String::as_str),
            Some("码头"),
            "elements first"
        );
        assert!(ix.has_element_named("约格") && !ix.has_element_named("约"));
    }

    #[test]
    fn the_picker_finds_names_by_their_pinyin_initials() {
        let ix = index();
        let rows: Vec<String> = ix.search("yg", 30).into_iter().map(|r| r.0).collect();
        assert_eq!(rows, ["约格"]);
        let rows: Vec<String> = ix.search("YQ", 30).into_iter().map(|r| r.0).collect();
        assert_eq!(rows, ["叶青", "叶青知"]);
        // A name that holds the query comes before one that only spells it.
        let ix = NameIndex::new(vec![
            LinkName::new("林雨", LinkTarget::new(EntityKind::Element, "e1")),
            LinkName::new("Lynn", LinkTarget::new(EntityKind::Element, "e2")),
        ]);
        let rows: Vec<String> = ix.search("ly", 30).into_iter().map(|r| r.0).collect();
        assert_eq!(rows, ["Lynn", "林雨"]);
    }

    /// The name written out comes before the ones it is part of (X-ent2-7),
    /// an alias too, in both searches.
    #[test]
    fn the_picker_puts_the_name_written_out_first() {
        let chapter = "《阿Q正传》的发表";
        let ix = NameIndex::new(vec![
            LinkName::new(chapter, LinkTarget::new(EntityKind::Entry, "c")),
            LinkName::new("阿Q", LinkTarget::new(EntityKind::Entry, "q")),
        ]);
        let first = |ix: &NameIndex, q: &str| ix.search(q, 30).remove(0).0;
        assert_eq!(first(&ix, "阿q"), "阿Q");
        assert_eq!(first(&ix, "阿Q正"), chapter);

        let none = Vec::<String>::new();
        let search = EntrySearch::new([
            ("c".to_owned(), chapter.to_owned(), none.clone()),
            ("q".to_owned(), "阿桂".to_owned(), vec!["阿Q".to_owned()]),
        ]);
        assert_eq!(search.search("阿Q ", ["c", "q"]), ["q", "c"]);
    }

    #[test]
    fn the_picker_groups_elements_chapters_and_ideas() {
        let node =
            |name: &str, id: &str| LinkName::new(name, LinkTarget::new(EntityKind::Node, id));
        let el =
            |name: &str, id: &str| LinkName::new(name, LinkTarget::new(EntityKind::Element, id));
        let ix = NameIndex::new(vec![
            node("潮水", "i1"),
            node("码头", "c1"),
            el("周阿婆", "e1"),
            node("灯塔", "c2"),
            el("安娜", "e2"),
        ])
        .with_groups(HashMap::from([
            ("c1".to_owned(), NameGroup::Chapter),
            ("c2".to_owned(), NameGroup::Chapter),
            ("i1".to_owned(), NameGroup::Idea),
        ]));
        let rows: Vec<(String, NameGroup)> = ix
            .search("", 30)
            .into_iter()
            .map(|(n, _, g)| (n, g))
            .collect();
        // Elements, chapters, ideas; pinyin within each (ān before zhōu,
        // dēng before mǎ).
        assert_eq!(
            rows,
            [
                ("安娜".to_owned(), NameGroup::Element),
                ("周阿婆".to_owned(), NameGroup::Element),
                ("灯塔".to_owned(), NameGroup::Chapter),
                ("码头".to_owned(), NameGroup::Chapter),
                ("潮水".to_owned(), NameGroup::Idea),
            ]
        );
    }
}
