//! Compact rich-text comment editor widget backed by [`gpui_prose::ProseEditor`]
//! and an isolated in-memory [`CommentSource`].
//!
//! Used across Review surfaces (filled Review right-side sheet, unfilled
//! right-rail detail view, comment composer popover, and floating comment
//! composer).

mod source;

use std::cell::Cell;
use std::rc::Rc;

use dr_model::v3::RichText;
use dr_ui::components::scroll_y;
use dr_ui::fonts::Role;
use dr_ui::style::{DrStyled as _, child_id};
use dr_ui::theme::Theme;
use dr_ui::tokens::{Palette, radius, surface};
use dr_workspace::{Workspace, WsEvent};
use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Bounds, Context, CursorStyle, ElementId, Entity, EventEmitter,
    FocusHandle, Focusable, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, ParentElement as _, Pixels, Render, SharedString, Styled as _,
    Subscription, Window, canvas, div, px,
};
use gpui_prose::ProseStyle;
use gpui_prose::input::actions::{Cut, Paste, SetH1, SetH2, SetH3};
use gpui_prose::render::{BlockStyle, Decoration, DecorationEvent, Look, Touch};
use gpui_prose::schema::{block, inline};
use gpui_prose::text::ORIGIN_USER;
use gpui_prose::{Book, Chapter, EditorEvent, EditorOptions, HostStep, ProseDoc, ProseEditor};
use loro::LoroValue;

use crate::assist::Assist;
use crate::decor::DecorLooks;
use crate::links::{DriftingExtension, LinkTargets};

pub use source::CommentSource;

/// Events emitted by [`CommentEditor`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommentEditorEvent {
    /// Content, formatting marks, block styles, or entity links changed.
    Changed,
    /// `Cmd+Enter` / `Ctrl+Enter` pressed with no assist popup open.
    Submitted,
    /// `Esc` pressed with no assist popup/bar open.
    Cancelled,
    /// Focus left the inner editor.
    Blurred,
}

/// Configuration for creating a [`CommentEditor`].
pub struct CommentEditorOptions {
    pub id: ElementId,
    pub initial: RichText,
    pub book: Option<String>,
    /// Entry excluded from `@` mentions and automatic entity links.
    pub owner_entry: Option<String>,
    pub placeholder: SharedString,
    pub min_height: Pixels,
    /// When set, constrains height inside an isolated vertical scroll container
    /// (`dr_ui::components::scroll_y`). When `None`, grows freely with content.
    pub max_height: Option<Pixels>,
    /// Workspace used to load `@` mention names, link target status, and `auto_links`.
    pub workspace: Option<Workspace>,
}

impl Default for CommentEditorOptions {
    fn default() -> Self {
        Self {
            id: ElementId::Name("comment-editor".into()),
            initial: RichText::default(),
            book: None,
            owner_entry: None,
            placeholder: SharedString::default(),
            min_height: px(68.0),
            max_height: None,
            workspace: None,
        }
    }
}

pub struct CommentEditor {
    id: ElementId,
    placeholder: SharedString,
    min_height: Pixels,
    max_height: Option<Pixels>,
    debug_selector: Option<SharedString>,
    disabled: bool,
    error: bool,
    ws: Option<Workspace>,
    extension: Rc<DriftingExtension>,
    editor: Entity<ProseEditor>,
    assist: Entity<Assist>,
    looks: Option<DecorLooks>,
    last_style: Option<(ProseStyle, BlockStyle)>,
    editor_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    _subs: Vec<Subscription>,
    _ws_events: Option<dr_workspace::events::Subscription>,
}

impl EventEmitter<CommentEditorEvent> for CommentEditor {}

impl Focusable for CommentEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.read(cx).focus_handle(cx)
    }
}

