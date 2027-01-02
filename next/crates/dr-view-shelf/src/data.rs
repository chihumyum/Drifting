//! What the bookshelf shows, read through F3 (`dr-workspace`) off the main
//! thread in one query (`book.shelf`): every book with its counts, words,
//! word target and last change, and the books in Recently Deleted with the
//! days they have left.
//!
//! - Words are the manuscript sequence's words (`in_book` prose modules) in
//!   the derived index: off-manuscript entries and prose modules with `in_book`
//!   turned off are excluded.
//! - The last change is the newest stored change of any of the book's
//!   documents; the book document holds no `updated_at`
//!   (simplifications.md, 第一节第 13 条).

use dr_workspace::{
    Actor, Workspace as Library, WsError,
    commands::{
        book::{BookShelf, ListBooksIn},
        v3::project_template::{
            ProjectTemplateList, ProjectTemplateListIn, ProjectTemplateSummary,
        },
    },
};

pub use dr_workspace::commands::book::{MAX_RECENT_ENTRIES, RecentEntry};

/// One book on the shelf.
#[derive(Clone, Debug, PartialEq)]
pub struct ShelfBook {
    pub id: String,
    pub name: String,
    pub summary: String,
    /// The 「副标题」 project fact, as the 0.1 shelf read it.
    pub subtitle: Option<String>,
    /// Whether `成书` (`project.book`) is enabled on this project.
    pub has_book: bool,
    pub chapters: u32,
    pub storylines: u32,
    pub elements: u32,
    /// Live content entries in this project.
    pub entry_count: u32,
    /// Recently modified live content entries, newest first.
    pub recent_entries: Vec<RecentEntry>,
    /// The live chapters' words (`None` while indexing, or when `has_book` is `false`).
    pub words: Option<u64>,
    /// `None`: no target (turned off, or `has_book` is `false`).
    pub word_target: Option<i64>,
    /// The newest stored change, ms since the epoch.
    pub edited_ms: Option<i64>,
}

impl Default for ShelfBook {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            summary: String::new(),
            subtitle: None,
            has_book: true,
            chapters: 0,
            storylines: 0,
            elements: 0,
            entry_count: 0,
            recent_entries: Vec::new(),
            words: None,
            word_target: None,
            edited_ms: None,
        }
    }
}

/// One book in Recently Deleted.
#[derive(Clone, Debug, PartialEq)]
pub struct TrashedBook {
    pub id: String,
    pub name: String,
    /// Whole days until it goes for good, rounded up; 0: due now.
    pub days_left: Option<i64>,
}

/// The whole shelf.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShelfData {
    /// Most recently changed first.
    pub books: Vec<ShelfBook>,
    /// Most recently deleted first.
    pub trashed: Vec<TrashedBook>,
    /// How many books are in the library but could not be read.
    pub unreadable: usize,
    /// Saved project templates (`project-template:<id>`), most recently updated first.
    pub templates: Vec<ProjectTemplateSummary>,
    /// My modules (`module:<id>`, CM3), most recently changed first, each
    /// with its value (its card draws it with its sample).
    pub modules: Vec<(
        dr_workspace::commands::v3::custom_module::ModuleSummary,
        Option<dr_model::custom_module::ModuleValue>,
    )>,
}

/// Whether `event` announces a saved project template created, updated, imported or deleted.
pub fn is_template_store_event(event: &dr_store::StoreEvent) -> bool {
    match event {
        dr_store::StoreEvent::Doc(ev) => ev.doc_id.starts_with("project-template:"),
        dr_store::StoreEvent::Local(c) => {
            matches!(c.table.as_str(), "doc" | "purged_doc")
                && c.key.starts_with("project-template:")
        }
    }
}

impl ShelfData {
    /// Every book-enabled project's words together (`None` when all projects on
    /// a non-empty shelf have `成书` turned off, or while an index is counting).
    pub fn words(&self) -> Option<u64> {
        if self.books.is_empty() {
            return Some(0);
        }
        if !self.books.iter().any(|book| book.has_book) {
            return None;
        }
        self.books
            .iter()
            .filter(|book| book.has_book)
            .try_fold(0u64, |sum, book| Some(sum + book.words?))
    }

