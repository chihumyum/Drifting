//! Settings → 智能 → Skill (`docs/rust-rewrite/skills.md` §5, §7): the
//! imported Skills, one card.
//!
//! - 「导入…」, then a row a Skill, the newest first: its name, its
//!   description under it. With a book open in the window, a switch column
//!   headed 「这本书」 (`skill.set_on`); on the shelf, none.
//! - Over a row, 「编辑」「导出」「删除」 at the right end of the name's line.
//!   A press on the row, or 「编辑」, opens the Skill in the card's place;
//!   「‹ Skill」 (the section's heading meanwhile) comes back.
//! - One note at a time, in place: why a folder is not a Skill (under
//!   「导入…」), 「已有同名的 Skill。」 (under the Skill of that name), 「已删除
//!   「名字」。」 (where the removed Skill was). It goes with its 「好」, or
//!   when the page is left.
//! - A Skill just imported is lit for a moment at the top.
//! - On a phone the opened Skill is a page over the list
//!   (`docs/rust-rewrite/phone.md`); it carries 「导出」 and 「删除」, a row has
//!   none.

use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use dr_i18n::{Key, keys};
use dr_model::id::BookId;
use dr_shell::{
    settings::{self, registry::Section},
    strings::{t, tf},
};
use dr_ui::{
    Theme,
    components::{Button, paper, scroll_y, toggles::Switch},
    files::Chosen,
    fonts::Role,
    form,
    input::{FieldEvent, TextArea, TextField, tab_through},
    sand::{self, Icon},
    style::DrStyled as _,
    tokens::radius,
    touch, walk,
};
use dr_workspace::{
    Actor, Workspace,
    commands::v3::skill::{
        ImportIn, ImportOutcome, ListIn, OnSameName, SetOnIn, SkillExport, SkillGet, SkillImport,
        SkillIn, SkillList, SkillRefusalReason, SkillRemove, SkillRestore, SkillSetOn,
        SkillSummary, SkillUpdate, UpdateIn, UpdateOutcome, is_skill_store_event,
        skill_zip_filename,
    },
};
use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement, PathPromptOptions, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Window, div,
    prelude::FluentBuilder as _, px,
};

use keys::skills as k;

/// The module row the page draws (`registry::INFO_ROWS`).
pub const ROW: &str = "skill.library";

/// How long a Skill just imported stays lit.
const LIT: Duration = Duration::from_millis(1600);
/// How long after the last keystroke an edit in the open Skill is saved.
const SAVE_AFTER: Duration = Duration::from_millis(500);

type Views = Rc<RefCell<HashMap<gpui::WindowId, Entity<SkillsView>>>>;

// A settings window can outlive its library. Drain even hidden views after
// input has blurred. A failed save keeps the view available for a retry.
fn drain_views(
    views: Views,
    cx: &mut App,
) -> futures::future::LocalBoxFuture<'static, Result<(), String>> {
    let app = cx.to_async();
    Box::pin(async move {
        let mut pending = Vec::new();
        app.update(|cx| {
            for view in views.borrow().values() {
                view.update(cx, |view, cx| {
                    view.save(cx);
                    pending.append(&mut view.pending);
                });
            }
        });
        let results = futures::future::join_all(pending).await;
        if !results.into_iter().all(|r| r == Ok(true)) {
            return Err(app.update(|cx| t(cx, keys::common::SAVE_FAILED).to_string()));
        }
        // GPUI drops released entities when an app update flushes its effects.
        // Finish that update before shutdown tries to unwrap the workspace.
        app.update(|_| views.borrow_mut().clear());
        Ok(())
    })
}

pub fn init(cx: &mut App) {
    let views: Views = Rc::default();
    let releasing = views.clone();
    dr_shell::release::before_release(cx, move |cx| drain_views(releasing.clone(), cx));
    let closed = views.clone();
    settings::on_panel_closed(cx, move |window, cx| {
        if let Some(view) = closed.borrow().get(&window).cloned() {
            view.update(cx, |view, cx| view.leave(cx));
        }
    });
    let dropped = views.clone();
    cx.on_window_closed(move |_, window| {
        dropped.borrow_mut().remove(&window);
    })
    .detach();
    let heads = views.clone();
    settings::set_section_head(cx, Section::Skill, move |window, cx| {
        let view = heads
            .borrow()
            .get(&window.window_handle().window_id())
            .cloned()?;
        // A phone's page has its own way back.
        (view.read(cx).detail.is_some() && !touch::is_phone(cx))
            .then(|| back_link(view, window, cx))
    });
    settings::set_module_row_when(cx, ROW, move |window, cx| {
        if dr_shell::release::is_releasing(cx) {
            return None;
        }
        let lib = cx
            .try_global::<dr_shell::Services>()
            .and_then(|s| s.library.clone())?;
        Some(
            views
                .borrow_mut()
                .entry(window.window_handle().window_id())
                .or_insert_with(|| cx.new(|cx| SkillsView::new(lib, cx)))
                .clone()
                .into_any_element(),
        )
    });
}

