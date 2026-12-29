//! 全部项目's row of projects (author 2026-11-14; m01-shelf.md, 第五轮):
//! what drops from the top of a book's workspace when the button right of
//! the traffic lights is pressed, so another project is one click away
//! without going to 全部项目.
//!
//! - **Its head**: 「全部项目 ›」 on the left goes to 全部项目 (the page
//!   that was the bookshelf); 「新建项目」 and 「导入 ▾」 (a project file,
//!   Drifting 0.1) on the right.
//! - **One row of cards** that scrolls sideways: the open project first
//!   (the still selected glass), then the others by their last change.
//!   A card is its cover (the shelf's, smaller), its name and when it last
//!   changed. A click opens it.
//! - **A card held under the pointer opens sideways** (220 ms, as a hover
//!   card): its state, words, the last 30 days with 16 weeks of writing
//!   days, the target, storylines and elements; the cards after it make
//!   way. The row comes down with its first card (the open project) open
//!   so, as if the pointer rested on it (the author, 12-03). Pointing at
//!   another card moves the opening there at once; 260 ms after the
//!   pointer leaves the row the opening goes back to the first card. A
//!   card that would open past the row's edge scrolls into view, and the
//!   row takes no pointing until it has settled.
//!
//! - **With only a keyboard** (XPL-002): the row takes it as it drops, on
//!   the open project's card. ← and → go along the cards, Tab also to its
//!   head, Enter opens; Esc puts the row away and gives the keyboard back.
//!
//! The shell (`dr_shell::pages::set_projects`) mounts it at the window's
//! top: it comes down over the title row too, as one sheet, with the
//! traffic lights and the buttons beside them left on top. Esc, a press
//! below it, or the button again puts it away; it
//! reads the shelf's own data (`book.shelf`, M25's covers and writing days)
//! each time it drops.

use std::{collections::HashMap, rc::Rc};

use dr_i18n::{
    keys,
    number::{compact, grouped},
};
use dr_shell::strings::{tf, tp};
use dr_shell::{Settings, Workspace, t};
use dr_ui::{
    Theme,
    anim::{self, Tween},
    components::{
        Menu, MenuItem, MenuWidth, before_items,
        overlay::{self, Align, Place},
        paper, scroll_x,
    },
    fonts::{Role, weight},
    glass::{self, Kind as GlassKind, Mode, Spec, Tone},
    sand::{Icon, Readout},
    style::DrStyled,
    tokens::{Rgb, menu as m, motion, radius},
    walk,
};
use dr_view_shelf_art::ShelfCover;
use dr_workspace::WsEvent;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, ClickEvent, Context, ElementId, Entity, FocusHandle,
    Focusable as _, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Task, WeakEntity, Window, div,
    prelude::FluentBuilder as _, px,
};

use crate::art::{self, ShelfArt};
use crate::data::{ShelfBook, ShelfData, Status, is_template_store_event, progress};
use crate::format;
use crate::templates::NewProjectModal;
use crate::view::{ImportBook, ImportLegacyLibrary};

/// How fast the row may still slide, in px a second, for a finger to have
/// meant the card it comes down on: a card is some 300 px wide.
const CARD_CAUGHT: f32 = 700.0;

/// The whole sheet: the window's title row (the traffic lights and the
/// buttons beside them stay on top of it), then the row. It comes down
/// from the window's top edge as one piece, so nothing of the page shows
/// above it.
pub const SHEET_H: f32 = dr_shell::workspace::PROJECTS_H;
/// A card's cover (126 × 226 on the shelf, scaled).
const COVER_W: f32 = 80.0;
const COVER_H: f32 = 143.0;
/// How far a card opens sideways.
const MORE_W: f32 = 196.0;
/// The writing days an open card shows: 16 weeks.
const DAYS: usize = 16 * 7;

pub struct Projects {
    jobs: crate::jobs::Jobs,
    ws: WeakEntity<Workspace>,
    /// The shelf as last read; `None` until the first read lands.
    data: Option<Rc<ShelfData>>,
    art: Option<Rc<ShelfArt>>,
    task: Option<Task<()>>,
    art_task: Option<Task<()>>,
    /// Which drop of the row this view has shown (the workspace counts).
    seen: u64,
    /// The row coming down (0 → 1).
    drop: Tween,
    scroll: ScrollHandle,
    menu_open: bool,
    /// 「导入 ▾」, and its menu when the keyboard opened it.
    import_keys: FocusHandle,
    menu_keys: FocusHandle,
    /// The keyboard opened it and goes into it once it is drawn.
    to_menu: bool,
    import_bounds: Entity<Option<Bounds<Pixels>>>,
    /// The cards, by project, for the keyboard.
    cards: HashMap<String, FocusHandle>,
    /// The row dropped and its cards are still to come: the keyboard goes to
    /// the first of them.
    to_first: bool,
    /// The card the keyboard was on when the row was last drawn.
    on_card: Option<usize>,
    form: Option<Entity<NewProjectModal>>,
    _events: Option<dr_workspace::Subscription>,
    _store_events: Option<dr_store::LibrarySubscription>,
    stale: bool,
}

