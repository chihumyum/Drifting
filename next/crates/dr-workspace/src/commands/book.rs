//! Books, project facts (项目设定) and Project Memory.

use dr_model::id::BookId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;
use crate::cx::{EffectAction, Invocation};
use crate::dto::BookInfo;
use crate::registry::Registry;

pub(crate) fn register(r: &mut Registry) {
    r.add::<BookList>()
        .add::<BookGet>()
        .add::<BookUpdate>()
        .add::<BookTrash>()
        .add::<BookRestore>()
        .add::<BookShelf>()
        .add::<BookPurge>()
        .add::<BookPurgeExpired>();
}

// ---- books ----------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct BookCreateIn {
    pub name: String,
    #[serde(default)]
    pub summary: String,
    /// Optional project template; omitted uses the built-in writing template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<crate::commands::v3::types::ProjectCreateTemplate>,
    /// The language of the built-in template's names (`en`, `pt-BR`, …);
    /// simplified Chinese when omitted. Another template keeps its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
}

impl<'de> Deserialize<'de> for BookCreateIn {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct RawBookCreateIn {
            name: String,
            #[serde(default)]
            summary: String,
            #[serde(default)]
            template: Option<serde_json::Value>,
            #[serde(default)]
            template_id: Option<String>,
            #[serde(default)]
            source: Option<crate::commands::v3::types::ProjectTemplateRef>,
            #[serde(default)]
            locale: Option<String>,
        }

        let raw = RawBookCreateIn::deserialize(deserializer)?;
        let template = match (raw.template, raw.template_id) {
            (Some(_), Some(_)) => {
                return Err(serde::de::Error::custom(
                    "cannot specify both template and template_id",
                ));
            }
            (None, Some(template_id)) => {
                if raw.source.is_some() {
                    return Err(serde::de::Error::custom(
                        "cannot specify custom source together with template_id",
                    ));
                }
                Some(crate::commands::v3::types::ProjectCreateTemplate::Library { template_id })
            }
            (Some(serde_json::Value::Null), None) | (None, None) => {
                if raw.source.is_some() {
                    return Err(serde::de::Error::custom("source requires a template value"));
                }
                None
            }
            (Some(val), None) => Some(
                crate::commands::v3::types::ProjectCreateTemplate::parse_json_value(
                    val, raw.source,
                )
                .map_err(serde::de::Error::custom)?,
            ),
        };
        Ok(Self {
            name: raw.name,
            summary: raw.summary,
            template,
            locale: raw.locale,
        })
    }
}

impl JsonSchema for BookCreateIn {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("BookCreateIn")
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        #[derive(JsonSchema)]
        #[allow(dead_code)]
        struct BookCreateInSchema {
            name: String,
            #[serde(default)]
            summary: String,
            /// Optional project template; omitted uses the built-in writing template.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            template: Option<crate::commands::v3::types::ProjectCreateTemplate>,
            /// Optional saved library template ID (`project-template:<id>`) to create from.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            template_id: Option<String>,
            /// Optional provenance recorded in `project.source` when `template` is a canonical template value.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            source: Option<crate::commands::v3::types::ProjectTemplateRef>,
            /// The language of the built-in template's names (`en`, `pt-BR`, …); simplified Chinese when omitted. Another template keeps its own.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            locale: Option<String>,
        }
        BookCreateInSchema::json_schema(generator)
    }
}

