//! The editors on the paper (`dr-editor`, F4e and M05).
//!
//! Every open tab whose page is a prose document (a chapter, an idea, an
//! element, a storyline, a category, a material) gets its own
//! [`ChapterEditor`] the first time its page is shown; the whole book's tab
//! gets a [`BookEditor`] (every chapter in one scroll, each edited in its
//! own document). A tab keeps its editor while it stays open: switching back
//! finds the caret, the scroll and the undo steps where they were, and the
//! page turn (180 ms) can draw the old page and the new one at once.
//!
//! Opening runs in two halves. On a background thread F3 opens the
//! documents' editing sessions (reading them from SQLite when they are not
//! open yet, the slow part); back on the main thread the editor view is
//! built on the documents that are now open. Typing goes through the
//! sessions: every keystroke is persisted, indexed for search and word
//! counts and announced on F3's bus like a command's write.
//!
//! What the shell keeps in step for every open editor:
//! - settings and the theme ([`Workspace::style_editors`]): sizes, colours,
//!   the block style (quotes, rules) and reduced motion;
//! - the keyboard: the focused page's editor has it unless something over
//!   the workspace or in a sidebar does; immersive writing fades every
//!   paragraph but the caret's in that editor only;
//! - M07's live word counts: the open documents' counts and the
//!   selection's, reported to `LiveWords` as the author types;
//! - the whole book's reading position, stored with the book's layout;
//! - the edit menu's commands (`edit::Undo`, `edit::Copy` …), which a
//!   binding without a context would otherwise take from the editor
//!   ([`forward_edit_actions`]).

use std::collections::{HashMap, HashSet};
use std::time::Instant;

pub use dr_editor::{
    BookEditor, BookEditorEvent, ChapterEditor, ChapterEditorEvent, EditorSettings,
    ReadingPosition, decor::DecorLooks,
};
use dr_text::TextMetrics;
use dr_ui::{Theme, tokens::motion};
use dr_view_stats::LiveWords;
use gpui::{
    AnyView, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    SharedString, Subscription, Task, Window, px,
};
use gpui_prose::render::BlockStyle;
use gpui_prose::{EditorEvent, ProseEditor, ProseStyle};
use serde::{Deserialize, Serialize};

use super::Workspace;
use crate::Settings;
use crate::actions as edit;
use crate::book;
use crate::nav::{Target, location};
use crate::settings::registry;

/// The paper's side margins around the text: the text stands this far in
/// from the paper's edges, on an entry's sheet (whose own padding is none
/// at the sides) and on the stage's paper alike. 2026-12-06, the author:
/// 「内部和文字的Padding也很大。减少内部的Padding」; it was 64 (as the
/// read-only page had them), 104 on an entry's sheet.
pub const PAGE_GUTTER: f32 = 40.0;
/// The 0.1 client's page title (`.page__title`: 42 px).
pub const TITLE_SIZE: f32 = 42.0;

/// The same on a phone (the phone prototype's `.doc`): 26 px at the sides, a
/// page's title at 25 on 34.
pub const PHONE_GUTTER: f32 = dr_ui::components::paper::PHONE_INSET;
pub const PHONE_TITLE: (f32, f32) = (25.0, 34.0);

/// A page's title on a phone, at the interface's text size.
pub fn phone_title(theme: &Theme) -> (f32, f32) {
    let more = theme.scale.body - 16.0;
    (PHONE_TITLE.0 + more, PHONE_TITLE.1 + more)
}

/// How far in from the paper's edges the text stands: [`PAGE_GUTTER`], or
/// the phone's.
pub fn page_gutter(cx: &App) -> f32 {
    if dr_ui::touch::is_phone(cx) {
        PHONE_GUTTER
    } else {
        PAGE_GUTTER
    }
}

/// A page's editor: one prose document, or the whole book.
#[derive(Clone)]
pub enum PageView {
    Doc(Entity<ChapterEditor>),
    Book(Entity<BookEditor>),
}

impl PageView {
    pub(super) fn identity(&self) -> gpui::EntityId {
        match self {
            Self::Doc(e) => e.entity_id(),
            Self::Book(e) => e.entity_id(),
        }
    }
    /// The gpui-prose editor inside.
    pub fn prose(&self, cx: &App) -> Entity<ProseEditor> {
        match self {
            PageView::Doc(e) => e.read(cx).editor().clone(),
            PageView::Book(e) => e.read(cx).editor().clone(),
        }
    }

    /// Its pickers, links and formats.
    pub(super) fn assist(&self, cx: &App) -> Entity<dr_editor::assist::Assist> {
        match self {
            PageView::Doc(e) => e.read(cx).assist().clone(),
            PageView::Book(e) => e.read(cx).assist().clone(),
        }
    }

    pub fn view(&self) -> AnyView {
        match self {
            PageView::Doc(e) => e.clone().into(),
            PageView::Book(e) => e.clone().into(),
        }
    }

    pub(super) fn restyle(
        &self,
        base: Option<&ProseStyle>,
        settings: Option<&EditorSettings>,
        cx: &mut App,
    ) {
        match self {
            PageView::Doc(e) => e.update(cx, |e, cx| {
                if let Some(base) = base {
                    e.set_base_style(base.clone(), cx);
                }
                if let Some(settings) = settings {
                    e.set_settings(settings.clone(), cx);
                }
            }),
            PageView::Book(e) => e.update(cx, |e, cx| {
                if let Some(base) = base {
                    e.set_base_style(base.clone(), cx);
                }
                if let Some(settings) = settings {
                    e.set_settings(settings.clone(), cx);
                }
            }),
        }
    }
}

/// Where the author was in one body of a page: the caret or selection, and
/// what was at the top of the view. With none of the page's bodies in view
/// (its fields were), how far the page was scrolled.
pub(super) struct Place {
    module: String,
    caret: std::ops::Range<usize>,
    reading: Option<(gpui_prose::layout::BookPos, f32)>,
    page: Option<gpui::Point<gpui::Pixels>>,
}

/// One tab's editor.
pub struct PageEditor {
    /// The prose document (`node:<id>`, `element:<id>` …); `None` for the
    /// whole book.
    pub doc: Option<String>,
    /// `None` while the documents are being opened, or when they could not
    /// be.
    pub view: Option<PageView>,
    /// Being opened; since when.
    pub loading: Option<Instant>,
    /// It could not be opened (logged). Tried again when the tab reopens.
    pub failed: bool,
    /// A module draws the page's head (M03, M11): the editor's own title
    /// row is not shown, so the shell does not set it.
    pub chrome: bool,
    /// A module draws the whole page instead of an editor (M19's image
    /// and PDF materials; [`crate::pages::add_page_view`]).
    pub module: Option<crate::pages::ModulePage>,
    pub v3: Option<Entity<crate::v3::page::EntryPage>>,
    /// Instances exposed by this page's mounted renderers, keyed by module.
    pub(super) mounted: HashMap<String, super::mounted::MountedEditor>,
    /// Live word counts, per document the editor holds.
    tallies: HashMap<String, Tally>,
    _prepare: Option<Task<()>>,
    _timer: Option<Task<()>>,
    _events: Vec<Subscription>,
}