fn comment_style(theme: &Theme, disabled: bool) -> ProseStyle {
    let p = theme.palette;
    let s = theme.scale;
    let body_size = px(s.secondary);
    let body_line_height = (s.line_body / s.secondary).max(1.35);
    ProseStyle {
        font_family: dr_ui::fonts::SANS.into(),
        mono_family: dr_ui::fonts::MONO.into(),
        body_size,
        body_line_height,
        heading_sizes: [body_size, body_size, body_size],
        heading_line_height: body_line_height,
        heading_weight: FontWeight::SEMIBOLD,
        bold_weight: FontWeight::SEMIBOLD,
        paragraph_spacing: 0.35,
        heading_space_above: 0.0,
        title_size: body_size,
        max_width: px(4000.0),
        gutter: px(0.0),
        text: if disabled {
            p.ink(4).solid()
        } else {
            p.ink(1).solid()
        },
        muted: p.muted().solid(),
        background: gpui::transparent_black(),
        selection: p.accent.alpha(0.22),
        cursor: p.accent.solid(),
        link: p.accent.solid(),
        first_line_indent: 0.0,
        justify: false,
        squeeze: true,
        typewriter: None,
    }
}

fn comment_block_style(palette: &Palette) -> BlockStyle {
    let mut b = crate::decor::block_style(palette);
    b.quote_inset = 0.75;
    b.list_step = 1.35;
    b.indent_step = 1.35;
    b.list_gap = 0.15;
    b.block_radius = px(radius::SM);
    b
}

impl CommentEditor {
    pub fn new(opts: CommentEditorOptions, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let theme = Theme::of(window, cx);
        let style = comment_style(&theme, false);
        let block_style = comment_block_style(theme.palette);
        let looks = DecorLooks::new(theme.palette, style.link, theme.reduce_motion);

        let targets: Option<Box<dyn LinkTargets>> = match (&opts.workspace, &opts.book) {
            (Some(ws), Some(book)) if !book.is_empty() => Some(Box::new(crate::v3::LinkTargets {
                workspace: ws.clone(),
                book: book.clone(),
            })),
            _ => None,
        };
        let extension = Rc::new(DriftingExtension::new(targets).comment_mode());
        extension.set_dry_underline(true);

        let source = CommentSource::from_rich(&opts.initial);
        let prose_book = Book::new(vec![Chapter {
            title: String::new().into(),
            doc: ProseDoc::open(Box::new(source)),
        }]);

        let ext = extension.clone();
        let initial_style = style.clone();
        let initial_block = block_style.clone();
        let editor = cx.new(|cx| {
            let mut e = ProseEditor::with_options(
                prose_book,
                initial_style,
                EditorOptions {
                    fit_content: true,
                    allow_task_toggle: false,
                    ..crate::editor_options()
                },
                window,
                cx,
            );
            e.set_extension(ext);
            e.set_list_shortcuts(true);
            e.set_block_style(initial_block, cx);
            let end = e.book().chapters[0].doc.max_cursor();
            if end > 0 {
                e.select(0, end..end, window, cx);
            }
            e
        });

        let assist_ext = extension.clone();
        let assist_ws = opts.workspace.clone();
        let assist_book = opts.book.clone();
        let assist_owner = opts.owner_entry;
        let assist = cx.new(|cx| {
            let mut a = Assist::for_comment(
                assist_ws,
                assist_book,
                assist_owner,
                editor.clone(),
                window,
                cx,
            );
            a.set_extension(assist_ext);
            a
        });

        let editor_events = cx.subscribe(&editor, |this, _, event: &EditorEvent, cx| match event {
            EditorEvent::Edited { .. } => {
                this.sync_decorations(cx);
                cx.emit(CommentEditorEvent::Changed);
                cx.notify();
            }
            EditorEvent::SelectionChanged => {
                cx.notify();
            }
            EditorEvent::AnchorsChanged { .. } => {}
        });

        let decor_events = cx.subscribe_in(
            &editor,
            window,
            |this, _, event: &DecorationEvent, window, cx| {
                if let DecorationEvent::TaskClicked { chapter, line } = event
                    && !this.disabled
                {
                    this.toggle_task_at(*chapter, *line, window, cx);
                }
            },
        );

        let blur_events = cx.on_blur(&editor.read(cx).focus_handle(cx), window, |_, _, cx| {
            cx.emit(CommentEditorEvent::Blurred);
            cx.notify();
        });

        let ws_events = opts
            .workspace
            .as_ref()
            .zip(opts.book.as_deref().filter(|b| !b.is_empty()))
            .map(|(ws, book)| Self::watch_workspace(ws, book.to_owned(), window, cx));

        let this = Self {
            id: opts.id,
            placeholder: opts.placeholder,
            min_height: opts.min_height,
            max_height: opts.max_height,
            debug_selector: None,
            disabled: false,
            error: false,
            ws: opts.workspace,
            extension,
            editor,
            assist,
            looks: Some(looks),
            last_style: Some((style, block_style)),
            editor_bounds: Rc::new(Cell::new(None)),
            _subs: vec![editor_events, decor_events, blur_events],
            _ws_events: ws_events,
        };
        this.sync_decorations(cx);
        this
    }

