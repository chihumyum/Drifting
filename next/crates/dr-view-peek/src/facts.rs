//! What the card says about an entry: its name and mark, where it lives, its
//! summary, its relations and what it is often named with.

use std::collections::{BTreeMap, HashSet};

use dr_model::v3::RelationDirection;
use dr_shell::book::v3::BookV3;
use dr_shell::book::{Book, color_of};
use dr_ui::sand;
use dr_ui::tokens::Rgb;
use dr_workspace::commands::v3::relations::{List as RelationList, ListIn, RelationInfo};
use dr_workspace::commands::v3::types::FieldValue;
use dr_workspace::{Actor, EntryCooccurrenceGraph, Workspace as Library};

/// Which way a relation points as seen from the peeked entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairDirection {
    Forward,
    Reverse,
    Both,
}

impl PairDirection {
    pub fn glyph(self) -> &'static str {
        match self {
            Self::Forward => "→",
            Self::Reverse => "←",
            Self::Both => "↔",
        }
    }

    pub fn icon(self) -> sand::Icon {
        match self {
            Self::Forward => sand::Icon::ArrowForward,
            Self::Reverse => sand::Icon::ArrowBack,
            Self::Both => sand::Icon::BothWays,
        }
    }
}

/// One pair of a relation row: a left member and a right member.
#[derive(Clone, Debug)]
pub struct GraphRelation {
    pub id: String,
    pub relation_type: String,
    pub from: String,
    pub to: String,
    pub directed: bool,
}

/// The book's relations as pairs. A row relates every member on its left
/// with every member on its right; members on one side are not related to
/// each other.
pub fn graph_relations(types: &[RelationInfo]) -> Vec<GraphRelation> {
    let mut result = Vec::new();
    for relation in types {
        let directed = relation.direction == RelationDirection::Directed;
        let mut seen = HashSet::new();
        for row in &relation.rows {
            for left in &row.left {
                for right in &row.right {
                    let key = if directed || left < right {
                        (left, right)
                    } else {
                        (right, left)
                    };
                    if seen.insert(key) {
                        result.push(GraphRelation {
                            id: format!("{}/{}/{}", row.id, left, right),
                            relation_type: relation.id.clone(),
                            from: left.clone(),
                            to: right.clone(),
                            directed,
                        });
                    }
                }
            }
        }
    }
    result
}

/// The book's relations and how often entries are named in one paragraph:
/// what a card needs beyond the book itself.
#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub types: Vec<RelationInfo>,
    pub relations: Vec<GraphRelation>,
    pub cooccurrences: EntryCooccurrenceGraph,
}

impl Graph {
    /// Reads the relations and the paragraph counts of `book_id`. What
    /// cannot be read stays empty: the card then shows less, never wrong.
    pub fn load(lib: &Library, book_id: &str) -> Self {
        let mut graph = Self::default();
        if book_id.is_empty() {
            return graph;
        }
        match lib.run::<RelationList>(
            &Actor::User,
            ListIn {
                book: book_id.to_owned(),
                entry: None,
            },
        ) {
            Ok(out) => {
                graph.relations = graph_relations(&out.output);
                graph.types = out.output;
            }
            Err(error) => log::warn!("peek: relations of {book_id}: {error}"),
        }
        match lib.entry_cooccurrences(book_id) {
            Ok(counts) => graph.cooccurrences = counts,
            Err(error) => log::warn!("peek: paragraph counts of {book_id}: {error}"),
        }
        graph
    }

    /// The relations `entry` takes part in ([`relations_of`]).
    pub fn relations_of(&self, book: &BookV3, entry: &str) -> Vec<Relation> {
        relations_of(&self.types, &self.relations, book, entry)
    }

    /// How many paragraphs name `entry`.
    pub fn mentions(&self, entry: &str) -> u32 {
        self.cooccurrences.mentions.get(entry).copied().unwrap_or(0)
    }
}

/// The relations `entry` takes part in, each with the entry at its other
/// end, while that entry is in the book.
pub fn relations_of(
    types: &[RelationInfo],
    relations: &[GraphRelation],
    book: &BookV3,
    entry: &str,
) -> Vec<Relation> {
    relations
        .iter()
        .filter_map(|edge| {
            let (other, direction) = if edge.from == entry {
                (&edge.to, PairDirection::Forward)
            } else if edge.to == entry {
                (&edge.from, PairDirection::Reverse)
            } else {
                return None;
            };
            let other_entry = book.entry(other)?;
            let relation = types.iter().find(|r| r.id == edge.relation_type)?;
            Some(Relation {
                relation: relation.id.clone(),
                name: relation.name.clone(),
                direction: if edge.directed {
                    direction
                } else {
                    PairDirection::Both
                },
                other: other.clone(),
                other_name: other_entry.title.clone(),
                other_mark: book
                    .appearance(other)
                    .map_or(sand::Kind::Element, |a| a.sand),
            })
        })
        .collect()
}

/// The entries named most often in one paragraph with `id`, among those
/// `present` keeps, most first, at most `limit`.
pub fn companions(
    id: &str,
    pairs: &BTreeMap<(String, String), u32>,
    present: &dyn Fn(&str) -> bool,
    limit: usize,
) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    for ((a, b), &count) in pairs {
        if a == id && present(b) {
            out.push((b.clone(), count));
        } else if b == id && present(a) {
            out.push((a.clone(), count));
        }
    }
    out.sort_by(|x, y| y.1.cmp(&x.1).then_with(|| x.0.cmp(&y.0)));
    out.truncate(limit);
    out
}

