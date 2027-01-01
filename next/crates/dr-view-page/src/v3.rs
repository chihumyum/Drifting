//! Stateful body-module host. One module, one session, one undo stack.
use dr_editor::ChapterEditor;
use dr_shell::{
    book::Book,
    nav::Lines,
    pages::{PageEditorRef, PageHost},
    v3::{ModuleHost, Rendered},
};
use dr_workspace::WsEvent;
use dr_workspace::sync::{Awaited, awaited};
use gpui::{prelude::*, *};
use std::rc::Rc;

/// The least height of a body that is part of the book, wherever it is
/// drawn (160 before 2026-12-30, when the author asked for two and a half
/// times the room).
pub const BODY_MIN: f32 = 400.0;
/// The same on a phone (`dr_shell::v3::page::PHONE_SHEET_MIN`).
pub const PHONE_BODY_MIN: f32 = 160.0;

pub struct BodyModule {
    host: ModuleHost,
    focus: FocusHandle,
    editor: Option<Entity<ChapterEditor>>,
    reveal: Option<Lines>,
    loading: Option<Task<()>>,
    error: Option<String>,
    /// The account has words for this body that are not here: a line says so
    /// where a blank page would stand, and the body opens when they come.
    awaited: Option<(Awaited, Arrival)>,
    /// The entry page's scroll, handed to the body's editor (it scrolls the
    /// page to follow the caret and keep the text in place).
    page_scroll: Option<dr_editor::PageScroll>,
    page_draws_lines: bool,
    _links: Option<Subscription>,
}

/// Tries the body again when something of it arrives.
type Arrival = (dr_workspace::Subscription, Task<()>);

pub fn register(cx: &mut App) {
    crate::whole::register(cx);
    crate::media::register(cx);
    crate::custom::register(cx);
    dr_shell::v3::add_module_view(cx, "prose", |host, window, cx| {
        let page = host.page.clone();
        let view = cx.new(|cx| BodyModule::new(host, window, cx));
        dr_shell::v3::register_editor_status(
            &page,
            &view,
            |v, _| {
                (
                    v.editor().map(dr_shell::workspace::editors::PageView::Doc),
                    v.loading.is_some(),
                    v.error.is_some(),
                )
            },
            cx,
        );
        let focus = view.read(cx).focus.clone();
        let refresh = view.downgrade();
        let reveal = view.downgrade();
        let scroll = view.downgrade();
        let ticks = view.downgrade();
        Rendered::new(view)
            .focus(focus)
            .on_refresh(move |book, cx| {
                refresh.update(cx, |v, cx| v.refresh(book, cx)).ok();
            })
            .on_reveal(move |lines, window, cx| {
                reveal
                    .update(cx, |v, cx| {
                        v.reveal = lines;
                        v.reveal_now(window, cx);
                    })
                    .ok();
            })
            .on_page_scroll(move |page, cx| {
                scroll
                    .update(cx, |v, cx| {
                        v.page_draws_lines = true;
                        v.set_page_scroll(page, cx);
                    })
                    .ok();
            })
            .on_tick_strip(move |_, cx| {
                let module = ticks.upgrade()?;
                let editor = module.read(cx).editor()?;
                let prose = editor.read(cx).editor().clone();
                if !prose.read(cx).has_ticks() {
                    return None;
                }
                Some(prose.update(cx, |p, cx| p.tick_strip(cx)))
            })
    });
}

impl BodyModule {
    pub fn new(host: ModuleHost, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        cx.on_focus(&focus, window, |v, window, cx| {
            if !crate::NewTitles::pending_entry(&v.host.entry, cx)
                && let Some(editor) = &v.editor
            {
                let prose = editor.read(cx).editor().clone();
                window.defer(cx, move |window, cx| {
                    prose.focus_handle(cx).focus(window, cx)
                });
            }
        })
        .detach();
        let mut view = Self {
            host,
            focus,
            editor: None,
            reveal: None,
            loading: None,
            error: None,
            awaited: None,
            page_scroll: None,
            page_draws_lines: false,
            _links: None,
        };
        view.load(window, cx);
        view
    }

    pub fn editor(&self) -> Option<Entity<ChapterEditor>> {
        self.editor.clone()
    }

