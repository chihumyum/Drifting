//! Compact rich-text comment editor widget backed by [`gpui_prose::ProseEditor`]
//! and an isolated in-memory [`CommentSource`].
//!
//! Used across Review surfaces (filled Review right-side sheet, unfilled
//! in-place expanded Review card, comment composer popover, and floating
//! comment composer).

mod source;

use std::cell::Cell;
use std::rc::Rc;

use dr_model::v3::RichText;
use dr_ui::components::keeps_caret;
use dr_ui::fonts::Role;
use dr_ui::style::{DrStyled as _, child_id};
use dr_ui::theme::Theme;
use dr_ui::tokens::{radius, surface};
use dr_ui::wheel::SharesWheel as _;
use dr_workspace::{Workspace, WsEvent};
use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Bounds, Context, CursorStyle, ElementId, Entity, EventEmitter,
    FocusHandle, Focusable, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement as _, Pixels, Point, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, canvas, div, px,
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
use crate::settings::{EditorSettings, LinkAppearance, SharedProseSettings};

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
    /// When set, no higher than this: more words are scrolled inside, and the
    /// wheel is left to what is around it while there are none. When `None`,
    /// grows freely with content.
    pub max_height: Option<Pixels>,
    /// When true, renders without an outer input box, background fill, or
    /// inner padding so the prose blends directly into its parent surface.
    pub borderless: bool,
    /// Optional window point from the click that opened this editor; after the
    /// first paint, the caret is placed at the nearest character instead of the
    /// end of the comment.
    pub initial_caret_point: Option<Point<Pixels>>,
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
            borderless: false,
            initial_caret_point: None,
            workspace: None,
        }
    }
}

#[derive(PartialEq)]
struct AppliedStyle {
    style: ProseStyle,
    block_style: BlockStyle,
    link_appearance: LinkAppearance,
    reduce_motion: bool,
}

pub struct CommentEditor {
    id: ElementId,
    placeholder: SharedString,
    min_height: Pixels,
    max_height: Option<Pixels>,
    /// Where the words are scrolled to, under `max_height`.
    scroll: ScrollHandle,
    borderless: bool,
    debug_selector: Option<SharedString>,
    disabled: bool,
    error: bool,
    ws: Option<Workspace>,
    extension: Rc<DriftingExtension>,
    editor: Entity<ProseEditor>,
    assist: Entity<Assist>,
    looks: Option<DecorLooks>,
    last_style: Option<AppliedStyle>,
    editor_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pending_caret_point: Option<Point<Pixels>>,
    _subs: Vec<Subscription>,
    _ws_events: Option<dr_workspace::events::Subscription>,
}

impl EventEmitter<CommentEditorEvent> for CommentEditor {}

impl Focusable for CommentEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.read(cx).focus_handle(cx)
    }
}

impl CommentEditor {
    fn resolved_style(
        theme: &Theme,
        disabled: bool,
        cx: &App,
    ) -> (ProseStyle, BlockStyle, EditorSettings) {
        let (mut style, block_style, settings) = crate::resolved_prose_style(theme, cx);
        style.max_width = px(4000.0);
        style.first_line_indent = 0.0;
        style.typewriter = None;
        if disabled {
            style.text = theme.palette.ink(4).solid();
        }
        (style, block_style, settings)
    }

