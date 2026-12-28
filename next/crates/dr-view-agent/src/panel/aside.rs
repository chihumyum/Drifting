//! The filled panel's right column: one row of tabs, 「引用」 (what the
//! conversation points at) and 「上下文」 (what fills the model's context),
//! then whatever the author opened there, each with its × ([`super::opened`]:
//! entries, files, drafts, side chats), and 「＋」 at the row's end
//! ([`super::plus`]). It stands beside the conversation, never over it; its
//! left edge drags its width.
use super::*;
use std::rc::Rc;

use dr_i18n::keys::agent_aside as ka;
use dr_ui::components::{
    DEFAULT_WIDTH_RATIO, SHEET_MIN_WIDTH, SectionHeader, Segmented, column_edge, scroll_x,
};

use super::opened::{Opened, What};
use crate::references::{self, Kind, Row, Section, Subject};

/// Whether the author keeps the column open in this book, and how wide with
/// lists and with a page in it (the book's memory).
const MEMORY: &str = "agent.aside";
const MEMORY_WIDTH: &str = "agent.aside_width";
const MEMORY_PAGE_WIDTH: &str = "agent.aside_page_width";
/// Below this the filled panel has no room for the history.
const HISTORY_MIN: f32 = 640.0;
/// The conversation beside the right column, with the history still shown.
const HISTORY_BESIDE: f32 = 760.0;
/// The column's own least width, and with a page in it.
const ASIDE_MIN: f32 = 280.0;
const PAGE_MIN: f32 = 400.0;
/// The column's width until the author drags it.
const ASIDE_WIDTH: f32 = 340.0;
/// What the author's drag leaves of the conversation.
const CHAT_MIN: f32 = 320.0;
/// The conversation's own lines are never longer than this.
pub(super) const READING: f32 = 760.0;
/// How much of an opened thing's name its tab shows.
const TAB_NAME: usize = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    References,
    Context,
    /// Something the author opened, by its serial.
    Opened(u64),
}

/// The tabs that are always there.
const TABS: [Tab; 2] = [Tab::References, Tab::Context];

/// The columns of a filled panel `width` wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Columns {
    pub history: bool,
    pub aside: Option<f32>,
}

/// How wide the column is: `kept` is the author's drag, `page` whether a
/// page is open in it.
fn aside_width(width: f32, kept: Option<f32>, page: bool) -> f32 {
    let (least, usual) = if page {
        (PAGE_MIN, (width * DEFAULT_WIDTH_RATIO).max(SHEET_MIN_WIDTH))
    } else {
        (ASIDE_MIN, ASIDE_WIDTH)
    };
    let most = (width - CHAT_MIN).max(ASIDE_MIN);
    kept.unwrap_or(usual).max(least).min(most)
}

/// `open`: the author's choice, if any was made.
pub(super) fn columns(width: f32, open: Option<bool>, kept: Option<f32>, page: bool) -> Columns {
    let aside = aside_width(width, kept, page);
    let both = width - aside >= HISTORY_BESIDE;
    // Open by itself where all three have room; not by how wide the author
    // drags it or what is open in it.
    let open = open.unwrap_or(width - ASIDE_WIDTH >= HISTORY_BESIDE);
    Columns {
        history: if open { both } else { width >= HISTORY_MIN },
        aside: open.then_some(aside),
    }
}

/// What the rows were read from; anything else and they are read again.
#[derive(Clone, PartialEq)]
pub(super) struct ReadFrom {
    conversation: ConversationId,
    entries: usize,
    changes: usize,
    book: usize,
}

