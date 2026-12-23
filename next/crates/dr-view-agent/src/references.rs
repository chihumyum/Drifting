//! What a conversation points at (「引用」 in the filled panel's right
//! column): its drafts, what it changed in the book, and what its replies
//! name. Read off the UI thread from the conversation as it stands; nothing
//! is stored.
//!
//! A reply names a thing with a link, or in words when the Agent handled the
//! thing with a tool in the same turn. Whatever is gone from the book is
//! left out.

use std::collections::{HashMap, HashSet};

use dr_agent::ContentBlock;
use dr_shell::{book::Book, nav::Target};
use dr_ui::{sand, tokens::Rgb};
use dr_workspace::{Actor, Workspace};
use serde_json::{Value, json};

use crate::{
    data::{self, ChangeLocation, ChangeTarget},
    markdown::{self, DeepLink, LinkTo},
    state::{ChatSnapshot, MessageContent},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Drafts,
    Changed,
    Mentioned,
}

/// What a row opens.
#[derive(Clone, Debug, PartialEq)]
pub enum Subject {
    Draft(String),
    Change(ChangeTarget),
    Link(DeepLink),
}

/// What kind of thing a row is, beside its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An entry's template, by its name.
    Named(String),
    Key(dr_i18n::Key),
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// One row per thing in its section.
    pub key: String,
    pub section: Section,
    pub name: String,
    pub kind: Kind,
    pub mark: (sand::Kind, Option<Rgb>),
    /// The words of the link to a passage, or a comment's own.
    pub excerpt: Option<String>,
    pub subject: Subject,
}

/// Longest excerpt (characters); a row shows two lines of it.
const EXCERPT_CHARS: usize = 120;
/// A name this short (in characters) turns up in other words too often to be
/// taken for the thing.
const MIN_NAME_CHARS: usize = 2;

/// Every row of the conversation, by section, the newest first.
pub fn read(ws: &Workspace, book_id: &str, snapshot: &ChatSnapshot) -> Result<Vec<Row>, String> {
    let book = Book::load(ws, book_id).map_err(|e| e.to_string())?;
    let mut rows = Rows {
        ws,
        book_id,
        book: &book,
        comments: None,
        seen: HashSet::new(),
        rows: Vec::new(),
    };
    for draft in dr_agent::drafts::of(&snapshot.entries).into_iter().rev() {
        rows.add(Row {
            key: format!("draft:{}", draft.id),
            section: Section::Drafts,
            name: draft.title,
            kind: Kind::None,
            mark: (sand::Kind::Element, None),
            excerpt: excerpt(&draft.text),
            subject: Subject::Draft(draft.id),
        });
    }
    for run in snapshot.runs.iter().rev() {
        for turn in (1..=run.turn).rev() {
            for change in data::change_targets(run, turn).into_iter().rev() {
                rows.change(change);
            }
        }
    }
    for link in mentions(snapshot, &book).into_iter().rev() {
        rows.link(link.0, link.1);
    }
    Ok(rows.rows)
}

/// The things the replies name, in reading order.
fn mentions(snapshot: &ChatSnapshot, book: &Book) -> Vec<(String, DeepLink)> {
    let mut out = Vec::new();
    // What each turn's tools handled, as pages of the book.
    let mut handled: HashMap<(&str, u32), Vec<Target>> = HashMap::new();
    for message in &snapshot.messages {
        let turn = (message.session.as_str(), message.turn);
        match &message.content {
            MessageContent::Assistant { message } => {
                for block in &message.blocks {
                    match block {
                        ContentBlock::Text { text, .. } => {
                            let links = markdown::links(text);
                            let named = handled.get(&turn).into_iter().flatten().filter(|target| {
                                book.title(target).is_some_and(|name| {
                                    name.chars().count() >= MIN_NAME_CHARS && text.contains(name)
                                }) && !links.iter().any(|(_, link)| {
                                    matches!(&link.to, LinkTo::Page(to) if same_page(to, target))
                                })
                            });
                            out.extend(
                                named.map(|target| (String::new(), DeepLink::page(target.clone()))),
                            );
                            out.extend(links);
                        }
                        ContentBlock::ToolCall { call } => {
                            pages(&call.arguments, book, handled.entry(turn).or_default());
                        }
                        ContentBlock::Thinking { .. } => {}
                    }
                }
            }
            MessageContent::ToolResult { output, .. } => {
                records(output, book, handled.entry(turn).or_default());
            }
            _ => {}
        }
    }
    out
}