impl PageEditor {
    fn opening(doc: Option<String>, prepare: Task<()>, timer: Task<()>) -> PageEditor {
        PageEditor {
            doc,
            view: None,
            loading: Some(Instant::now()),
            failed: false,
            chrome: false,
            module: None,
            v3: None,
            mounted: HashMap::new(),
            tallies: HashMap::new(),
            _prepare: Some(prepare),
            _timer: Some(timer),
            _events: Vec::new(),
        }
    }

    /// A page a module draws whole.
    fn module(page: crate::pages::ModulePage) -> PageEditor {
        PageEditor {
            doc: None,
            view: None,
            loading: None,
            failed: false,
            chrome: true,
            module: Some(page),
            v3: None,
            mounted: HashMap::new(),
            tallies: HashMap::new(),
            _prepare: None,
            _timer: None,
            _events: Vec::new(),
        }
    }

    /// The page is taking long to open: its pill drifts (`Pill::loading`).
    pub fn slow(&self) -> bool {
        self.loading
            .is_some_and(|since| since.elapsed() >= motion::dwell::LOADING_DELAY)
    }

    /// The documents this editor holds.
    fn docs(&self, cx: &App) -> Vec<String> {
        self.views()
            .into_iter()
            .flat_map(|view| match view {
                PageView::Doc(e) => vec![e.read(cx).doc_id().to_owned()],
                PageView::Book(b) => b.read(cx).chapter_docs().map(str::to_owned).collect(),
            })
            .collect()
    }

    pub(super) fn views(&self) -> Vec<&PageView> {
        if self.mounted.is_empty() {
            self.view.iter().collect()
        } else {
            self.mounted.values().map(|m| &m.view).collect()
        }
    }
}

/// What the background half of opening hands the main thread.
enum Prepared {
    /// One document's editing session.
    Doc(dr_editor::SessionSource),
    /// The whole book, read for `BookEditor::with_prepared`.
    Book(dr_editor::PreparedBook),
}

/// One document's word count, per paragraph; only the paragraphs whose text
/// changed are counted again.
#[derive(Default)]
struct Tally {
    lines: Vec<(SharedString, TextMetrics)>,
}

impl Tally {
    fn update(&mut self, doc: &gpui_prose::ProseDoc) -> TextMetrics {
        let lines = &doc.lines()[..doc.visible_lines()];
        let mut total = TextMetrics::default();
        let mut next = Vec::with_capacity(lines.len());
        for (i, line) in lines.iter().enumerate() {
            let metrics = match self.lines.get(i) {
                Some((text, m)) if *text == line.text => *m,
                _ => dr_text::paragraph_metrics(line.text.trim_end_matches('\n')),
            };
            total += metrics;
            next.push((line.text.clone(), metrics));
        }
        self.lines = next;
        total
    }
}

/// A level's flattened book-view reading position as the layout stores it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedPosition {
    pub doc: String,
    #[serde(default)]
    pub block: Option<String>,
    #[serde(default)]
    pub paragraph: usize,
    #[serde(default)]
    pub offset: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub at_title: bool,
}

impl From<ReadingPosition> for SavedPosition {
    fn from(p: ReadingPosition) -> SavedPosition {
        SavedPosition {
            doc: p.doc,
            block: p.block,
            paragraph: p.paragraph,
            offset: p.offset,
            at_title: p.at_title,
        }
    }
}

impl From<&SavedPosition> for ReadingPosition {
    fn from(p: &SavedPosition) -> ReadingPosition {
        ReadingPosition {
            doc: p.doc.clone(),
            block: p.block.clone(),
            paragraph: p.paragraph,
            offset: p.offset,
            at_title: p.at_title,
        }
    }
}

/// The editor settings as the settings file has them. The editor is given
/// the text's width (the paper less its margins) as its widest: it lays
/// paragraphs out inside its gutter but its title row only inside that
/// width, so this keeps the title over the text.
pub fn editor_settings(cx: &App) -> EditorSettings {
    let file = Settings::read(cx);
    let phone = dr_ui::touch::is_phone(cx);
    let mut settings = EditorSettings::from_values(|key| {
        Some(match registry::find(key) {
            // A phone has its own defaults, which settings shows too.
            Some(def) if phone => Settings::in_use(def, cx),
            _ => file.get(key),
        })
    });
    if phone {
        settings.heading_scale = registry::PHONE_HEADINGS;
    }
    settings.page_width -= 2.0 * page_gutter(cx);
    settings.font_family = crate::settings::fonts::resolved_prose_family(cx);
    settings
}

/// The theme's colours and the prose face, under the settings' sizes. The
/// editor draws no ground of its own: the paper under it is the page, with
/// its rounded corners.
pub fn base_style(theme: &Theme) -> ProseStyle {
    let (gutter, title) = if theme.touch() {
        (PHONE_GUTTER, PHONE_TITLE.0)
    } else {
        (PAGE_GUTTER, TITLE_SIZE)
    };
    dr_editor::prose_base_style(theme, px(gutter), px(title))
}

pub(crate) fn block_style_for(theme: &Theme, settings: &EditorSettings) -> BlockStyle {
    dr_editor::prose_block_style(theme, settings)
}

/// How comments, Agent changes, links and find hits look on the prose in
/// this theme (dr-editor's paint layers).
pub fn decor_looks(theme: &Theme, base: &ProseStyle) -> DecorLooks {
    DecorLooks::new(theme.palette, base.link, theme.reduce_motion)
}

pub(crate) fn decor_looks_for(
    theme: &Theme,
    base: &ProseStyle,
    settings: &EditorSettings,
) -> DecorLooks {
    decor_looks(theme, base).with_indent_step(f32::from(settings.tab_indent_width))
}