impl Projects {
    pub fn new(ws: WeakEntity<Workspace>, _: &mut Window, cx: &mut Context<Self>) -> Projects {
        let weak = cx.entity().downgrade();
        dr_shell::release::before_release(cx, move |cx| {
            weak.update(cx, |p, _| {
                p.task = None;
                p.art_task = None;
                p._events = None;
                p._store_events = None;
                p.jobs.drained()
            })
            .unwrap_or_else(|_| Box::pin(async { Ok(()) }))
        });
        Projects {
            jobs: Default::default(),
            ws,
            data: None,
            art: None,
            task: None,
            art_task: None,
            seen: 0,
            drop: Tween::still(1.0),
            scroll: ScrollHandle::new(),
            menu_open: false,
            import_keys: cx.focus_handle(),
            menu_keys: cx.focus_handle(),
            to_menu: false,
            import_bounds: cx.new(|_| None),
            cards: HashMap::new(),
            to_first: false,
            on_card: None,
            form: None,
            _events: None,
            _store_events: None,
            stale: true,
        }
    }

    pub fn data(&self) -> Option<&Rc<ShelfData>> {
        self.data.as_ref()
    }

    pub fn art(&self) -> Option<&Rc<ShelfArt>> {
        self.art.as_ref()
    }

    pub fn open_card(&self) -> Option<&str> {
        None
    }

    /// Scrolls `book`'s card into view immediately without animation (all
    /// cards are expanded by default, 2026-12-09).
    pub fn widen_immediately(&mut self, book: &str, cx: &mut Context<Self>) {
        self.drop = Tween::still(1.0);
        if let Some(index) = self.books(cx).iter().position(|b| b.id == book) {
            self.scroll.scroll_to_item(before_items(cx) + index);
        }
        cx.notify();
    }

    fn library(&self, cx: &App) -> Option<dr_workspace::Workspace> {
        if dr_shell::release::is_releasing(cx) {
            return None;
        }
        self.ws.upgrade().and_then(|ws| ws.read(cx).library.clone())
    }

    /// The book the window has open.
    fn current(&self, cx: &App) -> String {
        self.ws
            .upgrade()
            .map(|ws| ws.read(cx).book_id.clone())
            .unwrap_or_default()
    }

    /// The row dropped again: down from the top, the shelf read afresh,
    /// the first card open as the sheet comes down (one piece, no opening
    /// of its own).
    fn dropped(&mut self, window: &Window, cx: &mut Context<Self>) {
        let reduce = Theme::of(window, cx).reduce_motion;
        self.drop = Tween::still(0.0);
        self.drop
            .retarget_motion(1.0, anim::now(), motion::STRUCTURAL, reduce);
        self.menu_open = false;
        self.form = None;
        self.scroll.set_offset(gpui::point(px(0.0), px(0.0)));
        self.to_first = !dr_ui::touch::is_phone(cx);
        self.on_card = None;
        self.listen(cx);
        self.stale = true;
    }

