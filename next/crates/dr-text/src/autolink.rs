//! Where names occur in text, for automatic entity links (人物自动链接).
//!
//! The rule of the 0.1 client (`crates/drifting-document/src/entity_links.rs`,
//! `src/renderer/lib/entity-link-names.ts`), kept:
//!
//! - every name is matched verbatim: case-sensitive;
//! - at each position the longest name wins, matches never overlap, and the
//!   scan goes left to right (leftmost-longest);
//! - the same name given twice: the later entry wins (a JavaScript `Map`),
//!   so chapter and idea titles, added after element names, take a name an
//!   element also has;
//! - a document never links to itself, nor a patch to its own element.
//!
//! Changed on purpose:
//!
//! - names are trimmed and a name that is empty after trimming is ignored
//!   (0.1 ignored only the empty string; a name of spaces would have matched
//!   every run of spaces);
//! - a name that two live elements share after a merge (dr-doc marks the
//!   later one with `name_conflict`) links only to the element that keeps it,
//!   so automatic links never guess between two people;
//! - matching runs over a paragraph's text, not one style run at a time, so a
//!   half-bold name is still found;
//! - a Latin name stops at word boundaries (the author, 2026-12-04, r1204b
//!   A): at each end of an occurrence where the name's own character is a
//!   Latin letter or a digit ([`is_word_char`]), the character of the text
//!   next to it must not be one too. 「Eliza」 is no longer found inside
//!   「Elizabeth」, nor 「Mira」 inside 「Miranda」. An end where the name
//!   has any other character (a Chinese one, a full stop) is not checked,
//!   so 「阿Q」 is still found in 「阿Q正传」 and Chinese names match as they
//!   did. An occurrence that fails the check is not there at all: the
//!   longest name that passes at the leftmost place wins, as before. (0.1
//!   matched without boundaries as the author typed; its sample writer
//!   already linked Latin names between word boundaries.)
//!
//! This module only finds positions; writing links is the editor's and the
//! commands' job (M12).

use std::collections::HashMap;
use std::ops::Range;

use aho_corasick::{AhoCorasick, MatchKind};

use dr_doc::prose::{Paragraph, ProseView};
use dr_model::id::BlockId;
use dr_model::kind::EntityKind;
use prose_metrics::is_js_whitespace;

/// What a name links to.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LinkTarget {
    pub kind: EntityKind,
    pub id: String,
}

impl LinkTarget {
    pub fn new(kind: EntityKind, id: impl Into<String>) -> Self {
        Self {
            kind,
            id: id.into(),
        }
    }
}

/// One name and what it links to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkName<T> {
    pub name: String,
    pub target: T,
}

impl<T> LinkName<T> {
    pub fn new(name: impl Into<String>, target: T) -> Self {
        Self {
            name: name.into(),
            target,
        }
    }
}

/// One occurrence of a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkMatch {
    /// Unicode-scalar range in the text searched.
    pub range: Range<usize>,
    /// Index into [`LinkMatcher::names`].
    pub name: usize,
}

/// A link a document could gain: where, and to what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuggestedLink<T> {
    /// The paragraph's block id (as readers see it).
    pub block: Option<BlockId>,
    /// Unicode-scalar range in the whole document.
    pub range: Range<usize>,
    pub target: T,
}

/// Whether `c` is a letter or a digit of the Latin script, which a Latin
/// name must not run on into: ASCII letters and digits, the accented and
/// other letters of the Latin blocks (é, ñ, ß, ø, ł, ơ, …), combining
/// accents (they belong to the letter before them), the Latin ligatures (ﬁ)
/// and the full-width Latin letters and digits. Letters of other scripts
/// (Chinese, Japanese, Cyrillic, Greek, …) are not.
pub fn is_word_char(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric();
    }
    match c as u32 {
        // Combining Diacritical Marks.
        0x0300..=0x036F => true,
        // Latin-1 Supplement (ª, º and the letters, not × or ÷), Latin
        // Extended-A and -B, IPA Extensions.
        0x00AA | 0x00BA | 0x00C0..=0x00D6 | 0x00D8..=0x00F6 | 0x00F8..=0x02AF => true,
        // Latin Extended Additional, -C, -D and -E; the ligatures ﬀ–ﬆ.
        0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF | 0xAB30..=0xAB6F | 0xFB00..=0xFB06 => {
            c.is_alphanumeric()
        }
        // Full-width digits and Latin letters.
        0xFF10..=0xFF19 | 0xFF21..=0xFF3A | 0xFF41..=0xFF5A => true,
        _ => false,
    }
}

/// A compiled set of names.
pub struct LinkMatcher<T> {
    names: Vec<LinkName<T>>,
    /// Per name: whether its first and its last character are
    /// [`is_word_char`]s, so that end of an occurrence is checked.
    bounded: Vec<(bool, bool)>,
    automaton: Option<AhoCorasick>,
}