impl Workspace {
    /// Starts opening `target`'s editor (its documents' sessions first, off
    /// the main thread).
    pub(super) fn prepare_editor(
        &mut self,
        target: &Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(lib) = self.library.clone() else {
            return;
        };
        // A page a module draws whole (M19's image and PDF materials).
        let host = crate::pages::PageViewHost {
            workspace: cx.entity().downgrade(),
            library: lib.clone(),
            book_id: self.book_id.clone(),
            book: self.book.clone(),
        };
        if let Some(page) = crate::pages::page_view_for(target, host.clone(), window, cx) {
            self.editors.insert(target.key(), PageEditor::module(page));
            return;
        }
        // Materials retain their own prose document, and book views open a
        // flattened BookEditor when no module factory claims them. Only entry
        // and template pages belong to EntryPage.
        let v3_material = self.book.v3().is_some() && matches!(target, Target::Material(_));
        let v3_entry_or_template = self.book.v3().is_some()
            && matches!(target, Target::Entry { .. } | Target::Template(_));
        if v3_entry_or_template {
            let view = cx.new(|cx| crate::v3::page::EntryPage::new(host, target.clone(), cx));
            view.update(cx, |view, cx| view.sync_parts(window, cx));
            if let Some(lines) = self.nav.take_reveal(target) {
                view.update(cx, |view, cx| view.reveal(lines, cx));
            }
            let focus = view.read(cx).preferred_focus();
            let mut page = PageEditor::module(crate::pages::ModulePage {
                focus,
                view: view.clone().into(),
            });
            page.v3 = Some(view);
            self.editors.insert(target.key(), page);
            return;
        }
        let doc = book::doc_of(target);
        let flatten_from = target.flatten_from();
        let key = target.key();
        let prepared = key.clone();
        let (one, book_id) = (doc.clone(), self.book_id.clone());
        let prepare = cx.spawn_in(window, async move |this, cx| {
            let started = Instant::now();
            let sessions = cx
                .background_executor()
                .spawn(async move {
                    match (one, flatten_from) {
                        // One document: its editor's own session, for
                        // `ChapterEditor::with_session`.
                        (Some(doc), _) => {
                            // SessionSource opens a document by id. Capture
                            // this request's book before leaving the UI thread
                            // and refuse a material owned by a different book.
                            if v3_material
                                && lib.library().doc_info(&doc)?.is_none_or(|info| {
                                    info.book_id.as_deref() != Some(book_id.as_str())
                                })
                            {
                                return Err(dr_workspace::WsError::Invalid(
                                    "material prose does not belong to this book".into(),
                                ));
                            }
                            dr_editor::SessionSource::open(&lib, &doc).map(Prepared::Doc)
                        }
                        // Flattened book view from `root`, for
                        // `BookEditor::with_prepared`.
                        (None, Some(root)) => {
                            BookEditor::prepare_root(&lib, &book_id, root).map(Prepared::Book)
                        }
                        (None, None) => Err(dr_workspace::WsError::Invalid(
                            "page target has neither document nor level root".into(),
                        )),
                    }
                })
                .await;
            let ms = started.elapsed().as_secs_f64() * 1e3;
            this.update_in(cx, |ws, window, cx| {
                ws.editor_prepared(&prepared, sessions, ms, window, cx)
            })
            .ok();
        });
        // Past the loading delay, the pill shows it.
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(motion::dwell::LOADING_DELAY)
                .await;
            this.update(cx, |_, cx| cx.notify()).ok();
        });
        self.editors
            .insert(key, PageEditor::opening(doc, prepare, timer));
    }

    fn editor_prepared(
        &mut self,
        key: &str,
        sessions: dr_workspace::Result<Prepared>,
        ms: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(lib) = self.library.clone() else {
            return;
        };
        let lib_for_chrome = lib.clone();
        let book = self.book_id.clone();
        let settings = self.editor_settings.clone();
        let base = self.editor_base.clone();
        let title = self.page_title(key, cx);
        let position = Target::from_key(key)
            .and_then(|t| t.book_position_key())
            .and_then(|k| self.book_positions.get(&k).cloned());
        // The tab may have closed meanwhile.
        let Some(page) = self.editors.get_mut(key) else {
            return;
        };
        page.loading = None;
        page._timer = None;
        page._prepare = None;
        let sessions = match sessions {
            Ok(sessions) => sessions,
            Err(error) => {
                log::warn!("{key}: the editor could not open it: {error}");
                page.failed = true;
                cx.notify();
                return;
            }
        };
        let opened = Instant::now();
        // Both halves were read off the main thread above; building the
        // editors on them cannot fail (`with_session`, `with_prepared`).
        let view = match (page.doc.clone(), sessions) {
            (Some(doc), Prepared::Doc(source)) => {
                let reveal_on = settings.agent_edit_reveal_animation;
                let looks = decor_looks_for(&Theme::of(window, cx), &base, &settings);
                let editor = cx.new(|cx| {
                    ChapterEditor::with_session(lib, &book, &doc, source, settings, window, cx)
                });
                editor.update(cx, |e, cx| {
                    e.set_base_style(base, cx);
                    e.set_decor_looks(looks, cx);
                    e.set_commit_playback(
                        reveal_on.then(|| dr_editor::CommitPlaybackOptions::new("agent:")),
                        cx,
                    );
                });
                let events = cx.subscribe(&editor, |ws, editor, event: &ChapterEditorEvent, cx| {
                    ws.on_editor_event(&editor, event, cx)
                });
                page._events.push(events);
                let comments = cx.subscribe_in(
                    &editor,
                    window,
                    |ws, editor, req: &dr_editor::CommentRequested, window, cx| {
                        let prose = editor.read(cx).editor().clone();
                        ws.on_comment_requested(req, prose, 0, window, cx)
                    },
                );
                page._events.push(comments);
                page._events.extend(link_events(&editor, cx));
                page._events.push(cx.subscribe(
                    &editor,
                    |ws, _, typed: &dr_editor::WritingTyped, cx| {
                        crate::v3::fresh::wrote(&typed.doc, cx);
                        ws.author_wrote(cx)
                    },
                ));
                // F4e: a material embedded in a note opens in a preview tab
                // (the 0.1 note's embed opened it the same way).
                page._events.push(cx.subscribe(
                    &editor,
                    |ws, _, e: &dr_editor::MaterialOpened, cx| {
                        if let Some(target) = Target::from_key(&format!("material:{}", e.material))
                        {
                            ws.open(target, crate::nav::Open::PREVIEW, cx);
                        }
                    },
                ));
                PageView::Doc(editor)
            }
            (None, Prepared::Book(prepared)) => {
                let reveal_on = settings.agent_edit_reveal_animation;
                let looks = decor_looks_for(&Theme::of(window, cx), &base, &settings);
                let editor =
                    cx.new(|cx| BookEditor::with_prepared(lib, prepared, settings, window, cx));
                editor.update(cx, |e, cx| {
                    e.set_base_style(base, cx);
                    e.set_decor_looks(looks, cx);
                    e.set_commit_playback(
                        reveal_on.then(|| dr_editor::CommitPlaybackOptions::new("agent:")),
                        cx,
                    );
                    if let Some(at) = &position {
                        e.restore(&at.into(), cx);
                    }
                });
                let events = cx.subscribe(&editor, |ws, editor, event: &BookEditorEvent, cx| {
                    ws.on_book_event(&editor, event, cx)
                });
                page._events.push(events);
                let comments = cx.subscribe_in(
                    &editor,
                    window,
                    |ws, editor, req: &dr_editor::CommentRequested, window, cx| {
                        let (prose, chapter) = {
                            let b = editor.read(cx);
                            (b.editor().clone(), b.chapter_of(&req.doc))
                        };
                        if let Some(chapter) = chapter {
                            ws.on_comment_requested(req, prose, chapter, window, cx)
                        }
                    },
                );
                page._events.push(comments);
                page._events.extend(link_events(&editor, cx));
                page._events.push(cx.subscribe(
                    &editor,
                    |ws, _, typed: &dr_editor::WritingTyped, cx| {
                        crate::v3::fresh::wrote(&typed.doc, cx);
                        ws.author_wrote(cx)
                    },
                ));
                PageView::Book(editor)
            }
            _ => return,
        };
        // What the modules draw around the page's text (M03's chapter
        // page, M11's element and category pages), when one is registered.
        let host = crate::pages::PageHost {
            workspace: cx.entity().downgrade(),
            library: lib_for_chrome,
            book: book.clone(),
            editor: match &view {
                PageView::Doc(e) => crate::pages::PageEditorRef::Doc(e.downgrade()),
                PageView::Book(e) => crate::pages::PageEditorRef::Book(e.downgrade()),
            },
        };
        let chrome = Target::from_key(key)
            .and_then(|target| crate::pages::chrome_for(&target, host, window, cx));
        page.chrome = chrome.is_some();
        match (&view, chrome) {
            (PageView::Doc(e), Some(chrome)) => {
                e.update(cx, |e, cx| e.set_chrome(Some(chrome), cx))
            }
            (PageView::Book(e), Some(chrome)) => {
                e.update(cx, |e, cx| e.set_chrome(Some(chrome), cx))
            }
            // Without a module's head, the editor's own title row shows the
            // page's name.
            (PageView::Doc(e), None) => e.update(cx, |e, cx| set_title(e, title, cx)),
            (PageView::Book(_), None) => {}
        }
        let prose = view.prose(cx);
        let selection = cx.subscribe(&prose, |ws, prose, event: &EditorEvent, cx| {
            if matches!(event, EditorEvent::SelectionChanged) {
                report_selection(&prose, cx);
                ws.caret_moved(&prose, cx);
            }
        });
        page._events.push(selection);
        // Leaving the text: the edited chapters' patch sources are checked.
        let blur = cx.on_blur(&prose.focus_handle(cx), window, |ws, _, cx| {
            ws.check_sources(cx)
        });
        page._events.push(blur);
        page.view = Some(view);
        log::debug!(
            "{key}: sessions in {ms:.1} ms, editor in {:.2} ms",
            opened.elapsed().as_secs_f64() * 1e3
        );
        // Settings and the paint layers the theme sets.
        let theme = Theme::of(window, cx);
        let (blocks, reduce) = (
            block_style_for(&theme, &self.editor_settings),
            theme.reduce_motion,
        );
        prose.update(cx, |p, cx| {
            p.set_block_style(blocks, cx);
            p.set_reduce_motion(reduce, cx);
        });
        self.report_words(key, None, cx);
        cx.notify();
    }

    pub(super) fn on_editor_event(
        &mut self,
        editor: &Entity<ChapterEditor>,
        event: &ChapterEditorEvent,
        cx: &mut Context<Self>,
    ) {
        let doc = editor.read(cx).doc_id().to_owned();
        match event {
            ChapterEditorEvent::Edited => {
                if doc.starts_with("body:") {
                    self.unchecked.insert(doc.clone());
                }
                // The page that is being written in: another page with the
                // same text (the read-through) has not taken the words yet.
                let key = self
                    .editors
                    .iter()
                    .find(|(_, p)| {
                        p.views()
                            .iter()
                            .any(|v| matches!(v, PageView::Doc(e) if e == editor))
                    })
                    .map(|(k, _)| k.clone());
                if let Some(key) = key {
                    self.report_words(&key, Some(&doc), cx);
                }
            }
            // The editor projects its TODO markers (`todo.project`) and
            // stores re-anchored comments (`comment.reanchor`) itself
            // (dr-editor's decor module).
            ChapterEditorEvent::TodoMarkers(markers) => {
                log::debug!("{doc}: {} TODO markers", markers.len());
            }
            ChapterEditorEvent::AnchorsChanged(changes) => {
                log::debug!("{doc}: {} anchors re-stored", changes.len());
            }
        }
    }

    pub(super) fn on_book_event(
        &mut self,
        editor: &Entity<BookEditor>,
        event: &BookEditorEvent,
        cx: &mut Context<Self>,
    ) {
        let key = self
            .editors
            .iter()
            .find(|(_, p)| {
                p.views()
                    .iter()
                    .any(|v| matches!(v, PageView::Book(b) if b.entity_id() == editor.entity_id()))
            })
            .map(|(k, _)| k.clone())
            .unwrap_or_else(|| match editor.read(cx).root() {
                dr_model::v3::FlattenFrom::View { view } => format!("book-view:{view}"),
                dr_model::v3::FlattenFrom::Lane { view, entry } => {
                    format!("book-lane:{view}/{entry}")
                }
                _ => format!("book:{}", editor.read(cx).from_entry()),
            });
        match event {
            BookEditorEvent::Edited { doc } => {
                self.unchecked.insert(doc.clone());
                self.report_words(&key, Some(doc), cx)
            }
            BookEditorEvent::Reloaded => {
                if let Some(page) = self.editors.get_mut(&key) {
                    page.tallies.clear();
                }
                self.report_words(&key, None, cx);
            }
            // As for one chapter, the editor's paint layers project the TODO
            // markers (`todo.project`) and store re-anchored comments
            // (`comment.reanchor`) themselves, chapter by chapter.
            BookEditorEvent::TodoMarkers { doc, markers } => {
                log::debug!("{doc}: {} TODO markers", markers.len());
            }
            BookEditorEvent::AnchorsChanged { doc, changes } => {
                log::debug!("{doc}: {} comment anchors re-stored", changes.len());
            }
        }
    }

    /// The caret moved: when it left its paragraph, the edited chapters'
    /// patch sources are checked.
    pub(super) fn caret_moved(&mut self, prose: &Entity<ProseEditor>, cx: &mut Context<Self>) {
        let here = {
            let p = prose.read(cx);
            let sel = p.selection();
            let Some(chapter) = p.book().chapters.get(sel.chapter) else {
                return;
            };
            (
                prose.entity_id(),
                sel.chapter,
                chapter.doc.line_of(sel.head),
            )
        };
        if self
            .caret_paragraph
            .replace(here)
            .is_some_and(|was| was != here)
        {
            self.check_sources(cx);
        }
    }

    /// F3's `patch.check_sources` for every node edited since the last
    /// check: patches whose source paragraph went are marked 失效. The same
    /// moments as dr-editor's `todo.project`: the caret leaves a paragraph,
    /// the text loses the keyboard.
    pub(super) fn check_sources(&mut self, cx: &mut Context<Self>) {
        for doc in std::mem::take(&mut self.unchecked) {
            if let Some(id) = doc.strip_prefix("node:") {
                self.run_command(
                    "patch.check_sources",
                    serde_json::json!({ "book": self.book_id, "node": id }),
                    cx,
                );
            }
        }
    }

    /// Tells M07 the live word count of `doc` (or of every document the
    /// editor at `key` holds), counting only the paragraphs that changed.
    pub(super) fn report_words(&mut self, key: &str, doc: Option<&str>, cx: &mut Context<Self>) {
        let Some(page) = self.editors.get_mut(key) else {
            return;
        };
        let docs: Vec<String> = match doc {
            Some(d) => vec![d.to_owned()],
            None => page.docs(cx),
        };
        let mut counts = Vec::new();
        for d in docs {
            let Some(view) = page
                .views()
                .into_iter()
                .find(|v| match v {
                    PageView::Doc(e) => e.read(cx).doc_id() == d,
                    PageView::Book(b) => b.read(cx).chapter_of(&d).is_some(),
                })
                .cloned()
            else {
                continue;
            };
            let prose = view.prose(cx);
            let chapter = match &view {
                PageView::Doc(_) => Some(0),
                PageView::Book(b) => b.read(cx).chapter_of(&d),
            };
            let Some(chapter) = chapter else {
                continue;
            };
            let tally = page.tallies.entry(d.clone()).or_default();
            let total = {
                let p = prose.read(cx);
                match p.book().chapters.get(chapter) {
                    Some(c) => tally.update(&c.doc),
                    None => continue,
                }
            };
            counts.push((d, total));
        }
        for (d, total) in counts {
            self.live_docs.insert(d.clone());
            LiveWords::set_doc(d, total, cx);
        }
    }

    /// Documents no open editor holds any more count from the index again.
    pub(super) fn release_words(&mut self, cx: &mut Context<Self>) {
        let held: HashSet<String> = self.editors.values().flat_map(|p| p.docs(cx)).collect();
        let gone: Vec<String> = self
            .live_docs
            .iter()
            .filter(|d| !held.contains(*d))
            .cloned()
            .collect();
        for d in gone {
            self.live_docs.remove(&d);
            LiveWords::clear_doc(&d, cx);
        }
    }

    /// The title a page's editor shows over the prose.
    fn page_title(&self, key: &str, cx: &App) -> gpui::SharedString {
        match Target::from_key(key) {
            Some(target) => super::title_of(&self.book, &target, cx),
            None => gpui::SharedString::default(),
        }
    }

    /// The book was read again: the editors' titles follow renames.
    pub(super) fn retitle_editors(&mut self, cx: &mut Context<Self>) {
        for page in self.editors.values() {
            if let Some(v) = &page.v3 {
                v.update(cx, |v, cx| v.refresh(self.book.clone(), cx));
            }
        }
        let pages: Vec<(String, Entity<ChapterEditor>)> = self
            .editors
            .iter()
            .filter_map(|(key, p)| match &p.view {
                Some(PageView::Doc(e)) if !p.chrome => Some((key.clone(), e.clone())),
                _ => None,
            })
            .collect();
        for (key, editor) in pages {
            let title = self.page_title(&key, cx);
            editor.update(cx, |e, cx| set_title(e, title, cx));
        }
    }

    /// The page `target` is on: its own, or the entry's page opened under
    /// another of its targets (one page per entry).
    pub(crate) fn page_of(&self, target: &Target) -> Option<&PageEditor> {
        self.editors.get(&target.key()).or_else(|| {
            self.editors.iter().find_map(|(key, page)| {
                Target::from_key(key)
                    .is_some_and(|t| t.same_page(target))
                    .then_some(page)
            })
        })
    }

    /// The editor of `target`'s page, once it is open (one document): the
    /// module a target names, else the page's.
    pub fn editor_of(&self, target: &Target) -> Option<&Entity<ChapterEditor>> {
        let page = self.page_of(target)?;
        let view = match target.module() {
            Some(module) if page.mounted.contains_key(module.as_str()) => {
                &page.mounted[module.as_str()].view
            }
            _ => page.view.as_ref()?,
        };
        match view {
            PageView::Doc(e) => Some(e),
            PageView::Book(_) => None,
        }
    }

    /// The flattened book editor of `target`'s page, once its tab has shown it.
    pub fn book_editor_of(&self, target: &Target) -> Option<&Entity<BookEditor>> {
        match self.editors.get(&target.key())?.view.as_ref()? {
            PageView::Book(e) => Some(e),
            PageView::Doc(_) => None,
        }
    }

    /// The active tab's flattened book editor, once its tab has shown it.
    pub fn book_editor(&self) -> Option<&Entity<BookEditor>> {
        let current = self.nav.current()?;
        self.book_editor_of(current)
    }

    /// The editor of `target`'s page, whichever kind.
    pub fn page_view(&self, target: &Target) -> Option<&PageView> {
        self.page_of(target)?.view.as_ref()
    }

    /// The view a module draws for `target`'s whole page, if it does.
    pub fn module_page(&self, target: &Target) -> Option<&AnyView> {
        Some(&self.page_of(target)?.module.as_ref()?.view)
    }

    pub(super) fn turning_module_page(&self, target: &Target) -> Option<&AnyView> {
        self.module_page(target).or_else(|| {
            Some(
                &self
                    .turning_editors
                    .get(&target.key())?
                    .module
                    .as_ref()?
                    .view,
            )
        })
    }

    pub(super) fn turning_page_view(&self, target: &Target) -> Option<&PageView> {
        self.page_view(target)
            .or_else(|| self.turning_editors.get(&target.key())?.view.as_ref())
    }

    /// The editors of the pages on screen: opened when first shown, a
    /// location link's line selected once open, the focused page's editor
    /// given the keyboard when it changes.
    pub(super) fn ensure_editors(
        &mut self,
        shown: &[Target],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for target in shown {
            if !self.editors.contains_key(&target.key()) {
                self.prepare_editor(target, window, cx);
                continue;
            }
            if let Some(view) = self.editors.get(&target.key()).and_then(|p| p.v3.clone()) {
                if !view.read(cx).synced {
                    view.update(cx, |v, cx| v.sync_parts(window, cx));
                }
                // One page per entry: a module asked for on a page already
                // open is where it scrolls (and reveals a location) and what
                // takes typing.
                let section = self.nav.take_section(target).map(|m| m.to_string());
                let lines = self.nav.take_reveal(target);
                let asked = section.is_some() || lines.is_some();
                match (lines, section) {
                    (Some(lines), section) => {
                        view.update(cx, |v, cx| v.reveal_in(section, lines, cx))
                    }
                    (None, Some(module)) => view.update(cx, |v, cx| v.show_module(module, cx)),
                    (None, None) => {}
                }
                let focus = view.read(cx).preferred_focus();
                if let Some(module) = self
                    .editors
                    .get_mut(&target.key())
                    .and_then(|p| p.module.as_mut())
                    && module.focus != focus
                {
                    // The text came, or another module's is meant: it takes
                    // the keyboard, unless the author is somewhere else on
                    // the page and only the entry's template changed. A new
                    // entry's title waits for its name.
                    let page = view.read(cx).focus.clone();
                    let elsewhere = !asked
                        && page.contains_focused(window, cx)
                        && !page.is_focused(window)
                        && (module.focus == page || !module.focus.contains_focused(window, cx));
                    module.focus = focus;
                    if !elsewhere {
                        self.focused_editor = None;
                    }
                }
                continue;
            }
            let Some(editor) = self.editor_of(target).cloned() else {
                continue;
            };
            if let Some(lines) = self.nav.take_reveal(target) {
                let block = location::line_to_block(lines.start) as usize;
                editor.update(cx, |e, cx| {
                    let prose = e.editor().clone();
                    prose.update(cx, |p, cx| {
                        let doc = &p.book().chapters[0].doc;
                        let last = doc.visible_lines().saturating_sub(1);
                        let at = doc.line_start(block.min(last));
                        p.select(0, at..at, window, cx);
                    });
                });
            }
        }
        self.sync_mounted_editors(window, cx);
        self.keep_find_on_page(window, cx);
        self.focus_page(window, cx);
        self.dim_for_immersive(window, cx);
        self.repaint_turning(shown, cx);
    }

    /// While a page turns, its editor is drawn under a changing opacity; the
    /// editor is a cached view, which would keep the faint picture of its
    /// first frames. So the editors on screen are drawn again every frame of
    /// the turn and once after it.
    fn repaint_turning(&mut self, shown: &[Target], cx: &mut Context<Self>) {
        let keys: Vec<String> = shown.iter().map(Target::key).collect();
        if keys != self.shown_pages {
            self.shown_pages = keys;
            self.turning_until = Some(dr_ui::anim::now() + motion::PAGE_BLEND.duration);
            if self.keep_reading_position(cx) {
                self.layout_dirty = true;
            }
        }
        let Some(until) = self.turning_until else {
            return;
        };
        for target in shown {
            if let Some(view) = self.page_view(target) {
                view.prose(cx).update(cx, |_, cx| cx.notify());
            }
        }
        if dr_ui::anim::now() > until {
            self.turning_until = None;
        }
    }

    /// Every open flattened book view's reading position, for the layout.
    /// Returns whether any moved since it was last kept.
    pub(super) fn keep_reading_position(&mut self, cx: &App) -> bool {
        let mut moved = false;
        for page in self.editors.values() {
            for view in page.views() {
                let PageView::Book(book) = view else {
                    continue;
                };
                let b = book.read(cx);
                let from = b.from_entry().to_owned();
                let Some(at) = b.reading_position(cx).map(SavedPosition::from) else {
                    continue;
                };
                if self.book_positions.get(&from) != Some(&at) {
                    self.book_positions.insert(from, at);
                    moved = true;
                }
            }
        }
        moved
    }

    /// The pages open now are about to close with their book: where the
    /// author is in each stays, for when they come back to it.
    pub(super) fn keep_places(&mut self, cx: &App) {
        for (key, page) in &self.editors {
            let mut places: Vec<Place> = page
                .mounted
                .iter()
                .filter_map(|(module, mounted)| {
                    let PageView::Doc(editor) = &mounted.view else {
                        return None;
                    };
                    let prose = editor.read(cx).editor().read(cx);
                    Some(Place {
                        module: module.clone(),
                        caret: prose.selection().range(),
                        reading: prose.place(),
                        page: None,
                    })
                })
                .collect();
            if let Some(page) = &page.v3
                && places.iter().all(|place| place.reading.is_none())
            {
                let at = page.read(cx).scroll_handle().offset();
                places.iter_mut().for_each(|place| place.page = Some(at));
            }
            if !places.is_empty() {
                let at = (self.book_id.clone(), key.clone());
                self.places.insert(at, places);
            }
        }
    }

    /// Puts the caret and the page back where [`Self::keep_places`] left
    /// them, unless the page was opened for a place of its own.
    pub(super) fn restore_place(
        &mut self,
        key: &str,
        module: &str,
        view: &PageView,
        cx: &mut Context<Self>,
    ) {
        let PageView::Doc(editor) = view else {
            return;
        };
        let at = (self.book_id.clone(), key.to_owned());
        let Some(places) = self.places.get_mut(&at) else {
            return;
        };
        let Some(ix) = places.iter().position(|place| place.module == module) else {
            return;
        };
        let place = places.swap_remove(ix);
        if places.is_empty() {
            self.places.remove(&at);
        }
        let asked = self
            .editors
            .get(key)
            .and_then(|page| page.v3.as_ref())
            .is_some_and(|page| page.read(cx).revealed.is_some());
        if asked {
            return;
        }
        // Nor does the page hold the body's top in view.
        if let Some(page) = self.editors.get(key).and_then(|page| page.v3.clone()) {
            page.update(cx, |page, cx| {
                page.release_pin(cx);
                if let Some(at) = place.page {
                    page.scroll_handle().set_offset(at);
                }
            });
        }
        let prose = editor.read(cx).editor().clone();
        prose.update(cx, |prose, cx| {
            // Not into view: the caret may be far from where they read.
            prose.select_in_place(0, place.caret, cx);
            if let Some(reading) = place.reading {
                prose.go_to_place(reading, cx);
            }
        });
    }

    /// The prose editors of every open page.
    pub(super) fn all_page_views(&self) -> Vec<PageView> {
        self.editors
            .values()
            .flat_map(PageEditor::views)
            .cloned()
            .collect()
    }

    pub(super) fn all_prose(&self, cx: &App) -> Vec<Entity<ProseEditor>> {
        self.all_page_views().iter().map(|v| v.prose(cx)).collect()
    }

    /// The focused page's prose editor, if it is open.
    pub(super) fn focused_prose(&self, cx: &App) -> Option<Entity<ProseEditor>> {
        let target = self.nav.active_tab()?.focused().target.clone();
        Some(self.page_view(&target)?.prose(cx))
    }

    /// What takes the keyboard on the focused page: its editor's text, or
    /// a module's whole page (with the entity that tells them apart).
    fn front_focus(&self, cx: &App) -> Option<(gpui::EntityId, gpui::FocusHandle)> {
        let target = self.nav.active_tab()?.focused().target.clone();
        // Renderer-owned focus may first belong to a new entry's title.
        // Registering its body must not bypass that handoff policy.
        if self.book.v3().is_some()
            && let Some(page) = self.editors.get(&target.key())?.module.as_ref()
        {
            return Some((page.view.entity_id(), page.focus.clone()));
        }
        if let Some(prose) = self.focused_prose(cx) {
            return Some((prose.entity_id(), prose.focus_handle(cx)));
        }
        let target = self.nav.active_tab()?.focused().target.clone();
        let page = self.editors.get(&target.key())?.module.as_ref()?;
        Some((page.view.entity_id(), page.focus.clone()))
    }

    /// Whether `handle` is the focused page's: its editor's text, or in its
    /// entry page or module page (KB: where the keyboard goes back to).
    pub(super) fn front_page_holds(
        &self,
        handle: &gpui::FocusHandle,
        window: &Window,
        cx: &App,
    ) -> bool {
        let Some(target) = self.nav.active_tab().map(|t| t.focused().target.clone()) else {
            return false;
        };
        let Some(page) = self.editors.get(&target.key()) else {
            return false;
        };
        if page
            .v3
            .as_ref()
            .is_some_and(|v| v.read(cx).focus.contains(handle, window))
            || page
                .module
                .as_ref()
                .is_some_and(|m| m.focus.contains(handle, window))
        {
            return true;
        }
        self.page_view(&target)
            .is_some_and(|v| v.prose(cx).focus_handle(cx) == *handle)
    }

    /// Whether the focused page's entry page itself (not a part in it) has
    /// the keyboard: a press on it that no part took.
    pub(super) fn front_page_itself_focused(&self, window: &Window, cx: &App) -> bool {
        self.nav
            .active_tab()
            .and_then(|t| self.editors.get(&t.focused().target.key()))
            .and_then(|p| p.v3.as_ref())
            .is_some_and(|v| v.read(cx).focus.is_focused(window))
    }

    /// Gives the focused page's editor the keyboard when the page (or its
    /// editor) changes, unless something over the workspace or in a sidebar
    /// has it.
    fn focus_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A page opened with `Open::stay` that is no longer the one in front
        // (it never came to the front, or the author went elsewhere since):
        // its mark goes, so a later return to it by another road (⌘[, ⌘],
        // a tab key) hands its editor the keyboard as usual.
        let front_key = self.nav.active_tab().map(|t| t.focused().target.key());
        if self.stay_keyboard.is_some() && self.stay_keyboard != front_key {
            self.stay_keyboard = None;
        }
        let focused = window.focused(cx);
        let in_editor = focused.as_ref().is_some_and(|handle| {
            self.all_prose(cx)
                .iter()
                .any(|p| p.focus_handle(cx) == *handle)
                || self
                    .editors
                    .values()
                    .filter_map(|p| p.module.as_ref())
                    .any(|m| m.focus.contains_focused(window, cx))
                // An entry page's own head (its title) is the page's too.
                || self
                    .editors
                    .values()
                    .filter_map(|p| p.v3.as_ref())
                    .any(|v| v.read(cx).focus.contains_focused(window, cx))
        });
        // Module renderers hand focus from their wrapper to a child editor.
        // Remember the actual owned handle while it is still in the tree;
        // after a page turn that child may already have left the focus tree.
        if in_editor {
            self.gave_focus = focused.clone();
        }
        let in_text = focused.as_ref().is_some_and(|handle| {
            let texts = self.all_prose(cx);
            texts.iter().any(|p| p.focus_handle(cx) == *handle)
        });
        if !in_text {
            self.comments_beside(cx);
        }
        // The notifications, the account menu and the row of projects have
        // nothing to type in: while one of them is open the keyboard is not
        // with what lies behind it, and goes back there as it closes.
        if !self.is_phone() {
            let over = self.notifications_open || self.account_open || self.projects_open;
            // Not while this frame is drawn: what is drawn again as it was
            // would go on taking what is typed until the next one.
            if over {
                if self.keyboard_lent.is_none() {
                    self.keyboard_lent = Some(focused);
                    let own = self.focus.clone();
                    window.defer(cx, move |window, cx| own.focus(window, cx));
                }
                return;
            }
            // What it opened over the desk (a dialog, the search, Settings)
            // has the keyboard now, though it is not drawn yet, and gives
            // it back itself.
            let taken = self.modal()
                || self.settings.is_some()
                || self.search.is_some()
                || self.find.is_some();
            if let Some(lent) = self.keyboard_lent.take()
                && !taken
                && focused.as_ref().is_none_or(|now| {
                    *now == self.focus
                        || self.projects_focus.contains(now, window)
                        || !self.focus.contains(now, window)
                })
            {
                match lent.filter(|handle| self.focus.contains(handle, window)) {
                    Some(handle) => {
                        window.defer(cx, move |window, cx| window.focus(&handle, cx));
                        return;
                    }
                    None => self.refocus(window, cx),
                }
            }
        }
        let paper_hidden = self.covered() || self.fill_covers_paper();
        if paper_hidden || self.search.is_some() || self.find.is_some() {
            // Nothing under a covering layer or a search takes typing.
            if in_editor && self.find.is_none() && self.search.is_none() {
                self.focus.focus(window, cx);
            }
            if paper_hidden {
                self.focused_editor = None;
            }
            return;
        }
        let front = self.front_focus(cx);
        let want = front.as_ref().map(|(id, _)| *id);
        if want == self.focused_editor {
            // The page in front is the one that has been there: a stay mark
            // for it has nothing left to keep.
            if want.is_some() {
                self.stay_keyboard = None;
            }
            return;
        }
        // Opened at its title (`Open::at_title`): the page's head gives the
        // title the caret; the editor is left alone this once.
        let key = self.nav.active_tab().map(|t| t.focused().target.key());
        if want.is_some() && key.is_some() && key == self.title_first {
            self.title_first = None;
            self.focused_editor = want;
            return;
        }
        // On a phone a page opens to be read: the author's tap on its text
        // is what brings the keyboard up.
        if self.is_phone() {
            self.focused_editor = want;
            if in_editor
                && front
                    .as_ref()
                    .is_none_or(|(_, handle)| !handle.contains_focused(window, cx))
            {
                self.focus.focus(window, cx);
            }
            return;
        }
        // Opened with `Open::stay` (a preview from the left column's tree,
        // KB): the page is in front, the keyboard stays where it is.
        if want.is_some() && key.is_some() && key == self.stay_keyboard {
            self.stay_keyboard = None;
            self.focused_editor = want;
            // The page that had it went (`gone.rs`): nobody has it now.
            if focused.is_none() {
                self.focus.focus(window, cx);
            }
            return;
        }
        // The keyboard is already in the page in front (a field on it, the
        // comment composer over its picture): the page has it; leave it
        // there. Handing it to the page's own handle took it back from a
        // region composer that had just opened, when the page had come to
        // the front while the keyboard was in a side column
        // (sc-scenarios-v5, 2026-11-16).
        if let Some((_, handle)) = &front
            && handle.contains_focused(window, cx)
        {
            self.focused_editor = want;
            return;
        }
        // Ours to move: an editor, the workspace or nothing has it, or the
        // editor we gave it to last (whose tab may have closed).
        let free = in_editor
            || focused.as_ref().is_none_or(|handle| {
                *handle == self.focus || self.gave_focus.as_ref() == Some(handle)
            });
        if !free {
            return;
        }
        self.focused_editor = want;
        match front {
            Some((_, handle)) => {
                window.focus(&handle, cx);
                self.gave_focus = Some(handle);
            }
            None => self.focus.focus(window, cx),
        }
    }

    /// Immersive writing fades every paragraph but the caret's, in the
    /// focused page's editor and only while that is written in: a page that
    /// is read is all as clear as ever.
    fn dim_for_immersive(&mut self, window: &Window, cx: &mut Context<Self>) {
        // M26: every open editor (both pages of a split, new ones too) runs
        // its typewriter line while the window is immersed.
        let on = self.immersive;
        for view in self.all_page_views() {
            match view {
                PageView::Doc(e) if e.read(cx).immersive() != on => {
                    e.update(cx, |e, cx| e.set_immersive(on, cx))
                }
                PageView::Book(e) if e.read(cx).immersive() != on => {
                    e.update(cx, |e, cx| e.set_immersive(on, cx))
                }
                _ => {}
            }
        }
        let want = self
            .immersive
            .then(|| self.focused_prose(cx))
            .flatten()
            .filter(|p| p.focus_handle(cx).is_focused(window))
            .map(|p| p.entity_id());
        if want == self.dimmed {
            return;
        }
        self.dimmed = want;
        for prose in self.all_prose(cx) {
            let on = Some(prose.entity_id()) == want;
            if prose.read(cx).paragraph_focus() != on {
                prose.update(cx, |p, cx| p.set_paragraph_focus(on, cx));
            }
        }
    }

    /// Immersive writing began or ended by hand: whoever was writing goes on,
    /// and on a phone a page that was only read gets no keyboard. On a
    /// desktop the page has it again if it was elsewhere.
    pub(super) fn go_on_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on_page = window
            .focused(cx)
            .is_some_and(|handle| self.front_page_holds(&handle, window, cx));
        if !self.is_phone() && !on_page {
            self.refocus(window, cx);
        }
        cx.notify();
    }

    /// The keyboard back to the page (closing Settings or a fill): where it
    /// was in it, so the author types on where the caret is; else the page's
    /// own place when it is next drawn. On a phone only a tap brings the
    /// keyboard up.
    pub(crate) fn refocus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focused_editor = None;
        // A dialog over settings closed: back to the control it came from.
        if self.dialog.is_none()
            && let Some(from) = self.dialog_from.take()
            && self.focus.contains(&from, window)
        {
            window.focus(&from, cx);
            cx.notify();
            return;
        }
        let was = self
            .gave_focus
            .clone()
            .filter(|handle| !self.is_phone() && self.front_page_holds(handle, window, cx));
        match was {
            Some(handle) => window.focus(&handle, cx),
            None => self.focus.focus(window, cx),
        }
        cx.notify();
    }

    /// New settings or a new theme: every open editor is restyled.
    pub(super) fn style_editors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let theme = Theme::of(window, cx);
        let settings = editor_settings(cx);
        let base = base_style(&theme);
        let settings_changed = settings != self.editor_settings;
        let base_changed = base != self.editor_base;
        let reduce_changed = theme.reduce_motion != self.editor_reduce;
        if !settings_changed && !base_changed && !reduce_changed {
            return;
        }
        if settings_changed
            && settings.auto_entity_links != self.editor_settings.auto_entity_links
            && let Some(lib) = &self.library
        {
            lib.set_auto_links(settings.auto_entity_links);
            // Comments follow at once, as the prose does; the relations
            // rail follows when this workspace notifies (`kernel-v5.md` §16).
            dr_view_review::auto_links_changed(cx);
        }
        let reveal_changed = settings.agent_edit_reveal_animation
            != self.editor_settings.agent_edit_reveal_animation;
        let playback = settings
            .agent_edit_reveal_animation
            .then(|| dr_editor::CommitPlaybackOptions::new("agent:"));
        let indent_changed = settings.tab_indent_width != self.editor_settings.tab_indent_width;
        self.editor_settings = settings.clone();
        self.editor_base = base.clone();
        self.editor_reduce = theme.reduce_motion;
        dr_editor::set_prose_settings(settings.clone(), cx);
        let blocks = block_style_for(&theme, &settings);
        let views = self.all_page_views();
        for view in views {
            view.restyle(
                base_changed.then_some(&base),
                settings_changed.then_some(&settings),
                cx,
            );
            view.prose(cx).update(cx, |p, cx| {
                if base_changed || indent_changed {
                    p.set_block_style(blocks.clone(), cx);
                }
                if reduce_changed {
                    p.set_reduce_motion(theme.reduce_motion, cx);
                }
            });
            if reveal_changed {
                match &view {
                    PageView::Doc(e) => {
                        e.update(cx, |e, cx| e.set_commit_playback(playback.clone(), cx))
                    }
                    PageView::Book(e) => {
                        e.update(cx, |e, cx| e.set_commit_playback(playback.clone(), cx))
                    }
                }
            }
            if base_changed || reduce_changed || indent_changed {
                let looks = decor_looks_for(&theme, &base, &settings);
                match &view {
                    PageView::Doc(e) => e.update(cx, |e, cx| e.set_decor_looks(looks, cx)),
                    PageView::Book(e) => e.update(cx, |e, cx| e.set_decor_looks(looks, cx)),
                }
            }
        }
    }
}

