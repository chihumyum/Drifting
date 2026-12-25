//! A phone's pages over the workspace: the project's structure, one of its
//! levels, a template, a module's workbench.
//!
//! On a desktop these are a filled column, the panel floating over it and
//! papers of their own. A phone has one paper and no room beside it, so each
//! lies over the whole window (`dr_ui::touch::Page`), one opened from another
//! over that one, and the way back takes the top one away. The papers under
//! them stay as they were and nothing about these pages is kept.

use std::rc::Rc;

use dr_model::id::CustomModuleId;
use gpui::{AnyView, App, AppContext as _, Context, Window};

use super::Workspace;
use crate::{
    book::Book,
    nav::Target,
    pages::{PageViewHost, RunRow},
    v3::{
        self, CompactTemplate, Rendered,
        template_structure::phone::{LevelPage, StructurePage},
    },
};

/// One of the pages.
#[derive(Clone, Debug, PartialEq)]
pub enum Over {
    Structure,
    /// An entry that is a level or takes entries from elsewhere, by its id.
    Level(String),
    /// A template by its id; `None` is a new one, stored once the author
    /// changes something in it.
    Template(Option<String>),
    Module(CustomModuleId),
}

impl Over {
    /// The page a phone opens for `target` instead of a paper of its own.
    fn of(target: &Target) -> Option<Over> {
        match target {
            Target::Template(id) => Some(Over::Template(Some(id.to_string()))),
            Target::Module(id) => Some(Over::Module(id.clone())),
            _ => None,
        }
    }

    /// Whether what it shows is still in `book`.
    fn lives(&self, book: &Book) -> bool {
        let Some(v) = book.v3() else {
            return false;
        };
        match self {
            Over::Structure | Over::Template(None) | Over::Module(_) => true,
            Over::Level(id) => v.entry(id).is_some(),
            Over::Template(Some(id)) => v.template(id).is_some(),
        }
    }
}

struct Laid {
    page: Over,
    serial: u64,
    /// What it shows was in a book already read: gone from one, it closes.
    /// A template just stored is in the next.
    seen: bool,
    content: Rendered,
}

#[derive(Default)]
pub(super) struct Overs {
    laid: Vec<Laid>,
    /// Asked for where there was no window to make it in.
    wanted: Option<Over>,
    serial: u64,
    /// The book the pages last heard of.
    book: Option<Rc<Book>>,
}

impl Workspace {
    /// The pages over the workspace, the top one last (tests, the bridge).
    pub fn overs(&self) -> impl Iterator<Item = &Over> {
        self.overs.laid.iter().map(|l| &l.page)
    }

    pub fn has_over(&self) -> bool {
        !self.overs.laid.is_empty() || self.overs.wanted.is_some()
    }

    /// Whether a module's workbench is the page on top: the Agent's
    /// conversation is on screen under its preview.
    pub(super) fn bench_on_top(&self) -> bool {
        matches!(
            self.overs.laid.last(),
            Some(Laid {
                page: Over::Module(_),
                ..
            })
        )
    }

    /// Whether the page on top shows `target`.
    pub(super) fn is_over_on_top(&self, target: &Target) -> bool {
        let top = self.overs.laid.last().map(|l| &l.page);
        top.is_some() && top == Over::of(target).as_ref()
    }

    /// Lays `page` over the window. Does nothing off a phone.
    pub fn lay_over(&mut self, page: Over, cx: &mut Context<Self>) {
        let on_top = self.overs.laid.last().map(|l| &l.page);
        if !self.phone.on || self.overs.wanted.is_some() || on_top == Some(&page) {
            return;
        }
        self.overs.wanted = Some(page);
        cx.notify();
    }

    /// On a phone, opens `target` as a page over the workspace if it is one
    /// of these; whether it was.
    pub(super) fn open_over(&mut self, target: &Target, cx: &mut Context<Self>) -> bool {
        if !self.phone.on {
            return false;
        }
        match Over::of(target) {
            Some(page) => {
                self.lay_over(page, cx);
                true
            }
            None => {
                self.clear_overs(cx);
                false
            }
        }
    }