    pub fn new(opts: CommentEditorOptions, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let theme = Theme::of(window, cx);
        let (style, block_style, settings) = Self::resolved_style(&theme, false, cx);
        let link_appearance = settings.link_appearance();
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
        extension.set_appearance(link_appearance.clone());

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
            e.set_reduce_motion(theme.reduce_motion, cx);
            let end = e.book().chapters[0].doc.max_cursor();
            if end > 0 && opts.initial_caret_point.is_none() {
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
                this.pending_caret_point = None;
                this.sync_decorations(cx);
                cx.emit(CommentEditorEvent::Changed);
                cx.notify();
            }
            EditorEvent::SelectionChanged => {
                cx.notify();
            }
            EditorEvent::AnchorsChanged { .. } | EditorEvent::HandleLeft => {}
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

        let settings_events = cx.observe_global::<SharedProseSettings>(|_, cx| cx.notify());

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
            scroll: ScrollHandle::new(),
            borderless: opts.borderless,
            debug_selector: None,
            disabled: false,
            error: false,
            ws: opts.workspace,
            extension,
            editor,
            assist,
            looks: Some(looks),
            last_style: Some(AppliedStyle {
                style,
                block_style,
                link_appearance,
                reduce_motion: theme.reduce_motion,
            }),
            editor_bounds: Rc::new(Cell::new(None)),
            pending_caret_point: opts.initial_caret_point,
            _subs: vec![editor_events, decor_events, blur_events, settings_events],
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

    pub fn set_borderless(&mut self, borderless: bool, cx: &mut Context<Self>) {
        if self.borderless == borderless {
            return;
        }
        self.borderless = borderless;
        cx.notify();
    }

    pub fn is_borderless(&self) -> bool {
        self.borderless
    }

    pub fn set_min_height(&mut self, min_height: Pixels, cx: &mut Context<Self>) {
        if self.min_height == min_height {
            return;
        }
        self.min_height = min_height;
        cx.notify();
    }

    pub fn min_height(&self) -> Pixels {
        self.min_height
    }

    /// How high it grows before it scrolls inside ([`CommentEditorOptions`]).
    pub fn set_max_height(&mut self, max_height: Option<Pixels>, cx: &mut Context<Self>) {
        if self.max_height == max_height {
            return;
        }
        self.max_height = max_height;
        // The caret may be under its new foot. One still to be placed where
        // the words were clicked is in sight there.
        if max_height.is_some() && self.pending_caret_point.is_none() {
            self.editor.update(cx, |e, cx| e.reveal_caret(cx));
        }
        cx.notify();
    }

    pub fn max_height(&self) -> Option<Pixels> {
        self.max_height
    }

    /// Where its words are scrolled to under a `max_height`: whoever shows
    /// them read, before and after, shows the same ones.
    pub fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// Goes by `scroll` from here on ([`Self::scroll`]).
    pub fn scrolled_by(mut self, scroll: ScrollHandle) -> Self {
        self.scroll = scroll;
        self
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let handle = self.editor.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    /// Places the caret at the character nearest to window `position`, deferring
    /// until after the first paint if the editor has not laid out lines yet.
    pub fn place_caret_at_point(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let placed = self
            .editor
            .update(cx, |e, cx| e.place_caret_at_point(position, window, cx));
        if placed {
            self.pending_caret_point = None;
        } else {
            self.pending_caret_point = Some(position);
            cx.notify();
        }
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
        let (style, block_style, settings) = Self::resolved_style(theme, self.disabled, cx);
        let applied = AppliedStyle {
            style,
            block_style,
            link_appearance: settings.link_appearance(),
            reduce_motion: theme.reduce_motion,
        };
        if self.last_style.as_ref() == Some(&applied) {
            return;
        }
        self.looks = Some(DecorLooks::new(
            theme.palette,
            applied.style.link,
            theme.reduce_motion,
        ));
        self.extension
            .set_appearance(applied.link_appearance.clone());
        self.editor.update(cx, |e, cx| {
            e.set_style(applied.style.clone(), cx);
            e.set_block_style(applied.block_style.clone(), cx);
            e.set_reduce_motion(applied.reduce_motion, cx);
            cx.notify();
        });
        self.last_style = Some(applied);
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
        let focused = self.is_focused(window, cx);
        let show_placeholder = self.show_placeholder(cx);

        let inner_min_h = if self.borderless {
            self.min_height.max(px(20.0))
        } else {
            (self.min_height - px(16.0)).max(px(20.0))
        };
        let bounds_cell = self.editor_bounds.clone();
        let pending_pos = self.pending_caret_point;
        let weak_self = cx.weak_entity();
        let editor_box = div()
            .relative()
            .w_full()
            .child(ProseEditor::element(&self.editor, cx))
            .when(show_placeholder, |el| {
                let style = self.editor.read(cx).style();
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .font_role(Role::Prose)
                        .font_family(style.font_family.clone())
                        .text_size(style.body_size)
                        .line_height(gpui::relative(style.body_line_height))
                        .text_color(p.ink(4).solid())
                        .child(self.placeholder.clone()),
                )
            })
            .child(
                canvas(
                    move |bounds, _, _| bounds_cell.set(Some(bounds)),
                    move |_, _, window, cx| {
                        if let Some(pos) = pending_pos {
                            let view = weak_self.clone();
                            window.defer(cx, move |window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    if this.pending_caret_point == Some(pos) {
                                        this.pending_caret_point = None;
                                        let placed = this.editor.update(cx, |e, cx| {
                                            e.place_caret_at_point(pos, window, cx)
                                        });
                                        if !placed {
                                            this.editor.update(cx, |e, cx| {
                                                let end = e.book().chapters[0].doc.max_cursor();
                                                e.place_caret(0, end, window, cx);
                                            });
                                        }
                                    }
                                });
                            });
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );

        let body = if let Some(max_h) = self.max_height {
            let inner_max_h = if self.borderless {
                max_h.max(inner_min_h)
            } else {
                (max_h - px(16.0)).max(inner_min_h)
            };
            div()
                .w_full()
                .relative()
                .child(
                    div()
                        .id(child_id(&self.id, "scroll"))
                        .overflow_y_scroll()
                        .w_full()
                        .min_h(inner_min_h)
                        .max_h(inner_max_h)
                        .track_scroll(&self.scroll)
                        .shares_wheel(&self.scroll)
                        .child(editor_box),
                )
                .child(keeps_caret(&self.scroll))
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
            .when(!self.borderless, |el| {
                el.rounded(px(radius::SM))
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
            })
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
                    this.pending_caret_point = None;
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

#[cfg(test)]
mod tests {
    use dr_ui::theme::set_reduce_motion;
    use gpui::{TestAppContext, VisualTestContext, hsla, px, size};
    use gpui_prose::render::Emphasis;

    use super::*;
    use crate::settings::{
        EntityLinkBandStyle, EntityLinkColorMode, EntityLinkHighlightMode, set_prose_settings,
    };

    #[gpui::test]
    fn link_appearance_only_settings_change_propagates_to_extension_and_looks(
        cx: &mut TestAppContext,
    ) {
        let draw = |vcx: &mut VisualTestContext| {
            vcx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            });
            vcx.run_until_parked();
        };
        let probe_drawn = |view: &Entity<CommentEditor>,
                           id: &'static str,
                           seq: u64,
                           vcx: &mut VisualTestContext| {
            view.update(vcx, |v, cx| {
                v.prose_editor().update(cx, |e, cx| {
                    e.set_decorations(
                        0,
                        "probe",
                        vec![
                            Decoration::new(id, 0..2, Look::Ink(hsla(0., 0., 0., 1.)))
                                .emphasis(Emphasis::Drawn(seq)),
                        ],
                        cx,
                    );
                });
            });
            draw(vcx);
            view.read_with(vcx, |v, cx| {
                v.prose_editor()
                    .read(cx)
                    .painted_decoration(0, "probe", id)
                    .expect("probe decoration painted")
                    .drawn
            })
        };

        let (view, vcx) = cx.add_window_view(|window, cx| {
            CommentEditor::new(
                CommentEditorOptions {
                    initial: RichText::plain("甲乙丙丁"),
                    ..CommentEditorOptions::default()
                },
                window,
                cx,
            )
        });
        vcx.simulate_resize(size(px(480.0), px(320.0)));
        draw(vcx);

        assert_eq!(
            view.read_with(vcx, |v, _| v.extension.appearance()),
            LinkAppearance::default()
        );
        assert_eq!(
            view.read_with(vcx, |v, cx| v
                .prose_editor()
                .read(cx)
                .block_style()
                .indent_step),
            2.0
        );
        assert!(!view.read_with(vcx, |v, _| v.looks.as_ref().unwrap().reduce_motion));
        assert!(probe_drawn(&view, "d1", 1, vcx).is_some());

        let next = EditorSettings {
            entity_link_color_mode: EntityLinkColorMode::Kind,
            entity_link_highlight_mode: EntityLinkHighlightMode::Text,
            entity_link_band_style: EntityLinkBandStyle::Dots,
            ..EditorSettings::default()
        };
        let expected_appearance = next.link_appearance();
        vcx.update(|_, cx| set_prose_settings(next, cx));
        vcx.run_until_parked();
        draw(vcx);

        assert_eq!(
            view.read_with(vcx, |v, _| v.extension.appearance()),
            expected_appearance
        );

        let indented = EditorSettings {
            tab_indent_width: 3,
            ..EditorSettings::default()
        };
        vcx.update(|_, cx| set_prose_settings(indented, cx));
        vcx.run_until_parked();
        draw(vcx);

        assert_eq!(
            view.read_with(vcx, |v, cx| v
                .prose_editor()
                .read(cx)
                .block_style()
                .indent_step),
            3.0
        );

        vcx.update(|_, cx| set_reduce_motion(Some(true), cx));
        vcx.run_until_parked();
        draw(vcx);

        assert!(view.read_with(vcx, |v, _| v.looks.as_ref().unwrap().reduce_motion));
        assert_eq!(probe_drawn(&view, "d2", 2, vcx), None);

        let (initial_reduced, vcx_reduced) = cx.add_window_view(|window, cx| {
            CommentEditor::new(
                CommentEditorOptions {
                    initial: RichText::plain("甲乙丙丁"),
                    ..CommentEditorOptions::default()
                },
                window,
                cx,
            )
        });
        vcx_reduced.simulate_resize(size(px(480.0), px(320.0)));
        draw(vcx_reduced);

        assert!(
            initial_reduced.read_with(vcx_reduced, |v, _| v.looks.as_ref().unwrap().reduce_motion)
        );
        assert_eq!(
            probe_drawn(&initial_reduced, "d_init", 1, vcx_reduced),
            None
        );
    }
}