/// 「‹ Skill」: back to the list, where the section's name was.
fn back_link(view: Entity<SkillsView>, window: &mut Window, cx: &mut App) -> AnyElement {
    let theme = Theme::of(window, cx);
    let ink = theme.palette.ink(3).solid();
    walk::stop(
        div().id("skill-back"),
        &"skill-back".into(),
        radius::SM,
        false,
        window,
        cx,
    )
    .debug_selector(|| "skill-back".into())
    .role(gpui::Role::Button)
    .aria_label(t(cx, k::TITLE))
    .cursor_pointer()
    .flex()
    .flex_row()
    .items_center()
    .child(sand::icon(Icon::ChevronLeft, 12.0, ink))
    .child(paper::label(t(cx, k::TITLE), &theme))
    .on_click(move |_, _, cx| view.update(cx, |view, cx| view.back(cx)))
    .into_any_element()
}

/// The one note the page shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// Under 「导入…」: why `source` is not a Skill.
    Refused {
        reason: SkillRefusalReason,
        source: String,
    },
    /// Under Skill `existing`, whose name the one at `path` has:
    /// 「替换」「都留着」「取消」.
    SameName { existing: String, path: Chosen },
    /// Where `skill` was (its place in the list, `at`): 「撤销」「好」.
    Removed { skill: SkillSummary, at: usize },
}

/// What the page shows after `skill.import` answered `outcome` for the
/// folder or `.zip` at `path`: a note, or the Skill to light.
pub fn after_import(outcome: ImportOutcome, path: Chosen) -> (Option<Note>, Option<String>) {
    match outcome {
        ImportOutcome::Imported { skill } => (None, Some(skill.id)),
        ImportOutcome::SameName { existing } => (
            Some(Note::SameName {
                existing: existing.id,
                path,
            }),
            None,
        ),
        ImportOutcome::Refused { reason, source } => (Some(Note::Refused { reason, source }), None),
    }
}

/// The sentence for a folder or `.zip` that is not a Skill.
pub fn refusal(reason: SkillRefusalReason) -> Key {
    match reason {
        SkillRefusalReason::NoSkillMd => k::refused::NO_SKILL_MD,
        SkillRefusalReason::NoDescription => k::refused::NO_DESCRIPTION,
        SkillRefusalReason::NotUtf8 => k::refused::NOT_UTF8,
        SkillRefusalReason::TooLarge => k::refused::TOO_LARGE,
        SkillRefusalReason::Unreadable => k::refused::UNREADABLE,
    }
}

/// The open Skill's three words that can be edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Field {
    Name,
    Description,
    Body,
}

/// One Skill opened in the card's place.
struct Detail {
    id: String,
    name: Entity<TextField>,
    description: Entity<TextField>,
    body: Entity<TextArea>,
    files: Vec<String>,
    left_out: Vec<String>,
    /// The name typed is another Skill's: it is not saved.
    name_taken: bool,
    /// Edited, not yet saved; and the last edit's number, for the wait.
    dirty: BTreeSet<Field>,
    edits: u64,
    _fields: Vec<Subscription>,
}

impl Detail {
    fn text(&self, field: Field, cx: &App) -> String {
        match field {
            Field::Name => self.name.read(cx).text(),
            Field::Description => self.description.read(cx).text(),
            Field::Body => self.body.read(cx).text(),
        }
    }
}

pub struct SkillsView {
    lib: Workspace,
    /// The book open in the window: whose switches the column shows.
    book: Option<BookId>,
    /// The Skills as last read, the newest first (`None` before the first).
    list: Option<Vec<SkillSummary>>,
    reads: u64,
    note: Option<Note>,
    /// The Skill just imported, and which lighting it is.
    lit: Option<(String, u64)>,
    detail: Option<Detail>,
    pending: Vec<futures::channel::oneshot::Receiver<bool>>,
    _store: dr_store::LibrarySubscription,
}