    /// Esc, the system's way back: the top page goes, and what it holds is
    /// stored.
    /// Whether there was one.
    pub fn over_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(top) = self.overs.laid.pop() else {
            return false;
        };
        leave(top, cx);
        self.focus.focus(window, cx);
        cx.notify();
        true
    }

    /// One page's own way back: that page goes, whatever came over it since.
    fn close_over(&mut self, serial: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.overs.laid.iter().position(|l| l.serial == serial) else {
            return;
        };
        leave(self.overs.laid.remove(at), cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Every page goes, each storing what it holds.
    pub(super) fn clear_overs(&mut self, cx: &mut Context<Self>) {
        self.overs.wanted = None;
        while let Some(top) = self.overs.laid.pop() {
            leave(top, cx);
        }
    }

    /// What `target` names is gone: a page showing it closes.
    pub fn forget_over(&mut self, target: &Target, cx: &mut Context<Self>) {
        if let Some(page) = Over::of(target) {
            let laid = std::mem::take(&mut self.overs.laid);
            for l in laid {
                if l.page == page {
                    leave(l, cx);
                } else {
                    self.overs.laid.push(l);
                }
            }
            cx.notify();
        }
    }

    /// Makes the page asked for, and tells the others of a new book.
    pub(super) fn ensure_overs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_over() {
            return;
        }
        let Some(library) = self.library.clone().filter(|_| !self.book.is_empty()) else {
            return;
        };
        let known = self
            .overs
            .book
            .as_ref()
            .is_some_and(|b| Rc::ptr_eq(b, &self.book));
        if !known {
            let book = self.book.clone();
            self.overs.laid.retain_mut(|l| {
                let lives = l.page.lives(&book);
                let stays = lives || !l.seen;
                l.seen |= lives;
                stays
            });
            for laid in &self.overs.laid {
                if let Some(refresh) = &laid.content.refresh {
                    refresh(book.clone(), cx);
                }
            }
            self.overs.book = Some(book);
        }
        let Some(page) = self.overs.wanted.take() else {
            return;
        };
        let host = PageViewHost {
            workspace: cx.weak_entity(),
            library,
            book_id: self.book_id.clone(),
            book: self.book.clone(),
        };
        self.overs.serial += 1;
        let serial = self.overs.serial;
        if let Some(content) = make(&page, serial, host, window, cx) {
            self.focus.focus(window, cx);
            self.overs.laid.push(Laid {
                page,
                serial,
                seen: true,
                content,
            });
        }
    }

    /// The pages' views, the lowest first.
    pub(super) fn over_views(&self) -> Vec<AnyView> {
        self.overs
            .laid
            .iter()
            .map(|l| l.content.view.clone())
            .collect()
    }
}

fn leave(laid: Laid, cx: &mut App) {
    if let Some(leave) = &laid.content.leave {
        leave(cx);
    }
}

fn make(
    page: &Over,
    serial: u64,
    host: PageViewHost,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<Rendered> {
    if !page.lives(&host.book) {
        return None;
    }
    let ws = cx.weak_entity();
    let close: RunRow = {
        let ws = ws.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            ws.update(cx, |ws, cx| ws.close_over(serial, window, cx))
                .ok();
        })
    };
    match page {
        Over::Structure => {
            let view = cx.new(|_| StructurePage::new(host, close));
            let weak = view.downgrade();
            Some(Rendered::new(view).on_refresh(move |book, cx| {
                weak.update(cx, |page, cx| page.refresh(book, cx)).ok();
            }))
        }
        Over::Level(id) => {
            let view = cx.new(|_| LevelPage::new(host, id.clone(), close));
            let weak = view.downgrade();
            Some(Rendered::new(view).on_refresh(move |book, cx| {
                weak.update(cx, |page, cx| page.refresh(book, cx)).ok();
            }))
        }
        Over::Template(id) => v3::compact_template_editor(
            CompactTemplate {
                page: host,
                template: id.clone(),
                full: Rc::new(|_, _, _| ()),
                close,
                // The new one is stored: the page is that template's now.
                created: Rc::new(move |id, cx| {
                    ws.update(cx, |ws, _| {
                        if let Some(laid) = ws.overs.laid.iter_mut().find(|l| l.serial == serial) {
                            laid.page = Over::Template(Some(id));
                            laid.seen = false;
                        }
                    })
                    .ok();
                }),
            },
            window,
            cx,
        ),
        Over::Module(id) => {
            crate::pages::phone_page_for(&Target::Module(id.clone()), host, close, window, cx)
        }
    }
}
