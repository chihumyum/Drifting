//! The editor on the paper: one prose document of the workspace in a
//! gpui-prose editor, ready for the shell (F6) to place.
//!
//! ```ignore
//! let editor = cx.new(|cx| ChapterEditor::open(ws.clone(), &book, "node:<id>", settings, window, cx))?;
//! // in the page: editor.clone().into_any_element()
//! editor.update(cx, |e, cx| e.switch_to("node:<other>", window, cx))?;     // another chapter
//! editor.update(cx, |e, cx| e.set_settings(EditorSettings::from_values(..), cx));
//! cx.subscribe(&editor, |_, _, event: &ChapterEditorEvent, _| ..);          // edits, TODO markers, anchors
//! ```
//!
//! - The author's typing goes through the [`SessionSource`] (a workspace
//!   session): every keystroke is persisted, indexed for search and word
//!   counts and announced on the workspace's bus like a command's write.
//! - Someone else's change to the open document (an Agent's command, a sync,
//!   an undo of an Agent's turn) arrives as the workspace's `Prose` event on
//!   the holder thread; the view moves it to the main thread and folds it
//!   into the editor. A `Book` event makes entity links look their targets up
//!   again.
//! - Comment anchors on the document are loaded when it opens. When an undo
//!   brings anchored text back, the editor re-anchors them and the view
//!   reports the new anchors ([`ChapterEditorEvent::AnchorsChanged`]) for the
//!   book document (the command that stores them is F3's; see f4-editor.md).

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use dr_model::shared::EncodedAnchor;
use dr_workspace::{Workspace, WsError, WsEvent};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, IntoElement, Render, Subscription, Window,
};
use gpui_prose::{Book, Chapter, EditorEvent, ProseDoc, ProseEditor, ProseStyle};

use crate::anchors;
use crate::embeds::{NoteEmbeds, NoteEvent, NoteHost};
use crate::links::{DriftingExtension, LinkTargets};
use crate::settings::EditorSettings;
use crate::source::SessionSource;
use crate::todo::{self, TodoMarker};

/// What the view tells its host.
#[derive(Clone, Debug, PartialEq)]
pub enum ChapterEditorEvent {
    /// The author changed the document.
    Edited,
    /// The TODO markers in the document changed (for projecting them into
    /// TODOs).
    TodoMarkers(Vec<TodoMarker>),
    /// An undo re-anchored these comments: `(comment id, new anchor)`, to be
    /// stored in the book document.
    AnchorsChanged(Vec<(String, EncodedAnchor)>),
}

/// The selection bar's 添加批注: the host opens its comment composer on
/// `range` (characters) of document `doc`, which reads `text`. Its own event
/// type (both views emit it), so hosts matching every
/// [`ChapterEditorEvent`] are not broken by it.
#[derive(Clone, Debug, PartialEq)]
pub struct CommentRequested {
    pub doc: String,
    pub range: Range<usize>,
    pub text: String,
}

/// One prose document of the workspace, being edited.
type EditorParts = (Entity<ProseEditor>, Subscription, Option<Rc<NoteEmbeds>>);

pub struct ChapterEditor {
    ws: Workspace,
    book: String,
    doc_id: String,
    title: String,
    base_style: ProseStyle,
    settings: EditorSettings,
    extension: Rc<DriftingExtension>,
    editor: Entity<ProseEditor>,
    todos: Vec<TodoMarker>,
    /// The checklist items last seen: a change (a tick, a new or edited
    /// item) asks for the projection as a marker change does.
    tasks: Vec<crate::todo::TaskItem>,
    /// The page around the text: its facts and the host's chrome (M03).
    pages: crate::page::Pages,
    /// The pickers, automatic links and the selection bar.
    assist: Entity<crate::assist::Assist>,
    _assist_events: Subscription,
    /// The paint layers: comments, Agent changes, links (crate::decor).
    pub(crate) decor: crate::decor::Decor,
    /// A material note's tables and materials (`None` elsewhere).
    embeds: Option<Rc<NoteEmbeds>>,
    /// The paragraph gap a dragged file would land in.
    drop_gap: Option<crate::prose_files::DropGap>,
    /// Immersive writing: typewriter scrolling forced on (M26).
    immersive: bool,
    /// The page a body is part of ([`Self::set_page_scroll`]).
    page_scroll: Option<gpui_prose::render::PageScroll>,
    commit_playback: Option<gpui_prose::playback::CommitPlaybackOptions>,
    _editor_events: Subscription,
    _ws_events: dr_workspace::events::Subscription,
}

