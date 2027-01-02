//! The comment composer: a flat floating card that comes up beside the
//! selected text (docs/design-system/components.md, 新建批注) with a
//! [`CommentEditor`] for rich comment prose, 取消 as a text button, and 保存
//! as the primary button. Enter starts a new line, ⌘↵ (Ctrl+Enter) saves,
//! Esc cancels. The new comment is anchored to the selected characters; once
//! written it counts as chosen, so its sand is drawn along its rows in the
//! prose. The same composer comes up beside a rectangle just drawn on an
//! image or a PDF page (M19, [`CommentComposer::for_region`]); that comment
//! marks the rectangle.
//!
//! What is written and not saved yet is kept on this device
//! (`local_state`), one draft for each thing commented on, until it is saved
//! or cancelled: quitting, closing the window or going to another page does
//! not lose it, and the composer opened there again has it.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use dr_editor::assist::phone::card_button;
use dr_editor::decor::ReviewFocus;
use dr_editor::{ChapterEditor, CommentEditor, CommentEditorEvent, CommentEditorOptions};
use dr_i18n::{I18n, Locale, Platform, keys};
use dr_model::id::CommentId;
use dr_model::v3::RichText;
use dr_ui::Theme;
use dr_ui::components::{Button, IconButton};
use dr_ui::fonts::Role;
use dr_ui::glass::{self, Ground};
use dr_ui::sand::Icon;
use dr_ui::style::DrStyled as _;
use dr_ui::tokens::{radius, surface};
use dr_ui::touch;
use dr_workspace::commands::comment::CommentCreateIn;
use dr_workspace::dto::{AnchorBytes, CommentBodyIn, CommentPartDto, Region, Target};
use dr_workspace::{Actor, Workspace};
use gpui::{
    AnyElement, AppContext, Bounds, Context, Entity, EntityInputHandler, EventEmitter, Global,
    InteractiveElement as _, IntoElement, ParentElement, Pixels, Point, Render, SharedString,
    Styled, Subscription, Task, WeakEntity, Window, div, point, prelude::FluentBuilder as _, px,
};
use gpui_prose::ProseEditor;

/// The composer is done (saved or cancelled): the host drops it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposerEvent {
    Done,
    /// Saved as this comment.
    Saved(String),
    /// On a phone: what it is about and what was written, for the Agent
    /// instead.
    Agent(String),
}

/// What the new comment is on, beyond its target.
#[derive(Clone, Debug, PartialEq)]
pub enum Anchor {
    /// Characters `[start, end)` of the target's prose.
    Range(usize, usize),
    /// A rectangle on an image or a PDF page.
    Region(Region),
    /// Whole target (whole entry when `module == None`, whole module when
    /// `module == Some(_)`, or whole standalone asset when `target.kind == "asset"`).
    Target,
    /// A structured or file sub-part of a module (`Field`, `KvRow`, `PlotCell`,
    /// `Patch`, `Media`, `Embed`, or `Region`).
    Part(CommentPartDto),
}

pub struct CommentComposer {
    ws: Workspace,
    book: String,
    /// The comment's, whichever try writes it ([`CommentCreateIn::id`]).
    id: CommentId,
    target: Target,
    module: Option<String>,
    /// The file a rectangle is drawn on (an asset id).
    asset: Option<String>,
    anchor: Anchor,
    /// Captured while opening a v3 composer, before another writer can move
    /// the selected characters. A capture failure never falls back to offsets.
    source_anchor: Option<Result<AnchorBytes, String>>,
    field: Entity<CommentEditor>,
    /// The words it is about, shown over the field on a phone (where the
    /// card is not beside them).
    quote: SharedString,
    at: Point<Pixels>,
    i18n: I18n,
    saving: bool,
    error: Option<String>,
    /// Written since the draft was last kept.
    unkept: Option<Task<()>>,
    _field: Subscription,
}

/// `local_state`'s scope of the drafts, and how long after the last key one
/// is kept.
const DRAFTS: &str = "comment_draft";
const KEEP_AFTER: Duration = Duration::from_millis(400);

/// The composers open now, for a quit to keep their drafts.
#[derive(Default)]
struct Composers(Vec<WeakEntity<CommentComposer>>);

impl Global for Composers {}

/// Every open composer keeps its draft now.
pub(crate) fn keep_drafts(cx: &mut gpui::App) {
    let open = std::mem::take(&mut cx.default_global::<Composers>().0);
    for composer in &open {
        let _ = composer.update(cx, |composer, cx| composer.keep_draft(cx));
    }
    cx.global_mut::<Composers>().0 = open;
}

