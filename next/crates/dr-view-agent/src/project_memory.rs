//! The author edits F3 memory entries directly. There is no second Markdown
//! document and no approval tier. Only active entries appear as instructions.
use crate::controller::AgentController;
use dr_agent::memory::{self, ProjectSnapshot};
use dr_i18n::keys;
use dr_model::id::{BookId, MemoryId};
use dr_shell::strings::{hint, t, tf};
use dr_ui::{
    Theme,
    components::{Button, Dialog, EmptyState, IconButton, Layer, Place, float, paper, scroll_y},
    fonts::{Role, weight},
    input::{FieldEvent, TextArea},
    sand,
    style::DrStyled,
    text,
    tokens::surface,
    touch,
};
use dr_workspace::{Actor, RecordKey, WritePreconditions, WsEvent};
use futures::{
    StreamExt as _,
    channel::{mpsc, oneshot},
};
use gpui::{
    AnyElement, AppContext as _, Context, Div, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement, Render, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled, Subscription, Window, canvas, div,
    prelude::FluentBuilder as _, px,
};
use keys::project_memory as k;
use serde_json::json;
use std::{collections::HashMap, rc::Rc};

/// A finger's target.
const TARGET: f32 = 44.0;

struct Draft {
    id: Option<MemoryId>,
    /// The guard of the snapshot the author inspected.
    guard: WritePreconditions,
}
struct Reveal {
    id: MemoryId,
    serial: u64,
    loaded: bool,
    scrolled: bool,
    reply: oneshot::Sender<bool>,
}
/// What a phone's page has that the desktop's window does not: the way
/// back, and a field at its foot that a new entry is written in.
struct Page {
    back: touch::Close,
    note: Entity<TextArea>,
    /// The words in `note` are on their way.
    noting: bool,
    _input: Subscription,
}
/// What was typed at the foot of a phone's page and not written down when it
/// was left: it is there when the page is opened again.
#[derive(Default)]
struct Unsent(HashMap<BookId, String>);
impl gpui::Global for Unsent {}