pub(super) struct Aside {
    pub tab: Tab,
    /// What the author opened, in the order of the tabs.
    pub opened: Vec<Opened>,
    pub serial: u64,
    /// The column was opened by something that opened in it, not by the
    /// author: it closes with the last of them.
    pub lent: bool,
    /// The width under the author's drag, kept when it ends.
    dragged: Option<f32>,
    keep_width: Option<Task<()>>,
    /// The tabs scroll sideways when they are too many.
    strip: ScrollHandle,
    /// The conversation's drafts, oldest first.
    pub drafts: Rc<Vec<dr_agent::drafts::Draft>>,
    /// The draft open in the transcript's place, where there is no column.
    pub draft: Option<String>,
    pub selection: TextSelection,
    pub save_menu: bool,
    pub saving: bool,
    pub rows: Option<Rc<Vec<Row>>>,
    pub read: Option<ReadFrom>,
    reading: bool,
}

impl Aside {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            tab: Tab::default(),
            opened: Vec::new(),
            serial: 0,
            lent: false,
            dragged: None,
            keep_width: None,
            strip: ScrollHandle::new(),
            drafts: Rc::default(),
            draft: None,
            selection: TextSelection::new(cx.focus_handle()),
            save_menu: false,
            saving: false,
            rows: None,
            read: None,
            reading: false,
        }
    }

    /// Another conversation is shown: its drafts and references are not
    /// this one's.
    pub(super) fn leave(&mut self) {
        self.drafts = Rc::default();
        self.draft = None;
        self.selection.clear();
        self.save_menu = false;
        self.rows = None;
        self.read = None;
    }

    /// 「引用」 read with the conversation itself.
    pub(super) fn keep_rows(&mut self, from: ReadFrom, rows: Vec<Row>) {
        self.read = Some(from);
        self.rows = Some(Rc::new(rows));
    }

    pub(super) fn settled(&self) -> bool {
        !self.reading && !self.saving
    }
}

impl AgentPanel {
    fn memory_of(&self, key: &str, cx: &App) -> Option<serde_json::Value> {
        self.ws
            .upgrade()
            .and_then(|ws| ws.read(cx).book_memory(key).cloned())
    }

    /// The columns now; `None` where the panel does not fill the workspace.
    pub(super) fn columns(&self, cx: &App) -> Option<Columns> {
        let width = self.fill_width?;
        if self.old.is_open() {
            return None;
        }
        let open = if self.aside.lent {
            Some(true)
        } else {
            self.memory_of(MEMORY, cx).and_then(|v| v.as_bool())
        };
        let page = self.has_page();
        let kept = self.aside.dragged.or_else(|| {
            self.memory_of(width_memory(page), cx)
                .and_then(|v| v.as_f64())
                .map(|v| v as f32)
        });
        Some(columns(width, open, kept, page))
    }

    pub fn aside_shown(&self, cx: &App) -> bool {
        self.columns(cx).is_some_and(|c| c.aside.is_some())
    }

    pub fn aside_tab(&self) -> Tab {
        self.aside.tab
    }

    /// The tabs the author opened, by serial and name.
    pub fn opened_tabs(&self, cx: &App) -> Vec<(u64, SharedString)> {
        self.aside
            .opened
            .iter()
            .map(|o| (o.serial, self.opened_name(&o.what, cx)))
            .collect()
    }

    /// The rows of 「引用」 as last read.
    pub fn reference_rows(&self) -> Option<&[Row]> {
        self.aside.rows.as_ref().map(|rows| rows.as_slice())
    }

    /// The side chat in the tab shown, or the last one opened.
    pub fn side_chat(&self) -> Option<&Entity<AgentPanel>> {
        let side = |o: &&Opened| matches!(o.what, What::Side(_));
        let opened = self
            .opened_now()
            .filter(side)
            .or_else(|| self.aside.opened.iter().rev().find(side))?;
        match &opened.what {
            What::Side(side) => Some(side),
            _ => None,
        }
    }

    fn keep_aside(&mut self, open: bool, cx: &mut Context<Self>) {
        self.aside.lent = false;
        if let Some(ws) = self.ws.upgrade() {
            ws.update(cx, |ws, cx| ws.set_book_memory(MEMORY, json!(open), cx));
        }
        cx.notify();
    }

    /// The head's button.
    pub fn toggle_aside(&mut self, cx: &mut Context<Self>) {
        let open = !self.aside_shown(cx);
        self.keep_aside(open, cx);
    }