    /// Attaches a GPUI debug selector directly onto the outer editor chrome
    /// (for example `"comment-composer-field"`).
    pub fn with_debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.debug_selector = Some(selector.into());
        self
    }

    /// Replaces the editor's rich content without needing a `&mut Window`.
    /// Resets the local undo stack, closes any open assist popup/bar, and emits
    /// [`CommentEditorEvent::Changed`] if the normalized [`RichText`] changed.
    pub fn set_rich(&mut self, rich: RichText, cx: &mut Context<Self>) {
        let next = rich.normalized();
        let prev = self.rich_value(cx);
        self.editor.update(cx, |e, cx| {
            if let Some(src) = e.book_mut().chapters[0]
                .doc
                .source_as_mut::<CommentSource>()
            {
                src.reset_rich(&next);
            }
            e.reload_chapter_from_source(0, cx);
        });
        self.assist.update(cx, |a, cx| a.reset_state(cx));
        self.sync_decorations(cx);
        if next != prev {
            cx.emit(CommentEditorEvent::Changed);
        }
        cx.notify();
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.set_rich(RichText::plain(text), cx);
    }

    pub fn rich_value(&self, cx: &App) -> RichText {
        self.editor.read(cx).book().chapters[0]
            .doc
            .source_as::<CommentSource>()
            .map(CommentSource::to_rich)
            .unwrap_or_default()
    }

    /// Current plain text (trailing sentinel `\n` stripped).
    pub fn text(&self, cx: &App) -> String {
        self.editor.read(cx).book().chapters[0]
            .doc
            .source_as::<CommentSource>()
            .map(CommentSource::plain_text)
            .unwrap_or_default()
    }

    /// Enables or disables editing. While disabled, keyboard/mouse input and
    /// source writes are blocked and open assist overlays are dismissed.
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled == disabled {
            return;
        }
        self.disabled = disabled;
        self.editor.update(cx, |e, cx| {
            if let Some(src) = e.book_mut().chapters[0]
                .doc
                .source_as_mut::<CommentSource>()
            {
                src.set_disabled(disabled);
            }
            cx.notify();
        });
        if disabled {
            self.assist.update(cx, |a, cx| a.dismiss(cx));
        }
        cx.notify();
    }

    pub fn set_error(&mut self, error: bool, cx: &mut Context<Self>) {
        if self.error == error {
            return;
        }
        self.error = error;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let handle = self.editor.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.read(cx).focus_handle(cx)
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.editor.read(cx).focus_handle(cx).is_focused(window)
    }

    pub fn is_popup_open(&self, cx: &App) -> bool {
        self.assist.read(cx).menu().is_some()
    }

    pub fn prose_editor(&self) -> &Entity<ProseEditor> {
        &self.editor
    }

    pub fn assist(&self) -> &Entity<Assist> {
        &self.assist
    }

    fn toggle_task_at(
        &mut self,
        chapter: usize,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let checked = {
            let e = self.editor.read(cx);
            let Some(ch) = e.book().chapters.get(chapter) else {
                return;
            };
            if line >= ch.doc.visible_lines() {
                return;
            }
            matches!(
                ch.doc.line(line).block.get(block::CHECKED),
                Some(LoroValue::Bool(true))
            )
        };
        self.editor.update(cx, |e, cx| {
            e.edit_chapter(chapter, HostStep::Own, window, cx, |doc| {
                let value = (!checked).then_some(LoroValue::Bool(true));
                doc.set_block_attr(line, block::CHECKED, value, ORIGIN_USER);
                None
            });
        });
    }

    fn sync_decorations(&self, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |e, cx| crate::highlight::decorate(e, 0, cx));
        let Some(looks) = &self.looks else {
            return;
        };
        let appearance = self.extension.appearance();
        let found = {
            let e = self.editor.read(cx);
            crate::decor::find_links(e, 0, &self.extension, None)
        };
        let decorations: Vec<Decoration> = found
            .links
            .into_iter()
            .enumerate()
            .map(|(ix, (range, alive, _, color))| {
                let ul =
                    looks.entity_underline_for(color.unwrap_or(looks.entity), alive, &appearance);
                Decoration::new(format!("l{ix}"), range, Look::Underline(ul)).touch(Touch::HOVER)
            })
            .collect();
        self.editor
            .update(cx, |e, cx| e.set_decorations(0, "links", decorations, cx));
    }

    fn watch_workspace(
        ws: &Workspace,
        book: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> dr_workspace::events::Subscription {
        let (tx, mut rx) = mpsc::unbounded::<()>();
        let sub = ws.subscribe(move |e| {
            let should_refresh = match e {
                WsEvent::Book(b) if b.book.as_str() == book => {
                    let comments_only = !b.changes.is_empty()
                        && b.changes
                            .iter()
                            .all(|c| c.collection == dr_doc::v3::CollectionV3::Comments);
                    !comments_only
                }
                WsEvent::Removed(r) if r.book.as_str() == book => true,
                _ => false,
            };
            if should_refresh {
                let _ = tx.unbounded_send(());
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            while rx.next().await.is_some() {
                while rx.try_recv().is_ok() {}
                let alive = this.update(cx, |this, cx| this.on_book_changed(cx));
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        sub
    }

    fn on_book_changed(&mut self, cx: &mut Context<Self>) {
        self.extension.invalidate();
        let auto_links = self.ws.as_ref().is_some_and(Workspace::auto_links);
        self.assist.update(cx, |a, cx| {
            a.set_auto_links(auto_links);
            a.invalidate_names(cx);
        });
        self.sync_decorations(cx);
        cx.notify();
    }

    fn sync_theme(&mut self, theme: &Theme, cx: &mut Context<Self>) {
        let style = comment_style(theme, self.disabled);
        let block_style = comment_block_style(theme.palette);
        if self
            .last_style
            .as_ref()
            .is_some_and(|(s, b)| *s == style && *b == block_style)
        {
            return;
        }
        self.looks = Some(DecorLooks::new(
            theme.palette,
            style.link,
            theme.reduce_motion,
        ));
        self.editor.update(cx, |e, cx| {
            e.set_style(style.clone(), cx);
            e.set_block_style(block_style.clone(), cx);
        });
        self.last_style = Some((style, block_style));
        self.sync_decorations(cx);
    }

    fn show_placeholder(&self, cx: &App) -> bool {
        if self.placeholder.is_empty() {
            return false;
        }
        let e = self.editor.read(cx);
        if e.composition().is_some() {
            return false;
        }
        let doc = &e.book().chapters[0].doc;
        if doc.visible_lines() > 1 {
            return false;
        }
        let line0 = doc.line(0);
        line0.chars == 0
            && line0.block.get(block::QUOTE).is_none()
            && line0.block.get(block::LIST).is_none()
            && line0.block.get(block::INDENT).is_none()
    }
}

impl Render for CommentEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        self.sync_theme(&theme, cx);

        let p = theme.palette;
        let s = theme.scale;
        let focused = self.is_focused(window, cx);
        let show_placeholder = self.show_placeholder(cx);

        let inner_min_h = (self.min_height - px(16.0)).max(px(20.0));
        let bounds_cell = self.editor_bounds.clone();
        let editor_box = div()
            .relative()
            .w_full()
            .child(ProseEditor::element(&self.editor, cx))
            .when(show_placeholder, |el| {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .font_role(Role::Ui)
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(4).solid())
                        .child(self.placeholder.clone()),
                )
            })
            .child(
                canvas(
                    move |bounds, _, _| bounds_cell.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );

        let body = if let Some(max_h) = self.max_height {
            let inner_max_h = (max_h - px(16.0)).max(inner_min_h);
            scroll_y(child_id(&self.id, "scroll"))
                .w_full()
                .min_h(inner_min_h)
                .max_h(inner_max_h)
                .child(editor_box)
                .into_any_element()
        } else {
            div()
                .w_full()
                .min_h(inner_min_h)
                .child(editor_box)
                .into_any_element()
        };

        let wrapped = crate::assist::wrap_flat_module(&self.assist, body);

        div()
            .id(self.id.clone())
            .when_some(self.debug_selector.clone(), |el, sel| {
                el.debug_selector(move || sel.to_string())
            })
            .w_full()
            .relative()
            .rounded(px(radius::SM))
            .border(px(surface::HAIRLINE))
            .border_color(if self.disabled {
                p.hairline()
            } else if self.error {
                p.danger.alpha(0.6)
            } else if focused {
                p.accent.alpha(0.55)
            } else {
                p.rule_strong.alpha(0.65)
            })
            .bg(if self.disabled {
                p.page.alpha(0.45)
            } else {
                p.page.solid()
            })
            .px(px(10.0))
            .py(px(8.0))
            .cursor(if self.disabled {
                CursorStyle::Arrow
            } else {
                CursorStyle::IBeam
            })
            .capture_action(|_: &SetH1, _, cx| cx.stop_propagation())
            .capture_action(|_: &SetH2, _, cx| cx.stop_propagation())
            .capture_action(|_: &SetH3, _, cx| cx.stop_propagation())
            .capture_action(cx.listener(|this, _: &Paste, _, cx| {
                if this.disabled {
                    cx.stop_propagation();
                }
            }))
            .capture_action(
                cx.listener(|this, _: &crate::clipboard::PasteAsPlainText, _, cx| {
                    if this.disabled {
                        cx.stop_propagation();
                    }
                }),
            )
            .capture_action(cx.listener(|this, _: &Cut, _, cx| {
                if this.disabled {
                    cx.stop_propagation();
                }
            }))
            .on_action(
                cx.listener(|this, _: &crate::highlight::ToggleHighlight, window, cx| {
                    if !this.disabled {
                        this.editor.update(cx, |e, cx| {
                            e.toggle_mark_value(
                                crate::highlight::KEY,
                                crate::highlight::value(),
                                window,
                                cx,
                            );
                        });
                    }
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::highlight::ToggleInlineCode, window, cx| {
                    if !this.disabled {
                        this.editor.update(cx, |e, cx| {
                            e.toggle_mark(inline::CODE, window, cx);
                        });
                    }
                }),
            )
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.disabled {
                    cx.stop_propagation();
                    return;
                }
                let key = event.keystroke.key.as_str();
                let m = event.keystroke.modifiers;
                if key == "enter" && (m.platform || m.control) && !m.shift && !m.alt {
                    if this.editor.read(cx).composition().is_some() {
                        return;
                    }
                    if this.assist.read(cx).menu().is_some() {
                        this.assist.update(cx, |a, cx| a.choose(None, window, cx));
                    } else {
                        cx.emit(CommentEditorEvent::Submitted);
                    }
                    cx.stop_propagation();
                    return;
                }
                if key == "escape" && !m.modified() {
                    if this.editor.read(cx).composition().is_some() {
                        return;
                    }
                    if this.assist.read(cx).has_overlay() {
                        let focus = this.editor.read(cx).focus_handle(cx);
                        window.focus(&focus, cx);
                        this.assist.update(cx, |a, cx| a.dismiss(cx));
                    } else {
                        cx.emit(CommentEditorEvent::Cancelled);
                    }
                    cx.stop_propagation();
                }
            }))
            .capture_any_mouse_down(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                if this.disabled {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if this.disabled {
                        return;
                    }
                    let handle = this.editor.read(cx).focus_handle(cx);
                    window.focus(&handle, cx);
                    if let Some(bounds) = this.editor_bounds.get()
                        && !bounds.contains(&event.position)
                    {
                        this.editor.update(cx, |e, cx| {
                            let target = if event.position.y < bounds.top() {
                                0
                            } else {
                                e.book().chapters[0].doc.max_cursor()
                            };
                            e.place_caret(0, target, window, cx);
                        });
                    }
                }),
            )
            .child(wrapped)
    }
}