pub struct ProjectMemoryView {
    controller: AgentController,
    book: BookId,
    snapshot: Option<ProjectSnapshot>,
    editor: Entity<TextArea>,
    draft: Option<Draft>,
    busy: bool,
    loading: bool,
    visible: bool,
    embedded: bool,
    page: Option<Page>,
    closed: bool,
    serial: u64,
    next_reveal: u64,
    reveal: Option<Reveal>,
    error: Option<String>,
    confirm: Option<(MemoryId, WritePreconditions)>,
    scroll: ScrollHandle,
    _input: Subscription,
    subscription: Option<dr_workspace::Subscription>,
}
impl ProjectMemoryView {
    pub fn new(
        controller: AgentController,
        book: BookId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = cx.new(|cx| {
            TextArea::new("project-memory-editor", window, cx)
                .at_most(14.0)
                .framed(6.0)
                .placeholder(tf(
                    cx,
                    k::PLACEHOLDER,
                    &[(
                        "shortcut",
                        &if cfg!(target_vendor = "apple") {
                            "⌘↵"
                        } else {
                            "Ctrl+Enter"
                        },
                    )],
                ))
        });
        let input = cx.subscribe(&editor, |view, _, event, cx| {
            if matches!(event, FieldEvent::Submitted(_)) {
                view.save(cx);
            }
        });
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |view, cx| {
                view.watch(cx);
                view.refresh(cx);
            });
        })
        .detach();
        Self {
            controller,
            book,
            snapshot: None,
            editor,
            draft: None,
            busy: false,
            loading: false,
            visible: true,
            embedded: false,
            page: None,
            closed: false,
            serial: 0,
            next_reveal: 0,
            reveal: None,
            error: None,
            confirm: None,
            scroll: ScrollHandle::new(),
            _input: input,
            subscription: None,
        }
    }

    /// Whether an entry is being written: closing the view would lose it.
    pub fn is_editing(&self) -> bool {
        self.draft.is_some()
    }

    fn stop_editing(&mut self, cx: &mut Context<Self>) {
        self.draft = None;
        self.error = None;
        cx.notify();
    }

    /// Inline variant for Settings: flows inside the outer Settings scroll
    /// container without claiming `.size_full()` or swallowing scroll events.
    pub fn embedded(
        controller: AgentController,
        book: BookId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::new(controller, book, window, cx);
        view.embedded = true;
        view
    }

    /// On a phone: a page over the window, in the workspace's dialog slot.
    /// `back` runs once it is gone; [`Self::close`] takes it away.
    pub fn open_page(
        controller: AgentController,
        book: BookId,
        back: touch::Close,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Entity<Self> {
        let view = cx.new(|cx| Self::page(controller, book, back, window, cx));
        dr_shell::dialogs::show_in(window.window_handle(), cx, view.clone().into());
        view
    }

    fn page(
        controller: AgentController,
        book: BookId,
        back: touch::Close,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::new(controller, book, window, cx);
        let note = cx.new(|cx| {
            TextArea::new("project-memory-note", window, cx)
                .framed(1.0)
                .placeholder(hint(keys::phone::NOTE_MEMORY))
        });
        if let Some(text) = cx.default_global::<Unsent>().0.remove(&view.book) {
            note.update(cx, |note, cx| note.set_text(&text, cx));
        }
        let input = cx.subscribe(&note, |view, _, event, cx| match event {
            FieldEvent::Submitted(_) => view.note(cx),
            FieldEvent::Changed(_) => cx.notify(),
            _ => {}
        });
        view.page = Some(Page {
            back,
            note,
            noting: false,
            _input: input,
        });
        view
    }

    /// Whether the phone's field holds words not written down yet.
    fn has_note(&self, cx: &gpui::App) -> bool {
        self.page
            .as_ref()
            .is_some_and(|page| !page.note.read(cx).text().trim().is_empty())
    }

    /// Writes the phone's field down as a new entry.
    fn note(&mut self, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        let (Some(page), Some(snapshot)) = (&mut self.page, &self.snapshot) else {
            return;
        };
        let note = page.note.read(cx);
        let body = note.text();
        if body.trim().is_empty() || note.is_composing() {
            return;
        }
        page.noting = true;
        let guard = snapshot.guard.clone();
        self.mutate(
            "memory.add",
            json!({"book":self.book,"body":body}),
            guard,
            cx,
        );
    }
    fn watch(&mut self, cx: &mut Context<Self>) {
        let book = self.book.clone();
        let (send, mut receive) = mpsc::unbounded();
        let job = self.controller.workspace_job(move |ws| {
            Ok(ws.subscribe(move |event| {
                // Project Memory is the book's content; a writing day or a
                // saved checkpoint is not.
                if matches!(event,WsEvent::Book(change) if change.book==book) {
                    let _ = send.unbounded_send(());
                }
            }))
        });
        cx.spawn(async move |this, cx| {
            if let Ok(subscription) = job.await {
                let _ = this.update(cx, |view, cx| {
                    if !view.closed {
                        view.subscription = Some(subscription);
                        view.refresh(cx);
                    }
                });
                while receive.next().await.is_some() {
                    if this
                        .update(cx, |view, cx| {
                            if view.visible && !view.closed {
                                view.refresh(cx);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }
        })
        .detach();
    }
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if visible && !self.closed {
            self.refresh(cx);
        } else {
            self.cancel_reveal();
            self.confirm = None;
        }
        cx.notify();
    }
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.closed = true;
        self.visible = false;
        self.serial += 1;
        self.cancel_reveal();
        self.confirm = None;
        self.subscription = None;
        if let Some(page) = &self.page {
            let text = page.note.read(cx).text();
            if !text.trim().is_empty() {
                let unsent = cx.default_global::<Unsent>();
                unsent.0.insert(self.book.clone(), text);
            }
            let id = cx.entity_id();
            cx.defer(move |cx| dr_shell::dialogs::hide(cx, id));
        }
        cx.notify();
    }
    fn cancel_reveal(&mut self) {
        if let Some(request) = self.reveal.take() {
            let _ = request.reply.send(false);
        }
    }
    fn clean_reveal(&mut self) {
        if self.reveal.as_ref().is_some_and(|r| r.reply.is_canceled()) {
            self.reveal = None;
        }
    }
    pub fn reveal(&mut self, id: MemoryId, cx: &mut Context<Self>) -> oneshot::Receiver<bool> {
        self.cancel_reveal();
        let (send, receive) = oneshot::channel();
        if self.closed || !self.visible || self.controller.is_closed() {
            let _ = send.send(false);
            return receive;
        }
        self.next_reveal += 1;
        self.reveal = Some(Reveal {
            id,
            serial: self.next_reveal,
            loaded: false,
            scrolled: false,
            reply: send,
        });
        self.refresh(cx);
        receive
    }
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.clean_reveal();
        if self.closed || self.controller.is_closed() {
            self.cancel_reveal();
            return;
        }
        self.serial += 1;
        let serial = self.serial;
        let book = self.book.clone();
        let job = self
            .controller
            .workspace_job(move |ws| memory::project(ws, &book).map_err(|e| e.to_string()));
        self.loading = true;
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                if view.closed || view.controller.is_closed() || view.serial != serial {
                    return;
                }
                view.loading = false;
                view.clean_reveal();
                match result {
                    Ok(snapshot) => {
                        if let Some(request) = view.reveal.as_mut() {
                            if snapshot
                                .entries
                                .iter()
                                .any(|e| e.id == request.id && e.active())
                            {
                                request.loaded = true;
                            } else {
                                view.cancel_reveal();
                            }
                        }
                        view.snapshot = Some(snapshot);
                    }
                    Err(error) => {
                        view.snapshot = None;
                        view.error = Some(error);
                        view.cancel_reveal();
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn blocked(&self, cx: &gpui::App) -> bool {
        self.busy
            || self.closed
            || self.controller.is_closed()
            || dr_shell::release::is_releasing(cx)
    }
    fn begin_edit(&mut self, id: Option<MemoryId>, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let text = if let Some(id) = &id {
            let Some(entry) = snapshot.entries.iter().find(|e| e.id == *id && e.active()) else {
                return;
            };
            entry.body.as_str()
        } else {
            ""
        };
        self.editor
            .update(cx, |editor, cx| editor.set_text(text, cx));
        self.draft = Some(Draft {
            id,
            guard: snapshot.guard.clone(),
        });
        self.error = None;
        window.focus(&self.editor.focus_handle(cx), cx);
        cx.notify();
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        if self.blocked(cx) || self.editor.read(cx).is_composing() {
            return;
        }
        let Some(draft) = &self.draft else {
            return;
        };
        let body = self.editor.read(cx).text();
        if body.trim().is_empty() {
            return;
        }
        let (name, args) = if let Some(id) = &draft.id {
            (
                "memory.update",
                json!({"book":self.book,"id":id,"body":body}),
            )
        } else {
            ("memory.add", json!({"book":self.book,"body":body}))
        };
        self.mutate(name, args, draft.guard.clone(), cx);
    }
    fn mutate(
        &mut self,
        name: &'static str,
        args: serde_json::Value,
        guard: WritePreconditions,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) {
            return;
        }
        let book = self.book.clone();
        let job = self.controller.workspace_job(move |ws| {
            // Confirm this book is still live. The guard holds the write to
            // the entry as the author inspected it and to the book not being
            // in the trash, so a concurrent trash/edit fails atomically.
            memory::project(ws, &book).map_err(|e| e.to_string())?;
            ws.call_guarded(
                &Actor::User,
                name,
                args,
                guard.with_value(
                    format!("book:{book}"),
                    RecordKey::record("meta", "deleted_at"),
                    [serde_json::Value::Null],
                ),
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        });
        self.busy = true;
        self.error = None;
        self.confirm = None;
        self.lock_fields(true, cx);
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                if view.closed || view.controller.is_closed() {
                    return;
                }
                view.busy = false;
                view.lock_fields(false, cx);
                let noted = view
                    .page
                    .as_mut()
                    .and_then(|page| std::mem::take(&mut page.noting).then(|| page.note.clone()));
                match (result, noted) {
                    (Ok(()), Some(note)) => note.update(cx, |note, cx| note.set_text("", cx)),
                    (Ok(()), None) => view.draft = None,
                    (Err(error), _) => view.error = Some(error),
                }
                view.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn lock_fields(&mut self, on: bool, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.set_disabled(on, cx));
        if let Some(page) = &self.page {
            page.note.update(cx, |note, cx| note.set_disabled(on, cx));
        }
    }

    /// 「删除这条项目记忆？」, over everything.
    fn confirm_delete(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, guard) = self.confirm.clone()?;
        let cancel = cx.entity();
        let close = cx.entity();
        let confirm = cx.entity();
        let book = self.book.clone();
        Some(
            float(
                Place::Center,
                Layer::Dialog,
                Dialog::new("project-memory-delete", t(cx, k::DELETE))
                    .body(div().child(t(cx, k::DELETE_CONFIRM)))
                    .action(
                        Button::new("project-memory-delete-cancel", t(cx, k::CANCEL)).on_click(
                            move |_, _, cx| {
                                cancel.update(cx, |view, cx| {
                                    view.confirm = None;
                                    cx.notify();
                                })
                            },
                        ),
                    )
                    .action(
                        Button::new("project-memory-delete-yes", t(cx, k::DELETE))
                            .danger()
                            .on_click(move |_, _, cx| {
                                confirm.update(cx, |view, cx| {
                                    view.mutate(
                                        "memory.remove",
                                        json!({"book":book,"id":id}),
                                        guard.clone(),
                                        cx,
                                    )
                                })
                            }),
                    )
                    .on_close(move |_, cx| {
                        close.update(cx, |view, cx| {
                            view.confirm = None;
                            cx.notify();
                        })
                    }),
            )
            .into_any_element(),
        )
    }

    /// The same question on a phone: a card at the window's foot.
    fn delete_card(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, guard) = self.confirm.clone()?;
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let view = cx.entity();
        let close: touch::Close = Rc::new(move |_, cx| {
            view.update(cx, |view, cx| {
                view.confirm = None;
                cx.notify();
            })
        });
        let no = close.clone();
        let half = || div().flex_1().min_w_0();
        let content = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .px(px(2.0))
                    .font_role(Role::Ui)
                    .type_px(s.body, s.line_body)
                    .text_color(p.ink(1).solid())
                    .child(text::wrapped(t(cx, k::DELETE_CONFIRM))),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        half().child(
                            Button::new("project-memory-delete-cancel", t(cx, k::CANCEL))
                                .full_width()
                                .on_click(move |_, window, cx| no(window, cx)),
                        ),
                    )
                    .child(
                        half().child(
                            Button::new("project-memory-delete-yes", t(cx, k::DELETE))
                                .danger()
                                .full_width()
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.mutate(
                                        "memory.remove",
                                        json!({"book":view.book,"id":id}),
                                        guard.clone(),
                                        cx,
                                    )
                                })),
                        ),
                    ),
            );
        Some(touch::sheet(
            "project-memory-delete",
            content,
            close,
            window,
            cx,
        ))
    }

    /// An entry on a phone: a slip with its words, and what can be done to
    /// it under them.
    fn phone_row(
        &self,
        body: String,
        id: MemoryId,
        guard: WritePreconditions,
        blocked: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (p, s) = (theme.palette, theme.scale);
        let (edit, remove) = (id.clone(), id.clone());
        let word = |id: String, text: SharedString| {
            let selector = id.clone();
            div()
                .id(id)
                .debug_selector(move || selector)
                .role(gpui::Role::Button)
                .aria_label(text.clone())
                .min_h(px(TARGET))
                .px(px(10.0))
                .flex()
                .items_center()
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(3).solid())
                .child(text)
        };
        paper::slip_box(format!("project-memory-{id}"), p)
            .debug_selector(move || format!("project-memory-{id}"))
            .relative()
            .flex_none()
            .mb(px(10.0))
            .gap(px(0.0))
            .pt(px(13.0))
            .pb(px(2.0))
            .child(
                div()
                    .px(px(16.0))
                    .min_w_0()
                    .type_px(s.body, s.line_body + 1.0)
                    .text_color(p.ink(1).solid())
                    .child(text::wrapped(body)),
            )
            .child(
                div()
                    .px(px(6.0))
                    .flex()
                    .child(word(format!("memory-edit-{edit}"), t(cx, k::EDIT)).when(
                        !blocked,
                        |el| {
                            el.on_click(cx.listener(move |view, _, window, cx| {
                                view.begin_edit(Some(edit.clone()), window, cx)
                            }))
                        },
                    ))
                    .child(
                        word(format!("memory-delete-{remove}"), t(cx, k::DELETE)).when(
                            !blocked,
                            |el| {
                                el.on_click(cx.listener(move |view, _, _, cx| {
                                    view.confirm = Some((remove.clone(), guard.clone()));
                                    cx.notify();
                                }))
                            },
                        ),
                    ),
            )
    }

    /// The page on a phone: what the memory is for, its entries, and at the
    /// foot the field a new one is written in. An entry is written again in
    /// a card over the page.
    fn phone_page(
        &mut self,
        rows: Vec<AnyElement>,
        blocked: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(page) = &self.page else {
            return div().into_any_element();
        };
        let (p, s) = (theme.palette, theme.scale);
        let (back, note) = (page.back.clone(), page.note.clone());
        let edge = touch::edge(cx);
        // Under the words it was about.
        let mut refused = self.error.as_ref().map(|error| {
            div()
                .debug_selector(|| "project-memory-error".into())
                .font_role(Role::Ui)
                .type_px(s.caption, s.line_caption)
                .text_color(p.danger.solid())
                .child(text::wrapped(format!(
                    "{}: {error}",
                    t(cx, keys::common::SAVE_FAILED)
                )))
        });
        let editing = self.draft.is_some();
        let list = scroll_y("project-memory-list")
            .flex_1()
            .min_h_0()
            .track_scroll(&self.scroll)
            .px(px(16.0))
            .pt(px(6.0))
            .pb(px(16.0))
            .child(
                div()
                    .px(px(2.0))
                    .pb(px(14.0))
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(3).solid())
                    .child(text::wrapped(t(cx, k::DESC))),
            )
            .children(rows);
        let ready = !blocked && self.snapshot.is_some() && self.has_note(cx);
        let foot = div()
            .flex_none()
            .px(px(16.0))
            .pt(px(8.0))
            .pb(px(edge + 8.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .children(refused.take_if(|_| !editing))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_end()
                    .gap(px(8.0))
                    .child(
                        // A long one scrolls in the field.
                        scroll_y("project-memory-note-scroll")
                            .max_h(px(160.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .debug_selector(|| "project-memory-note".into())
                                    .child(note),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .debug_selector(|| "project-memory-add".into())
                            .child(
                                IconButton::new("project-memory-add", sand::Icon::Plus)
                                    .label(t(cx, k::ADD))
                                    .disabled(!ready)
                                    .on_click(cx.listener(|view, _, _, cx| view.note(cx))),
                            ),
                    ),
            );
        let view = cx.entity();
        let card = editing.then(|| {
            let close: touch::Close = {
                let view = view.clone();
                // Words written over stay until 「取消」 lets go of them.
                Rc::new(move |_, cx| {
                    view.update(cx, |view, cx| {
                        if !view.is_rewritten(cx) {
                            view.stop_editing(cx);
                        }
                    })
                })
            };
            let content = div()
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .debug_selector(|| "project-memory-editor".into())
                        .child(self.editor.clone()),
                )
                .children(refused)
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            div().flex_1().min_w_0().child(
                                Button::new("project-memory-cancel", t(cx, k::CANCEL))
                                    .full_width()
                                    .disabled(blocked)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        window.blur(cx);
                                        view.stop_editing(cx);
                                    })),
                            ),
                        )
                        .child(
                            div().flex_1().min_w_0().child(
                                Button::new("project-memory-save", t(cx, k::SAVE))
                                    .primary()
                                    .full_width()
                                    .disabled(blocked)
                                    .on_click(cx.listener(|view, _, _, cx| view.save(cx))),
                            ),
                        ),
                );
            touch::sheet("project-memory-card", content, close, window, cx)
        });
        let body = div().size_full().flex().flex_col().child(list).child(foot);
        let page = touch::Page::new(
            "project-memory-page",
            t(cx, k::TITLE),
            t(cx, keys::shell_ui::BACK_PLAIN),
            move |window, cx| {
                window.blur(cx);
                back(window, cx);
            },
        )
        .render(body, window, cx);
        // Over the Agent's card it was opened from, which floats.
        let viewport = window.viewport_size();
        let delete = self.delete_card(window, cx);
        float(
            Place::Window,
            Layer::Popover,
            div()
                .relative()
                .w(viewport.width)
                .h(viewport.height)
                .child(page)
                .children(card)
                .children(delete),
        )
        .into_any_element()
    }

    /// Whether the entry being written again says something new.
    fn is_rewritten(&self, cx: &gpui::App) -> bool {
        let Some(id) = self.draft.as_ref().and_then(|draft| draft.id.as_ref()) else {
            return self.draft.is_some();
        };
        let stored = self
            .snapshot
            .as_ref()
            .and_then(|s| s.entries.iter().find(|e| e.id == *id))
            .map(|e| e.body.as_str());
        stored != Some(self.editor.read(cx).text().as_str())
    }
}
impl Render for ProjectMemoryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.clean_reveal();
        if !self.visible || self.closed || self.controller.is_closed() {
            self.cancel_reveal();
        }
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let muted = p.muted().solid();
        let blocked = self.blocked(cx);
        let mut rows = Vec::new();
        if let Some(snapshot) = &self.snapshot {
            for entry in snapshot.entries.iter().filter(|e| e.active()) {
                let id = entry.id.clone();
                let remove_id = id.clone();
                let guard = snapshot.guard.clone();
                let editing = self
                    .draft
                    .as_ref()
                    .is_some_and(|d| d.id.as_ref() == Some(&id));
                let mut row = if self.page.is_some() {
                    self.phone_row(entry.body.clone(), id, guard, blocked, &theme, cx)
                } else {
                    div()
                        .id(format!("project-memory-{id}"))
                        .debug_selector(|| format!("project-memory-{id}"))
                        .relative()
                        .w_full()
                        .min_w_0()
                        .px(px(r.card_pad_x))
                        .py(px(r.card_pad_y))
                        .border_b(px(surface::HAIRLINE))
                        .border_color(p.subtle_hairline())
                        .flex()
                        .flex_col()
                        .gap(px(r.item_gap))
                        .child(
                            div()
                                .min_w_0()
                                .type_px(s.secondary, s.line_body)
                                .text_color(p.ink(1).solid())
                                .child(text::wrapped(entry.body.clone())),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(r.item_gap))
                                .child(
                                    Button::new(format!("memory-edit-{id}"), t(cx, k::EDIT))
                                        .small()
                                        .text()
                                        .disabled(blocked || editing)
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.begin_edit(Some(id.clone()), window, cx)
                                        })),
                                )
                                .child(
                                    Button::new(
                                        format!("memory-delete-{remove_id}"),
                                        t(cx, k::DELETE),
                                    )
                                    .small()
                                    .text()
                                    .disabled(blocked)
                                    .on_click(cx.listener(
                                        move |view, _, _, cx| {
                                            view.confirm = Some((remove_id.clone(), guard.clone()));
                                            cx.notify();
                                        },
                                    )),
                                ),
                        )
                };
                if let Some(request) = self
                    .reveal
                    .as_mut()
                    .filter(|r| r.loaded && r.id == entry.id)
                {
                    if !request.scrolled {
                        if !self.embedded {
                            // The page's own line comes first in its list.
                            let lead = usize::from(self.page.is_some());
                            self.scroll.scroll_to_top_of_item(rows.len() + lead);
                        }
                        request.scrolled = true;
                    }
                    let serial = request.serial;
                    let book = self.book.clone();
                    let view = cx.weak_entity();
                    row = row.child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, cx| {
                                let mask = window.content_mask().bounds;
                                let shown = bounds.intersect(&mask);
                                // A very long entry need not fit: its heading/start must
                                // actually be painted inside the scroll viewport.
                                if !shown.is_empty()
                                    && bounds.top() >= mask.top() - px(1.0)
                                    && shown.size.height
                                        >= bounds.size.height.min(px(24.0)) - px(1.0)
                                {
                                    window.defer(cx, move |_, cx| {
                                        let _ = view.update(cx, |view, _| {
                                            if view.visible
                                                && !view.closed
                                                && !view.controller.is_closed()
                                                && view.book == book
                                                && view.reveal.as_ref().is_some_and(|r| {
                                                    r.serial == serial
                                                        && r.loaded
                                                        && !r.reply.is_canceled()
                                                })
                                                && let Some(request) = view.reveal.take()
                                            {
                                                let _ = request.reply.send(true);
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
                }
                rows.push(row.into_any_element());
            }
        }
        if self.page.is_some() {
            return self.phone_page(rows, blocked, &theme, window, cx);
        }
        let list = if self.embedded {
            div().id("project-memory-list").w_full().flex().flex_col()
        } else {
            scroll_y("project-memory-list")
                .flex_1()
                .min_h_0()
                .track_scroll(&self.scroll)
        }
        .when(rows.is_empty() && !self.loading, |list| {
            list.child(
                EmptyState::new("project-memory-empty", t(cx, k::EMPTY)).icon(sand::Icon::OpenBook),
            )
        })
        .children(rows);
        let mut body = div()
            .id("project-memory")
            .when(self.embedded, |el| el.w_full())
            .when(!self.embedded, |el| el.size_full())
            .flex()
            .flex_col()
            .gap(px(r.card_gap))
            // Its window over the workspace has the title and the padding.
            .when(self.embedded, |el| el.px(px(r.pad_x)).py(px(r.pad_y)))
            .children(self.embedded.then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .font_role(Role::Structure)
                            .weight(weight::BOLD)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.ink(1).solid())
                            .child(t(cx, k::TITLE)),
                    )
                    .child(
                        div()
                            .font_role(Role::Ui)
                            .type_px(s.caption, s.line_caption)
                            .text_color(muted)
                            .child(text::wrapped(t(cx, k::DESC))),
                    )
            }))
            .child(list);
        if self.draft.is_some() {
            body = body.child(self.editor.clone()).child(
                div()
                    .flex()
                    .gap(px(r.item_gap))
                    .child(
                        Button::new("project-memory-save", t(cx, k::SAVE))
                            .primary()
                            .disabled(blocked)
                            .on_click(cx.listener(|view, _, _, cx| view.save(cx))),
                    )
                    .child(
                        Button::new("project-memory-cancel", t(cx, k::CANCEL))
                            .disabled(blocked)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.draft = None;
                                view.error = None;
                                cx.notify();
                            })),
                    ),
            );
        } else {
            body = body.child(
                Button::new("project-memory-add", t(cx, k::ADD))
                    .disabled(blocked || self.snapshot.is_none())
                    .on_click(cx.listener(|view, _, window, cx| view.begin_edit(None, window, cx))),
            );
        }
        if let Some(error) = &self.error {
            body = body.child(
                div()
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.danger.solid())
                    .child(text::wrapped(format!(
                        "{}: {error}",
                        t(cx, keys::common::SAVE_FAILED)
                    ))),
            );
        }
        body.children(self.confirm_delete(cx)).into_any_element()
    }
}