impl EventEmitter<ChapterEditorEvent> for ChapterEditor {}
impl EventEmitter<CommentRequested> for ChapterEditor {}
impl EventEmitter<PositionLinkCopied> for ChapterEditor {}
impl EventEmitter<EntityLinkOpened> for ChapterEditor {}
impl EventEmitter<MaterialOpened> for ChapterEditor {}
impl EventEmitter<EmbedCommentRequested> for ChapterEditor {}
impl EventEmitter<EmbedFrameRequested> for ChapterEditor {}
impl EventEmitter<WritingTyped> for ChapterEditor {}

/// The author started writing in `doc`: typed text, an input method's
/// confirmed text, Enter (in a note's table cells too); not a paste, a
/// deletion or an undo ([`gpui_prose::AuthorTyped`]). The shell begins
/// immersive writing on it when 「打字时自动沉浸」 is on (M26). Both views
/// emit it; its own event type, like [`CommentRequested`].
#[derive(Clone, Debug, PartialEq)]
pub struct WritingTyped {
    pub doc: String,
}

/// A click on a material embedded in note `doc`: the host opens material
/// `material` (in a tab, as the 0.1 client did). Its own event type, like
/// [`CommentRequested`].
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialOpened {
    pub doc: String,
    pub material: String,
}

/// Hover card's 写批注 on an embedded file `embed` (`asset`) in `doc`.
#[derive(Clone, Debug, PartialEq)]
pub struct EmbedCommentRequested {
    pub doc: String,
    pub embed: String,
    pub asset: String,
    pub at: gpui::Point<gpui::Pixels>,
}

/// Hover card's 框一块写批注 on an embedded file `embed` (`asset`) in `doc`.
#[derive(Clone, Debug, PartialEq)]
pub struct EmbedFrameRequested {
    pub doc: String,
    pub embed: String,
    pub asset: String,
}

/// A plain click on a live entity link in `doc`: the host opens what it
/// links to (`kind`, `id`), in a preview tab as the 0.1 client did. Its own
/// event type, like [`CommentRequested`].
#[derive(Clone, Debug, PartialEq)]
pub struct EntityLinkOpened {
    pub doc: String,
    pub kind: dr_model::kind::EntityKind,
    pub id: String,
}

/// The slash menu's 位置链接 put `link` (to a paragraph of `doc`) on the
/// clipboard: the host may say so (a toast). Its own event type, like
/// [`CommentRequested`].
#[derive(Clone, Debug, PartialEq)]
pub struct PositionLinkCopied {
    pub doc: String,
    pub link: String,
}