    /// F3's bus while the row is up: a book or saved template changed, came or went.
    fn listen(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.library(cx) else {
            return;
        };
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        let tx_ws = tx.clone();
        self._events = Some(lib.subscribe(move |event| {
            let counts = match event {
                WsEvent::Book(_) | WsEvent::Stats(_) => true,
                WsEvent::SaveFailed(_)
                | WsEvent::SaveWaits(_)
                | WsEvent::Checkpoints(_)
                | WsEvent::Layout(_)
                | WsEvent::Rescued(_) => false,
                WsEvent::Removed(_) | WsEvent::Prose(_) => true,
                WsEvent::Local(change) => dr_workspace::is_text_index(change),
            };
            if counts {
                let _ = tx_ws.unbounded_send(());
            }
        }));
        self._store_events = Some(lib.library().subscribe(move |event| {
            if is_template_store_event(event) {
                let _ = tx.unbounded_send(());
            }
        }));
        cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while rx.next().await.is_some() {
                while rx.try_recv().is_ok() {}
                if this
                    .update(cx, |p, cx| {
                        p.stale = true;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// Reads the shelf, then its covers and writing days, off the main
    /// thread.
    fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.library(cx) else {
            return;
        };
        if self.task.is_some() {
            return;
        }
        self.stale = false;
        let lib = self.jobs.enter(lib);
        self.task = Some(cx.spawn(async move |this, cx| {
            let data = cx
                .background_executor()
                .spawn(async move { ShelfData::load(&lib) })
                .await;
            this.update(cx, |p, cx| {
                p.task = None;
                match data {
                    Ok(data) => {
                        if let Some(modal) = &p.form {
                            let tpls = data.templates.clone();
                            modal.update(cx, |m, cx| m.set_templates(tpls, cx));
                        }
                        p.data = Some(Rc::new(data));
                        p.load_art(cx);
                    }
                    Err(error) => log::warn!("the projects could not be read: {error}"),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn load_art(&mut self, cx: &mut Context<Self>) {
        let (Some(lib), Some(data)) = (self.library(cx), self.data.clone()) else {
            return;
        };
        let books: Vec<(String, String)> = data
            .books
            .iter()
            .map(|b| (b.id.clone(), b.name.clone()))
            .collect();
        let today = art::today(cx);
        let lib = self.jobs.enter(lib);
        self.art_task = Some(cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { ShelfArt::load(&lib, &books, &today) })
                .await;
            this.update(cx, |p, cx| {
                p.art_task = None;
                p.art = Some(Rc::new(ShelfArt::from_loaded(loaded)));
                cx.notify();
            })
            .ok();
        }));
    }

    /// The cards in their order: the open project, then by last change.
    fn books(&self, cx: &App) -> Vec<ShelfBook> {
        let Some(data) = &self.data else {
            return Vec::new();
        };
        let current = self.current(cx);
        let mut books = data.books.clone();
        if let Some(i) = books.iter().position(|b| b.id == current) {
            let book = books.remove(i);
            books.insert(0, book);
        }
        books
    }

    // The keyboard.

    /// The keyboard to the card `to` cards along from the one it is on, or
    /// to the first from anywhere else in the row. Its card comes into view.
    fn along(&mut self, to: isize, window: &mut Window, cx: &mut Context<Self>) {
        let books = self.books(cx);
        let Some(last) = books.len().checked_sub(1) else {
            return;
        };
        let index = match self.card_with_keyboard(&books, window) {
            Some(at) => at.saturating_add_signed(to).min(last),
            None => 0,
        };
        let card = self.card_focus(&books[index].id, cx);
        window.focus(&card, cx);
        cx.notify();
    }

    fn card_with_keyboard(&self, books: &[ShelfBook], window: &Window) -> Option<usize> {
        books.iter().position(|book| {
            self.cards
                .get(&book.id)
                .is_some_and(|card| card.is_focused(window))
        })
    }

    fn card_focus(&mut self, book: &str, cx: &mut Context<Self>) -> FocusHandle {
        self.cards
            .entry(book.to_owned())
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    /// Where the keyboard goes as the row is drawn: to the first card once
    /// the row dropped and has its cards, and into a menu it opened; a card it
    /// came to is brought into view.
    fn follow_keyboard(
        &mut self,
        books: &[ShelfBook],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.to_first
            && let Some(ws) = self.ws.upgrade()
        {
            // The workspace took it from the page under the row, for the row.
            let place = ws.read(cx).projects_focus();
            let lent = ws.focus_handle(cx).is_focused(window);
            let to = match books.first() {
                Some(first) if lent || place.is_focused(window) => {
                    self.to_first = false;
                    Some(self.card_focus(&first.id, cx))
                }
                None if lent => Some(place),
                _ => None,
            };
            if let Some(to) = to {
                window.defer(cx, move |window, cx| window.focus(&to, cx));
            }
        }
        if std::mem::take(&mut self.to_menu) {
            let menu = self.menu_keys.clone();
            window.defer(cx, move |window, cx| {
                window.focus(&menu, cx);
                walk::step(&menu, false, window, cx);
            });
        }
        let on_card = self.card_with_keyboard(books, window);
        if on_card != self.on_card {
            self.on_card = on_card;
            if let Some(index) = on_card
                && window.last_input_was_keyboard()
            {
                self.scroll.scroll_to_item(before_items(cx) + index);
            }
        }
    }

    /// 「导入 ▾」's menu, and out of it back to the button.
    fn set_menu(&mut self, open: bool, by_key: bool, cx: &mut Context<Self>) {
        self.menu_open = open;
        self.to_menu = open && by_key;
        cx.notify();
    }

    // Acting.

    fn open_book(&mut self, book: &str, window: &mut Window, cx: &mut Context<Self>) {
        let book = book.to_owned();
        self.ws
            .update(cx, |ws, cx| ws.open_book(&book, window, cx))
            .ok();
    }

    fn go_to_all_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ws
            .update(cx, |ws, cx| {
                ws.show_shelf(window, cx);
            })
            .ok();
    }

    fn put_away(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.ws
            .update(cx, |ws, cx| {
                ws.set_projects_open(false, window, cx);
            })
            .ok();
    }

    /// 「新建项目」: the same dialog as on 全部项目, holding the keyboard the
    /// same way (the open book's prose under it takes nothing; ↩ and ⌘↵
    /// create, ↩ once Tab went to a control presses that; Esc closes the dialog and leaves the row down). Closing it
    /// gives the keyboard back to where it was.
    fn start_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        let my_templates = self
            .data
            .as_ref()
            .map(|d| d.templates.clone())
            .unwrap_or_default();
        let jobs = self.jobs.clone();
        let ws = self.ws.clone();
        let created_this = cx.weak_entity();
        let closed_this = cx.weak_entity();
        let back = window.focused(cx).or_else(|| {
            self.ws
                .upgrade()
                .map(|ws| ws.read(cx).focus_handle().clone())
        });
        let modal = cx.new(|cx| {
            NewProjectModal::new(
                jobs,
                ws,
                my_templates,
                move |id, window, cx| {
                    let _ = created_this.update(cx, |p, cx| {
                        p.form = None;
                        p.open_book(&id, window, cx);
                        cx.notify();
                    });
                },
                move |window, cx| {
                    if let Some(back) = &back {
                        back.focus(window, cx);
                    }
                    let _ = closed_this.update(cx, |p, cx| {
                        p.form = None;
                        cx.notify();
                    });
                },
                cx,
            )
        });
        modal.focus_handle(cx).focus(window, cx);
        self.form = Some(modal);
        cx.notify();
    }

    /// The open 「新建项目」 dialog, for tests.
    pub fn new_project_dialog(&self) -> Option<Entity<NewProjectModal>> {
        self.form.clone()
    }

    fn import(&mut self, legacy: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        self.put_away(window, cx);
        if legacy {
            window.dispatch_action(Box::new(ImportLegacyLibrary), cx);
        } else {
            window.dispatch_action(Box::new(ImportBook), cx);
        }
    }
}

impl Render for Projects {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self
            .ws
            .upgrade()
            .map(|ws| ws.read(cx).projects_dropped)
            .unwrap_or(0);
        if shown != self.seen {
            self.seen = shown;
            self.dropped(window, cx);
        }
        if self.stale && self.task.is_none() {
            self.reload(cx);
        }
        let books = self.books(cx);
        let phone = dr_ui::touch::is_phone(cx);
        if !phone {
            self.follow_keyboard(&books, window, cx);
        }
        let walking = (!phone).then(walk::walking);
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let now = anim::now();
        // On a phone the shell moves the sheet: a finger may be on it.
        let down = if phone { 1.0 } else { self.drop.value(now) };
        anim::keep_going(!self.drop.settled(now), window);

        let head = head(self, window, cx);
        let current = self.current(cx);
        let mut row = scroll_x("projects-row", cx)
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(theme.density.page().card_gap))
            .px(px(18.0))
            .pt(px(2.0))
            .pb(px(14.0));
        for book in books {
            let keys = self.card_focus(&book.id, cx);
            row = row.child(card(
                self,
                &keys,
                book.clone(),
                book.id == current,
                1.0,
                window,
                cx,
            ));
        }
        let body = paper::flat_surface(
            p.desk,
            div()
                .relative()
                .top(px(-(1.0 - down) * SHEET_H))
                .h(px(SHEET_H))
                .w_full()
                .flex()
                .flex_col()
                .border_b(px(0.5))
                .border_color(p.hairline())
                .child(
                    div()
                        .flex_none()
                        .h(px(dr_shell::workspace::TITLEBAR_HEIGHT)),
                )
                .child(head)
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(row)
                        .child(dr_ui::touch::tapped_below(CARD_CAUGHT)),
                ),
        );
        let menu = self.menu_open.then(|| import_menu(self, window, cx));
        drop(walking);
        let form = self.form.clone();
        let sheet = div().id("projects-sheet").size_full().child(body);
        let place = self
            .ws
            .upgrade()
            .map(|ws| ws.read(cx).projects_focus())
            .filter(|_| !phone);
        let sheet = match place {
            Some(place) => {
                let entity = cx.entity();
                let sheet = sheet.on_key_down(move |e: &KeyDownEvent, window, cx| {
                    if e.keystroke.modifiers.modified() {
                        return;
                    }
                    let to = match e.keystroke.key.as_str() {
                        "left" => -1,
                        "right" => 1,
                        "home" => isize::MIN,
                        "end" => isize::MAX,
                        _ => return,
                    };
                    cx.stop_propagation();
                    entity.update(cx, |p, cx| p.along(to, window, cx));
                });
                walk::walk(sheet, &place).into_any_element()
            }
            None => sheet.into_any_element(),
        };
        div()
            .id("projects")
            .w_full()
            .h(px((SHEET_H * down).round()))
            .overflow_hidden()
            .occlude()
            .shadow(dr_ui::components::menu::float_shadow(p))
            .child(sheet)
            .children(menu)
            .children(form.map(|form| match phone {
                true => form.into_any_element(),
                false => walk::over(form).into_any_element(),
            }))
    }
}

/// 「全部项目 ›」, and 「新建项目」「导入 ▾」.
fn head(projects: &Projects, window: &mut Window, cx: &mut Context<Projects>) -> AnyElement {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let s = theme.scale;
    let entity = cx.entity();
    let link = |id: &'static str,
                selected: bool,
                keys: Option<&FocusHandle>,
                window: &mut Window,
                cx: &mut App| {
        let row = glass::glass_box(
            id,
            GlassKind::Hidden,
            Mode::default(),
            selected,
            Spec::new(Tone::Clear, radius::MENU_ROW),
            window,
            cx,
        );
        let (id, round) = (id.into(), radius::MENU_ROW);
        match keys {
            Some(keys) => walk::stop_as(row, keys, &id, round, selected, window, cx),
            None => walk::stop(row, &id, round, selected, window, cx),
        }
        .h(px(28.0))
        .px(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .rounded(px(radius::MENU_ROW))
        .cursor_pointer()
        .role(gpui::Role::Button)
        .font_role(Role::Ui)
        .type_px(s.secondary, s.line_body)
        .text_color(p.ink(2).solid())
    };
    let all = {
        let entity = entity.clone();
        link("projects-all", false, None, window, cx)
            .weight(weight::MEDIUM)
            .aria_label(t(cx, keys::all_projects::TITLE))
            .on_click(move |_, window, cx| {
                entity.update(cx, |p, cx| p.go_to_all_projects(window, cx))
            })
            .child(t(cx, keys::all_projects::TITLE))
            .child(dr_ui::sand::icon(
                Icon::ChevronRight,
                12.0,
                p.ink(3).solid(),
            ))
    };
    let new = {
        let entity = entity.clone();
        link("projects-new", projects.form.is_some(), None, window, cx)
            .debug_selector(|| "projects-new".into())
            .aria_label(t(cx, keys::all_projects::NEW_PROJECT))
            .on_click(move |_, window, cx| entity.update(cx, |p, cx| p.start_create(window, cx)))
            .child(dr_ui::sand::icon(Icon::Plus, 14.0, p.ink(3).solid()))
            .child(t(cx, keys::all_projects::NEW_PROJECT))
    };
    let import = {
        let entity = entity.clone();
        let keys = Some(&projects.import_keys);
        link("projects-import", projects.menu_open, keys, window, cx)
            .debug_selector(|| "projects-import".into())
            .aria_label(t(cx, keys::user_menu::IMPORT))
            .on_click(move |e, _, cx| {
                let by_key = matches!(e, ClickEvent::Keyboard(_));
                entity.update(cx, |p, cx| p.set_menu(!p.menu_open, by_key, cx))
            })
            .child(overlay::probe(projects.import_bounds.clone()))
            .child(dr_ui::sand::icon(Icon::ArrowIn, 14.0, p.ink(3).solid()))
            .child(t(cx, keys::user_menu::IMPORT))
            .child(dr_ui::sand::icon(Icon::ChevronDown, 11.0, p.ink(3).solid()))
    };
    div()
        .flex_none()
        .h(px(42.0))
        .px(px(12.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(all)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(new)
                .child(import),
        )
        .into_any_element()
}

/// One project: its cover, name and last change; opened sideways, the rest.
fn card(
    projects: &Projects,
    keys: &FocusHandle,
    book: ShelfBook,
    current: bool,
    open: f32,
    window: &mut Window,
    cx: &mut Context<Projects>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let s = theme.scale;
    let now = format::now_ms();
    let title: SharedString = if book.name.trim().is_empty() {
        t(cx, keys::project_picker::desk::UNTITLED)
    } else {
        book.name.clone().into()
    };
    let entity = cx.entity();
    let id = book.id.clone();
    let cover = div()
        .flex_none()
        .w(px(COVER_W))
        .h(px(COVER_H))
        .rounded(px(2.0))
        .overflow_hidden()
        .bg(p.page.solid())
        .when_some(
            projects.art.as_ref().and_then(|a| a.books.get(&book.id)),
            |el, drawn| {
                el.child(
                    ShelfCover::new(
                        ElementId::Name(format!("projects-cover-{}", book.id).into()),
                        book.id.clone(),
                        art::cover_style(cx),
                        drawn.cover.clone(),
                    )
                    .size(COVER_W, COVER_H),
                )
            },
        );
    let lead = if book.has_book {
        div()
            .flex_none()
            .w(px(COVER_W))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(cover)
            .child(
                div()
                    .h(px(s.line_body * 2.0))
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(1).solid())
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(dr_ui::text::wrapped(title.clone())),
            )
            .child(
                div()
                    .mt(px(-6.0))
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(4).solid())
                    .whitespace_nowrap()
                    .children(book.edited_ms.map(|at| format::ago(at, now, cx))),
            )
    } else {
        let locale = Settings::locale(cx);
        let book_id = book.id.clone();
        div()
            .flex_none()
            .w(px(COVER_W))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(cover)
            .child(
                div()
                    .mt(px(4.0))
                    .h(px(s.line_body))
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(1).solid())
                    .line_clamp(1)
                    .text_ellipsis()
                    .child(dr_ui::text::wrapped(title.clone())),
            )
            .child(
                div()
                    .id(ElementId::Name(
                        format!("projects-entry-count-{}", book.id).into(),
                    ))
                    .debug_selector(move || format!("projects-entry-count-{book_id}"))
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.micro, s.line_micro)
                    .text_color(p.ink(3).solid())
                    .whitespace_nowrap()
                    .child(tp(
                        cx,
                        keys::k4_book::ENTRY_COUNT,
                        book.entry_count as u64,
                        &[("count", &grouped(book.entry_count as u64, locale))],
                    )),
            )
            .child(
                div()
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.micro, s.line_micro)
                    .text_color(p.ink(4).solid())
                    .whitespace_nowrap()
                    .children(book.edited_ms.map(|at| format::ago(at, now, cx))),
            )
    };
    let more = (open > 0.0).then(|| {
        div()
            .flex_none()
            .w(px(MORE_W * open))
            .overflow_hidden()
            .child(more(projects, &book, open, window, cx))
    });
    let card_id = ElementId::Name(format!("projects-card-{}", book.id).into());
    let glass = glass::glass_box(
        card_id.clone(),
        GlassKind::Hidden,
        Mode::default(),
        current,
        Spec::new(Tone::Clear, radius::SM),
        window,
        cx,
    );
    let glass = walk::stop_as(glass, keys, &card_id, radius::SM, current, window, cx)
        .flex_none()
        .p(px(6.0))
        .flex()
        .flex_row()
        .cursor_pointer()
        .role(gpui::Role::Button)
        .aria_label(tf(
            cx,
            keys::project_picker::desk::OPEN,
            &[("name", &title)],
        ))
        .debug_selector({
            let id = book.id.clone();
            move || format!("projects-card-{id}")
        })
        .on_click(move |_, window, cx| entity.update(cx, |p, cx| p.open_book(&id, window, cx)))
        .child(lead)
        .children(more);
    div()
        .id(ElementId::Name(
            format!("projects-card-place-{}", book.id).into(),
        ))
        .flex_none()
        .child(glass)
        .into_any_element()
}