fn same_page(a: &Target, b: &Target) -> bool {
    match (a, b) {
        (Target::Entry { id: a, .. }, Target::Entry { id: b, .. }) => a == b,
        _ => a == b,
    }
}

/// The entries and files a tool's result is about: the records in it, not
/// what those point at (the level one lives in, the storyline it is on).
fn records(value: &Value, book: &Book, out: &mut Vec<Target>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| records(item, book, out)),
        Value::Object(fields) => {
            for (name, field) in fields {
                match field {
                    Value::String(_) if ["id", "entry", "asset", "doc"].contains(&&**name) => {
                        pages(field, book, out);
                    }
                    Value::String(_) => {}
                    _ => records(field, book, out),
                }
            }
        }
        _ => {}
    }
}

/// The entries and files whose ids stand in a tool's arguments.
fn pages(value: &Value, book: &Book, out: &mut Vec<Target>) {
    match value {
        Value::String(text) => {
            let id = text.strip_prefix("body:").unwrap_or(text);
            let id = id.split('/').next().unwrap_or(id);
            // An id is short and without spaces; prose is neither.
            if id.is_empty() || id.len() > 64 || id.contains(char::is_whitespace) {
                return;
            }
            let found = [format!("entry:{id}"), format!("material:{id}")]
                .iter()
                .filter_map(|key| Target::from_key(key))
                .find(|target| book.exists(target));
            if let Some(target) = found
                && !out.contains(&target)
            {
                out.push(target);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| pages(item, book, out)),
        Value::Object(fields) => fields.values().for_each(|field| pages(field, book, out)),
        _ => {}
    }
}

/// The first line of words in `text` (Markdown), as plain words. A heading
/// counts only when nothing else is there: it says what the title says.
fn excerpt(text: &str) -> Option<String> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.clone().next()?;
    let line = lines.find(|line| !line.starts_with('#')).unwrap_or(first);
    let line = markdown::without_links(line.trim_start_matches(['#', '>', '-', '*', ' ']));
    let line = line.trim();
    let mut out: String = line.chars().take(EXCERPT_CHARS).collect();
    if line.chars().count() > EXCERPT_CHARS {
        out.push('…');
    }
    Some(out)
}

struct Rows<'a> {
    ws: &'a Workspace,
    book_id: &'a str,
    book: &'a Book,
    /// Each comment's words, read once.
    comments: Option<HashMap<String, Option<String>>>,
    seen: HashSet<(Section, String)>,
    rows: Vec<Row>,
}