op! {
    BookList = "book.list", Read, Shared,
    "List the library's books (trashed ones when asked); a template's working copy is not one of them.",
    fn(cx, input: ListBooksIn) -> Vec<BookInfo> {
        let mut out = Vec::new();
        let copies = cx.workspace().working_copy_books()?;
        for d in cx.workspace().library().docs(None, Some("book"))? {
            let Some(id) = d.doc_id.strip_prefix("book:") else { continue };
            if copies.contains(id) { continue; }
            match listed(cx.workspace(), &super::pid("book", id)?, input.trashed) {
                Ok(found) => out.extend(found),
                // The shelf says it is there; the others go on without it.
                Err(e) if cannot_be_read(&e) => log::warn!("book {id} not listed: {e}"),
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }
}

fn listed(ws: &crate::Workspace, book: &BookId, trashed: bool) -> Result<Option<BookInfo>> {
    let raw = ws.library().load_copy(&format!("book:{book}"))?;
    if !dr_doc::v3::is_book_doc(&raw) {
        return Ok(None);
    }
    let reader = dr_doc::v3::BookReaderV3::from_loro(book.clone(), &raw)?;
    let v = reader.view();
    let m = v.meta();
    Ok((m.deleted_at.is_none() || trashed).then(|| BookInfo::from_book(&m, &v.project())))
}

/// The stored bytes of a book's own document are damaged, or a later
/// version's.
fn cannot_be_read(e: &crate::WsError) -> bool {
    matches!(
        e,
        crate::WsError::Store(dr_store::StoreError::Loro(_))
            | crate::WsError::Doc(dr_doc::DocError::Loro(_))
    )
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct ListBooksIn {
    #[serde(default)]
    pub trashed: bool,
}

op! {
    BookTrash = "book.trash", Write, Book,
    "Move a book to the trash (restorable; storage deletes it for good later).",
    fn(cx, input: BookIn) -> Done {
        let slot = cx.book(&input.book)?;
        cx.write_book_v3(&slot, Replaces::record(dr_doc::v3::CollectionV3::Meta, "deleted_at"), |txn| { txn.meta().deleted_at(Some(now()))?; Ok(()) })?;
        cx.effect(EffectAction::Trashed, "book", &input.book, Some(&slot.reader_v3.view().meta().name));
        cx.undo_with(Invocation::new("book.restore", &input));
        Ok(Done { id: input.book })
    }
}

op! {
    BookRestore = "book.restore", Write, Book,
    "Bring a book back from the trash.",
    fn(cx, input: BookIn) -> Done {
        let slot = cx.book(&input.book)?;
        cx.write_book_v3(&slot, Replaces::record(dr_doc::v3::CollectionV3::Meta, "deleted_at"), |txn| { txn.meta().deleted_at(None)?; Ok(()) })?;
        cx.effect(EffectAction::Restored, "book", &input.book, Some(&slot.reader_v3.view().meta().name));
        cx.undo_with(Invocation::new("book.trash", &input));
        Ok(Done { id: input.book })
    }
}

// ---- the shelf and the trash ---------------------------------------------------

/// Days a book stays in Recently Deleted before it goes for good (the 0.1
/// shelf's rule).
pub const BOOK_TRASH_DAYS: i64 = 30;

pub(crate) const DAY_SECS: i64 = 86_400;

/// One book as the bookshelf shows it.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ShelfBook {
    /// Extra input for the desktop shelf, outside the command wire format.
    #[serde(skip)]
    pub details: ShelfDetails,
    #[serde(flatten)]
    pub info: BookInfo,
    /// The 「副标题」 project fact, trimmed, when it has a value.
    pub subtitle: Option<String>,
    /// Live chapters, storylines and elements (entries under the levels made
    /// for them, not ideas or notes).
    pub chapters: u32,
    pub storylines: u32,
    pub elements: u32,
    /// Words in the live chapters only (not ideas, elements or notes), as
    /// the derived index counts them.
    pub words: Option<u64>,
    /// The newest stored change of any of its documents (Unix seconds).
    pub updated_at: Option<i64>,
    /// In Recently Deleted since (Unix seconds).
    pub deleted_at: Option<i64>,
    /// In Recently Deleted: when it goes for good (Unix seconds) …
    pub purge_at: Option<i64>,
    /// … and the whole days left until then, rounded up (0: due now).
    pub days_left: Option<i64>,
}

/// When a book trashed at `deleted_at` goes for good, and the days left at
/// `now` (all Unix seconds).
pub fn purge_due(deleted_at: i64, now: i64) -> (i64, i64) {
    let at = deleted_at + BOOK_TRASH_DAYS * DAY_SECS;
    // A deletion dated in the future (another device's clock) has the 30
    // days, not more.
    let left = (at - now).clamp(0, BOOK_TRASH_DAYS * DAY_SECS);
    (at, (left + DAY_SECS - 1) / DAY_SECS)
}

/// Maximum number of recently modified entries shown on hover for a bookless project.
pub const MAX_RECENT_ENTRIES: usize = 4;

/// One recently modified entry in a project (`kernel-v5.md` §3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentEntry {
    pub id: String,
    pub title: String,
    /// Newest change of the entry or its prose documents, ms since the epoch.
    pub edited_ms: Option<i64>,
}

#[derive(Clone, Debug, Default)]
pub struct ShelfDetails {
    pub has_book: bool,
    pub entry_count: u32,
    pub recent_entries: Vec<RecentEntry>,
    pub chapter_words: Vec<u64>,
    pub lanes: Vec<ShelfLane>,
}

#[derive(Clone, Debug)]
pub struct ShelfLane {
    pub color: String,
    pub chapters: Vec<usize>,
}

type Revisions = std::collections::BTreeMap<String, dr_store::index::SummaryRevision>;
pub(crate) type ShelfCache = std::collections::HashMap<BookId, (Revisions, ShelfBook)>;

fn uuid_v7_ms(id: &str) -> Option<i64> {
    if id.len() != 36 {
        return None;
    }
    let bytes = id.as_bytes();
    if bytes[8] != b'-' || bytes[13] != b'-' || bytes[14] != b'7' {
        return None;
    }
    let hi = u64::from_str_radix(&id[0..8], 16).ok()?;
    let lo = u64::from_str_radix(&id[9..13], 16).ok()?;
    Some(((hi << 16) | lo) as i64)
}

/// Detached shelf projection. Keep only summary data, never a live book
/// holder. Index catch-up and edits of any child invalidate the projection.
pub fn stored_shelf_book(ws: &crate::Workspace, book: &str) -> Result<ShelfBook> {
    shelf_book(ws, &super::pid("book", book)?, now().0)
}

/// Whether `level` is one for elements (characters, places …): what the
/// author makes there goes by other names too, so the template of its new
/// entries has aliases, or is a level (a category) whose new entries' does.
fn holds_elements(
    level: &dr_model::id::EntryId,
    entries: &std::collections::BTreeMap<dr_model::id::EntryId, dr_model::v3::Entry>,
    templates: &std::collections::BTreeMap<
        dr_model::id::EntryTemplateId,
        dr_model::v3::EntryTemplate,
    >,
) -> bool {
    let mut next =
        dr_model::v3::resolve_level_settings(Some(level), entries, templates).default_template;
    let mut seen = std::collections::BTreeSet::new();
    while let Some(template) = next.take().and_then(|id| templates.get(&id)) {
        if !seen.insert(&template.id) {
            return false;
        }
        if template.modules.iter().any(|m| {
            m.config.aliases_field.is_some()
                || m.config
                    .defs
                    .iter()
                    .any(|d| d.field_type == dr_model::v3::FieldType::Aliases)
        }) {
            return true;
        }
        if template.level {
            next = template.settings.default_template.clone().flatten();
        }
    }
    false
}

fn shelf_book(ws: &crate::Workspace, id: &BookId, now: i64) -> Result<ShelfBook> {
    let lib = ws.library();
    let revisions = lib.summary_revisions(id.as_str())?;
    if let Some((seen, cached)) = crate::holder::lock(&ws.inner.shelf).get(id)
        && *seen == revisions
    {
        let mut row = cached.clone();
        row.days_left = match row.deleted_at {
            Some(at) => Some(ws.trash_days_left(id, at, now)?),
            None => None,
        };
        return Ok(row);
    }
    let raw = lib.load_copy(&dr_model::DocId::Book(id.clone()).to_string())?;
    if !dr_doc::v3::is_book_doc(&raw) {
        return Err(crate::WsError::invalid("a current-format book is required"));
    }
    let reader = dr_doc::v3::BookReaderV3::from_loro(id.clone(), &raw)?;
    let v = reader.view();
    let m = v.meta();
    let structure = v.structure_snapshot();
    let entries = structure.entries_map();
    let templates = structure.templates_map();
    let live = |e: &&dr_model::v3::Entry| {
        !e.is_trashed()
            && dr_model::v3::effective_ancestors(entries, &e.id)
                .iter()
                .all(|id| entries.get(id).is_some_and(|a| !a.is_trashed()))
    };
    // The book sequence (`project.book`): when `成书` is enabled, the book's
    // words are its book prose and its chapters the entries carrying book
    // prose (nothing is numbered, so no entry under another is left out of
    // the count); when `成书` is off (`project.book` is `None`), word counts
    // are absent.
    let project = structure.project();
    let sequence = structure.book_sequence();
    // Every entry carrying book prose.
    let with_prose: std::collections::BTreeSet<_> = sequence
        .iter()
        .filter(|e| !e.prose.is_empty())
        .map(|e| e.entry.id.clone())
        .collect();
    let mut details = ShelfDetails {
        has_book: project.book.is_some(),
        ..Default::default()
    };
    let mut words = details.has_book.then_some(0u64);
    let mut chapters = Vec::new();
    for entry in sequence.iter().filter(|e| !e.prose.is_empty()) {
        let mut chapter_words = 0;
        for prose in &entry.prose {
            let count = match revisions.get(&prose.doc.to_string()) {
                Some(head) if head.seq.is_some() => head.words,
                _ => Some(0),
            };
            words = words.zip(count).map(|(a, b)| a + b);
            chapter_words += count.unwrap_or(0);
        }
        chapters.push(&entry.entry.id);
        details.chapter_words.push(chapter_words);
    }
    let views = v.timeline_views_raw();
    let lane_ids = dr_model::v3::active_lane_ids(&views, entries);
    let element_levels: std::collections::BTreeSet<_> = entries
        .values()
        .filter(|e| e.has_below(templates) && holds_elements(&e.id, entries, templates))
        .map(|e| &e.id)
        .collect();
    // The app takes an entry's first snapshot on its own, half a minute after
    // it starts: no change to the book, and neither is the empty prose it
    // starts for an entry nobody has written in (X-r5b-4).
    let snapshots = dr_model::DocId::Checkpoints(id.clone()).to_string();
    let written: Vec<_> = revisions
        .iter()
        .filter(|(doc, rev)| {
            let untouched = doc.starts_with("body:")
                && rev.seq.is_some_and(|seq| seq <= 1)
                && rev.words.unwrap_or(0) == 0;
            **doc != snapshots && !untouched
        })
        .collect();
    let mut body_ts = std::collections::BTreeMap::new();
    for (doc, rev) in &written {
        if let Some((entry, _)) = doc.strip_prefix("body:").and_then(|s| s.split_once('/'))
            && let Some(ts) = rev.ts
        {
            let time = body_ts.entry(entry).or_insert(ts);
            *time = (*time).max(ts);
        }
    }
    let updated_at = written
        .iter()
        .filter_map(|(_, r)| r.ts)
        .max()
        .map(|t| t.div_euclid(1000));
    for e in structure.entries().filter(live) {
        if lane_ids.contains(&e.id) {
            let color = dr_model::v3::entry_color(
                e,
                entries,
                templates,
                structure.memberships(),
                &lane_ids,
            )
            .unwrap_or_default();
            let members: std::collections::BTreeSet<_> = structure
                .memberships()
                .iter()
                .filter(|m| m.host == e.id)
                .map(|m| &m.member)
                .collect();
            details.lanes.push(ShelfLane {
                color,
                chapters: chapters
                    .iter()
                    .enumerate()
                    .filter_map(|(i, id)| members.contains(id).then_some(i))
                    .collect(),
            });
        }
        if e.is_linkable(templates) {
            let created = e.created_at.map(|t| {
                uuid_v7_ms(e.id.as_str())
                    .filter(|ms| ms.div_euclid(1000) == t.0)
                    .unwrap_or(t.0 * 1000)
            });
            let edited_ms = [
                body_ts.get(e.id.as_str()).copied(),
                e.updated_at.map(|t| t.0 * 1000),
                created,
            ]
            .into_iter()
            .flatten()
            .max();
            details.entry_count += 1;
            let at = details
                .recent_entries
                .partition_point(|other| other.edited_ms > edited_ms);
            if at < MAX_RECENT_ENTRIES {
                details.recent_entries.insert(
                    at,
                    RecentEntry {
                        id: e.id.to_string(),
                        title: e.title.clone(),
                        edited_ms,
                    },
                );
                details.recent_entries.truncate(MAX_RECENT_ENTRIES);
            }
        }
    }
    let deleted_at = m.deleted_at.map(|t| t.0);
    let days_left = match deleted_at {
        Some(at) => Some(ws.trash_days_left(id, at, now)?),
        None => None,
    };
    let row = ShelfBook {
        details,
        info: BookInfo::from_book(&m, project),
        subtitle: v
            .facts()
            .iter()
            .find(|f| f.key.trim() == "副标题")
            .map(|f| f.value.trim().to_owned())
            .filter(|v| !v.is_empty()),
        chapters: with_prose.len() as u32,
        storylines: {
            entries
                .values()
                .filter(live)
                .filter(|e| lane_ids.contains(&e.id))
                .count() as u32
        },
        elements: entries
            .values()
            .filter(live)
            // Content entries (a `linkable` template, or none) that carry
            // no book prose, whatever their switch, under a level for
            // elements: an idea or a note is none.
            .filter(|e| e.is_linkable(templates) && !with_prose.contains(&e.id))
            .filter(|e| {
                dr_model::v3::effective_ancestors(entries, &e.id)
                    .iter()
                    .any(|level| element_levels.contains(level))
            })
            .count() as u32,
        words,
        updated_at,
        deleted_at,
        purge_at: deleted_at.map(|at| purge_due(at, now).0),
        days_left,
    };
    crate::holder::lock(&ws.inner.shelf).insert(id.clone(), (revisions, row.clone()));
    Ok(row)
}

op! {
    BookShelf = "book.shelf", Read, Shared,
    "Everything the bookshelf shows, in one read: every book (not a template's working copy) with its counts, chapter words, creation, last change, and (in Recently Deleted) when it goes for good. Live books first, most recently changed first; then the trashed ones, most recently deleted first.",
    fn(cx, input: ListBooksIn) -> Vec<ShelfBook> {
        let now = now().0;
        let mut live = Vec::new();
        let mut trashed = Vec::new();
        let mut unreadable = std::collections::BTreeSet::new();
        let copies = cx.workspace().working_copy_books()?;
        for d in cx.workspace().library().docs(None, Some("book"))? {
            let Some(id) = d.doc_id.strip_prefix("book:") else { continue };
            // A template's working copy is not a project (`WORKING-COPY-LOCAL`).
            if copies.contains(id) { continue; }
            let id: BookId = super::pid("book", id)?;
            match shelf_book(cx.workspace(), &id, now) {
                Ok(b) if b.info.trashed => { if input.trashed { trashed.push(b) } }
                Ok(b) => live.push(b),
                // One unreadable book leaves the rest of the shelf, which
                // says there is one (`Workspace::unreadable_books`).
                Err(e) => {
                    log::warn!("book {id} not on the shelf: {e}");
                    if cannot_be_read(&e) {
                        unreadable.insert(id);
                    }
                }
            }
        }
        *crate::holder::lock(&cx.workspace().inner.unreadable) = unreadable;
        live.sort_by(|a, b| b.updated_at.cmp(&a.updated_at)
            .then_with(|| a.info.name.cmp(&b.info.name))
            .then_with(|| a.info.id.cmp(&b.info.id)));
        trashed.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at).then_with(|| a.info.id.cmp(&b.info.id)));
        live.extend(trashed);
        Ok(live)
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct BookPurged {
    pub id: String,
    /// Stored documents deleted (the book's and its prose).
    pub docs: usize,
    /// Asset files deleted.
    pub assets: usize,
}

op! {
    BookPurge = "book.purge", Write, Library,
    "Delete a book in Recently Deleted for good, now: its documents, history and assets on this device. Refused for a book not in the trash or still open in an editor. Cannot be undone.",
    fn(cx, input: BookIn) -> BookPurged {
        let id: BookId = super::pid("book", &input.book)?;
        let ws = cx.workspace();
        // No command may write the book meanwhile.
        let gate = ws.book_gate(&id);
        let _lease = gate.enter();
        let (name, trashed) = {
            let slot = ws.book_slot(&id)?;
            let m = slot.reader_v3.view().meta();
            (m.name.clone(), m.deleted_at.is_some())
        };
        if !trashed {
            return Err(WsError::Conflict(format!("book {id} is not in Recently Deleted")));
        }
        let out = ws.purge_book(&id)?;
        cx.effect(EffectAction::Purged, "book", id.as_str(), Some(&name));
        cx.irreversible();
        Ok(BookPurged { id: input.book, docs: out.0, assets: out.1 })
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ExpiredPurged {
    /// The books deleted for good.
    pub purged: Vec<String>,
    /// Books whose 30 days are over that stay for now: in use, not seen here
    /// for all of those days, or the account could not be asked. The next
    /// run tries again.
    pub waiting: Vec<String>,
}

op! {
    BookPurgeExpired = "book.purge_expired", Write, Library,
    "Delete for good every book whose 30 days in Recently Deleted are over, by the clock and by the days this device has seen pass; in an account's library only right after everything other devices did has arrived (the shelf runs it a while after it opens). Cannot be undone.",
    fn(cx, input: NoInput) -> ExpiredPurged {
        let expired = cx.workspace().purge_expired(now().0)?;
        for (id, name) in &expired.purged {
            cx.effect(EffectAction::Purged, "book", id.as_str(), Some(name));
        }
        if !expired.purged.is_empty() { cx.irreversible(); } else { cx.undo_nothing(); }
        Ok(ExpiredPurged {
            purged: expired.purged.iter().map(|(id, _)| id.to_string()).collect(),
            waiting: expired.waiting.iter().map(ToString::to_string).collect(),
        })
    }
}

pub use super::v3::book::{BookGet, BookUpdate, BookUpdateIn};

pub use super::v3::project::FactList;

#[cfg(test)]
mod shelf_tests {
    use super::uuid_v7_ms;

    #[test]
    fn uuid_v7_extracts_subsecond_creation_ms() {
        assert_eq!(
            uuid_v7_ms("01a1de2b-df74-7401-b3b2-54df5fa0a665"),
            Some(0x01a1_de2b_df74)
        );
        assert_eq!(uuid_v7_ms("not-a-uuid"), None);
    }
}