/// A card's figures, as the shelf card has them, and its last 16 weeks (or
/// its entry count and recently modified entries when `成书` is off).
fn more(
    projects: &Projects,
    book: &ShelfBook,
    open: f32,
    window: &mut Window,
    cx: &mut Context<Projects>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let s = theme.scale;
    let locale = Settings::locale(cx);
    let now = format::now_ms();
    let (status_key, status_ink) = match Status::of(book.edited_ms, now) {
        Status::Writing => (keys::project_picker::status::WRITING, p.ink(2)),
        Status::Draft => (keys::project_picker::status::DRAFT, p.ink(3)),
        Status::Paused => (keys::project_picker::status::PAUSED, p.ink(4)),
    };
    let index = |text: SharedString, ink: Rgb| {
        div()
            .font_role(Role::Index)
            .tabular_nums()
            .type_px(s.caption, s.line_caption)
            .text_color(ink.solid())
            .whitespace_nowrap()
            .child(text)
    };
    if !book.has_book {
        let recent_list = (!book.recent_entries.is_empty()).then(|| {
            let book_id = book.id.clone();
            let mut rows = div()
                .id(ElementId::Name(
                    format!("projects-recent-entries-{}", book.id).into(),
                ))
                .debug_selector(move || format!("projects-recent-entries-{book_id}"))
                .mt(px(2.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(index(t(cx, keys::all_projects::RECENT_ENTRIES), p.ink(4)));
            for item in &book.recent_entries {
                let entry_title: SharedString = if item.title.trim().is_empty() {
                    t(cx, keys::k4_book::UNTITLED_ENTRY)
                } else {
                    item.title.clone().into()
                };
                rows = rows.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_baseline()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_role(Role::Ui)
                                .type_px(s.caption, s.caption * 1.35)
                                .text_color(p.ink(2).solid())
                                .truncate()
                                .child(entry_title),
                        )
                        .when_some(item.edited_ms, |el, at| {
                            el.child(
                                div()
                                    .flex_none()
                                    .font_role(Role::Index)
                                    .tabular_nums()
                                    .type_px(s.micro, s.line_micro)
                                    .text_color(p.ink(4).solid())
                                    .child(format::ago(at, now, cx)),
                            )
                        }),
                );
            }
            rows
        });
        return div()
            .w(px(MORE_W))
            .pl(px(14.0))
            .pr(px(4.0))
            .pt(px(2.0))
            .flex()
            .flex_col()
            .gap(px(7.0))
            .opacity(((open - 0.3) / 0.7).clamp(0.0, 1.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .gap(px(8.0))
                    .child(index(t(cx, status_key), status_ink))
                    .children(
                        book.edited_ms
                            .map(|at| index(format::ago(at, now, cx), p.ink(4))),
                    ),
            )
            .child(
                div()
                    .font_role(Role::Structure)
                    .weight(weight::BOLD)
                    .tabular_nums()
                    .type_px(s.title, s.line_title)
                    .text_color(p.ink(1).solid())
                    .child(tp(
                        cx,
                        keys::k4_book::ENTRY_COUNT,
                        book.entry_count as u64,
                        &[("count", &grouped(book.entry_count as u64, locale))],
                    )),
            )
            .children(recent_list)
            .into_any_element();
    }
    let pair = |label: SharedString, value: SharedString| {
        div()
            .flex()
            .flex_row()
            .justify_between()
            .gap(px(8.0))
            .child(index(label, p.ink(4)))
            .child(index(value, p.ink(2)))
    };
    let words = book
        .words
        .map(|n| compact(n, locale))
        .unwrap_or_else(|| t(cx, keys::workspace_word_tally::COUNTING).to_string());
    let recent = projects
        .art
        .as_ref()
        .map(|a| a.year.recent(&book.id, DAYS))
        .unwrap_or_default();
    let last30: u64 = recent.iter().rev().take(30).sum();
    let unit = t(cx, keys::project_picker::desk::WORDS_UNIT);
    let progress_row = book
        .words
        .and_then(|w| progress(w, book.word_target))
        .map(|value| {
            let target = book.word_target.unwrap_or(0).max(0) as u64;
            let book_id = book.id.clone();
            div()
                .id(ElementId::Name(
                    format!("projects-progress-wrap-{}", book.id).into(),
                ))
                .debug_selector(move || format!("projects-progress-wrap-{book_id}"))
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(index(
                    tf(
                        cx,
                        keys::project_picker::desk::GOAL,
                        &[
                            ("pct", &((value * 100.0).round() as u32)),
                            ("target", &compact(target, locale)),
                        ],
                    ),
                    p.ink(3),
                ))
                .child(
                    Readout::new(
                        ElementId::Name(format!("projects-progress-{}", book.id).into()),
                        value,
                    )
                    .color(p.ink(2)),
                )
        });
    let counts = format!(
        "{} {} · {} {}",
        grouped(book.storylines as u64, locale),
        tp(
            cx,
            keys::project_picker::desk::STORYLINES_UNIT,
            book.storylines as u64,
            &[]
        ),
        grouped(book.elements as u64, locale),
        tp(
            cx,
            keys::project_picker::desk::ELEMENTS_UNIT,
            book.elements as u64,
            &[]
        ),
    );
    let words_id = book.id.clone();
    let heat_id = book.id.clone();
    div()
        .w(px(MORE_W))
        .pl(px(14.0))
        .pr(px(4.0))
        .pt(px(2.0))
        .flex()
        .flex_col()
        .gap(px(7.0))
        .opacity(((open - 0.3) / 0.7).clamp(0.0, 1.0))
        .child(index(t(cx, status_key), status_ink))
        .child(
            div()
                .id(ElementId::Name(
                    format!("projects-words-{}", book.id).into(),
                ))
                .debug_selector(move || format!("projects-words-{words_id}"))
                .flex()
                .flex_row()
                .items_baseline()
                .gap(px(4.0))
                .child(
                    div()
                        .font_role(Role::Structure)
                        .weight(weight::BOLD)
                        .tabular_nums()
                        .type_px(s.title + 2.0, s.line_title)
                        .text_color(p.ink(1).solid())
                        .child(words),
                )
                .child(index(unit.clone(), p.ink(4))),
        )
        .child(pair(
            t(cx, keys::project_picker::desk::RECENT),
            if last30 > 0 {
                format!("+{} {unit}", grouped(last30, locale)).into()
            } else {
                "—".into()
            },
        ))
        .child(
            div()
                .id(ElementId::Name(format!("projects-heat-{}", book.id).into()))
                .debug_selector(move || format!("projects-heat-{heat_id}"))
                .child(heat(&recent, art::book_color(&book.id, p), p)),
        )
        .children(progress_row)
        .child(index(counts.into(), p.ink(4)))
        .into_any_element()
}

/// The last 16 weeks of writing days: a dot of the book's colour where
/// there were words (deeper for more), a speck of ink where there were none.
fn heat(days: &[u64], color: Rgb, p: &dr_ui::tokens::color::Palette) -> AnyElement {
    let max = days.iter().copied().max().unwrap_or(0).max(1) as f32;
    let start = days.len().saturating_sub(DAYS);
    let days = &days[start..];
    let mut grid = div().flex().flex_row().gap(px(2.0));
    for week in days.chunks(7) {
        let mut column = div().flex().flex_col().gap(px(2.0));
        for &words in week {
            column = column.child(if words > 0 {
                let strength = 0.3 + 0.6 * (words as f32 / max).sqrt();
                div()
                    .size(px(6.0))
                    .rounded(px(1.5))
                    .bg(p.sand_on(color, p.desk).alpha(strength * p.pigment))
            } else {
                div()
                    .size(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(px(2.0)).rounded_full().bg(p.ink(6).solid()))
            });
        }
        grid = grid.child(column);
    }
    grid.into_any_element()
}

/// 「导入 ▾」's menu: a project file, or a Drifting 0.1 library.
fn import_menu(projects: &Projects, window: &mut Window, cx: &mut Context<Projects>) -> AnyElement {
    let anchor = *projects.import_bounds.read(cx);
    let entity = cx.entity();
    // Esc closes the menu alone, and the keyboard goes back to its button.
    let shut = cx.entity();
    let escape = overlay::escape(
        "projects-import-escape",
        window,
        cx,
        move |_, window, cx| {
            shut.update(cx, |p, cx| {
                let within = p.menu_keys.contains_focused(window, cx);
                p.set_menu(false, false, cx);
                if within {
                    window.focus(&p.import_keys, cx);
                }
            })
        },
    );
    let pick = move |legacy: bool| {
        let entity = entity.clone();
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
            entity.update(cx, |p, cx| p.import(legacy, window, cx))
        }
    };
    let menu = Menu::new("projects-import-menu")
        .width(MenuWidth::Wide)
        .item(
            MenuItem::new(
                "projects-import-file",
                Icon::ArrowIn,
                t(cx, keys::all_projects::IMPORT_FILE),
            )
            .on_click(pick(false)),
        );
    // A phone never had the 0.1 client.
    let menu = if dr_ui::touch::is_phone(cx) {
        menu
    } else {
        menu.item(
            MenuItem::new(
                "projects-import-legacy",
                Icon::GateIn,
                t(cx, keys::all_projects::IMPORT_LEGACY),
            )
            .on_click(pick(true)),
        )
    };
    let place = match anchor {
        Some(rect) => Place::Rect {
            rect,
            align: Align::End,
            gap: m::HOVER_CARD_GAP,
        },
        None => Place::Center,
    };
    let keys = projects.menu_keys.clone();
    let menu = div()
        .id("projects-import-keys")
        .on_key_down(move |e: &KeyDownEvent, window, cx| {
            let back = match e.keystroke.key.as_str() {
                "up" => true,
                "down" => false,
                _ => return,
            };
            if !e.keystroke.modifiers.modified() {
                cx.stop_propagation();
                walk::step(&keys, back, window, cx);
            }
        })
        .child(menu)
        .child(escape);
    let menu = if dr_ui::touch::is_phone(cx) {
        menu.into_any_element()
    } else {
        walk::walk(menu, &projects.menu_keys).into_any_element()
    };
    overlay::float_in_dialog(place, menu).into_any_element()
}