/// The entry's summary (its template's summary field) and its aliases.
pub fn summary_and_aliases(v3: &BookV3, entry_id: &str) -> (String, Vec<String>) {
    let Some(entry) = v3.entry(entry_id) else {
        return (String::new(), Vec::new());
    };
    let Some(tpl) = v3.template_of(entry_id) else {
        return (String::new(), Vec::new());
    };
    let mut summary = String::new();
    let mut aliases: Vec<String> = Vec::new();
    for m in &tpl.modules {
        if m.kind != "fields" {
            continue;
        }
        let Some(fmap) = entry.fields.get(&m.id) else {
            continue;
        };
        if summary.is_empty()
            && let Some(sf) = m.config.summary_field.as_ref()
            && let Some(FieldValue::Text(s)) = fmap.get(sf)
            && !s.trim().is_empty()
        {
            summary = s.trim().to_owned();
        }
        if let Some(af) = m.config.aliases_field.as_ref()
            && let Some(val) = fmap.get(af)
        {
            match val {
                FieldValue::List(xs) => {
                    for x in xs {
                        let trimmed = x.trim();
                        if !trimmed.is_empty() && !aliases.iter().any(|a| a == trimmed) {
                            aliases.push(trimmed.to_owned());
                        }
                    }
                }
                FieldValue::Text(s) => {
                    for part in s.split([',', '，', '、', ';', '；']) {
                        let trimmed = part.trim();
                        if !trimmed.is_empty() && !aliases.iter().any(|a| a == trimmed) {
                            aliases.push(trimmed.to_owned());
                        }
                    }
                }
                _ => {}
            }
        }
    }
    (summary, aliases)
}

/// A relation on the card: its name, its direction and the entry at the
/// other end.
#[derive(Clone, Debug, PartialEq)]
pub struct Relation {
    pub relation: String,
    pub name: String,
    pub direction: PairDirection,
    pub other: String,
    pub other_name: String,
    pub other_mark: sand::Kind,
}

/// Another entry the card names: a companion, a chip in the sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub mark: sand::Kind,
    pub color: Option<Rgb>,
    /// Paragraphs naming both (companions; 0 for a chip).
    pub count: u32,
}

/// Everything the card and the sheet show about one entry. The canvas builds
/// it (the islands from what they already hold, others with
/// [`Facts::of`]) and hands it over again whenever the book changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    /// The entry; the sheet opens its page.
    pub id: String,
    pub name: String,
    pub mark: sand::Kind,
    pub color: Option<Rgb>,
    /// Where it lives, under the name. `None` hides the row.
    pub home: Option<String>,
    pub summary: String,
    pub mentions: u32,
    pub relations: Vec<Relation>,
    pub companions: Vec<Peer>,
    /// The chips at the top of the sheet: quick switches to entries nearby.
    pub switch: Vec<Peer>,
    /// Whether the small card shows while the sheet is closed. A canvas
    /// that draws its own small card for this subject (an island's) sets it
    /// off and only borrows the sheet.
    pub card: bool,
}

impl Facts {
    /// The facts of entry `id`: where it lives is its parent, companions
    /// and chips are the entries `present` keeps.
    pub fn of(
        book: &Book,
        id: &str,
        graph: &Graph,
        present: &dyn Fn(&str) -> bool,
    ) -> Option<Self> {
        let v3 = book.v3()?;
        let entry = v3.entry(id)?;
        let look = |id: &str| {
            let appearance = v3.appearance(id);
            (
                appearance.as_ref().map_or(sand::Kind::Element, |a| a.sand),
                appearance
                    .as_ref()
                    .and_then(|a| a.color.as_deref())
                    .and_then(color_of),
            )
        };
        let (mark, color) = look(id);
        let home = entry
            .parent
            .as_deref()
            .and_then(|parent| v3.entry(parent))
            .map(|parent| parent.title.clone())
            .filter(|title| !title.trim().is_empty());
        let peer = |(other, count): (String, u32)| {
            let entry = v3.entry(&other)?;
            let (mark, color) = look(&other);
            Some(Peer {
                name: entry.title.clone(),
                id: other,
                mark,
                color,
                count,
            })
        };
        let near = companions(id, &graph.cooccurrences.pairs, present, 6);
        let (summary, _) = summary_and_aliases(v3, id);
        Some(Self {
            id: id.to_owned(),
            name: entry.title.clone(),
            mark,
            color,
            home,
            summary,
            mentions: graph.mentions(id),
            relations: graph.relations_of(v3, id),
            companions: near.iter().take(5).cloned().filter_map(peer).collect(),
            switch: near
                .into_iter()
                .filter_map(peer)
                .map(|p| Peer { count: 0, ..p })
                .collect(),
            card: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pair_direction_maps_to_sand_arrow_icons() {
        assert_eq!(PairDirection::Forward.icon(), sand::Icon::ArrowForward);
        assert_eq!(PairDirection::Reverse.icon(), sand::Icon::ArrowBack);
        assert_eq!(PairDirection::Both.icon(), sand::Icon::BothWays);
    }
}