    /// Read stored summaries off the main thread without opening editors.
    pub fn load(lib: &Library) -> Result<ShelfData, WsError> {
        let mut data = ShelfData::default();
        // F3 sorts: live books by their last change, then the trashed ones,
        // most recently deleted first.
        for book in lib
            .run::<BookShelf>(&Actor::User, ListBooksIn { trashed: true })?
            .output
        {
            if book.info.trashed {
                data.trashed.push(TrashedBook {
                    id: book.info.id,
                    name: book.info.name,
                    days_left: book.days_left,
                });
                continue;
            }
            let has_book = book.details.has_book;
            let entry_count = book.details.entry_count;
            let recent_entries = book.details.recent_entries;
            data.books.push(ShelfBook {
                id: book.info.id,
                name: book.info.name,
                summary: book.info.summary,
                subtitle: book.subtitle,
                has_book,
                chapters: if has_book { book.chapters } else { 0 },
                storylines: book.storylines,
                elements: book.elements,
                entry_count,
                recent_entries,
                words: if has_book { book.words } else { None },
                word_target: if has_book {
                    book.info.word_target
                } else {
                    None
                },
                edited_ms: book.updated_at.map(|s| s * 1000),
            });
        }
        data.unreadable = lib.unreadable_books().len();
        data.templates = lib
            .run::<ProjectTemplateList>(&Actor::User, ProjectTemplateListIn {})?
            .output;
        data.modules = read_my_modules(lib)?;
        Ok(data)
    }
}

/// My modules and their values (a module whose value cannot be read is
/// listed without one).
type MyModules = Vec<(
    dr_workspace::commands::v3::custom_module::ModuleSummary,
    Option<dr_model::custom_module::ModuleValue>,
)>;

fn read_my_modules(lib: &Library) -> Result<MyModules, dr_workspace::WsError> {
    use dr_workspace::commands::v3::custom_module::{CustomModuleList, ListIn, my_module};
    let list = lib.run::<CustomModuleList>(&Actor::User, ListIn {})?.output;
    Ok(list
        .into_iter()
        .map(|summary| {
            let value = summary
                .id
                .parse()
                .ok()
                .and_then(|id| my_module(lib, &id).ok().flatten())
                .map(|(_, v)| v);
            (summary, value)
        })
        .collect())
}

/// How a book is doing by its last edit (the 0.1 shelf's `statusFor`):
/// 在写 within a week, 草稿 within a month, 搁置 after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Writing,
    Draft,
    Paused,
}

impl Status {
    pub fn of(edited_ms: Option<i64>, now_ms: i64) -> Status {
        let Some(at) = edited_ms else {
            return Status::Draft;
        };
        let days = (now_ms - at) as f64 / 86_400_000.0;
        if days <= 7.0 {
            Status::Writing
        } else if days <= 30.0 {
            Status::Draft
        } else {
            Status::Paused
        }
    }
}

/// Progress towards the word target, 0–1; `None` without a target.
pub fn progress(words: u64, target: Option<i64>) -> Option<f32> {
    let target = target.filter(|t| *t > 0)?;
    Some((words as f64 / target as f64).clamp(0.0, 1.0) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_follows_the_last_edit() {
        let day = 86_400_000;
        let now = 100 * day;
        assert_eq!(Status::of(Some(now - 2 * day), now), Status::Writing);
        assert_eq!(Status::of(Some(now - 7 * day), now), Status::Writing);
        assert_eq!(Status::of(Some(now - 8 * day), now), Status::Draft);
        assert_eq!(Status::of(Some(now - 30 * day), now), Status::Draft);
        assert_eq!(Status::of(Some(now - 31 * day), now), Status::Paused);
        assert_eq!(Status::of(None, now), Status::Draft);
    }

    #[test]
    fn progress_needs_a_target() {
        assert_eq!(progress(500, None), None);
        assert_eq!(progress(500, Some(0)), None);
        assert_eq!(progress(500, Some(1000)), Some(0.5));
        assert_eq!(progress(5000, Some(1000)), Some(1.0));
    }
}