    /// The entry page's scroll, for the body's editor (now, or when it
    /// loads).
    pub fn set_page_scroll(&mut self, page: dr_editor::PageScroll, cx: &mut Context<Self>) {
        self.page_scroll = Some(page.clone());
        if let Some(editor) = &self.editor {
            editor.update(cx, |e, cx| e.set_page_scroll(Some(page), cx));
        }
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        let host = self.host.clone();
        let doc = self.doc();
        let prepare = cx.background_spawn(async move {
            let lib = &host.page.library;
            if let Some(why) = awaited(lib.library(), &doc)? {
                return Ok(Err(why));
            }
            dr_editor::v3::prepare_body(lib, &host.page.book_id, &host.entry, &host.module.id)
                .map(Ok)
        });
        self.loading = Some(cx.spawn_in(window, async move |this, cx| {
            let ready = prepare.await;
            this.update_in(cx, |view, window, cx| {
                view.loading = None;
                let missing = matches!(ready, Ok(Err(_)));
                if !missing {
                    view.awaited = None;
                }
                match ready {
                    Ok(Err(why)) => view.wait_for_words(why, window, cx),
                    Ok(Ok(source)) => {
                        let doc = view.doc();
                        let host = &view.host;
                        let settings = dr_shell::workspace::editors::editor_settings(cx);
                        let editor = cx.new(|cx| {
                            ChapterEditor::with_session(
                                host.page.library.clone(),
                                &host.page.book_id,
                                &doc,
                                source,
                                settings,
                                window,
                                cx,
                            )
                        });
                        let page = PageHost {
                            workspace: host.page.workspace.clone(),
                            library: host.page.library.clone(),
                            book: host.page.book_id.clone(),
                            editor: PageEditorRef::Doc(editor.downgrade()),
                        };
                        dr_shell::Workspace::register_v3_outline_editor(
                            &page,
                            Some((&host.entry, &host.module.id)),
                            cx,
                        );
                        let base =
                            dr_shell::workspace::editors::base_style(&dr_ui::Theme::of(window, cx));
                        let looks = dr_shell::workspace::editors::decor_looks(
                            &dr_ui::Theme::of(window, cx),
                            &base,
                        );
                        let playback = dr_shell::workspace::editors::commit_playback(
                            &dr_shell::workspace::editors::editor_settings(cx),
                        );
                        editor.update(cx, |e, cx| {
                            use dr_i18n::keys::k4_pages as k;
                            let entry_label = dr_shell::t(cx, k::ENTRIES);
                            let relation_labels = relation_labels(cx);
                            e.assist().update(cx, |a, _| {
                                a.set_entry_label(entry_label);
                                a.set_relation_labels(relation_labels);
                                if view.page_draws_lines {
                                    a.set_page_relation_layer();
                                }
                            });
                            e.set_base_style(base, cx);
                            e.set_decor_looks(looks, cx);
                            e.set_commit_playback(playback, cx);
                            e.set_chrome(
                                Some(Rc::new(
                                    crate::Chrome::with_book(page, host.page.book.clone())
                                        .on_entry_page(),
                                )),
                                cx,
                            );
                        });
                        if let Some(page) = view.page_scroll.clone() {
                            editor.update(cx, |e, cx| e.set_page_scroll(Some(page), cx));
                        }
                        let assist = editor.read(cx).assist().clone();
                        let links = bind_links(&assist, &host.page, window, cx);
                        let page_ws = host.page.workspace.clone();
                        let mat_sub = cx.subscribe(
                            &editor,
                            move |_, _, e: &dr_editor::MaterialOpened, cx| {
                                if let Ok(id) = dr_model::id::MediaItemId::parse(&e.material) {
                                    page_ws
                                        .update(cx, |ws, cx| {
                                            ws.open(
                                                dr_shell::nav::Target::Material(id),
                                                dr_shell::nav::Open::PREVIEW,
                                                cx,
                                            );
                                        })
                                        .ok();
                                }
                            },
                        );
                        view._links = Some(gpui::Subscription::join(links, mat_sub));
                        view.editor = Some(editor);
                        view.reveal_now(window, cx);
                        let workspace = view.host.page.workspace.clone();
                        window.defer(cx, move |_, cx| {
                            workspace.update(cx, |_, cx| cx.notify()).ok();
                        });
                    }
                    Err(error) => {
                        log::warn!("body module: {error}");
                        view.error = Some(error.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn doc(&self) -> String {
        format!("body:{}/{}", self.host.entry, self.host.module.id)
    }

    fn wait_for_words(&mut self, why: Awaited, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((now, _)) = &mut self.awaited {
            *now = why;
            return;
        }
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        let doc = self.doc();
        let library = self.host.page.library.clone();
        let events = library.subscribe({
            let doc = doc.clone();
            move |event| {
                let about = match event {
                    WsEvent::Prose(prose) => prose.doc.to_string() == doc,
                    WsEvent::Local(row) => row.table == "local_state" && row.key.ends_with(&doc),
                    _ => false,
                };
                if about {
                    let _ = tx.unbounded_send(());
                }
            }
        });
        let again = cx.spawn_in(window, async move |this, cx| {
            use futures::StreamExt as _;
            while rx.next().await.is_some() {
                if this
                    .update_in(cx, |view, window, cx| view.load(window, cx))
                    .is_err()
                {
                    return;
                }
            }
        });
        self.awaited = Some((why, (events, again)));
        // It came before anyone listened.
        if !matches!(awaited(library.library(), &doc), Ok(Some(now)) if now == why) {
            self.load(window, cx);
        }
    }

    pub fn refresh(&mut self, book: Rc<Book>, cx: &mut Context<Self>) {
        if let Some(module) = book
            .v3()
            .and_then(|b| b.template_of(&self.host.entry))
            .and_then(|t| t.modules.iter().find(|m| m.id == self.host.module.id))
        {
            self.host.module = module.clone();
        }
        self.host.page.book = book.clone();
        let doc = self.doc();
        if let Some((head, _)) = crate::page_views(&doc, cx) {
            head.update(cx, |h, cx| h.set_book(book, cx));
        }
        // ChapterEditor receives prose and catalogue events itself. Replacing it
        // here would destroy its selection and its author-only undo history.
        cx.notify();
    }

    fn reveal_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else {
            return;
        };
        if let Some(lines) = self.reveal.take() {
            let prose = editor.read(cx).editor().clone();
            prose.update(cx, |p, cx| {
                let doc = &p.book().chapters[0].doc;
                let line = dr_shell::nav::location::line_to_block(lines.start) as usize;
                let at = doc.line_start(line.min(doc.visible_lines().saturating_sub(1)));
                let end = lines
                    .end
                    .map(|end| {
                        let last = dr_shell::nav::location::line_to_block(end) as usize;
                        doc.line_start(last.min(doc.visible_lines().saturating_sub(1)))
                            + doc
                                .line(last.min(doc.visible_lines().saturating_sub(1)))
                                .chars
                    })
                    .unwrap_or(at);
                p.select(0, at..end.max(at), window, cx);
                p.hold_selection(cx);
            });
        }
    }
}

impl Focusable for BodyModule {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for BodyModule {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The shell may focus this wrapper before its asynchronous editor and
        // title exist. Do not queue prose focus over the new title's handoff.
        if self.focus.is_focused(window)
            && !crate::NewTitles::pending_entry(&self.host.entry, cx)
            && let Some(editor) = &self.editor
        {
            let prose = editor.read(cx).editor().clone();
            window.defer(cx, move |window, cx| {
                prose.focus_handle(cx).focus(window, cx)
            });
        }
        let body_id = format!("v3-body-{}-{}", self.host.entry, self.host.module.id);
        let body_dbg = body_id.clone();
        let least = if dr_ui::Theme::of(window, cx).touch() {
            PHONE_BODY_MIN
        } else {
            BODY_MIN
        };
        div()
            .id(SharedString::from(body_id))
            .debug_selector(move || body_dbg.clone())
            .track_focus(&self.focus)
            .when(self.host.module.config.in_book, |el| el.min_h(px(least)))
            .w_full()
            .min_w_0()
            // As tall as the paper it is given, if that is more.
            .flex()
            .flex_col()
            .flex_grow(1.0)
            .flex_shrink_0()
            .children(
                self.editor
                    .clone()
                    .map(|e| div().w_full().flex_none().child(e)),
            )
            .children(self.editor.as_ref().map(|_| {
                // The blank under the text is the page too: a click there
                // puts the caret at the text's end.
                let blank = format!("v3-body-blank-{}-{}", self.host.entry, self.host.module.id);
                let blank_dbg = blank.clone();
                div()
                    .id(SharedString::from(blank))
                    .debug_selector(move || blank_dbg.clone())
                    .w_full()
                    .flex_grow(1.0)
                    .cursor_text()
                    .on_click(cx.listener(|this, e: &ClickEvent, window, cx| {
                        let Some(editor) = &this.editor else {
                            return;
                        };
                        let prose = editor.read(cx).editor().clone();
                        prose.update(cx, |p, cx| {
                            if p.place_caret_at_point(e.position(), window, cx) && p.touch() {
                                // The keyboard may be away with the caret
                                // still here.
                                window.request_virtual_keyboard();
                            }
                        });
                    }))
            }))
            .children(self.awaited.as_ref().map(|(why, _)| {
                use dr_i18n::keys::k4_pages as k;
                let words = match why {
                    Awaited::Coming => k::BODY_COMING,
                    Awaited::Failed => k::BODY_FAILED,
                };
                div()
                    .debug_selector(|| "v3-body-awaited".into())
                    // Where the text will stand: the editor has the sheet's
                    // margin, and there is none yet.
                    .when(self.host.module.config.in_book, |el| {
                        el.px(px(dr_shell::workspace::editors::page_gutter(cx)))
                    })
                    .text_color(dr_ui::Theme::of(window, cx).palette.muted().solid())
                    .child(dr_shell::t(cx, words))
            }))
            .children(self.error.as_ref().map(|_| {
                div()
                    .when(self.host.module.config.in_book, |el| {
                        el.px(px(dr_shell::workspace::editors::page_gutter(cx)))
                    })
                    .child(dr_shell::t(cx, dr_i18n::keys::markdown_share::LOAD_FAILED))
                    .child(
                        dr_ui::components::Button::new(
                            "retry-body",
                            dr_shell::t(cx, dr_i18n::keys::markdown_share::RETRY),
                        )
                        .on_click(cx.listener(|v, _, window, cx| v.load(window, cx))),
                    )
            }))
    }
}

/// The relation layer's words (RL, `kernel-v5.md` §19).
pub(crate) fn relation_labels(cx: &App) -> dr_editor::assist::relate::RelationLabels {
    use dr_i18n::keys::v5_relations_prose as k;
    dr_editor::assist::relate::RelationLabels {
        create: dr_shell::t(cx, k::CREATE),
        confirm: dr_shell::t(cx, k::CONFIRM),
        cancel: dr_shell::t(cx, dr_i18n::keys::common::CANCEL),
        direction: dr_shell::t(cx, k::DIRECTION),
        other_entry: dr_shell::t(cx, k::OTHER_ENTRY),
        relation: dr_shell::t(cx, k::RELATION),
        change: dr_shell::t(cx, k::CHANGE),
        auto_link: dr_shell::t(cx, dr_i18n::keys::v3_levels::AUTO_LINK),
    }
}

/// A relation placed in the prose: the right column shows its row
/// (`dr_shell::actions::RevealRelationRow`, handled by the relations rail
/// on the workspace; with no rail nothing happens).
pub fn bind_relations<T: 'static>(
    assist: &Entity<dr_editor::assist::Assist>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Subscription {
    cx.subscribe_in(assist, window, move |_, _, event, window, cx| {
        if let dr_editor::assist::AssistEvent::RelationPlaced { row } = event {
            window.dispatch_action(
                Box::new(dr_shell::actions::RevealRelationRow { row: row.clone() }),
                cx,
            );
        }
    })
}

/// The G1 hosts consume v3 entity links directly until the shell registers module editors.
pub(crate) fn bind_links<T: 'static>(
    assist: &Entity<dr_editor::assist::Assist>,
    host: &dr_shell::pages::PageViewHost,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Subscription {
    let host = host.clone();
    let relations = bind_relations(assist, window, cx);
    // The link card's 「自动链接」 (`kernel-v5.md` §16): a refused write
    // says 「未能保存」. Held to the book as it is now: the page was given
    // its own when it opened, and against that one the switch worked once.
    let switch_host = host.clone();
    let switches = cx.subscribe_in(assist, window, move |_, _, event, _, cx| {
        if let dr_editor::assist::AssistEvent::AutoLink { entry, on } = event {
            let mut host = switch_host.clone();
            if let Some(ws) = host.workspace.upgrade() {
                let ws = ws.read(cx);
                if ws.book_id == host.book_id {
                    host.book = ws.book.clone();
                }
            }
            dr_shell::v3::page::set_auto_link(&host, entry, *on, false, cx);
        }
        if let dr_editor::assist::AssistEvent::RelationNotPlaced = event {
            let text = dr_shell::t(cx, dr_i18n::keys::common::SAVE_FAILED);
            switch_host
                .workspace
                .update(cx, |ws, cx| {
                    if ws.book_id == switch_host.book_id {
                        ws.toast_error(text, cx);
                    }
                })
                .ok();
        }
    });
    let relations = Subscription::join(relations, switches);
    let links = cx.subscribe_in(assist, window, move |_, _, event, window, cx| {
        let dr_editor::assist::AssistEvent::OpenLink { target, module, .. } = event else {
            return;
        };
        let target = match target.kind {
            dr_model::kind::EntityKind::Entry => {
                let id = target.id.clone();
                let Ok(id) = dr_model::id::EntryId::parse(&id) else {
                    return;
                };
                let Ok(module) = module
                    .as_deref()
                    .map(dr_model::id::ModuleId::parse)
                    .transpose()
                else {
                    return;
                };
                dr_shell::nav::Target::Entry { id, module }
            }
            dr_model::kind::EntityKind::Asset | dr_model::kind::EntityKind::Material => {
                let Ok(id) = dr_model::id::MediaItemId::parse(&target.id) else {
                    return;
                };
                dr_shell::nav::Target::Material(id)
            }
            _ => return,
        };
        let workspace = host.workspace.clone();
        window.defer(cx, move |_, cx| {
            workspace
                .update(cx, |ws, cx| {
                    ws.name_followed(&target, cx);
                    ws.open(target, dr_shell::nav::Open::PREVIEW, cx)
                })
                .ok();
        });
    });
    Subscription::join(links, relations)
}