impl EventEmitter<ComposerEvent> for CommentComposer {}

/// How wide the composer is.
pub const WIDTH: f32 = 300.0;

fn capture_anchor(
    ws: &Workspace,
    doc: &str,
    start: usize,
    end: usize,
) -> Result<AnchorBytes, String> {
    let id = dr_model::DocId::parse(doc).map_err(|e| e.to_string())?;
    let handle = ws
        .library()
        .open_doc(doc, dr_store::OpenDoc::Existing)
        .map_err(|e| e.to_string())?;
    handle
        .read(move |doc| {
            let prose = dr_doc::prose::BorrowedProse::new(doc, &id).map_err(|e| e.to_string())?;
            prose
                .view()
                .anchor(start..end)
                .map(|a| AnchorBytes::from(&a.encode()))
                .ok_or_else(|| "selection cannot be anchored".to_owned())
        })
        .map_err(|e| e.to_string())?
}

fn draft_key(book: &str, target: &Target, module: Option<&str>) -> String {
    format!(
        "{book}/{}:{}/{}",
        target.kind,
        target.id,
        module.unwrap_or_default()
    )
}

impl CommentComposer {
    /// A composer for the selection in a chapter editor, placed under its
    /// last row; `None` without a selection.
    pub fn for_selection(
        editor: &Entity<ChapterEditor>,
        ws: Workspace,
        locale: Locale,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Option<Entity<CommentComposer>> {
        let (book, doc, prose) = {
            let e = editor.read(cx);
            (
                e.book_id().to_owned(),
                e.doc_id().to_owned(),
                e.editor().clone(),
            )
        };
        Self::for_prose(&prose, ws, &book, &doc, locale, window, cx)
    }

    /// A composer for the selection in `prose` (any editor: one chapter's,
    /// or the whole book's), the selection being in document `doc` of
    /// `book`; placed under its last row, lined up with where it starts.
    pub fn for_prose(
        prose: &Entity<ProseEditor>,
        ws: Workspace,
        book: &str,
        doc: &str,
        locale: Locale,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Option<Entity<CommentComposer>> {
        let sel = prose.read(cx).selection();
        if sel.is_empty() || sel.spans_chapters() {
            return None;
        }
        Self::on_range(
            prose,
            ws,
            book,
            doc,
            (sel.chapter, sel.range()),
            locale,
            window,
            cx,
        )
    }

    /// [`Self::for_prose`] on a range of a chapter in `prose` (the one the
    /// caret is in), whatever is selected; `None` when there are no words
    /// in it.
    #[allow(clippy::too_many_arguments)]
    pub fn on_range(
        prose: &Entity<ProseEditor>,
        ws: Workspace,
        book: &str,
        doc: &str,
        (chapter, r): (usize, Range<usize>),
        locale: Locale,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Option<Entity<CommentComposer>> {
        let (kind, id) = doc.split_once(':')?;
        let target = Target {
            kind: kind.to_owned(),
            id: id.to_owned(),
        };
        let (range, start16, end16, source_anchor, quote) = {
            let doc = &prose.read(cx).book().chapters.get(chapter)?.doc;
            let r = r.start..r.end.min(doc.max_cursor());
            let quote = doc.slice(r.clone()).trim().to_owned();
            if quote.is_empty() {
                return None;
            }
            (
                (r.start, r.end),
                doc.offset_to_utf16(r.start),
                doc.offset_to_utf16(r.end),
                doc.source()
                    .anchor(r)
                    .map(|a| AnchorBytes::from(&dr_editor::anchors::encode(&a))),
                quote,
            )
        };
        let (first, last) = prose.update(cx, |e, cx| {
            (
                e.bounds_for_range(start16..start16 + 1, Bounds::default(), window, cx),
                e.bounds_for_range(
                    end16.saturating_sub(1)..end16,
                    Bounds::default(),
                    window,
                    cx,
                ),
            )
        });
        let below = match (first, last) {
            (Some(f), Some(l)) => point(f.left().min(l.left()), l.bottom() + px(8.0)),
            (_, Some(l)) => point(l.left(), l.bottom() + px(8.0)),
            _ => window.mouse_position(),
        };
        let book = book.to_owned();
        Some(cx.new(|cx| {
            let mut composer =
                CommentComposer::new(ws, book, target, range, below, locale, window, cx);
            composer.quote = format!("「{quote}」").into();
            if composer.source_anchor.is_some() {
                composer.source_anchor =
                    Some(source_anchor.ok_or_else(|| "selection cannot be anchored".into()));
            }
            composer
        }))
    }

    /// A composer for characters `range` of `target`'s prose, its top left
    /// corner at `at`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        ws: Workspace,
        book: String,
        target: Target,
        range: (usize, usize),
        at: Point<Pixels>,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommentComposer {
        let anchor = Anchor::Range(range.0, range.1);
        Self::with_anchor(ws, book, target, None, None, anchor, at, locale, window, cx)
    }

    /// A composer for a rectangle on an image or PDF file (`asset`) in the
    /// media module `module` of `target`, its top left corner at `at`.
    #[allow(clippy::too_many_arguments)]
    pub fn for_region(
        ws: Workspace,
        book: String,
        target: Target,
        module: Option<String>,
        asset: String,
        region: Region,
        at: Point<Pixels>,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommentComposer {
        let anchor = Anchor::Region(region);
        Self::with_anchor(
            ws,
            book,
            target,
            module,
            Some(asset),
            anchor,
            at,
            locale,
            window,
            cx,
        )
    }

    /// A composer for the whole entry (`target = entry, module = None, part = None`).
    pub fn for_entry(
        ws: Workspace,
        book: String,
        entry: String,
        at: Point<Pixels>,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommentComposer {
        Self::with_anchor(
            ws,
            book,
            Target {
                kind: "entry".into(),
                id: entry,
            },
            None,
            None,
            Anchor::Target,
            at,
            locale,
            window,
            cx,
        )
    }

    /// A composer for a whole module on an entry (`target = entry, module = Some(module), part = None`).
    #[allow(clippy::too_many_arguments)]
    pub fn for_module(
        ws: Workspace,
        book: String,
        entry: String,
        module: String,
        at: Point<Pixels>,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommentComposer {
        Self::with_anchor(
            ws,
            book,
            Target {
                kind: "entry".into(),
                id: entry,
            },
            Some(module),
            None,
            Anchor::Target,
            at,
            locale,
            window,
            cx,
        )
    }

    /// A composer for a sub-part inside an entry's module (`Field`, `KvRow`,
    /// `PlotCell`, `Patch`, `Media`, or `Embed`).
    #[allow(clippy::too_many_arguments)]
    pub fn for_part(
        ws: Workspace,
        book: String,
        entry: String,
        module: String,
        part: CommentPartDto,
        at: Point<Pixels>,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommentComposer {
        Self::with_anchor(
            ws,
            book,
            Target {
                kind: "entry".into(),
                id: entry,
            },
            Some(module),
            None,
            Anchor::Part(part),
            at,
            locale,
            window,
            cx,
        )
    }

    /// A composer directly on an asset file (`target = asset`, optionally on a
    /// framed `region`).
    #[allow(clippy::too_many_arguments)]
    pub fn for_asset(
        ws: Workspace,
        book: String,
        asset: String,
        region: Option<Region>,
        at: Point<Pixels>,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommentComposer {
        let anchor = match region {
            Some(r) => Anchor::Region(r),
            None => Anchor::Target,
        };
        Self::with_anchor(
            ws,
            book,
            Target {
                kind: "asset".into(),
                id: asset.clone(),
            },
            None,
            Some(asset),
            anchor,
            at,
            locale,
            window,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn with_anchor(
        ws: Workspace,
        book: String,
        target: Target,
        explicit_module: Option<String>,
        asset: Option<String>,
        anchor: Anchor,
        at: Point<Pixels>,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommentComposer {
        let i18n = I18n::new(locale, Platform::current());
        let placeholder: SharedString = i18n
            .t(keys::review_panel::COMMENT_PLACEHOLDER)
            .to_owned()
            .into();
        let source_doc = format!("{}:{}", target.kind, target.id);
        let v3_prose = target.kind == "body";
        let source_anchor = match &anchor {
            Anchor::Range(start, end) if v3_prose => {
                Some(capture_anchor(&ws, &source_doc, *start, *end))
            }
            _ => None,
        };
        let (target, module) =
            match dr_model::DocId::parse(&format!("{}:{}", target.kind, target.id)) {
                Ok(dr_model::DocId::Body(body)) => (
                    Target {
                        kind: "entry".into(),
                        id: body.entry().to_string(),
                    },
                    Some(body.module().to_string()),
                ),
                _ => (target, explicit_module),
            };
        let owner_entry = (target.kind == "entry").then(|| target.id.clone());
        let kept = ws
            .library()
            .local_get(DRAFTS, &draft_key(&book, &target, module.as_deref()))
            .unwrap_or_else(|error| {
                log::warn!("review: the comment's draft could not be read: {error}");
                None
            })
            .and_then(|kept| serde_json::from_str::<RichText>(&kept).ok())
            .unwrap_or_default();
        let min_height = px(Theme::of(window, cx).scale.line_body * 3.0).max(px(68.0));
        let field_ws = ws.clone();
        let field_book = book.clone();
        let field = cx.new(|cx| {
            CommentEditor::new(
                CommentEditorOptions {
                    id: "comment-composer-field".into(),
                    initial: kept,
                    book: Some(field_book),
                    owner_entry,
                    placeholder,
                    min_height,
                    max_height: Some(px(220.0)),
                    borderless: false,
                    initial_caret_point: None,
                    workspace: Some(field_ws),
                },
                window,
                cx,
            )
            .with_debug_selector("comment-composer-field")
        });
        let sub = cx.subscribe_in(
            &field,
            window,
            |this, _, e: &CommentEditorEvent, _, cx| match e {
                CommentEditorEvent::Submitted => this.save(cx),
                CommentEditorEvent::Cancelled if !this.saving => this.cancel(cx),
                CommentEditorEvent::Changed => this.written(cx),
                CommentEditorEvent::Cancelled | CommentEditorEvent::Blurred => {}
            },
        );
        field.update(cx, |f, cx| f.focus(window, cx));
        cx.on_release(|this, cx| {
            if this.unkept.take().is_some() {
                this.store_draft(this.words(cx));
            }
        })
        .detach();
        let this = cx.weak_entity();
        let open = &mut cx.default_global::<Composers>().0;
        open.retain(|composer| composer.upgrade().is_some());
        open.push(this);
        CommentComposer {
            ws,
            book,
            id: CommentId::new_v7(),
            target,
            module,
            asset,
            anchor,
            source_anchor,
            field,
            at,
            i18n,
            saving: false,
            error: None,
            unkept: None,
            _field: sub,
            quote: SharedString::default(),
        }
    }

    fn draft_key(&self) -> String {
        draft_key(&self.book, &self.target, self.module.as_deref())
    }

    fn written(&mut self, cx: &mut Context<Self>) {
        self.unkept = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(KEEP_AFTER).await;
            let _ = this.update(cx, |this, cx| this.keep_draft(cx));
        }));
    }

    /// Keeps what is written now, when it changed since it was kept.
    fn keep_draft(&mut self, cx: &mut Context<Self>) {
        if self.unkept.take().is_some() {
            self.store_draft(self.words(cx));
        }
    }

    fn words(&self, cx: &gpui::App) -> Option<RichText> {
        (!self.is_blank(cx)).then(|| self.field.read(cx).rich_value(cx))
    }

    fn store_draft(&self, words: Option<RichText>) {
        let (library, key) = (self.ws.library(), self.draft_key());
        let stored = match words {
            None => library.local_remove(DRAFTS, &key).map(|_| ()),
            Some(words) => {
                let words = serde_json::to_string(&words).expect("serializable comment words");
                library.local_set(DRAFTS, &key, &words, Some(&self.book))
            }
        };
        if let Err(error) = stored {
            log::warn!("review: the comment's draft could not be kept: {error}");
        }
    }

    /// The draft became a comment, or the author let it go.
    fn drop_draft(&mut self) {
        self.unkept = None;
        self.store_draft(None);
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.drop_draft();
        cx.emit(ComposerEvent::Done);
    }

    /// Where its top left corner goes, in the window.
    pub fn position(&self) -> Point<Pixels> {
        self.at
    }

    /// What the new comment will be on.
    pub fn anchor(&self) -> Anchor {
        self.anchor.clone()
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.field.update(cx, |f, cx| f.set_text(text, cx));
    }

    /// Names what the comment is on (a phone shows it over the field).
    pub fn set_quote(&mut self, quote: impl Into<SharedString>) {
        self.quote = quote.into();
    }

    /// The last try to save it did not: it says so, and keeps the words.
    pub fn failed(&self) -> bool {
        self.error.is_some()
    }

    /// Nothing is written in it yet.
    pub fn is_blank(&self, cx: &gpui::App) -> bool {
        self.field.read(cx).text(cx).trim().is_empty()
    }

    /// 交给 Agent on a phone: what it is about and what was written go to
    /// the Agent's composer; no comment is made.
    fn hand_over(&mut self, cx: &mut Context<Self>) {
        let mut words = String::new();
        for part in [self.quote.trim(), self.field.read(cx).text(cx).trim()] {
            if !part.is_empty() {
                words.push_str(part);
                words.push('\n');
            }
        }
        self.drop_draft();
        cx.emit(ComposerEvent::Agent(words));
        cx.emit(ComposerEvent::Done);
    }

    pub fn editor(&self) -> &Entity<CommentEditor> {
        &self.field
    }

    /// Writes the comment and closes.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        if let Some(Err(error)) = &self.source_anchor {
            self.error = Some(error.clone());
            cx.notify();
            return;
        }
        self.saving = true;
        self.error = None;
        self.field
            .update(cx, |field, cx| field.set_disabled(true, cx));
        let body = CommentBodyIn::Rich(self.field.read(cx).rich_value(cx));
        let (range, part) = match &self.anchor {
            Anchor::Range(start, end) => (Some((*start, *end)), None),
            // Straight on a file of the asset library: a region of it.
            Anchor::Region(region) if self.target.kind == "asset" => {
                (None, Some(CommentPartDto::Region { region: *region }))
            }
            Anchor::Region(r) => (
                None,
                Some(CommentPartDto::Media {
                    asset: self.asset.clone().unwrap_or_else(|| self.target.id.clone()),
                    region: Some(*r),
                }),
            ),
            Anchor::Target => (None, None),
            Anchor::Part(part) => (None, Some(part.clone())),
        };
        let input = CommentCreateIn {
            book: self.book.clone(),
            id: Some(self.id.to_string()),
            // Written in the composer: by hand (marker and checklist comments
            // are only projected from prose).
            origin: Some("manual".into()),
            target: Some(dr_workspace::commands::v3::comment::Target {
                kind: self.target.kind.clone(),
                id: self.target.id.clone(),
            }),
            module: self.module.clone(),
            part,
            anchor: None,
            block_id: None,
            range,
            body,
            author_name: None,
        };
        // Named calls select the book version. A v3 body always carries the
        // exact module; materials retain their common target shape.
        let mut input = serde_json::to_value(input).expect("serializable comment input");
        if let Some(module) = &self.module {
            input["module"] = module.clone().into();
        }
        if let Some(Ok(anchor)) = &self.source_anchor {
            input
                .as_object_mut()
                .expect("comment object")
                .remove("range");
            input["anchor"] = serde_json::to_value(anchor).expect("serializable anchor");
        }
        let ws = self.ws.clone();
        let task = cx
            .background_executor()
            .spawn(async move { ws.call(&Actor::User, "comment.create", input) });
        cx.spawn(async move |this, cx| {
            let made = task.await;
            this.update(cx, |this, cx| {
                this.saving = false;
                this.field
                    .update(cx, |field, cx| field.set_disabled(false, cx));
                match made {
                    Ok(done) => {
                        let id = done["output"]["id"]
                            .as_str()
                            .expect("created comment id")
                            .to_owned();
                        // Written: chosen, so its sand is drawn along its rows.
                        this.drop_draft();
                        ReviewFocus::jump(&id, cx);
                        cx.emit(ComposerEvent::Saved(id));
                        cx.emit(ComposerEvent::Done);
                    }
                    Err(e) => {
                        log::warn!("review: comment.create: {e}");
                        this.error = Some(e.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

impl Render for CommentComposer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let phone = touch::is_phone(cx);
        glass::surface(
            Ground::flat(p.desk),
            div()
                // A card over what it is about (a drawn region, a selection): a
                // press on it is the composer's alone. Let through, the stage
                // or editor under it takes the keyboard back on the same press.
                .occlude()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .map(|el| {
                    if phone {
                        // The sheet it stands in is its card.
                        let drop = cx.entity();
                        return el.w_full().p(px(16.0)).child(
                            div()
                                .flex()
                                .flex_row()
                                .items_start()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        // Its first line level with the button.
                                        .pt(px(((theme.scale.control_height
                                            - theme.scale.line_body)
                                            / 2.0)
                                            .max(0.0)))
                                        .font_role(Role::Structure)
                                        .type_px(theme.scale.body, theme.scale.line_body)
                                        .text_color(p.ink(3).solid())
                                        .line_clamp(3)
                                        .child(self.quote.clone()),
                                )
                                .child(
                                    IconButton::new("comment-composer-cancel", Icon::Close)
                                        .label(self.i18n.t(keys::common::CANCEL).to_owned())
                                        .on_click(move |_, _, cx| {
                                            drop.update(cx, |this, cx| this.cancel(cx))
                                        }),
                                ),
                        );
                    }
                    el.w(px(WIDTH))
                        .p(px(12.0))
                        .bg(p.desk.solid())
                        .rounded(px(radius::SHEET))
                        .border(px(surface::HAIRLINE))
                        .border_color(p.hairline())
                        .shadow_md()
                })
                .children(self.error.as_ref().map(|_| {
                    div()
                        .text_color(p.danger.solid())
                        .child(self.i18n.t(keys::common::SAVE_FAILED).to_owned())
                }))
                .child(self.field.clone())
                .map(|el| {
                    if phone {
                        el.child(self.phone_buttons(&theme, cx))
                    } else {
                        el.child(self.buttons(cx))
                    }
                }),
        )
    }
}

impl CommentComposer {
    fn buttons(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let entity = cx.entity();
        let (cancel, save) = (entity.clone(), entity);
        div()
            .flex()
            .flex_row()
            .justify_end()
            .gap(px(8.0))
            .child(
                Button::new(
                    "comment-composer-cancel",
                    self.i18n.t(keys::common::CANCEL).to_owned(),
                )
                .text()
                .disabled(self.saving)
                .on_click(move |_, _, cx| cancel.update(cx, |this, cx| this.cancel(cx))),
            )
            .child(
                Button::new(
                    "comment-composer-save",
                    self.i18n.t(keys::common::SAVE).to_owned(),
                )
                .primary()
                .busy(self.saving)
                .disabled(self.saving)
                .on_click(move |_, _, cx| save.update(cx, |c, cx| c.save(cx))),
            )
    }

    /// 批注 and 交给 Agent, along the card's foot.
    fn phone_buttons(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let entity = cx.entity();
        let (save, agent) = (entity.clone(), entity);
        div()
            .mx(px(-8.0))
            .mb(px(-10.0))
            .pt(px(4.0))
            .border_t(px(surface::HAIRLINE))
            .border_color(theme.palette.local_hairline())
            .flex()
            .flex_row()
            .child(card_button(
                "comment-composer-save",
                Icon::Comment,
                self.i18n
                    .t(keys::v3_review::COMMENT_BUTTON)
                    .to_owned()
                    .into(),
                theme,
                move |_, cx| {
                    save.update(cx, |c, cx| {
                        // Nothing written makes no comment, as at a desk.
                        if !c.saving {
                            c.save(cx)
                        }
                    })
                },
            ))
            .children(dr_ui::agent::shown(cx).then(|| {
                card_button(
                    "comment-composer-agent",
                    Icon::Shikigami,
                    self.i18n
                        .t(keys::v3_review::HAND_TO_AGENT)
                        .to_owned()
                        .into(),
                    theme,
                    move |_, cx| agent.update(cx, |c, cx| c.hand_over(cx)),
                )
            }))
    }
}

/// The composer as a phone's card at the window's foot. A press off it puts
/// it away while nothing is written; what is written stays, and × lets it
/// go.
pub fn sheet(
    id: &'static str,
    view: &Entity<CommentComposer>,
    window: &mut Window,
    cx: &mut gpui::App,
) -> AnyElement {
    let close = view.clone();
    touch::sheet(
        id,
        view.clone(),
        Rc::new(move |window, cx| {
            if close.read(cx).is_blank(cx) {
                close.update(cx, |this, cx| this.cancel(cx));
            } else {
                window.blur(cx);
                window.dismiss_virtual_keyboard();
            }
        }),
        window,
        cx,
    )
}

#[cfg(test)]
mod v3_tests {
    use super::*;
    use dr_doc::prose::ProseDoc;
    use dr_model::{
        DocId, Origin,
        id::{BodyDocId, ModuleId},
        v3::ModuleSpec,
    };
    use gpui::{TestAppContext, VisualTestContext};
    use serde_json::json;
    use std::time::{Duration, Instant};

    struct Frame(Entity<CommentComposer>);
    impl Render for Frame {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().child(self.0.clone())
        }
    }
    fn wait(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            if done(cx) {
                return;
            }
            assert!(Instant::now() < deadline, "v3 composer timed out");
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    #[gpui::test]
    fn composer_keeps_the_exact_module_and_retains_a_refused_draft(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::open_dir(dir.path(), "v3-composer").unwrap();
        let mut seed = dr_testkit::seed::generate_v3(
            dr_testkit::seed::Preset::Tiny,
            dr_testkit::seed::DEFAULT_SEED,
        )
        .unwrap();
        let b = &mut seed.books[0];
        let book = b.book_id().to_string();
        let source = b
            .book
            .view()
            .comments()
            .into_iter()
            .find(|c| c.target_module.is_some())
            .unwrap();
        let entry = source.target.as_ref().unwrap().id.clone();
        let original = b
            .prose
            .iter()
            .find(|p| p.doc_id() == &crate::v3::prose_doc(&source).unwrap())
            .unwrap();
        let text = original
            .view()
            .text_in(0..original.view().len() - 1)
            .unwrap();
        let template = b
            .book
            .view()
            .entry(&entry.parse().unwrap())
            .unwrap()
            .template
            .unwrap();
        let module = ModuleId::parse("composer-second-body").unwrap();
        let doc = DocId::Body(BodyDocId::new(entry.parse().unwrap(), module.clone()));
        let mut prose = ProseDoc::create(doc, 8437).unwrap();
        prose
            .edit(Origin::User, |t| t.insert_paragraphs(0, &text))
            .0
            .unwrap();
        b.book
            .edit(Origin::User, |t| {
                t.template(&template)?.put_module(&ModuleSpec::prose(
                    module.clone(),
                    "Second body",
                    true,
                    false,
                ))?;
                Ok(())
            })
            .0
            .unwrap();
        b.prose.push(prose);
        seed.write_to(ws.library()).unwrap();
        let body = format!("{}\n{}", source.body.text, source.body.text);
        let (frame, cx) = cx.add_window_view(|window, cx| {
            Frame(cx.new(|cx| {
                CommentComposer::new(
                    ws.clone(),
                    book.clone(),
                    Target {
                        kind: "body".into(),
                        id: format!("{entry}/{module}"),
                    },
                    (0, 4),
                    point(px(0.0), px(0.0)),
                    Locale::En,
                    window,
                    cx,
                )
            }))
        });
        let composer = frame.read_with(cx, |f, _| f.0.clone());
        let session = ws.prose_session(&format!("body:{entry}/{module}")).unwrap();
        let quote = session.reader().view().text_in(0..4).unwrap();
        let prefix = format!("{quote} ");
        session.edit(move |t| t.insert_text(0, &prefix)).unwrap();
        composer.update(cx, |c, cx| {
            c.set_text(&body, cx);
            c.save(cx);
            c.save(cx);
        });
        wait(cx, |cx| composer.read_with(cx, |c, _| !c.saving));
        assert!(composer.read_with(cx, |c, _| c.error.is_none()));
        let comments = ws
            .call(
                &Actor::User,
                "comment.list",
                json!({"book":book,"target":{"kind":"entry","id":entry},"module":module}),
            )
            .unwrap()["output"]
            .clone();
        assert_eq!(
            comments.as_array().unwrap().len(),
            1,
            "a second submit while saving cannot duplicate the comment"
        );
        assert_eq!(comments[0]["module"], module.as_str());
        assert_eq!(comments[0]["body"]["text"], body);
        assert_eq!(comments[0]["target"]["id"], entry);
        assert_eq!(
            comments[0]["quote"], quote,
            "a peer's prefix cannot change the selected quote"
        );
        let end = session.reader().view().len() - 1;
        session.edit(move |t| t.delete(0..end)).unwrap();
        composer.update(cx, |c, cx| c.save(cx));
        wait(cx, |cx| composer.read_with(cx, |c, _| c.error.is_some()));
        assert_eq!(
            composer.read_with(cx, |c, cx| c.field.read(cx).text(cx)),
            body
        );
        ws.close();
    }

    #[gpui::test]
    fn composer_saves_entry_module_part_and_asset_targets(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::open_dir(dir.path(), "v3-composer-targets").unwrap();
        let seed = dr_testkit::seed::generate_v3(
            dr_testkit::seed::Preset::Tiny,
            dr_testkit::seed::DEFAULT_SEED,
        )
        .unwrap();
        let book = seed.books[0].book_id().to_string();
        seed.write_to(ws.library()).unwrap();

        let entries = ws
            .call(
                &Actor::User,
                "entry.list",
                json!({"book": book, "all": true}),
            )
            .unwrap()["output"]
            .clone();
        let templates = ws
            .call(&Actor::User, "entry_template.list", json!({"book": book}))
            .unwrap()["output"]
            .clone();
        let (tpl_id, mod_id, field_id) = templates
            .as_array()
            .unwrap()
            .iter()
            .find_map(|t| {
                let fm = t["modules"].as_array()?.iter().find(|m| {
                    m["kind"] == "fields"
                        && m["config"]["defs"]
                            .as_array()
                            .is_some_and(|d| !d.is_empty())
                })?;
                Some((
                    t["id"].as_str()?.to_owned(),
                    fm["id"].as_str()?.to_owned(),
                    fm["config"]["defs"][0]["id"].as_str()?.to_owned(),
                ))
            })
            .expect("template with fields module");
        let entry_id = entries
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["template"] == tpl_id)
            .map(|e| e["id"].as_str().unwrap().to_owned())
            .unwrap_or_else(|| {
                ws.call(
                    &Actor::User,
                    "entry.create",
                    json!({"book": book, "template": tpl_id, "title": "林晚"}),
                )
                .unwrap()["output"]["id"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            });

        ws.call(
            &Actor::User,
            "asset.put",
            json!({
                "book": book,
                "id": "asset-map",
                "name": "城门草图.png",
                "kind": "image",
                "mime": "image/png",
                "size": 64,
                "sha256": "b".repeat(64),
                "width": 120,
                "height": 90
            }),
        )
        .unwrap();

        // 1. Whole entry
        let (frame, cx) = cx.add_window_view(|window, cx| {
            Frame(cx.new(|cx| {
                CommentComposer::for_entry(
                    ws.clone(),
                    book.clone(),
                    entry_id.clone(),
                    point(px(0.0), px(0.0)),
                    Locale::ZhCn,
                    window,
                    cx,
                )
            }))
        });
        let c1 = frame.read_with(cx, |f, _| f.0.clone());
        c1.update(cx, |c, cx| {
            c.set_text("整条设定再核对", cx);
            c.save(cx);
        });
        wait(cx, |cx| c1.read_with(cx, |c, _| !c.saving));
        assert!(c1.read_with(cx, |c, _| c.error.is_none()));

        // 2. Whole module
        let c2 = cx.update(|window, cx| {
            cx.new(|cx| {
                CommentComposer::for_module(
                    ws.clone(),
                    book.clone(),
                    entry_id.clone(),
                    mod_id.clone(),
                    point(px(0.0), px(0.0)),
                    Locale::ZhCn,
                    window,
                    cx,
                )
            })
        });
        c2.update(cx, |c, cx| {
            c.set_text("整块属性补全", cx);
            c.save(cx);
        });
        wait(cx, |cx| c2.read_with(cx, |c, _| !c.saving));
        assert!(c2.read_with(cx, |c, _| c.error.is_none()));

        // 3. Structured sub-part (Field)
        let c3 = cx.update(|window, cx| {
            cx.new(|cx| {
                CommentComposer::for_part(
                    ws.clone(),
                    book.clone(),
                    entry_id.clone(),
                    mod_id.clone(),
                    CommentPartDto::Field {
                        field: field_id.clone(),
                    },
                    point(px(0.0), px(0.0)),
                    Locale::ZhCn,
                    window,
                    cx,
                )
            })
        });
        c3.update(cx, |c, cx| {
            c.set_text("字段值改一下", cx);
            c.save(cx);
        });
        wait(cx, |cx| c3.read_with(cx, |c, _| !c.saving));
        assert!(c3.read_with(cx, |c, _| c.error.is_none()));

        // 4. Standalone asset
        let c4 = cx.update(|window, cx| {
            cx.new(|cx| {
                CommentComposer::for_asset(
                    ws.clone(),
                    book.clone(),
                    "asset-map".into(),
                    None,
                    point(px(0.0), px(0.0)),
                    Locale::ZhCn,
                    window,
                    cx,
                )
            })
        });
        c4.update(cx, |c, cx| {
            c.set_text("城门高度要标尺寸", cx);
            c.save(cx);
        });
        wait(cx, |cx| c4.read_with(cx, |c, _| !c.saving));
        assert!(c4.read_with(cx, |c, _| c.error.is_none()));

        let all = ws
            .call(&Actor::User, "comment.list", json!({"book": book}))
            .unwrap()["output"]
            .clone();
        let arr = all.as_array().unwrap();
        assert!(arr.iter().any(|c| {
            c["body"]["text"] == "整条设定再核对"
                && c["target"]["kind"] == "entry"
                && c["target"]["id"] == entry_id
                && c["module"].is_null()
                && c["part"].is_null()
        }));
        assert!(arr.iter().any(|c| {
            c["body"]["text"] == "整块属性补全"
                && c["target"]["id"] == entry_id
                && c["module"] == mod_id
                && c["part"].is_null()
        }));
        assert!(arr.iter().any(|c| {
            c["body"]["text"] == "字段值改一下"
                && c["module"] == mod_id
                && c["part"]["kind"] == "field"
                && c["part"]["field"] == field_id
        }));
        assert!(arr.iter().any(|c| {
            c["body"]["text"] == "城门高度要标尺寸"
                && c["target"]["kind"] == "asset"
                && c["target"]["id"] == "asset-map"
                && c["part"].is_null()
        }));
        ws.close();
    }
}