impl ChapterEditor {
    /// Opens prose document `doc_id` of `book` for the author.
    pub fn open(
        ws: Workspace,
        book: &str,
        doc_id: &str,
        settings: EditorSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<ChapterEditor, WsError> {
        let source = SessionSource::open(&ws, doc_id)?;
        Ok(Self::with_session(
            ws, book, doc_id, source, settings, window, cx,
        ))
    }

    /// [`ChapterEditor::open`] on a session the host already opened (on a
    /// background thread, say: the slow half, reading the document from
    /// SQLite). Cannot fail, so it fits in `cx.new`.
    pub fn with_session(
        ws: Workspace,
        book: &str,
        doc_id: &str,
        source: SessionSource,
        settings: EditorSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ChapterEditor {
        let base_style = ProseStyle::default();
        let extension = Rc::new(Self::extension(&ws, book));
        extension.set_appearance(settings.link_appearance());
        let (editor, editor_events, embeds) = Self::editor_on(
            &ws,
            book,
            doc_id,
            source,
            "",
            &settings.style(&base_style),
            &extension,
            window,
            cx,
        );
        let ws_events = Self::watch(&ws, doc_id, window, cx);
        let (assist, assist_events) = Self::make_assist(
            &ws, book, &editor, &extension, doc_id, &settings, window, cx,
        );
        let decor =
            crate::decor::Decor::new(&ws, book, doc_id, &editor, extension.clone(), window, cx);
        if !settings.comment_marks_visible {
            decor
                .layers()
                .update(cx, |l, cx| l.set_comment_marks_visible(false, cx));
        }
        let mut this = ChapterEditor {
            ws,
            book: book.to_owned(),
            doc_id: doc_id.to_owned(),
            title: String::new(),
            base_style,
            settings,
            extension,
            editor,
            todos: Vec::new(),
            tasks: Vec::new(),
            pages: Default::default(),
            assist,
            _assist_events: assist_events,
            decor,
            embeds,
            drop_gap: None,
            immersive: false,
            page_scroll: None,
            commit_playback: None,
            _editor_events: editor_events,
            _ws_events: ws_events,
        };
        this.todos = this.find_todos(cx);
        this.tasks = this.find_tasks(cx);
        this
    }

    #[allow(clippy::too_many_arguments)]
    fn make_assist(
        ws: &Workspace,
        book: &str,
        editor: &Entity<ProseEditor>,
        extension: &Rc<DriftingExtension>,
        doc_id: &str,
        settings: &EditorSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<crate::assist::Assist>, Subscription) {
        let note = is_note(ws, book, doc_id);
        let ext = extension.clone();
        let assist = cx.new(|cx| {
            let mut a = crate::assist::Assist::new(
                ws.clone(),
                book,
                editor.clone(),
                vec![doc_id.to_owned()],
                window,
                cx,
            );
            a.set_auto_links(settings.auto_entity_links);
            a.set_entity_link_interactive(settings.entity_link_interactive);
            a.set_note(note);
            a.set_extension(ext);
            a
        });
        let events = cx.subscribe_in(
            &assist,
            window,
            |this, _, event: &crate::assist::AssistEvent, window, cx| match event {
                crate::assist::AssistEvent::Comment { range, .. } => {
                    let text = this.editor.read(cx).book().chapters[0]
                        .doc
                        .slice(range.clone());
                    cx.emit(CommentRequested {
                        doc: this.doc_id.clone(),
                        range: range.clone(),
                        text,
                    });
                }
                crate::assist::AssistEvent::LinkCopied { link, .. } => {
                    cx.emit(PositionLinkCopied {
                        doc: this.doc_id.clone(),
                        link: link.clone(),
                    });
                }
                crate::assist::AssistEvent::OpenLink { target, .. } => {
                    cx.emit(EntityLinkOpened {
                        doc: this.doc_id.clone(),
                        kind: target.kind.clone(),
                        id: target.id.clone(),
                    });
                }
                crate::assist::AssistEvent::InsertTable { .. } => {
                    this.insert_table(window, cx);
                }
                crate::assist::AssistEvent::InsertMaterial { material, .. } => {
                    this.insert_material(material, window, cx);
                }
                // The host shows the row (dr-view-page).
                // The page host writes the switch (`dr-view-page`).
                crate::assist::AssistEvent::RelationPlaced { .. }
                | crate::assist::AssistEvent::AutoLink { .. } => {}
            },
        );
        (assist, events)
    }

    fn extension(ws: &Workspace, book: &str) -> DriftingExtension {
        let targets = Some(Box::new(crate::v3::LinkTargets {
            workspace: ws.clone(),
            book: book.to_owned(),
        }) as Box<dyn LinkTargets>);
        DriftingExtension::new(targets)
    }

    #[allow(clippy::too_many_arguments)]
    fn make_editor(
        ws: &Workspace,
        book: &str,
        doc_id: &str,
        title: &str,
        style: &ProseStyle,
        extension: &Rc<DriftingExtension>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<EditorParts, WsError> {
        let source = SessionSource::open(ws, doc_id)?;
        Ok(Self::editor_on(
            ws, book, doc_id, source, title, style, extension, window, cx,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn editor_on(
        ws: &Workspace,
        book: &str,
        doc_id: &str,
        source: SessionSource,
        title: &str,
        style: &ProseStyle,
        extension: &Rc<DriftingExtension>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> EditorParts {
        // Every prose document draws tables and embedded assets (`embeds.rs`)
        // and highlights; they write through its own session.
        let shortcuts = crate::v3::uses_note_shortcuts(ws, book, doc_id);
        let (session, handle) = (source.shared_session(), source.handle().clone());
        extension.set_note(shortcuts);
        let mut doc = ProseDoc::open(Box::new(source));
        match anchors::comment_anchors(ws, book, doc_id) {
            Ok(found) => {
                for (id, anchor) in found {
                    doc.set_anchor(id, anchor);
                }
            }
            Err(e) => log::warn!("dr-editor: comment anchors of {doc_id}: {e}"),
        }
        let prose = Book::new(vec![Chapter {
            title: title.to_owned().into(),
            doc,
        }]);
        let body_style = style.clone();
        let ext = extension.clone();
        // Typed `- `, `1. `, `[ ] `, `==字==`, `` `code` `` follow the resident
        // parent level's `format_shortcuts` (`kernel-v4.md` §3, `kernel-v5.md` §6).
        // A v3 body is part of its entry page: as tall as its text, the page
        // scrolling it, only what the page shows drawn.
        let flow = crate::v3::body(doc_id).is_some();
        let editor = cx.new(|cx| {
            let mut editor = ProseEditor::with_options(
                prose,
                body_style,
                gpui_prose::EditorOptions {
                    flow,
                    ..crate::editor_options()
                },
                window,
                cx,
            );
            editor.set_extension(ext);
            editor.set_list_shortcuts(shortcuts);
            editor
        });
        let events = cx.subscribe(&editor, |this, _, event: &EditorEvent, cx| {
            this.on_editor(event, cx)
        });
        let typed = cx.subscribe(&editor, |this, _, _: &gpui_prose::AuthorTyped, cx| {
            cx.emit(WritingTyped {
                doc: this.doc_id.clone(),
            })
        });
        let events = Subscription::join(events, typed);
        let embeds = {
            let weak = cx.weak_entity();
            let host = NoteHost {
                ws: ws.clone(),
                book: book.to_owned(),
                doc_id: doc_id.to_owned(),
                session,
                handle,
                body: editor.downgrade(),
                chapter: 0,
                style: RefCell::new(style.clone()),
                extension: extension.clone(),
                // Deferred: an embed may report from inside this view's own
                // update (inserting a table).
                notify: Rc::new(move |event: NoteEvent, cx: &mut App| {
                    let weak = weak.clone();
                    cx.defer(move |cx| {
                        if let Some(this) = weak.upgrade() {
                            this.update(cx, |this, cx| this.on_note(event, cx));
                        }
                    });
                }),
            };
            let embeds = Rc::new(NoteEmbeds::new(Rc::new(host)));
            let views: Rc<dyn gpui_prose::EmbedViews> = embeds.clone();
            editor.update(cx, |e, cx| {
                e.set_embed_views(Some(views), cx);
                crate::highlight::decorate(e, 0, cx);
            });
            Some(embeds)
        };
        (editor, events, embeds)
    }

    fn on_note(&mut self, event: NoteEvent, cx: &mut Context<Self>) {
        match event {
            NoteEvent::OpenLinkV3(link) => {
                self.assist
                    .update(cx, |a, cx| a.open_entity_link_v3(link, cx));
            }
            NoteEvent::Edited => {
                self.pages.edited(0, &self.editor, cx);
                cx.emit(ChapterEditorEvent::Edited);
            }
            NoteEvent::OpenMaterial(material) => cx.emit(MaterialOpened {
                doc: self.doc_id.clone(),
                material,
            }),
            NoteEvent::CommentEmbed { embed, asset, at } => cx.emit(EmbedCommentRequested {
                doc: self.doc_id.clone(),
                embed,
                asset,
                at,
            }),
            NoteEvent::FrameEmbed { embed, asset } => cx.emit(EmbedFrameRequested {
                doc: self.doc_id.clone(),
                embed,
                asset,
            }),
            NoteEvent::Typed => cx.emit(WritingTyped {
                doc: self.doc_id.clone(),
            }),
        }
    }

    /// The workspace's events, moved to the main thread.
    fn watch(
        ws: &Workspace,
        doc_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> dr_workspace::events::Subscription {
        let (tx, mut rx) = mpsc::unbounded::<Notice>();
        let watched = doc_id.to_owned();
        let sub = ws.subscribe(move |e| {
            let notice = match e {
                WsEvent::Prose(p) if p.doc.to_string() == watched => Some(Notice::Prose),
                // Names, link targets and the page's facts are the book's
                // content: a writing day or a saved checkpoint changes none.
                WsEvent::Book(_) => Some(Notice::Book),
                WsEvent::Removed(_) => Some(Notice::Book),
                _ => None,
            };
            if let Some(n) = notice {
                let _ = tx.unbounded_send(n);
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(first) = rx.next().await {
                let mut notices = vec![first];
                while let Ok(n) = rx.try_recv() {
                    notices.push(n);
                }
                let alive = this.update(cx, |this, cx| this.on_workspace(&notices, cx));
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        sub
    }

    fn on_workspace(&mut self, notices: &[Notice], cx: &mut Context<Self>) {
        if notices.contains(&Notice::Book) {
            if let Some(embeds) = &self.embeds {
                embeds.book_changed(cx);
            }
            let shortcuts = crate::v3::uses_note_shortcuts(&self.ws, &self.book, &self.doc_id);
            self.extension.set_note(shortcuts);
            self.editor
                .update(cx, |e, _| e.set_list_shortcuts(shortcuts));
            self.extension.invalidate();
            self.assist.update(cx, |a, cx| a.invalidate_names(cx));
            if self.pages.has_chrome() {
                self.refresh_page(cx);
            }
            cx.notify();
        }
        if notices.contains(&Notice::Prose) {
            // The author's own edits are already folded in; this drains what
            // someone else committed.
            self.editor.update(cx, |e, cx| e.refresh_chapter(0, cx));
            if let Some(embeds) = &self.embeds {
                embeds.refresh(cx);
                self.editor
                    .update(cx, |e, cx| crate::highlight::decorate(e, 0, cx));
            }
            self.update_todos(cx);
        }
    }

    fn on_editor(&mut self, event: &EditorEvent, cx: &mut Context<Self>) {
        match event {
            EditorEvent::Edited { .. } => {
                cx.emit(ChapterEditorEvent::Edited);
                self.update_todos(cx);
                self.pages.edited(0, &self.editor, cx);
                if let Some(embeds) = &self.embeds {
                    embeds.refresh(cx);
                    self.editor
                        .update(cx, |e, cx| crate::highlight::decorate(e, 0, cx));
                }
            }
            EditorEvent::AnchorsChanged { changes, .. } => {
                let changes = changes
                    .iter()
                    .map(|c| (c.id.to_string(), anchors::encode(&c.anchor)))
                    .collect();
                cx.emit(ChapterEditorEvent::AnchorsChanged(changes));
            }
            _ => {}
        }
    }

    fn find_todos(&self, cx: &App) -> Vec<TodoMarker> {
        let editor = self.editor.read(cx);
        let doc = &editor.book().chapters[0].doc;
        todo::markers(
            doc.lines()[..doc.visible_lines()]
                .iter()
                .map(|l| (l.text.as_ref(), l.bid())),
        )
    }

    fn find_tasks(&self, cx: &App) -> Vec<crate::todo::TaskItem> {
        let editor = self.editor.read(cx);
        let doc = &editor.book().chapters[0].doc;
        crate::todo::task_items(doc.lines()[..doc.visible_lines()].iter())
    }

    fn update_todos(&mut self, cx: &mut Context<Self>) {
        let todos = self.find_todos(cx);
        let tasks = self.find_tasks(cx);
        // The checklist items project with the markers: a changed item asks
        // for the projection too.
        if todos != self.todos || tasks != self.tasks {
            self.todos = todos.clone();
            self.tasks = tasks;
            cx.emit(ChapterEditorEvent::TodoMarkers(todos));
        }
    }

    /// Edits another prose document (another chapter, an idea …) in this view.
    pub fn switch_to(
        &mut self,
        doc_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), WsError> {
        if doc_id == self.doc_id {
            return Ok(());
        }
        let style = self.settings.style_for(&self.base_style, self.immersive);
        let (editor, events, embeds) = Self::make_editor(
            &self.ws,
            &self.book,
            doc_id,
            &self.title,
            &style,
            &self.extension,
            window,
            cx,
        )?;
        self._ws_events = Self::watch(&self.ws, doc_id, window, cx);
        self.editor = editor;
        self._editor_events = events;
        self.embeds = embeds;
        self.doc_id = doc_id.to_owned();
        let page = self.page_scroll.clone();
        let playback = self.commit_playback.clone();
        self.editor.update(cx, |e, cx| {
            e.set_page_scroll(page);
            if let Some(options) = playback {
                e.set_commit_playback(Some(options), cx);
            }
        });
        if self.pages.has_chrome() {
            self.pages.attach(&self.editor, cx);
            self.refresh_page(cx);
        }
        let (editor, docs) = (self.editor.clone(), vec![self.doc_id.clone()]);
        let note = is_note(&self.ws, &self.book, doc_id);
        self.assist.update(cx, |a, cx| {
            a.attach(editor, docs, window, cx);
            a.set_note(note);
        });
        self.decor
            .rebind(&self.ws, &self.book, doc_id, &self.editor, window, cx);
        if !self.settings.comment_marks_visible {
            self.decor_layers()
                .clone()
                .update(cx, |l, cx| l.set_comment_marks_visible(false, cx));
        }
        self.todos = self.find_todos(cx);
        self.tasks = self.find_tasks(cx);
        cx.emit(ChapterEditorEvent::TodoMarkers(self.todos.clone()));
        cx.notify();
        Ok(())
    }

    /// Applies new settings (sizes, spacing, paper width, link appearance, etc.).
    pub fn set_settings(&mut self, settings: EditorSettings, cx: &mut Context<Self>) {
        if settings == self.settings {
            return;
        }
        let auto_changed = settings.auto_entity_links != self.settings.auto_entity_links;
        let appearance_changed = settings.link_appearance() != self.settings.link_appearance();
        let comments_changed =
            settings.comment_marks_visible != self.settings.comment_marks_visible;
        self.settings = settings;
        let style = self.settings.style_for(&self.base_style, self.immersive);
        if let Some(embeds) = &self.embeds {
            embeds.restyle(style.clone(), cx);
        }
        if appearance_changed {
            self.extension
                .set_appearance(self.settings.link_appearance());
        }
        self.editor.update(cx, |e, cx| e.set_style(style, cx));
        let auto = self.settings.auto_entity_links;
        let interactive = self.settings.entity_link_interactive;
        self.assist.update(cx, |a, _| {
            a.set_auto_links(auto);
            a.set_entity_link_interactive(interactive);
        });
        if auto_changed || appearance_changed {
            self.decor_layers()
                .clone()
                .update(cx, |l, cx| l.refresh_links(cx));
        }
        if comments_changed {
            let visible = self.settings.comment_marks_visible;
            self.decor_layers()
                .clone()
                .update(cx, |l, cx| l.set_comment_marks_visible(visible, cx));
        }
        cx.notify();
    }

    /// Colours and fonts (the shell's theme); the settings still apply.
    pub fn set_base_style(&mut self, style: ProseStyle, cx: &mut Context<Self>) {
        self.base_style = style;
        let style = self.settings.style_for(&self.base_style, self.immersive);
        if let Some(embeds) = &self.embeds {
            embeds.restyle(style.clone(), cx);
        }
        let note = self.embeds.is_some();
        self.editor.update(cx, |e, cx| {
            e.set_style(style, cx);
            if note {
                crate::highlight::decorate(e, 0, cx);
            }
        });
        cx.notify();
    }

    /// Immersive writing (M26), which the shell turns on and off with its
    /// chrome: typewriter scrolling is on whatever its setting says, on the
    /// setting's line (the caret goes there at once); off, the setting's own
    /// switch again. The paragraph fade stays with the editor that has the
    /// keyboard ([`ProseEditor::set_paragraph_focus`], the shell's call).
    pub fn set_immersive(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.immersive == on {
            return;
        }
        self.immersive = on;
        let style = self.settings.style_for(&self.base_style, on);
        self.editor.update(cx, |e, cx| e.set_style(style, cx));
        cx.notify();
    }

    pub fn immersive(&self) -> bool {
        self.immersive
    }

    pub fn doc_id(&self) -> &str {
        &self.doc_id
    }

    pub fn book_id(&self) -> &str {
        &self.book
    }

    pub fn settings(&self) -> &EditorSettings {
        &self.settings
    }

    /// The gpui-prose editor (selection, focus, reveal a paragraph …).
    pub fn editor(&self) -> &Entity<ProseEditor> {
        &self.editor
    }

    /// The page this body is part of (an entry page): the body's editor
    /// scrolls it to keep the caret in view and the text in place
    /// ([`gpui_prose::ProseEditor::set_page_scroll`]).
    pub fn set_page_scroll(
        &mut self,
        page: Option<gpui_prose::render::PageScroll>,
        cx: &mut Context<Self>,
    ) {
        self.page_scroll = page.clone();
        let handle = page.as_ref().map(|p| p.handle.clone());
        self.editor.update(cx, |e, _| e.set_page_scroll(page));
        self.assist.update(cx, |a, _| a.set_page(handle));
    }

    /// Enables or disables post-commit grapheme reveal playback for matching
    /// external commits (for example `CommitPlaybackOptions::new("agent:")`),
    /// preserving the setting across [`Self::switch_to`].
    pub fn set_commit_playback(
        &mut self,
        options: Option<gpui_prose::playback::CommitPlaybackOptions>,
        cx: &mut Context<Self>,
    ) {
        self.commit_playback = options.clone();
        self.editor
            .update(cx, |e, cx| e.set_commit_playback(options, cx));
    }

    pub fn todo_markers(&self) -> &[TodoMarker] {
        &self.todos
    }

    /// The document's text as the editor holds it.
    pub fn plain_text(&self, cx: &App) -> String {
        self.editor.read(cx).book().chapters[0].doc.plain_text()
    }

    /// Draws the host's head and end around the text (M03: the folio line,
    /// the title, the synopsis, the empty-chapter hint), or the editor's
    /// own title row again (`None`). See [`crate::page`].
    pub fn set_chrome(
        &mut self,
        chrome: Option<Rc<dyn crate::page::PageChrome>>,
        cx: &mut Context<Self>,
    ) {
        self.pages.set_chrome(chrome, &self.editor, cx);
        self.refresh_page(cx);
        cx.notify();
    }

    /// The page's facts as the chrome sees them.
    pub fn page_info(&self) -> Option<crate::page::PageInfo> {
        self.pages.info(0)
    }

    fn refresh_page(&mut self, cx: &mut Context<Self>) {
        self.pages.refresh(
            &self.ws,
            &self.book,
            std::slice::from_ref(&self.doc_id),
            &self.editor,
            cx,
        );
    }

    /// The pickers, automatic links and the selection bar (for tests and
    /// the shell's own checks).
    pub fn assist(&self) -> &Entity<crate::assist::Assist> {
        &self.assist
    }

    /// The caret at the start of the text, the editor focused (the title
    /// field's Enter, or ↓ at its end).
    pub fn focus_body(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |e, cx| e.focus_chapter_start(0, window, cx));
    }
}

/// Whether `doc_id` enables note format shortcuts and slash entries.
fn is_note(ws: &Workspace, book: &str, doc_id: &str) -> bool {
    crate::v3::uses_note_shortcuts(ws, book, doc_id)
}

impl ChapterEditor {
    /// A prose document's tables and embedded assets (`None` for other documents).
    pub fn note_embeds(&self) -> Option<&Rc<NoteEmbeds>> {
        self.embeds.as_ref()
    }

    /// The editor the author is typing in: the body, or a table's cell.
    pub fn focused_prose(&self, window: &Window, cx: &App) -> Option<Entity<ProseEditor>> {
        if gpui::Focusable::focus_handle(self.editor.read(cx), cx).is_focused(window) {
            return Some(self.editor.clone());
        }
        self.embeds
            .as_ref()?
            .tables()
            .into_iter()
            .find_map(|t| t.read(cx).focused_editor(window, cx))
    }

    /// The slash menu's 表格: a 3 × 3 table with a header row at the caret,
    /// the caret in its first cell. Returns whether one was inserted.
    pub fn insert_table(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(embeds) = self.embeds.clone() else {
            return false;
        };
        let offset = self.editor.read(cx).selection().head;
        crate::embeds::insert_new_table(&embeds, offset, window, cx).is_some()
    }

    /// Embeds asset `material` (an image or a PDF) at the caret.
    /// Returns whether it was.
    pub fn insert_material(
        &mut self,
        material: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (Some(embeds), Ok(id)) = (self.embeds.clone(), dr_model::id::AssetId::parse(material))
        else {
            return false;
        };
        let offset = self.editor.read(cx).selection().head;
        crate::embeds::insert_material(&embeds, offset, id, cx).is_some()
    }

    /// ⌘⇧H: toggle highlight on the selection (or for what is typed next), in
    /// the body or the cell the author is in.
    pub fn toggle_highlight(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.embeds.is_none() {
            return;
        }
        let editor = self
            .focused_prose(window, cx)
            .unwrap_or_else(|| self.editor.clone());
        editor.update(cx, |e, cx| {
            e.toggle_mark_value(crate::highlight::KEY, crate::highlight::value(), window, cx)
        });
    }

    /// ⌘⇧E: toggle inline code on the selection (or for what is typed next),
    /// in the body or the cell the author is in.
    pub fn toggle_inline_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self
            .focused_prose(window, cx)
            .unwrap_or_else(|| self.editor.clone());
        editor.update(cx, |e, cx| {
            e.toggle_mark(gpui_prose::schema::inline::CODE, window, cx)
        });
    }

    /// Copy or cut over a selection holding embeds ([`crate::prose_files::copy`]).
    /// Returns whether it handled the key.
    fn note_copy(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        crate::prose_files::copy(self, cut, window, cx)
    }

    /// Paste a table, an image or image and PDF files
    /// ([`crate::prose_files::paste`]). Returns whether it handled the key.
    fn note_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        crate::prose_files::paste(self, window, cx)
    }

    fn update_drop_gap(
        &mut self,
        mouse: gpui::Point<gpui::Pixels>,
        container: gpui::Bounds<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let next = {
            let e = self.editor.read(cx);
            let lines = (0..e.book().chapters[0].doc.visible_lines()).map(|ix| (0, ix));
            let embeds = self.embeds.clone();
            crate::prose_files::drop_gap(e, lines, move |_| embeds.clone(), 0, mouse, container, cx)
        };
        if self.drop_gap != next {
            self.drop_gap = next;
            cx.notify();
        }
    }

    /// The gap a drop lands in: `line_ix`, else the drop line's, else the
    /// paragraph after the caret's.
    fn drop_line(&mut self, line_ix: Option<usize>, cx: &App) -> usize {
        line_ix
            .or_else(|| self.drop_gap.take().map(|g| g.line))
            .unwrap_or_else(|| {
                crate::prose_files::after_caret(self.editor.read(cx)).map_or(0, |(_, line)| line)
            })
    }

    /// Drops library assets (or folders) into paragraph gap `line_ix` (`None`: current drop gap or caret).
    pub fn drop_asset_drag(
        &mut self,
        drag: &dr_ui::AssetDrag,
        line_ix: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let gap = self.drop_line(line_ix, cx);
        crate::prose_files::drop_library(self, drag, 0, gap, cx);
    }

    /// Moves a dragged file embed of this body into paragraph gap `line_ix`
    /// (`None`: the drop line's). Returns whether it moved.
    pub fn drop_embed_drag(
        &mut self,
        drag: &crate::embeds::EmbedDrag,
        line_ix: Option<usize>,
        cx: &mut Context<Self>,
    ) -> bool {
        let gap = line_ix.or_else(|| self.drop_gap.take().map(|g| g.line));
        let (Some(embeds), Some(gap)) = (self.embeds.clone(), gap) else {
            return false;
        };
        drag.doc == self.doc_id && crate::embeds::move_embed_to_gap(&embeds, &drag.embed, gap, cx)
    }

    /// Imports external file paths into the library and embeds them at `gap` (or `caret`).
    pub fn drop_external_paths(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        line_ix: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let place = match line_ix.or_else(|| self.drop_gap.take().map(|g| g.line)) {
            Some(line) => crate::prose_files::Place::Gap(line),
            None => crate::prose_files::Place::Caret(self.editor.read(cx).selection().head),
        };
        crate::prose_files::import_files(self, 0, paths, place, cx);
    }
}

impl crate::prose_files::FileView for ChapterEditor {
    fn file_ws(&self) -> &Workspace {
        &self.ws
    }

    fn file_book(&self) -> &str {
        &self.book
    }

    fn file_prose(&self) -> &Entity<ProseEditor> {
        &self.editor
    }

    fn chapter_embeds(&self, chapter: usize) -> Option<Rc<NoteEmbeds>> {
        if chapter == 0 {
            self.embeds.clone()
        } else {
            None
        }
    }

    fn doc_embeds(&self, doc: &str) -> Option<Rc<NoteEmbeds>> {
        if doc == self.doc_id {
            self.embeds.clone()
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Notice {
    Prose,
    Book,
}

impl Render for ChapterEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cx.has_active_drag() && self.drop_gap.is_some() {
            self.drop_gap = None;
        }
        let flat = crate::v3::body(&self.doc_id).is_some();
        let inner = if flat {
            crate::assist::wrap_flat_module(&self.assist, ProseEditor::element(&self.editor, cx))
                .into_any_element()
        } else {
            crate::assist::wrap(&self.assist, ProseEditor::element(&self.editor, cx))
                .into_any_element()
        };
        if self.embeds.is_none() {
            return inner.into_any_element();
        }
        // A material note or v3 body with embeds: tables on the clipboard, file drops/paste, and the highlight key.
        use gpui::{
            DragMoveEvent, ExternalPaths, InteractiveElement as _, ParentElement as _, Styled as _,
            prelude::FluentBuilder as _,
        };
        use gpui_prose::input::actions::{Copy, Cut, Paste};
        let dropline = self
            .drop_gap
            .filter(|_| cx.has_active_drag())
            .map(|gap| crate::prose_files::dropline(gap, window, cx));
        gpui::div()
            .id("dr-editor-chapter-drop-zone")
            .relative()
            .when(flat, |d| d.w_full())
            .when(!flat, |d| d.size_full())
            .on_drag_move::<dr_ui::AssetDrag>(cx.listener(
                |this, e: &DragMoveEvent<dr_ui::AssetDrag>, _, cx| {
                    if e.drag(cx).book == this.book {
                        this.update_drop_gap(e.event.position, e.bounds, cx);
                    }
                },
            ))
            .on_drag_move::<ExternalPaths>(cx.listener(
                |this, e: &DragMoveEvent<ExternalPaths>, _, cx| {
                    this.update_drop_gap(e.event.position, e.bounds, cx);
                },
            ))
            .on_drag_move::<crate::embeds::EmbedDrag>(cx.listener(
                |this, e: &DragMoveEvent<crate::embeds::EmbedDrag>, _, cx| {
                    if e.drag(cx).doc == this.doc_id {
                        this.update_drop_gap(e.event.position, e.bounds, cx);
                    }
                },
            ))
            .on_drop(cx.listener(|this, drag: &dr_ui::AssetDrag, _, cx| {
                this.drop_asset_drag(drag, None, cx);
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.drop_external_paths(paths.paths().to_vec(), None, cx);
            }))
            .on_drop(cx.listener(|this, drag: &crate::embeds::EmbedDrag, _, cx| {
                this.drop_embed_drag(drag, None, cx);
            }))
            .capture_action(cx.listener(|this, _: &Copy, window, cx| {
                if this.note_copy(false, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Cut, window, cx| {
                if this.note_copy(true, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                if this.note_paste(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(
                cx.listener(|this, _: &crate::highlight::ToggleHighlight, window, cx| {
                    this.toggle_highlight(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::highlight::ToggleInlineCode, window, cx| {
                    this.toggle_inline_code(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::highlight::ToggleCodeBlock, window, cx| {
                    crate::highlight::toggle_code_block(&this.editor, window, cx)
                }),
            )
            .child(inner)
            .children(dropline)
            .into_any_element()
    }
}