impl Rows<'_> {
    fn add(&mut self, row: Row) {
        if self.seen.insert((row.section, row.key.clone())) {
            self.rows.push(row);
        }
    }

    /// The words of a comment still in the book.
    fn comment(&mut self, id: &str) -> Option<Option<String>> {
        let (ws, book) = (self.ws, self.book_id);
        self.comments
            .get_or_insert_with(|| {
                ws.call(&Actor::User, "comment.list", json!({"book": book}))
                    .ok()
                    .and_then(|out| out["output"].as_array().cloned())
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|c| {
                        let words = c["body"]["text"]
                            .as_str()
                            .and_then(excerpt)
                            .or_else(|| c["quote"].as_str().and_then(excerpt));
                        Some((c["id"].as_str()?.to_owned(), words))
                    })
                    .collect()
            })
            .get(id)
            .cloned()
    }

    /// The row of a page of the book; `None` when it is gone.
    fn page(&self, target: &Target) -> Option<Row> {
        if !self.book.exists(target) {
            return None;
        }
        let kind = match target {
            Target::Entry { id, .. } => self
                .book
                .v3()
                .and_then(|v3| v3.template_of(id.as_str()))
                .map_or(Kind::None, |t| Kind::Named(t.name.clone())),
            Target::Material(id) => match self
                .book
                .material_info(id.as_str())
                .map(|m| m.kind.as_str())
            {
                Some("image") => Kind::Key(dr_i18n::keys::agent_images::IMAGE),
                Some("pdf") => Kind::Named("PDF".into()),
                _ => Kind::None,
            },
            _ => Kind::None,
        };
        Some(Row {
            key: target.key(),
            section: Section::Mentioned,
            name: self.book.title(target).unwrap_or_default().to_owned(),
            kind,
            mark: self.book.mark(target),
            excerpt: None,
            subject: Subject::Link(DeepLink::page(target.clone())),
        })
    }

    fn change(&mut self, change: ChangeTarget) {
        let key = change.key();
        let row = if change.kind == "comment" {
            self.comment(&change.id).map(|words| Row {
                key,
                section: Section::Changed,
                name: words.unwrap_or_default(),
                kind: Kind::Key(dr_i18n::keys::agent_aside::COMMENT),
                mark: (sand::Kind::Element, None),
                excerpt: None,
                subject: Subject::Change(change),
            })
        } else {
            match data::resolve_change_in(self.ws, self.book_id, self.book, &change, false) {
                Ok(ChangeLocation::Page(target)) => self.page(&target).map(|row| Row {
                    key,
                    section: Section::Changed,
                    subject: Subject::Change(change),
                    ..row
                }),
                Ok(ChangeLocation::Home) => Some(Row {
                    key,
                    section: Section::Changed,
                    name: self.book.name.clone(),
                    kind: Kind::None,
                    mark: (sand::Kind::All, None),
                    excerpt: None,
                    subject: Subject::Change(change),
                }),
                Ok(ChangeLocation::ProjectMemory(_)) => Some(Row {
                    key,
                    section: Section::Changed,
                    name: String::new(),
                    kind: Kind::Key(dr_i18n::keys::project_memory::TITLE),
                    mark: (sand::Kind::All, None),
                    excerpt: None,
                    subject: Subject::Change(change),
                }),
                _ => None,
            }
        };
        if let Some(row) = row {
            self.add(row);
        }
    }

    fn link(&mut self, words: String, link: DeepLink) {
        let row = match &link.to {
            LinkTo::Comment(id) => self.comment(id).map(|text| Row {
                key: link.key(),
                section: Section::Mentioned,
                name: text.unwrap_or(words),
                kind: Kind::Key(dr_i18n::keys::agent_aside::COMMENT),
                mark: (sand::Kind::Element, None),
                excerpt: None,
                subject: Subject::Link(link.clone()),
            }),
            LinkTo::Page(target) => {
                // What it changed stands above; only a passage of it is
                // something more.
                let changed = link.blocks.is_none()
                    && self.rows.iter().any(|row| {
                        row.section == Section::Changed
                            && match target {
                                Target::Entry { id, .. } => {
                                    let key = format!("entry:{id}");
                                    row.key == key || row.key.starts_with(&format!("{key}/"))
                                }
                                Target::Material(id) => row.key == format!("asset:{id}"),
                                _ => false,
                            }
                    });
                if changed {
                    return;
                }
                self.page(target).map(|row| Row {
                    key: match (&link.blocks, target) {
                        // A module of an entry is the entry's row.
                        (None, Target::Entry { id, .. }) => format!("entry:{id}"),
                        _ => link.key(),
                    },
                    excerpt: link
                        .blocks
                        .is_some()
                        .then(|| excerpt(&words))
                        .flatten()
                        .filter(|words| *words != row.name),
                    subject: Subject::Link(link.clone()),
                    ..row
                })
            }
        };
        if let Some(row) = row {
            self.add(row);
        }
    }
}