/// F4's links: a click on a live entity link opens its target as a preview
/// (as the 0.1 client did); the slash menu's 位置链接 says it was copied.
pub(super) fn link_events<E>(editor: &Entity<E>, cx: &mut Context<Workspace>) -> [Subscription; 2]
where
    E: gpui::EventEmitter<dr_editor::EntityLinkOpened>
        + gpui::EventEmitter<dr_editor::PositionLinkCopied>
        + 'static,
{
    [
        cx.subscribe(editor, |ws, _, e: &dr_editor::EntityLinkOpened, cx| {
            if let Some(target) = link_target(&ws.book, &e.kind, &e.id) {
                ws.name_followed(&target, cx);
                ws.open(target, crate::nav::Open::PREVIEW, cx);
            }
        }),
        cx.subscribe(editor, |ws, _, _: &dr_editor::PositionLinkCopied, cx| {
            let text = crate::t(cx, dr_i18n::keys::position_link::COPIED);
            ws.toast(text, cx);
        }),
    ]
}

/// The page an entity link names: a node is a chapter or an idea, by the
/// book's lists; patches and comments have no page.
pub fn link_target(
    book: &crate::book::Book,
    kind: &dr_model::kind::EntityKind,
    id: &str,
) -> Option<Target> {
    use dr_model::kind::EntityKind;
    let target = match kind {
        EntityKind::Entry => Target::from_key(&format!("entry:{id}"))?,
        EntityKind::Material | EntityKind::Asset => Target::from_key(&format!("material:{id}"))?,
        _ => return None,
    };
    book.exists(&target).then_some(target)
}