impl<T> LinkMatcher<T> {
    /// Compile `names`. Names are trimmed; empty ones are ignored; for a name
    /// given twice the later target replaces the earlier one, keeping the
    /// first one's place.
    pub fn new(names: impl IntoIterator<Item = LinkName<T>>) -> Self {
        let mut out: Vec<LinkName<T>> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for n in names {
            let name = n.name.trim_matches(is_js_whitespace);
            if name.is_empty() {
                continue;
            }
            match index.get(name) {
                Some(&i) => out[i].target = n.target,
                None => {
                    index.insert(name.to_string(), out.len());
                    out.push(LinkName {
                        name: name.to_string(),
                        target: n.target,
                    });
                }
            }
        }
        // Every occurrence of every name, overlapping: one that fails the
        // word-boundary check must not hide a shorter name at the same place
        // or one starting inside it, so [`Self::find`] picks the
        // leftmost-longest among those that pass.
        let automaton = (!out.is_empty()).then(|| {
            AhoCorasick::builder()
                .match_kind(MatchKind::Standard)
                .build(out.iter().map(|n| n.name.as_str()))
                .expect("names compile into an automaton")
        });
        let bounded = out
            .iter()
            .map(|n| {
                (
                    n.name.chars().next().is_some_and(is_word_char),
                    n.name.chars().next_back().is_some_and(is_word_char),
                )
            })
            .collect();
        Self {
            names: out,
            bounded,
            automaton,
        }
    }

    /// The names after trimming and de-duplication, in first-seen order.
    pub fn names(&self) -> &[LinkName<T>] {
        &self.names
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub fn target(&self, m: &LinkMatch) -> &T {
        &self.names[m.name].target
    }

    /// Every occurrence in `text`: on word boundaries where the name is
    /// Latin (module documentation), leftmost-longest, non-overlapping, in
    /// order. Ranges are in Unicode scalars.
    pub fn find(&self, text: &str) -> Vec<LinkMatch> {
        let Some(ac) = &self.automaton else {
            return Vec::new();
        };
        // The occurrences that pass (byte ranges), longest first where
        // several start at one place.
        let mut found: Vec<(usize, usize, usize)> = ac
            .find_overlapping_iter(text)
            .filter_map(|m| {
                let name = m.pattern().as_usize();
                let (first, last) = self.bounded[name];
                let runs_on_before = first
                    && text[..m.start()]
                        .chars()
                        .next_back()
                        .is_some_and(is_word_char);
                let runs_on_after =
                    last && text[m.end()..].chars().next().is_some_and(is_word_char);
                (!runs_on_before && !runs_on_after).then_some((m.start(), m.end(), name))
            })
            .collect();
        found.sort_unstable_by_key(|&(start, end, _)| (start, std::cmp::Reverse(end)));
        let mut out = Vec::new();
        // Byte offsets to scalar offsets, counted as the scan moves on.
        let mut byte = 0usize;
        let mut chars = 0usize;
        let mut to_chars = |b: usize| {
            chars += text[byte..b].chars().count();
            byte = b;
            chars
        };
        let mut free_from = 0usize;
        for (start, end, name) in found {
            if start < free_from {
                continue;
            }
            free_from = end;
            let start = to_chars(start);
            let end = to_chars(end);
            out.push(LinkMatch {
                range: start..end,
                name,
            });
        }
        out
    }
}

impl<T: PartialEq + Clone> LinkMatcher<T> {
    /// Occurrences in one paragraph that are not already linked to their
    /// target over their whole length. `link_target` reads the target of an
    /// existing link the way this matcher's targets are spelled. Ranges are
    /// in the whole document.
    pub fn suggest_in(
        &self,
        p: &Paragraph,
        link_target: impl Fn(&dr_model::prose::EntityLink) -> T,
    ) -> Vec<SuggestedLink<T>> {
        let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
        let found = self.find(&text);
        if found.is_empty() {
            return Vec::new();
        }
        // Each run's range in the paragraph and its links' targets.
        let mut runs: Vec<(Range<usize>, Vec<T>)> = Vec::with_capacity(p.runs.len());
        let mut at = 0usize;
        for r in &p.runs {
            let n = r.text.chars().count();
            runs.push((
                at..at + n,
                r.marks.entities.iter().map(&link_target).collect(),
            ));
            at += n;
        }
        found
            .into_iter()
            .filter(|m| {
                let target = self.target(m);
                // Linked already when every run under the match links there.
                !runs
                    .iter()
                    .filter(|(r, _)| r.start < m.range.end && m.range.start < r.end)
                    .all(|(_, links)| links.contains(target))
            })
            .map(|m| SuggestedLink {
                block: p.id.clone(),
                range: p.range.start + m.range.start..p.range.start + m.range.end,
                target: self.target(&m).clone(),
            })
            .collect()
    }
}

impl LinkMatcher<LinkTarget> {
    /// Occurrences in a whole document that are not linked yet.
    pub fn suggest(&self, view: &ProseView<'_>) -> Vec<SuggestedLink<LinkTarget>> {
        if self.is_empty() {
            return Vec::new();
        }
        view.paragraphs()
            .flat_map(|p| {
                self.suggest_in(&p, |l| LinkTarget::new(l.kind.clone(), l.target.clone()))
            })
            .collect()
    }
}