impl SkillsView {
    pub fn new(lib: Workspace, cx: &mut Context<Self>) -> Self {
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        // A Skill written here or by sync, or a book's switches.
        let store = lib.library().subscribe(move |event| {
            let book =
                matches!(event, dr_store::StoreEvent::Doc(ev) if ev.doc_id.starts_with("book:"));
            if book || is_skill_store_event(event) {
                let _ = tx.unbounded_send(());
            }
        });
        cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while rx.next().await.is_some() {
                while rx.try_recv().is_ok() {}
                if this.update(cx, |view, cx| view.read(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut view = Self {
            lib,
            book: None,
            list: None,
            reads: 0,
            note: None,
            lit: None,
            detail: None,
            pending: Vec::new(),
            _store: store,
        };
        view.read(cx);
        view
    }

    /// The Skills as last read (tests, the debug bridge).
    pub fn list(&self) -> Option<&[SkillSummary]> {
        self.list.as_deref()
    }

    pub fn note(&self) -> Option<&Note> {
        self.note.as_ref()
    }

    /// The Skill open in the card's place.
    pub fn open_skill(&self) -> Option<&str> {
        self.detail.as_ref().map(|d| d.id.as_str())
    }

    /// Follows the window's book (the switch column), reading again when it
    /// changes.
    pub fn set_book(&mut self, book: Option<BookId>, cx: &mut Context<Self>) {
        if self.book != book {
            self.book = book;
            self.read(cx);
        }
    }

    // Join the work itself, not UI callbacks that might outlive their window.
    // A read error is handled in the view and cannot lose an accepted edit.
    fn job<T: Send + 'static>(
        &mut self,
        write: bool,
        work: impl FnOnce(&Workspace) -> dr_workspace::Result<T> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Task<dr_workspace::Result<T>> {
        // During a release, even a field that finished while the next
        // field was being submitted must contribute its result to the drain.
        if !dr_shell::release::is_releasing(cx) {
            self.pending
                .retain_mut(|done| matches!(done.try_recv(), Ok(None)));
        }
        let (tx, rx) = futures::channel::oneshot::channel();
        self.pending.push(rx);
        let lib = self.lib.clone();
        cx.background_spawn(async move {
            let result = work(&lib);
            drop(lib);
            let _ = tx.send(!write || result.is_ok());
            result
        })
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        if dr_shell::release::is_releasing(cx) {
            return;
        }
        self.reads += 1;
        let reads = self.reads;
        let book = self.book.as_ref().map(|b| b.to_string());
        let job = self.job(
            false,
            move |lib| {
                lib.run::<SkillList>(&Actor::User, ListIn { book })
                    .map(|o| o.output)
            },
            cx,
        );
        cx.spawn(async move |this, cx| {
            let list = job.await;
            this.update(cx, |view, cx| {
                if view.reads != reads {
                    return;
                }
                match list {
                    Ok(list) => {
                        // A same-name question about a Skill that has gone
                        // has nothing to ask.
                        if let Some(Note::SameName { existing, .. }) = &view.note
                            && !list.iter().any(|s| &s.id == existing)
                        {
                            view.note = None;
                        }
                        view.list = Some(list);
                    }
                    Err(error) => log::warn!("the Skills could not be read: {error}"),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The page was left (the settings closed): notes go, an open Skill is
    /// saved and closed.
    fn leave(&mut self, cx: &mut Context<Self>) {
        self.back(cx);
        self.note = None;
        self.lit = None;
        cx.notify();
    }

    // ---- import ---------------------------------------------------------------

    /// 「导入…」: a folder or a `.zip`, then [`Self::import_path`]. Where the
    /// panel takes only files (Windows), the folder's `SKILL.md` stands for it.
    fn import(&mut self, cx: &mut Context<Self>) {
        let paths = dr_ui::files::choose(
            PathPromptOptions {
                files: true,
                directories: true,
                multiple: false,
                prompt: Some(t(cx, k::IMPORT_PROMPT)),
            },
            &["zip"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = paths.await {
                this.update(cx, |view, cx| view.import_path(path, None, cx))
                    .ok();
            }
        })
        .detach();
    }

    /// Imports the Skill at `path` (asking again with `on_same_name` after
    /// 「替换」 or 「都留着」).
    pub fn import_path(
        &mut self,
        path: impl Into<Chosen>,
        on_same_name: Option<OnSameName>,
        cx: &mut Context<Self>,
    ) {
        self.note = None;
        let path = path.into();
        let input = ImportIn {
            path: path
                .first()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default(),
            book: self.book.as_ref().map(|b| b.to_string()),
            on_same_name,
        };
        let job = self.job(
            true,
            move |lib| {
                lib.run::<SkillImport>(&Actor::User, input)
                    .map(|o| o.output)
            },
            cx,
        );
        cx.spawn(async move |this, cx| {
            let outcome = job.await;
            this.update(cx, |view, cx| match outcome {
                Ok(outcome) => {
                    let (note, lit) = after_import(outcome, path);
                    view.note = note;
                    if let Some(id) = lit {
                        view.light(id, cx);
                    }
                    view.read(cx);
                }
                Err(error) => {
                    log::warn!("a Skill could not be imported: {error}");
                    failed(cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn light(&mut self, id: String, cx: &mut Context<Self>) {
        let serial = self.lit.as_ref().map_or(0, |(_, n)| n + 1);
        self.lit = Some((id, serial));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LIT).await;
            this.update(cx, |view, cx| {
                if view.lit.as_ref().is_some_and(|(_, n)| *n == serial) {
                    view.lit = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    // ---- a row's actions ------------------------------------------------------

    fn set_on(&mut self, skill: String, on: bool, cx: &mut Context<Self>) {
        let Some(book) = self.book.clone() else {
            return;
        };
        if let Some(row) = self.list.iter_mut().flatten().find(|s| s.id == skill) {
            row.on = Some(on);
        }
        self.run(
            move |lib| {
                lib.run::<SkillSetOn>(
                    &Actor::User,
                    SetOnIn {
                        book: book.to_string(),
                        skill,
                        on,
                    },
                )
                .map(drop)
            },
            cx,
        );
        cx.notify();
    }

    /// 「删除」: gone at once; 「已删除「名字」。」 takes its place.
    fn remove(&mut self, skill: SkillSummary, cx: &mut Context<Self>) {
        self.close_detail(cx);
        let at = self
            .list
            .iter()
            .flatten()
            .position(|s| s.id == skill.id)
            .unwrap_or(0);
        if let Some(list) = &mut self.list {
            list.retain(|s| s.id != skill.id);
        }
        let id = skill.id.clone();
        self.note = Some(Note::Removed { skill, at });
        self.run(
            move |lib| {
                lib.run::<SkillRemove>(&Actor::User, SkillIn { skill: id })
                    .map(drop)
            },
            cx,
        );
        cx.notify();
    }

    /// 「撤销」: the removed Skill comes back as it was.
    fn restore(&mut self, cx: &mut Context<Self>) {
        let Some(Note::Removed { skill, .. }) = self.note.take() else {
            return;
        };
        self.run(
            move |lib| {
                lib.run::<SkillRestore>(&Actor::User, SkillIn { skill: skill.id })
                    .map(drop)
            },
            cx,
        );
        cx.notify();
    }

    /// 「导出」: a save panel at `<name>.zip`, then `skill.export`.
    fn export(&mut self, skill: String, name: String, cx: &mut Context<Self>) {
        let start = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let path = dr_ui::files::choose_new(&start, Some(&skill_zip_filename(&name)), cx);
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(to))) = path.await {
                this.update(cx, |view, cx| {
                    let path = to.path().to_string_lossy().into_owned();
                    view.run_then(
                        move |lib| {
                            lib.run::<SkillExport>(
                                &Actor::User,
                                dr_workspace::commands::v3::skill::ExportIn { skill, path },
                            )
                            .map(drop)
                        },
                        |cx| to.finish(cx).detach(),
                        cx,
                    );
                })
                .ok();
            }
        })
        .detach();
    }

    /// Runs a write in the background; a failure says so and reads again.
    fn run(
        &mut self,
        job: impl FnOnce(&Workspace) -> dr_workspace::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.run_then(job, |_| (), cx);
    }

    /// [`Self::run`], and `then` once it went well.
    fn run_then(
        &mut self,
        job: impl FnOnce(&Workspace) -> dr_workspace::Result<()> + Send + 'static,
        then: impl FnOnce(&mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let task = self.job(true, job, cx);
        cx.spawn(async move |this, cx| match task.await {
            Ok(()) => cx.update(then),
            Err(error) => {
                log::warn!("a Skill could not be changed: {error}");
                this.update(cx, |view, cx| {
                    failed(cx);
                    view.read(cx);
                })
                .ok();
            }
        })
        .detach();
    }

    // ---- the open Skill ---------------------------------------------------------

    /// Opens Skill `id` in the card's place.
    pub fn open(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.note = None;
        let skill = id.clone();
        let job = self.job(
            false,
            move |lib| {
                lib.run::<SkillGet>(&Actor::User, SkillIn { skill })
                    .map(|o| o.output)
            },
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Ok(detail) = job.await else {
                return;
            };
            this.update_in(cx, |view, window, cx| {
                view.close_detail(cx);
                let value = detail.value;
                let phone = touch::is_phone(cx);
                let dress = move |field: TextField| {
                    if phone { field.tall() } else { field.bare() }
                };
                let name = cx.new(|cx| {
                    dress(TextField::new("skill-name", window, cx)).with_text(value.name)
                });
                let description = cx.new(|cx| {
                    dress(TextField::new("skill-description", window, cx))
                        .with_text(value.description)
                });
                let body =
                    cx.new(|cx| TextArea::new("skill-body", window, cx).with_text(value.body));
                let fields = vec![
                    view.watch(&name, Field::Name, window, cx),
                    view.watch(&description, Field::Description, window, cx),
                    view.watch(&body, Field::Body, window, cx),
                ];
                view.detail = Some(Detail {
                    id,
                    name,
                    description,
                    body,
                    files: value.files.into_iter().map(|f| f.path).collect(),
                    left_out: value.left_out,
                    name_taken: false,
                    dirty: BTreeSet::new(),
                    edits: 0,
                    _fields: fields,
                });
                if phone {
                    view.show_page(window, cx);
                } else {
                    // In place of the list: its head (「‹ Skill」) in view.
                    dr_shell::settings::reveal_section(Section::Skill, window, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn watch<T: gpui::EventEmitter<FieldEvent>>(
        &mut self,
        field: &Entity<T>,
        which: Field,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(
            field,
            window,
            move |view, _, event: &FieldEvent, _, cx| match event {
                FieldEvent::Changed(_) => view.edited(which, cx),
                FieldEvent::Blurred | FieldEvent::Submitted(_) => view.save(cx),
                FieldEvent::Cancelled => {}
            },
        )
    }

    /// An edit: saved once the typing pauses, or when the field is left.
    fn edited(&mut self, field: Field, cx: &mut Context<Self>) {
        let Some(detail) = &mut self.detail else {
            return;
        };
        detail.dirty.insert(field);
        detail.edits += 1;
        let (id, edits) = (detail.id.clone(), detail.edits);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            this.update(cx, |view, cx| {
                if view
                    .detail
                    .as_ref()
                    .is_some_and(|d| d.id == id && d.edits == edits)
                {
                    view.save(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Saves what was edited in the open Skill, a field at a time: a name
    /// another Skill has is not saved (「已有同名的 Skill。」 says so), and
    /// neither is an empty name or description.
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(detail) = &mut self.detail else {
            return;
        };
        let id = detail.id.clone();
        let edits: Vec<(Field, String)> = std::mem::take(&mut detail.dirty)
            .into_iter()
            .map(|field| (field, detail.text(field, cx)))
            .filter(|(field, text)| *field == Field::Body || !text.trim().is_empty())
            .collect();
        for (field, text) in edits {
            let mut input = UpdateIn {
                skill: id.clone(),
                name: None,
                description: None,
                body: None,
            };
            match field {
                Field::Name => input.name = Some(text),
                Field::Description => input.description = Some(text),
                Field::Body => input.body = Some(text),
            }
            let job = self.job(
                true,
                move |lib| {
                    lib.run::<SkillUpdate>(&Actor::User, input)
                        .map(|o| o.output)
                },
                cx,
            );
            let id = id.clone();
            cx.spawn(async move |this, cx| {
                let outcome = job.await;
                this.update(cx, |view, cx| {
                    let open = view.detail.as_mut().filter(|d| d.id == id);
                    match outcome {
                        Ok(outcome) => {
                            if let Some(detail) = open
                                && field == Field::Name
                            {
                                detail.name_taken =
                                    matches!(outcome, UpdateOutcome::SameName { .. });
                            }
                        }
                        Err(error) => {
                            if let Some(detail) = open {
                                detail.dirty.insert(field);
                            }
                            log::warn!("a Skill could not be saved: {error}");
                            failed(cx);
                        }
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    /// Saves and closes the open Skill.
    fn close_detail(&mut self, cx: &mut Context<Self>) {
        self.save(cx);
        self.detail = None;
    }

    /// On a phone: the open Skill as a page over the settings, gone once no
    /// Skill is open.
    fn show_page(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (skills, handle) = (cx.entity(), window.window_handle());
        cx.defer(move |cx| {
            let page = cx.new(|cx| {
                let _skills = cx.observe(&skills, |_: &mut SkillPage, skills, cx| {
                    if skills.read(cx).detail.is_none() {
                        let id = cx.entity_id();
                        cx.defer(move |cx| dr_shell::dialogs::hide(cx, id));
                    }
                    cx.notify();
                });
                SkillPage { skills, _skills }
            });
            dr_shell::dialogs::show_in(handle, cx, page.into());
        });
    }

    /// 「‹ Skill」: back to the list.
    fn back(&mut self, cx: &mut Context<Self>) {
        if self.detail.is_some() {
            self.close_detail(cx);
            self.read(cx);
        }
        cx.notify();
    }
}

/// 「保存未完成，请重试。」 in the window's toast.
fn failed(cx: &mut App) {
    dr_shell::workspace::with_workspace(cx, |ws, _, cx| {
        ws.toast_error(t(cx, keys::common::SAVE_FAILED), cx)
    });
}

// ---- drawing ----------------------------------------------------------------------

/// A row's inner padding: its hover wash reaches past the words.
const ROW_PAD_X: f32 = 10.0;

impl Render for SkillsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.set_book(crate::settings::active_book(window, cx), cx);
        let el = match &self.detail {
            Some(_) if !touch::is_phone(cx) => self.render_detail(window, cx),
            _ => self.render_list(window, cx),
        };
        div()
            .id("skill-settings")
            .debug_selector(|| "skill-settings".into())
            .w_full()
            .child(el)
    }
}

/// The open Skill on a phone.
struct SkillPage {
    skills: Entity<SkillsView>,
    _skills: Subscription,
}

impl Render for SkillPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = self
            .skills
            .update(cx, |view, cx| view.render_detail(window, cx));
        let name = self
            .skills
            .read(cx)
            .detail
            .as_ref()
            .map(|detail| detail.name.read(cx).text())
            .unwrap_or_default();
        let skills = self.skills.clone();
        touch::Page::new(
            "skill-page",
            name,
            t(cx, keys::shell_ui::BACK_PLAIN),
            move |window, cx| {
                window.blur(cx);
                skills.update(cx, |view, cx| view.back(cx))
            },
        )
        .render(
            touch::in_sight(
                scroll_y("skill-page-body")
                    .size_full()
                    .px(px(form::INSET))
                    .pt(px(8.0))
                    .pb(px(touch::edge(cx) + 24.0))
                    .child(body),
            ),
            window,
            cx,
        )
    }
}

/// How far a row's words stand in: on a phone its slip's own inset does.
fn row_inset(theme: &Theme) -> f32 {
    if theme.touch() { 0.0 } else { ROW_PAD_X }
}

impl SkillsView {
    fn render_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let book = self.book.is_some();
        let mut column = div().w_full().flex().flex_col().child(
            // Sized to its words, as 「管理 API Key」 on the Agent page.
            div().flex().px(px(row_inset(&theme))).py(px(4.0)).child(
                Button::new("skill-import", t(cx, k::IMPORT))
                    .on_click(cx.listener(|view, _, _, cx| view.import(cx))),
            ),
        );
        if let Some(Note::Refused { reason, source }) = &self.note {
            let words = tf(cx, refusal(*reason), &[("source", source)]);
            column = column.child(div().mt(px(8.0)).child(note_box(
                "skill-note-refused",
                words,
                vec![
                    Button::new("skill-note-ok", t(cx, k::OK))
                        .small()
                        .text()
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.note = None;
                            cx.notify();
                        }))
                        .into_any_element(),
                ],
                window,
                cx,
            )));
        }
        let list = self.list.clone().unwrap_or_default();
        if book && !list.is_empty() {
            column = column.child(
                div()
                    .mt(px(14.0))
                    .px(px(row_inset(&theme)))
                    .flex()
                    .justify_end()
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(4).solid())
                    .child(t(cx, k::THIS_BOOK)),
            );
        } else if !list.is_empty() || matches!(self.note, Some(Note::Removed { .. })) {
            column = column.child(div().h(px(12.0)));
        }
        let removed = match &self.note {
            Some(Note::Removed { skill, at }) => Some((skill.clone(), (*at).min(list.len()))),
            _ => None,
        };
        for (ix, skill) in list.iter().enumerate() {
            if let Some((gone, at)) = &removed
                && *at == ix
            {
                column = column.child(self.removed_row(gone, window, cx));
            }
            column = column.child(self.row(skill, ix > 0, window, cx));
        }
        if let Some((gone, at)) = &removed
            && *at >= list.len()
        {
            column = column.child(self.removed_row(gone, window, cx));
        }
        column.into_any_element()
    }

    fn row(
        &self,
        skill: &SkillSummary,
        rule: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let id = skill.id.clone();
        let group = SharedString::from(format!("skill-row-{id}"));
        let lit = self.lit.as_ref().is_some_and(|(lit, _)| *lit == id);
        let open = id.clone();
        let words_id = ElementId::from(SharedString::from(format!("skill-open-{id}")));
        let words = div().id(words_id.clone());
        let words = walk::stop(words, &words_id, radius::SM, false, window, cx)
            .debug_selector({
                let id = id.clone();
                move || format!("skill-open-{id}")
            })
            .role(gpui::Role::Button)
            .aria_label(SharedString::from(skill.name.clone()))
            .cursor_pointer()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .font_role(Role::Ui)
                    .type_px(s.body, s.line_body)
                    .text_color(p.ink(1).solid())
                    .truncate()
                    .child(skill.name.clone()),
            )
            .child(
                div()
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(3).solid())
                    .truncate()
                    .child(one_line(&skill.description)),
            )
            .on_click(cx.listener(move |view, _, window, cx| view.open(open.clone(), window, cx)));
        let action = |name: &'static str, label: Key, cx: &mut Context<Self>| {
            Button::new(
                SharedString::from(format!("skill-{name}-{id}")),
                t(cx, label),
            )
            .small()
            .text()
        };
        let (edit, export, delete) = (id.clone(), id.clone(), skill.clone());
        let name = skill.name.clone();
        let actions = div()
            .absolute()
            .top(px(4.0))
            .right(px(if self.book.is_some() { 56.0 } else { ROW_PAD_X }))
            .flex()
            .flex_row()
            .items_center()
            .rounded(px(radius::MD))
            .bg(if lit { p.wash_active() } else { p.wash_hover() })
            .invisible()
            .group_hover(group.clone(), |st| st.visible())
            .child(action("edit", keys::common::EDIT, cx).on_click(cx.listener(
                move |view, _, window, cx| {
                    cx.stop_propagation();
                    view.open(edit.clone(), window, cx);
                },
            )))
            .child(
                action("export", k::EXPORT, cx).on_click(cx.listener(move |view, _, _, cx| {
                    cx.stop_propagation();
                    view.export(export.clone(), name.clone(), cx);
                })),
            )
            .child(
                action("delete", keys::common::DELETE, cx).on_click(cx.listener(
                    move |view, _, _, cx| {
                        cx.stop_propagation();
                        view.remove(delete.clone(), cx);
                    },
                )),
            );
        let switch = self.book.is_some().then(|| {
            let (view, target) = (cx.entity().downgrade(), id.clone());
            // Not known yet: on, as a new Skill is in every book.
            let selector = format!("skill-on-{id}");
            div()
                .debug_selector(move || selector)
                .flex_none()
                .pt(px(2.0))
                .child(
                    Switch::new(
                        SharedString::from(format!("skill-on-{id}")),
                        skill.on.unwrap_or(true),
                    )
                    .label(skill.name.clone())
                    .on_change(move |on, _, cx| {
                        view.update(cx, |view, cx| view.set_on(target.clone(), on, cx))
                            .ok();
                    }),
                )
        });
        let same_name = match &self.note {
            Some(Note::SameName { existing, path }) if *existing == id => {
                Some(self.same_name_note(path.clone(), window, cx))
            }
            _ => None,
        };
        div()
            .id(SharedString::from(format!("skill-row-{id}")))
            .debug_selector({
                let id = id.clone();
                move || format!("skill-row-{id}")
            })
            .group(group)
            // One Skill's controls together (VoiceOver; the bridge's
            // `within`).
            .role(gpui::Role::Group)
            .aria_label(SharedString::from(skill.name.clone()))
            .relative()
            .w_full()
            .px(px(row_inset(&theme)))
            .py(px(theme.density.page().row_pad_y))
            .rounded(px(radius::MD))
            .when(rule && !lit, |el| {
                el.border_t(px(dr_ui::tokens::surface::HAIRLINE))
                    .border_color(p.subtle_hairline())
            })
            .when(lit, |el| el.bg(p.wash_active()))
            .hover(|st| st.bg(p.wash_hover()))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(16.0))
                    .child(words)
                    .children(switch),
            )
            .children(same_name)
            .when(!theme.touch(), |el| el.child(actions))
            .into_any_element()
    }

    fn same_name_note(
        &self,
        path: Chosen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (replace, keep) = (path.clone(), path);
        div()
            .when(self.book.is_some(), |el| el.mr(px(56.0)))
            .child(note_box(
                "skill-note-same-name",
                t(cx, k::SAME_NAME),
                vec![
                    Button::new("skill-note-replace", t(cx, k::REPLACE))
                        .small()
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.import_path(replace.clone(), Some(OnSameName::Replace), cx)
                        }))
                        .into_any_element(),
                    Button::new("skill-note-keep-both", t(cx, k::KEEP_BOTH))
                        .small()
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.import_path(keep.clone(), Some(OnSameName::KeepBoth), cx)
                        }))
                        .into_any_element(),
                    Button::new("skill-note-cancel", t(cx, keys::common::CANCEL))
                        .small()
                        .text()
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.note = None;
                            cx.notify();
                        }))
                        .into_any_element(),
                ],
                window,
                cx,
            ))
            .into_any_element()
    }

    fn removed_row(
        &self,
        skill: &SkillSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .py(px(4.0))
            .child(note_box(
                "skill-note-removed",
                tf(cx, k::REMOVED, &[("name", &skill.name)]),
                vec![
                    Button::new("skill-note-undo", t(cx, k::UNDO))
                        .small()
                        .on_click(cx.listener(|view, _, _, cx| view.restore(cx)))
                        .into_any_element(),
                    Button::new("skill-note-ok", t(cx, k::OK))
                        .small()
                        .text()
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.note = None;
                            cx.notify();
                        }))
                        .into_any_element(),
                ],
                window,
                cx,
            ))
            .into_any_element()
    }

    fn render_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let Some(detail) = &self.detail else {
            return div().into_any_element();
        };
        let label = |key: Key, cx: &App| {
            div()
                .flex_none()
                .w(px(76.0))
                .pt(px(2.0))
                .font_role(Role::Ui)
                .type_px(s.caption, s.line_body)
                .text_color(p.ink(3).solid())
                .child(t(cx, key))
        };
        let stacked = theme.touch();
        let line = |key: Key, value: AnyElement, cx: &App| {
            if stacked {
                return form::field(t(cx, key), value, &theme);
            }
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(12.0))
                .child(label(key, cx))
                .child(div().flex_1().min_w_0().child(value))
        };
        let paths = |paths: &[String], ink: gpui::Hsla| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .pt(px(4.0))
                .children(paths.iter().map(|path| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .font_role(Role::Code)
                        .type_px(s.caption, s.line_caption)
                        .text_color(ink)
                        .child(sand::icon(Icon::FileText, 12.0, ink))
                        .child(div().min_w_0().truncate().child(path.clone()))
                }))
                .into_any_element()
        };
        let name = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .debug_selector(|| "skill-name".into())
                    .child(detail.name.clone()),
            )
            .when(detail.name_taken, |el| {
                el.child(
                    div()
                        .debug_selector(|| "skill-name-taken".into())
                        .font_role(Role::Ui)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(2).solid())
                        .child(t(cx, k::SAME_NAME)),
                )
            })
            .into_any_element();
        let body_field = detail.body.clone();
        let body = div()
            .id("skill-body-box")
            .debug_selector(|| "skill-body-box".into())
            .w_full()
            .min_h(px(s.line_body * 12.0))
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(radius::MD))
            .bg(p.wash_subtle())
            .font_role(Role::Code)
            .type_px(s.caption, s.line_body)
            .text_color(p.ink(1).solid())
            .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
                body_field.update(cx, |area, cx| area.press_beside(event, window, cx))
            })
            .child(detail.body.clone())
            .into_any_element();
        let (id, export_name) = (detail.id.clone(), detail.name.read(cx).text());
        let remove = self
            .list
            .iter()
            .flatten()
            .find(|s| s.id == detail.id)
            .cloned()
            .unwrap_or_else(|| SkillSummary {
                id: detail.id.clone(),
                name: detail.name.read(cx).text(),
                description: detail.description.read(cx).text(),
                files: detail.files.clone(),
                left_out: detail.left_out.clone(),
                created_at: 0,
                updated_at: 0,
                on: None,
            });
        div()
            .w_full()
            .px(px(row_inset(&theme)))
            .py(px(4.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .map(|form| {
                tab_through(
                    form,
                    [
                        detail.name.focus_handle(cx),
                        detail.description.focus_handle(cx),
                        detail.body.focus_handle(cx),
                    ],
                )
            })
            .child(line(k::NAME, name, cx))
            .child(line(
                k::DESCRIPTION,
                div()
                    .debug_selector(|| "skill-description".into())
                    .child(detail.description.clone())
                    .into_any_element(),
                cx,
            ))
            .when(!stacked, |el| el.child(div().h(px(4.0))))
            .child(line(k::BODY, body, cx))
            .when(!detail.files.is_empty(), |el| {
                el.child(line(k::FILES, paths(&detail.files, p.ink(2).solid()), cx))
            })
            .when(!detail.left_out.is_empty(), |el| {
                el.child(line(
                    k::LEFT_OUT,
                    paths(&detail.left_out, p.ink(4).solid()),
                    cx,
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .when(!stacked, |el| el.justify_end())
                    .gap(px(4.0))
                    .child(
                        Button::new("skill-detail-export", t(cx, k::EXPORT))
                            .small()
                            .text()
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.save(cx);
                                view.export(id.clone(), export_name.clone(), cx)
                            })),
                    )
                    .child(
                        Button::new("skill-detail-delete", t(cx, keys::common::DELETE))
                            .small()
                            .text()
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.remove(remove.clone(), cx)),
                            ),
                    ),
            )
            .into_any_element()
    }
}