/// M07's selection reading: the words in the selection, or none.
pub(super) fn report_selection(prose: &Entity<ProseEditor>, cx: &mut App) {
    let words = {
        let p = prose.read(cx);
        let sel = p.selection();
        (!sel.is_empty()).then(|| {
            // Across chapters, each chapter's part (F4c's `selected_text`).
            let text = if sel.spans_chapters() {
                p.selected_text()
            } else {
                p.book().chapters[sel.chapter].doc.slice(sel.range())
            };
            dr_text::count_words(&text)
        })
    };
    LiveWords::set_selection(words, cx);
}

/// Shows `title` in the editor's title row over the prose (it scrolls with
/// the text). Measured again only when it changed.
fn set_title(
    editor: &mut ChapterEditor,
    title: gpui::SharedString,
    cx: &mut Context<ChapterEditor>,
) {
    let prose = editor.editor().clone();
    prose.update(cx, |p, cx| {
        let chapter = &mut p.book_mut().chapters[0];
        if chapter.title != title {
            chapter.title = title;
            p.list_state().remeasure_items(0..1);
            cx.notify();
        }
    });
}

/// The edit menu's 「剪切」 「拷贝」 「粘贴」 「全选」 for whatever has the
/// caret, prose or a field: its items have no key to fall through with to
/// that one's own binding (「撤销」 and 「重做」: `Workspace::on_edit_undo`).
pub(super) fn menu_edits(el: gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> {
    use dr_ui::input::field;
    use gpui_prose::input::actions as prose;
    fn hand_on(actions: [&dyn gpui::Action; 2], window: &mut Window, cx: &mut App) {
        let taken = actions
            .into_iter()
            .find(|action| window.is_action_available(*action, cx));
        match taken {
            Some(action) => window.dispatch_action(action.boxed_clone(), cx),
            None => cx.propagate(),
        }
    }
    el.on_action(|_: &edit::Cut, window, cx| hand_on([&prose::Cut, &field::Cut], window, cx))
        .on_action(|_: &edit::Copy, window, cx| hand_on([&prose::Copy, &field::Copy], window, cx))
        .on_action(|_: &edit::Paste, window, cx| {
            hand_on([&prose::Paste, &field::Paste], window, cx)
        })
        .on_action(|_: &edit::SelectAll, window, cx| {
            hand_on([&prose::SelectAll, &field::SelectAll], window, cx)
        })
}

/// Hands the edit menu's commands to the editor inside `el`. They are bound
/// without a context (the menu shows their keys), which outranks the
/// editor's own `ProseEditor` bindings in GPUI, so they arrive here. In the
/// whole book, undo and redo reach `BookEditor`, which undoes in the
/// chapter the caret is in.
pub fn forward_edit_actions(el: gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> {
    use gpui_prose::input::actions as prose;
    fn hand_on(action: impl gpui::Action) -> impl Fn(&mut Window, &mut App) {
        let action = action.boxed_clone();
        move |window, cx| window.dispatch_action(action.boxed_clone(), cx)
    }
    let undo = hand_on(prose::Undo);
    let redo = hand_on(prose::Redo);
    let cut = hand_on(prose::Cut);
    let copy = hand_on(prose::Copy);
    let paste = hand_on(prose::Paste);
    let all = hand_on(prose::SelectAll);
    el.on_action(move |_: &edit::Undo, window, cx| undo(window, cx))
        .on_action(move |_: &edit::Redo, window, cx| redo(window, cx))
        .on_action(move |_: &edit::Cut, window, cx| cut(window, cx))
        .on_action(move |_: &edit::Copy, window, cx| copy(window, cx))
        .on_action(move |_: &edit::Paste, window, cx| paste(window, cx))
        .on_action(move |_: &edit::SelectAll, window, cx| all(window, cx))
}