    /// Shows `tab`, opening the column.
    pub fn show_aside(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.aside.tab = tab;
        self.aside.save_menu = false;
        self.aside.selection.clear();
        if self.aside.lent || !self.aside_shown(cx) {
            self.keep_aside(true, cx);
        }
        cx.notify();
    }

    /// The author drags the column's left edge: it is `width` wide.
    pub fn drag_aside(&mut self, width: f32, cx: &mut Context<Self>) {
        let Some(total) = self.fill_width else {
            return;
        };
        let page = self.has_page();
        let width = aside_width(total, Some(width), page).round();
        if self.aside.dragged == Some(width) {
            return;
        }
        self.aside.dragged = Some(width);
        // Kept once the hand rests, not at every step.
        self.aside.keep_width = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.aside.dragged = None;
                if let Some(ws) = panel.ws.upgrade() {
                    ws.update(cx, |ws, cx| {
                        ws.set_book_memory(width_memory(page), json!(width), cx)
                    });
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The conversation has a turn to hang a side chat on.
    pub(super) fn has_turns(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|s| !s.messages.is_empty() || !s.runs.is_empty())
    }

    /// A side chat hangs on an ordinary conversation, not on another.
    pub(super) fn can_have_side(&self) -> bool {
        self.beside.is_none() && self.main_of().is_none() && self.has_turns()
    }

    /// The side chats of the conversation shown, the newest first.
    pub(super) fn side_chats(&self) -> impl Iterator<Item = &ConversationSummary> {
        self.conversations.iter().filter(|c| {
            c.origin
                .as_ref()
                .is_some_and(|o| o.side && Some(&o.conversation) == self.selected.as_ref())
        })
    }

    /// What a side chat's tab is called: its title once it has one.
    pub(super) fn side_name(&self, cx: &App) -> SharedString {
        self.selected
            .as_ref()
            .and_then(|id| self.conversations.iter().find(|c| c.id == *id))
            .map(|c| dr_shell::review_agent::clean_conversation_title(&c.title).trim())
            .filter(|title| !title.is_empty())
            .map(|title| SharedString::from(title.to_owned()))
            .unwrap_or_else(|| t(cx, ka::SIDE))
    }

    /// A side chat under a turn of the history: it opens in the column.
    pub(super) fn open_side(
        &mut self,
        id: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.side(Some(id), window, cx);
    }

    /// A side chat in a tab of the column: `id`, or a new one. The tab it
    /// is in already is shown; one nothing was said in yet is as good as
    /// new.
    pub(super) fn side(
        &mut self,
        id: Option<ConversationId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<AgentPanel> {
        let open = self.aside.opened.iter().find_map(|o| match &o.what {
            What::Side(side) => {
                let panel = side.read(cx);
                (panel.selected == id && (id.is_some() || !panel.busy))
                    .then(|| (o.serial, side.clone()))
            }
            _ => None,
        });
        if let Some((serial, side)) = open {
            self.show_opened(serial, cx);
            return side;
        }
        let (ws, hub, connections) = (self.ws.clone(), self.hub.clone(), self.connections.clone());
        let main = cx.weak_entity();
        let side = cx.new(|cx| AgentPanel::build(ws, hub, connections, Some(main), window, cx));
        if let Some(id) = id {
            side.update(cx, |side, cx| side.select_conversation(id, cx));
        }
        self.open_tab(What::Side(side.clone()), cx);
        side
    }

    /// `/side chat`, `/btw` and 「＋」: a side chat of the conversation shown,
    /// asked `question` when there is one. In a filled panel it opens in
    /// the right column; in the narrow one it takes the panel, with a way
    /// back ([`Self::back_to_main`]).
    pub fn start_side(
        &mut self,
        question: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_side_at(None, question, window, cx);
    }

    /// [`Self::start_side`] at the end of the turn `at`, not of the
    /// conversation so far.
    pub(super) fn start_side_at(
        &mut self,
        at: Option<(String, u32)>,
        question: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_have_side() {
            return;
        }
        let field = if self.docks() {
            let side = self.side(None, window, cx);
            side.update(cx, |side, _| side.side_at = at);
            let field = side.read(cx).linked.clone();
            if let Some(question) = question {
                // After this: it reads the conversation it is asked beside.
                cx.spawn(async move |_, cx| {
                    side.update(cx, |side, cx| side.ask(question, cx));
                })
                .detach();
            }
            field
        } else {
            let from = self.selected.clone();
            self.new_conversation(cx);
            // What was written for a new conversation is not for this one.
            self.keep_unsent(cx);
            self.side_of = from;
            self.side_at = at;
            match question {
                Some(question) => self.ask(question, cx),
                None => self.restore_unsent(cx),
            }
            self.linked.clone()
        };
        field.update(cx, |field, cx| field.focus(window, cx));
    }

    /// Sends `question`, once the panel follows its book. What is being
    /// written is left as it is.
    pub(super) fn ask(&mut self, question: String, cx: &mut Context<Self>) {
        if !self.followed {
            self.asked = Some(question);
            return;
        }
        if self.composer.read(cx).text().trim().is_empty() && self.attached.is_empty() {
            // In the composer it is there to send again should this fail.
            self.linked
                .update(cx, |field, cx| field.set_text(question, cx));
            self.send(cx);
        } else {
            self.send_after_list(Some(question), false, cx);
        }
    }

    /// What [`Self::ask`] left for when the book is followed.
    pub(super) fn ask_waiting(&mut self, cx: &mut Context<Self>) {
        if let Some(question) = self.asked.take() {
            self.ask(question, cx);
        }
    }

    /// The conversation the one shown is a side chat of, in a panel that
    /// shows it in the place of its own.
    pub(super) fn main_of(&self) -> Option<ConversationId> {
        if self.beside.is_some() {
            return None;
        }
        self.side_of.clone().or_else(|| {
            let id = self.selected.as_ref()?;
            let origin = self
                .conversations
                .iter()
                .find(|c| c.id == *id)?
                .origin
                .as_ref()?;
            origin.side.then(|| origin.conversation.clone())
        })
    }

    /// From a side chat in the narrow panel back to its conversation.
    pub(super) fn back_to_main(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.main_of() {
            self.select_conversation(id, cx);
        }
    }

    /// The side chat shown that can be made an ordinary conversation: one
    /// something was asked in.
    pub(super) fn promotable(&self) -> Option<ConversationId> {
        let side = self.beside.is_some() || self.main_of().is_some();
        self.selected
            .clone()
            .filter(|_| side && !self.show_list && self.has_turns())
    }

    /// 「转为正式对话」 of the side chat shown. From the right column it goes
    /// to the middle and its tab closes; words not sent yet go along.
    pub(super) fn promote(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(controller), Some(book)) = (
            self.promotable(),
            self.controller.clone(),
            self.book.clone(),
        ) else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        let generation = self.generation;
        let promoted = cx.background_executor().spawn({
            let id = id.clone();
            async move { controller.promote_side_chat(&book, &id) }
        });
        cx.spawn(async move |this, cx| {
            let promoted = promoted.await;
            let to = this.update(cx, |panel, cx| {
                if panel.generation != generation {
                    return None;
                }
                panel.busy = false;
                cx.notify();
                if let Err(error) = promoted {
                    panel.error = Some(error);
                    return None;
                }
                let Some(main) = &panel.beside else {
                    panel.show_promoted(id.clone(), cx);
                    return None;
                };
                let draft = panel.composer_draft(cx);
                Some((main.clone(), draft, panel.attached.clone()))
            });
            // Outside the side chat: its panel goes with its tab.
            if let Ok(Some((main, draft, attached))) = to {
                let _ = main.update(cx, |main, cx| {
                    main.show_promoted(id, cx);
                    main.add_to_composer(draft, cx);
                    main.add_attached(attached, cx);
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Shows the side chat `id` as the conversation it now is.
    fn show_promoted(&mut self, id: ConversationId, cx: &mut Context<Self>) {
        // Until the list is read again.
        for conversation in &mut self.conversations {
            if conversation.id == id
                && let Some(origin) = &mut conversation.origin
            {
                (origin.side, origin.promoted) = (false, true);
            }
        }
        self.select_conversation(id, cx);
    }

    /// 「从这里分支」: a conversation that starts with this one's turns up to
    /// this one, and shows it.
    pub(super) fn branch_here(&mut self, session: String, turn: u32, cx: &mut Context<Self>) {
        let (Some(controller), Some(book), Some(from)) = (
            self.controller.clone(),
            self.book.clone(),
            self.selected.clone(),
        ) else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        let generation = self.generation;
        let begun = cx.background_executor().spawn(async move {
            controller.begin_branch(&book, &from, Some((&session, turn)), false)
        });
        cx.spawn(async move |this, cx| {
            let begun = begun.await;
            let _ = this.update(cx, |panel, cx| {
                if panel.generation != generation {
                    return;
                }
                panel.busy = false;
                match begun {
                    Ok(id) => panel.select_conversation(id, cx),
                    Err(error) => panel.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Puts `draft` after what is in the composer.
    fn add_to_composer(&mut self, draft: Draft, cx: &mut Context<Self>) {
        if draft.text.trim().is_empty() {
            return;
        }
        let before = self.composer_draft(cx);
        self.linked.update(cx, |field, cx| {
            let start = before.text.trim_end();
            if start.is_empty() {
                field.set_draft(draft, cx);
                return;
            }
            let text = format!("{start}\n\n{}", draft.text);
            let by = text.len() - draft.text.len();
            let mut links = before.links;
            links.extend(draft.links.into_iter().map(|mut link| {
                link.range = link.range.start + by..link.range.end + by;
                link
            }));
            field.set_draft(Draft::new(text, links), cx);
        });
        cx.notify();
    }

    /// What 「引用」 of the conversation shown is read from now.
    pub(super) fn read_from(&self) -> Option<ReadFrom> {
        let (snapshot, view) = (self.snapshot.as_ref()?, self.book_view.as_ref()?);
        Some(ReadFrom {
            conversation: snapshot.conversation.clone(),
            entries: snapshot.entries.len(),
            changes: snapshot.runs.iter().map(|run| run.changes.len()).sum(),
            book: Rc::as_ptr(view) as usize,
        })
    }

    /// Reads 「引用」 off the main thread when what it was read from moved on.
    pub(super) fn want_references(&mut self, cx: &mut Context<Self>) {
        let (Some(controller), Some(book), Some(snapshot), Some(from)) = (
            &self.controller,
            &self.book,
            &self.snapshot,
            self.read_from(),
        ) else {
            return;
        };
        if self.aside.reading || self.aside.read.as_ref() == Some(&from) {
            return;
        }
        let (controller, book, snapshot) = (controller.clone(), book.clone(), snapshot.clone());
        self.aside.reading = true;
        let read = cx.background_executor().spawn(async move {
            controller.with_workspace_read(|ws| references::read(ws, book.as_str(), &snapshot))
        });
        cx.spawn(async move |this, cx| {
            let rows = read.await;
            let _ = this.update(cx, |panel, cx| {
                panel.aside.reading = false;
                // Read for a conversation left meanwhile: asked for again
                // when drawn.
                if panel.selected.as_ref() == Some(&from.conversation) {
                    panel.aside.read = Some(from);
                    if let Ok(rows) = rows {
                        panel.aside.rows = Some(Rc::new(rows));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_reference(&mut self, row: &Row, window: &mut Window, cx: &mut Context<Self>) {
        // It opens on the paper, or in the conversation's place.
        self.phone = Default::default();
        match &row.subject {
            Subject::Draft(id) => self.open_draft(id.clone(), cx),
            Subject::Change(change) => self.change(&change.clone(), false, window, cx),
            Subject::Link(link) => self.follow_link(link.clone(), window, cx),
        }
    }

    pub(super) fn render_aside(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let tab = self.aside.tab;
        let mut labels = vec![t(cx, ka::REFERENCES), t(cx, ka::CONTEXT)];
        let mut keys: Vec<SharedString> = vec!["references".into(), "context".into()];
        let mut tabs = TABS.to_vec();
        for opened in &self.aside.opened {
            labels.push(short(&self.opened_name(&opened.what, cx)));
            keys.push(format!("opened-{}", opened.serial).into());
            tabs.push(Tab::Opened(opened.serial));
        }
        let selected = tabs.iter().position(|t| *t == tab).unwrap_or(0);
        let tabs = Rc::new(tabs);
        let (pick, close, picks) = (cx.weak_entity(), cx.weak_entity(), tabs.clone());
        let head = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(r.item_gap))
            .px(px(r.pad_x))
            .py(px(r.pad_y))
            .border_b(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .child(
                scroll_x("agent-aside-strip", cx)
                    .debug_selector(|| "agent-aside-strip".into())
                    // The tabs are as wide as they are, not as this.
                    .flex()
                    .min_w_0()
                    .track_scroll(&self.aside.strip)
                    .child(
                        Segmented::new("agent-aside-tabs", labels, selected)
                            .keys(keys)
                            .panel_tabs()
                            .text_size(s.label)
                            .reveal_in(self.aside.strip.clone())
                            .closable(
                                TABS.len(),
                                t(cx, dr_i18n::keys::common::CLOSE),
                                move |index, _, cx| {
                                    if let Tab::Opened(serial) = tabs[index] {
                                        let _ = close
                                            .update(cx, |panel, cx| panel.close_tab(serial, cx));
                                    }
                                },
                            )
                            .on_change(move |index, _, cx| {
                                let _ = pick.update(cx, |panel, cx| match picks[index] {
                                    Tab::Opened(serial) => panel.show_opened(serial, cx),
                                    tab => panel.show_aside(tab, cx),
                                });
                            }),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .debug_selector(|| "agent-aside-plus".into())
                    .child(
                        PanelIconButton::new("agent-aside-plus", sand::Icon::Plus)
                            .label(t(cx, ka::NEW_TAB))
                            .on_click(cx.listener(|panel, _, _, cx| panel.open_new(cx))),
                    ),
            );
        // A tab the author opened is the same whichever conversation is
        // shown; the lists turn with it.
        let body = if self.opened_now().is_some() {
            self.aside_page(window, cx)
        } else {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(self.turned(
                    "agent-aside-page",
                    true,
                    |panel, _, window, cx| panel.aside_page(window, cx),
                    cx,
                ))
                .into_any_element()
        };
        let edge = column_edge(
            "agent-aside-edge",
            t(cx, dr_i18n::keys::super_element::isles::island::RESIZE),
            window,
            cx,
        );
        div()
            .id("agent-aside")
            .debug_selector(|| "agent-aside".into())
            .relative()
            .w(px(width))
            .flex_none()
            .h_full()
            .min_h_0()
            .border_l(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .flex()
            .flex_col()
            .child(head)
            .child(body)
            .child(edge)
            .into_any_element()
    }

    /// What the tab shown holds.
    fn aside_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let r = Theme::of(window, cx).density.rail();
        let opened = self.opened_now().map(|o| match &o.what {
            What::Entry { peek, .. } => Page::View(peek.clone().into_any_element()),
            What::Side(side) => Page::View(side.clone().into_any_element()),
            What::File { id, page } => Page::File(id.clone(), page.clone()),
            What::Draft(id) => Page::Draft(id.clone()),
            What::New(_) => Page::New,
        });
        let filling = |inner: AnyElement| {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(inner)
                .into_any_element()
        };
        match opened {
            Some(Page::View(view)) => filling(view),
            Some(Page::File(id, page)) => filling(self.file_sheet(id, page, window, cx)),
            Some(Page::Draft(id)) => self
                .draft_page(&id, false, window, cx)
                .unwrap_or_else(|| div().flex_1().into_any_element()),
            Some(Page::New) => self.render_new(window, cx),
            None if self.aside.tab == Tab::Context => {
                // Nothing was sent to the model yet.
                if self.context_metrics().is_none() {
                    padded(
                        EmptyState::new("agent-context-empty", t(cx, ka::NO_CONTEXT))
                            .icon(sand::Icon::OpenBook),
                        r.pad_x,
                    )
                } else {
                    scroll_y("agent-aside-context")
                        .flex_1()
                        .min_h_0()
                        .px(px(r.pad_x))
                        .py(px(r.pad_y))
                        .child(self.context_body(window, cx))
                        .into_any_element()
                }
            }
            None => self.render_references(window, cx),
        }
    }

    pub(super) fn render_references(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.want_references(cx);
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let rows = self.aside.rows.clone().unwrap_or_default();
        if rows.is_empty() {
            // Nothing is said before the first read is back.
            return if self.aside.reading {
                div().flex_1().into_any_element()
            } else {
                padded(
                    EmptyState::new("agent-references-empty", t(cx, ka::NO_REFERENCES))
                        .icon(sand::Icon::KnotLinks),
                    r.pad_x,
                )
            };
        }
        // In a phone's card the card scrolls.
        let list = match theme.touch() {
            true => div().id("agent-references"),
            false => scroll_y("agent-references").flex_1().min_h_0(),
        };
        let mut list = list
            .px(px(r.pad_x))
            .py(px(r.pad_y))
            .flex()
            .flex_col()
            .gap(px(r.section_gap));
        for (section, label) in [
            (Section::Drafts, ka::DRAFTS),
            (Section::Changed, ka::CHANGED),
            (Section::Mentioned, ka::MENTIONED),
        ] {
            let mut group = div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .min_w_0()
                .child(SectionHeader::new(t(cx, label)).pad_x(r.item_gap));
            let mut any = false;
            for row in rows.iter().filter(|row| row.section == section) {
                any = true;
                let kind = match &row.kind {
                    Kind::Named(name) => Some(SharedString::from(name.clone())),
                    Kind::Key(key) => Some(t(cx, *key)),
                    Kind::None => None,
                };
                // A thing without a name of its own is called by its kind.
                let (name, kind) = if row.name.trim().is_empty() {
                    let name = kind.unwrap_or_else(|| {
                        t(cx, dr_i18n::keys::top_timeline::untitled::LIBRARY_ITEM)
                    });
                    (name, None)
                } else {
                    (SharedString::from(row.name.clone()), kind)
                };
                let selector = format!("agent-reference-{}", row.key);
                let mark = match &row.subject {
                    Subject::Draft(_) => {
                        sand::icon(sand::Icon::FileText, 13.0, p.ink(3).solid()).into_any_element()
                    }
                    Subject::Change(change) if change.kind == "comment" => {
                        sand::icon(sand::Icon::Comment, 13.0, p.ink(3).solid()).into_any_element()
                    }
                    Subject::Link(DeepLink {
                        to: crate::markdown::LinkTo::Comment(_),
                        ..
                    }) => {
                        sand::icon(sand::Icon::Comment, 13.0, p.ink(3).solid()).into_any_element()
                    }
                    _ => sand::KindMark::new(
                        SharedString::from(format!("{selector}-mark-{section:?}")),
                        row.mark.0,
                    )
                    .color(row.mark.1.unwrap_or(p.ink(3)))
                    .scale(13.0 / 14.0)
                    .into_any_element(),
                };
                let open = row.clone();
                group = group.child(
                    div()
                        .id(SharedString::from(format!("{selector}-{section:?}")))
                        .debug_selector(move || selector)
                        .role(gpui::Role::Button)
                        .aria_label(name.clone())
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_start()
                        .gap(px(r.item_gap))
                        .px(px(r.item_gap))
                        .py(px(r.row_gap + 1.0))
                        .rounded(px(radius::SM))
                        .cursor_pointer()
                        .hover(move |st| st.bg(p.wash_hover()))
                        .on_click(cx.listener(move |panel, _, window, cx| {
                            panel.open_reference(&open, window, cx);
                        }))
                        .child(
                            div()
                                .flex_none()
                                .h(px(s.line_body))
                                .flex()
                                .items_center()
                                .child(mark),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .flex()
                                        .items_baseline()
                                        .gap(px(r.item_gap))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .type_px(s.secondary, s.line_body)
                                                .text_color(p.ink(1).solid())
                                                .child(name),
                                        )
                                        .when_some(kind, |el, kind| {
                                            el.child(
                                                div()
                                                    .flex_none()
                                                    .type_px(s.caption, s.line_caption)
                                                    .text_color(p.ink(4).solid())
                                                    .child(kind),
                                            )
                                        }),
                                )
                                .when_some(row.excerpt.clone(), |el, words| {
                                    el.child(
                                        div()
                                            .line_clamp(2)
                                            .type_px(s.caption, s.line_caption)
                                            .text_color(p.ink(3).solid())
                                            .child(text::wrapped(words)),
                                    )
                                }),
                        ),
                );
            }
            if any {
                list = list.child(group);
            }
        }
        list.into_any_element()
    }
}

/// What the tab shown draws, taken out of the panel before it is changed.
enum Page {
    View(AnyElement),
    File(String, Entity<dr_view_material::MediaPage>),
    Draft(String),
    New,
}

fn width_memory(page: bool) -> &'static str {
    if page {
        MEMORY_PAGE_WIDTH
    } else {
        MEMORY_WIDTH
    }
}

/// A name as a tab has room for it.
fn short(name: &SharedString) -> SharedString {
    if name.chars().count() <= TAB_NAME {
        return name.clone();
    }
    let mut cut: String = name.chars().take(TAB_NAME).collect();
    cut.push('…');
    cut.into()
}

pub(super) fn padded(inner: impl IntoElement, pad: f32) -> AnyElement {
    div()
        .flex_1()
        .min_h_0()
        .p(px(pad))
        .child(inner)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_columns_give_way_in_order() {
        let of = |width, open| {
            let c = columns(width, open, None, false);
            (c.history, c.aside)
        };
        // A wide panel opens with both, and keeps what the author chose.
        assert_eq!(of(1400.0, None), (true, Some(340.0)));
        assert_eq!(of(1400.0, Some(false)), (true, None));
        // A narrower one keeps to the history until the column is asked for,
        // and has room for one of them.
        assert_eq!(of(900.0, None), (true, None));
        assert_eq!(of(900.0, Some(true)), (false, Some(340.0)));
        assert_eq!(of(620.0, Some(true)), (false, Some(300.0)));
        assert_eq!(of(620.0, None), (false, None));
    }

    #[test]
    fn a_page_widens_the_column_and_the_author_s_drag_wins() {
        assert_eq!(aside_width(1400.0, None, false), 340.0);
        assert_eq!(aside_width(1400.0, None, true), 560.0);
        assert_eq!(aside_width(1800.0, None, true), 720.0);
        assert_eq!(aside_width(1400.0, Some(450.0), true), 450.0);
        assert_eq!(aside_width(1400.0, Some(450.0), false), 450.0);
        // Neither the column nor the conversation is dragged away.
        assert_eq!(aside_width(1400.0, Some(20.0), false), 280.0);
        assert_eq!(aside_width(1400.0, Some(20.0), true), 400.0);
        assert_eq!(aside_width(1400.0, Some(1390.0), false), 1080.0);
        // Dragged wide, a column nobody asked for stays.
        assert!(columns(1400.0, None, Some(1080.0), false).aside.is_some());
        // The history goes when the conversation would be left too narrow.
        assert!(columns(1400.0, Some(true), Some(640.0), true).history);
        assert!(!columns(1400.0, Some(true), Some(641.0), true).history);
    }
}