/// The description as one line (the list shows its first stretch).
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A note in place: its words, its buttons at the right end.
fn note_box(
    id: &'static str,
    words: SharedString,
    buttons: Vec<AnyElement>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    div()
        .id(id)
        .debug_selector(move || id.into())
        .w_full()
        .px(px(12.0))
        .py(px(6.0))
        .rounded(px(radius::MD))
        .bg(p.wash_subtle())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(2).solid())
                .child(dr_ui::text::wrapped(words)),
        )
        .children(buttons)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn cached_skill_views_wait_for_writes_and_survive_failed_release(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let lib = Workspace::open_dir(dir.path(), "skill-release").unwrap();
        let views: Views = Rc::default();
        let (finish, pending) = futures::channel::oneshot::channel();
        let cache = views.clone();
        let view = cx.update(|cx| {
            dr_shell::init(
                dr_shell::ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "skill-release",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                dr_shell::Services::default(),
                dr_shell::SettingsFile::in_memory(),
                cx,
            );
            let view = cx.new(|cx| SkillsView::new(lib.clone(), cx));
            view.update(cx, |v, _| v.pending.push(pending));
            cache.borrow_mut().insert(1_u64.into(), view.clone());
            view.downgrade()
        });
        let mut drain = cx.update(|cx| drain_views(views.clone(), cx));
        use futures::FutureExt as _;
        assert!(drain.as_mut().now_or_never().is_none());
        assert!(view.upgrade().is_some());
        finish.send(false).unwrap();
        cx.run_until_parked();
        assert!(drain.now_or_never().unwrap().is_err());
        assert!(view.upgrade().is_some());
        let retry = cx.update(|cx| drain_views(views.clone(), cx));
        assert!(retry.now_or_never().unwrap().is_ok());
        cx.run_until_parked();
        assert!(views.borrow().is_empty());
        assert!(view.upgrade().is_none());
        lib.try_shutdown()
            .expect("the hidden view released the old library");
    }

    fn summary(id: &str, name: &str) -> SkillSummary {
        SkillSummary {
            id: id.into(),
            name: name.into(),
            description: "改稿时去掉套话。".into(),
            files: Vec::new(),
            left_out: Vec::new(),
            created_at: 1,
            updated_at: 1,
            on: Some(true),
        }
    }

    #[test]
    fn an_import_s_answer_is_a_note_or_a_lit_row() {
        let path = Chosen::from(PathBuf::from("/tmp/去 AI 味"));
        assert_eq!(
            after_import(
                ImportOutcome::Imported {
                    skill: summary("s1", "去 AI 味")
                },
                path.clone()
            ),
            (None, Some("s1".to_owned()))
        );
        assert_eq!(
            after_import(
                ImportOutcome::SameName {
                    existing: summary("s0", "去 AI 味")
                },
                path.clone()
            ),
            (
                Some(Note::SameName {
                    existing: "s0".into(),
                    path: path.clone()
                }),
                None
            )
        );
        assert_eq!(
            after_import(
                ImportOutcome::Refused {
                    reason: SkillRefusalReason::NoSkillMd,
                    source: "my-notes".into()
                },
                path
            ),
            (
                Some(Note::Refused {
                    reason: SkillRefusalReason::NoSkillMd,
                    source: "my-notes".into()
                }),
                None
            )
        );
    }

    #[test]
    fn every_refusal_says_its_own_sentence_in_chinese() {
        let zh = dr_i18n::I18n::new(dr_i18n::Locale::ZhCn, dr_i18n::Platform::Mac);
        let say = |reason| zh.fmt(refusal(reason), &[("source", &"my-notes")]);
        assert_eq!(
            say(SkillRefusalReason::NoSkillMd),
            "my-notes 里没有 SKILL.md。"
        );
        assert_eq!(
            say(SkillRefusalReason::NoDescription),
            "my-notes 的 SKILL.md 开头缺一句说明（description）。"
        );
        assert_eq!(
            say(SkillRefusalReason::NotUtf8),
            "my-notes 的 SKILL.md 不是 UTF-8 文字。"
        );
        assert_eq!(say(SkillRefusalReason::TooLarge), "my-notes 太大了。");
        assert_eq!(say(SkillRefusalReason::Unreadable), "my-notes 打不开。");
    }
}
