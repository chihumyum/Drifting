//! A pane is a view of a conversation. The application hub owns its runs.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use dr_agent::{AssistantMessage, ContentBlock, RequestId, Start, State};
use dr_i18n::Arg;
use dr_i18n::keys::agent_panel as k;
use dr_model::id::{BookId, ConversationId};
use dr_shell::{
    Workspace,
    nav::Open,
    strings::{t, tf},
};
use dr_ui::{
    Theme,
    components::{
        Button, Dialog, EmptyState, InlineEdit, Layer, PanelIconButton, Place, SheetResizeDrag,
        column_width_from_drag, float, scroll_y, tooltip,
    },
    fonts::{Role, weight},
    glass,
    input::{FieldEvent, TextArea, TextField},
    linked::{Draft, LinkedArea, LinkedEvent, Trigger},
    sand,
    selectable::{Joint, TextSelection, selectable},
    style::DrStyled as _,
    text,
    tokens::{radius, surface},
};
use futures::{
    StreamExt as _,
    channel::{mpsc, oneshot},
    future::{BoxFuture, Either, select},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ListAlignment, ListOffset, ListState, ParentElement as _,
    PathBuilder, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Task, WeakEntity, Window, canvas, div, list, point, prelude::FluentBuilder as _,
    px, relative,
};
use serde_json::json;

use crate::{
    connection::Connections,
    connection_view::{self, ConnectionView},
    controller::{AgentController, Subscription as RunSubscription},
    data,
    hub::AgentHub,
    images,
    markdown::{DeepLink, OpenLinkFn, Pieces},
    onboarding::{self, StarterSource},
    state::{
        ChatMessage, ChatSnapshot, ConversationSummary, MessageContent, RunSnapshot, TranscriptItem,
    },
};

mod aside;
mod calls;
mod config;
mod continuity;
mod draft;
mod failures;
mod head;
mod middle;
mod old;
mod opened;
mod phone;
mod plus;
mod reply;
mod restore;
mod rewind;
pub mod skills;
mod turn;

/// A phone's least button.
const HIT: f32 = 44.0;

pub use aside::Tab as AsideTab;
pub use head::PanelHead;
pub use old::{EYEBROW, Results as HistoryResults};
pub use phone::Card as PhoneCard;

/// The conversation a book's Agent panel shows (the workspace's book memory).
pub(crate) const MEMORY: &str = "agent.conversation";

struct Navigation {
    /// Dropping this ticket cancels the view-owned wait, independently of
    /// whether M18's globally cached view is ever rendered again.
    _cancel: oneshot::Sender<()>,
    review_pane: Option<dr_shell::panes::PaneId>,
    project_memory: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReturnToReview {
    pub book_id: String,
    pub comment_id: String,
    pub title: String,
}

/// Virtualized row descriptor for an active Agent conversation transcript.
#[derive(Clone)]
enum TranscriptRow {
    Header {
        show_unavailable: bool,
        has_load_earlier: bool,
    },
    Message {
        msg_ix: usize,
        id: String,
        /// The end of a turn no run of this device's shows.
        ends: bool,
    },
    Run {
        run_ix: usize,
        turn: u32,
        id: String,
    },
    Continuation,
}

pub struct AgentPanel {
    ws: WeakEntity<Workspace>,
    hub: Entity<AgentHub>,
    connections: Entity<Connections>,
    connect: Entity<ConnectionView>,
    /// The composer: its `/` list names Skills ([`skills`]).
    linked: Entity<LinkedArea>,
    /// The input inside it.
    composer: Entity<TextArea>,
    /// The Skills on in the book, for `/`; read again when they change.
    on_skills: skills::OnSkills,
    /// Whether 「/btw」 is in the composer's list.
    side_offer: skills::SideOffer,
    skill_store: Option<dr_store::LibrarySubscription>,
    controller: Option<AgentController>,
    book: Option<BookId>,
    name: String,
    selected: Option<ConversationId>,
    fresh: bool,
    snapshot: Option<Arc<ChatSnapshot>>,
    conversations: Vec<ConversationSummary>,
    starters: Option<StarterSource>,
    /// They are read again for the new conversation begun.
    starters_due: bool,
    book_view: Option<std::rc::Rc<dr_shell::book::Book>>,
    show_list: bool,
    return_to_review: Option<ReturnToReview>,
    expanded: HashSet<String>,
    busy: bool,
    loading: bool,
    navigation: HashMap<u64, Navigation>,
    navigation_serial: u64,
    /// What of the turns' changes was taken back here, by its button.
    restored: HashMap<String, restore::Restore>,
    again: bool,
    generation: u64,
    error: Option<String>,
    scroll: ScrollHandle,
    transcript_list: ListState,
    transcript_conv: Option<ConversationId>,
    transcript_count: usize,
    transcript_pin_bottom: bool,
    /// The transcript's size when last laid out, and whether it was read at
    /// its end then.
    transcript_size: gpui::Size<gpui::Pixels>,
    transcript_at_end: bool,
    /// The filled panel's conversations in its head.
    pills: head::Pills,
    /// What was written in the conversations not shown, and not sent.
    unsent: HashMap<head::UnsentIn, head::Unsent>,
    /// The way from one conversation to another.
    turning: turn::Turning,
    /// How many of the conversation's items stand above the rows shown.
    transcript_skip: usize,
    /// The turn (session, turn) to bring to the top at the next draw.
    transcript_goto: Option<(String, u32)>,
    _run_subscription: Option<RunSubscription>,
    _signal: Option<Task<()>>,
    _subs: Vec<Subscription>,
    continuity: continuity::Continuity,
    /// 「0.1 的旧对话」 and the search of 「历史」.
    old: old::Old,
    /// CM4a: images waiting in the composer for the next message.
    attached: Vec<images::Attached>,
    /// Pictures of images, by digest: the composer's and the transcript's.
    thumbs: HashMap<String, images::Thumb>,
    /// Attachments still being read; and which composer they belong to (a
    /// new book or conversation empties it).
    attaching: usize,
    tray_generation: u64,
    /// CW: images handed over before the panel first followed its window's
    /// book (it was made to take them): following the book empties the
    /// composer, so they are taken after it.
    followed: bool,
    handed: Vec<dr_shell::pages::AgentImages>,
    /// Words handed over before it did.
    handed_words: Vec<String>,
    /// Context pressure breakdown modal visibility.
    show_context_modal: bool,
    /// Inline conversation rename state (conversation id, field, field subscription).
    renaming: Option<Renaming>,
    /// Pagination window for long transcripts (number of tail items rendered).
    visible_limit: usize,
    /// Current Fill width when the right sidebar fills the workspace (`None` when narrow).
    fill_width: Option<f32>,
    /// The composer's 「模型与推理」 menu.
    config: config::Config,
    /// What a phone's panel keeps for its cards.
    phone: phone::PhoneAgent,
    /// What a page put in the composer ([`AgentPanel::offer_words`]).
    offered: Option<String>,
    /// What the pointer selected in the transcript's words (2026-12-17):
    /// ⌘C copies it.
    selection: TextSelection,
    /// The filled panel's right column.
    aside: aside::Aside,
    /// The panel this one is a side chat of (「旁聊」): it is drawn in that
    /// one's right column, and what it names opens there.
    beside: Option<WeakEntity<AgentPanel>>,
    /// The conversation the one begun here is a side chat of, in the narrow
    /// panel, which has no column for it.
    side_of: Option<ConversationId>,
    /// The turn a side chat not begun yet is asked about; the last one
    /// without it.
    side_at: Option<(String, u32)>,
    /// What 「撤回到这里」 put into the composer.
    asked_again: Option<String>,
    /// What a side chat was opened with, until it follows its book.
    asked: Option<String>,
}

/// A conversation's name being typed.
struct Renaming {
    id: ConversationId,
    field: Entity<TextField>,
    from: String,
    _sub: Subscription,
}

/// What a conversation is called, at most `most` characters of it; a branch
/// the author has not named says it is one. Empty when it has no title.
pub(crate) fn shown_title(
    conversation: &ConversationSummary,
    most: usize,
    cx: &App,
) -> SharedString {
    let title = dr_shell::review_agent::clean_conversation_title(&conversation.title).trim();
    let title = head::cut(title, most);
    if title.is_empty() || !conversation.branch {
        return title;
    }
    tf(
        cx,
        dr_i18n::keys::agent_aside::BRANCH_NAME,
        &[("name", &title)],
    )
}

impl AgentPanel {
    pub fn new(
        ws: WeakEntity<Workspace>,
        hub: Entity<AgentHub>,
        connections: Entity<Connections>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(ws, hub, connections, None, window, cx)
    }

    fn build(
        ws: WeakEntity<Workspace>,
        hub: Entity<AgentHub>,
        connections: Entity<Connections>,
        beside: Option<WeakEntity<AgentPanel>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let side = beside.is_some();
        let on_skills = skills::OnSkills::default();
        let side_offer = skills::SideOffer::default();
        let placeholder = dr_shell::hint(dr_i18n::keys::agent_aside::ASK);
        // One row on a phone, taller as it is written in.
        let rows = if dr_ui::touch::is_phone(cx) { 1.0 } else { 3.0 };
        let linked = cx.new(|cx| {
            LinkedArea::new(
                if side {
                    "side-agent-composer"
                } else {
                    "agent-composer"
                },
                Draft::default(),
                on_skills.candidates(),
                move |a| a.framed(rows).placeholder(placeholder),
                window,
                cx,
            )
            .with_trigger(Trigger::Slash)
            .with_commands(side_offer.commands())
        });
        let composer = linked.read(cx).area().clone();
        let connect = cx.new(|cx| ConnectionView::new_companion(connections.clone(), window, cx));
        let (old, old_field) = old::Old::new(window, cx);
        let mut panel = Self {
            ws,
            hub: hub.clone(),
            connections: connections.clone(),
            connect: connect.clone(),
            linked,
            composer: composer.clone(),
            on_skills,
            side_offer,
            skill_store: None,
            controller: None,
            book: None,
            name: String::new(),
            selected: None,
            fresh: side,
            snapshot: None,
            conversations: Vec::new(),
            starters: None,
            starters_due: false,
            book_view: None,
            show_list: false,
            return_to_review: None,
            expanded: HashSet::new(),
            busy: false,
            loading: false,
            navigation: HashMap::new(),
            restored: HashMap::new(),
            navigation_serial: 0,
            again: false,
            generation: 0,
            error: None,
            scroll: ScrollHandle::new(),
            transcript_list: turn::transcript_list(),
            transcript_conv: None,
            transcript_count: 0,
            transcript_pin_bottom: true,
            transcript_size: gpui::Size::default(),
            transcript_at_end: true,
            pills: Default::default(),
            unsent: HashMap::new(),
            turning: Default::default(),
            transcript_skip: 0,
            transcript_goto: None,
            _run_subscription: None,
            _signal: None,
            _subs: vec![old_field],
            continuity: Default::default(),
            old,
            attached: Vec::new(),
            thumbs: HashMap::new(),
            attaching: 0,
            tray_generation: 0,
            followed: false,
            handed: Vec::new(),
            handed_words: Vec::new(),
            show_context_modal: false,
            selection: TextSelection::new(cx.focus_handle()),
            renaming: None,
            visible_limit: 40,
            fill_width: None,
            config: Default::default(),
            phone: Default::default(),
            offered: None,
            aside: aside::Aside::new(cx),
            beside,
            side_of: None,
            side_at: None,
            asked_again: None,
            asked: None,
        };
        panel._subs.push(
            cx.subscribe_in(
                &composer,
                window,
                |panel, _, event, window, cx| match event {
                    FieldEvent::Submitted(_) => panel.submit(window, cx),
                    FieldEvent::Cancelled => panel.composer_escape(cx),
                    _ => {}
                },
            ),
        );
        panel._subs.push({
            let field = panel.composer.focus_handle(cx);
            cx.on_focus(&field, window, |_, _, cx| {
                dr_ui::touch::write_at_head(false, cx);
            })
        });
        let linked = panel.linked.clone();
        panel._subs.push(
            cx.subscribe_in(&linked, window, |panel, _, event, window, cx| {
                if let LinkedEvent::Command { words, .. } = event {
                    let question = skills::side_words(words).unwrap_or_default().to_owned();
                    panel.start_side((!question.is_empty()).then_some(question), window, cx);
                }
            }),
        );
        if let Some(lib) = cx
            .try_global::<dr_shell::Services>()
            .and_then(|s| s.library.clone())
        {
            panel.listen_skills(&lib, cx);
        }
        panel
            ._subs
            .push(cx.observe(&connections, |_, _, cx| cx.notify()));
        panel._subs.push(
            cx.subscribe_in(&connect, window, |panel, _, event, window, cx| {
                if *event == connection_view::ConnectionEvent::Connected {
                    panel.composer.focus_handle(cx).focus(window, cx);
                }
            }),
        );
        panel
            ._subs
            .push(cx.observe(&hub, |panel, _, cx| panel.bind_controller(cx)));
        if !side {
            let review_tracker = dr_shell::review_agent::ensure_tracker(cx);
            panel
                ._subs
                .push(cx.observe(&review_tracker, |panel, _, cx| {
                    panel.consume_pending_review_open(cx);
                }));
        }
        if !side && cx.has_global::<crate::AgentViews>() {
            let self_weak = cx.entity().downgrade();
            let views = cx.global_mut::<crate::AgentViews>();
            views.panels.retain(|p| p.upgrade().is_some());
            if !views
                .panels
                .iter()
                .any(|p| p.entity_id() == self_weak.entity_id())
            {
                views.panels.push(self_weak);
            }
        }
        // The companion factory runs inside Workspace::render. Read it only
        // after that render has returned, then follow its book selection.
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |panel, cx| panel.follow(cx));
        })
        .detach();
        panel
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        if let Some(ws) = self.ws.upgrade() {
            self.follow_book(&ws, cx);
            self._subs
                .push(cx.observe(&ws, |panel, ws, cx| panel.follow_book(&ws, cx)));
            self.bind_controller(cx);
            if self.beside.is_none() {
                self.consume_pending_review_open(cx);
            }
        }
        // Images handed over before now (CW): the book is followed, the
        // composer is the book's.
        self.followed = true;
        for images in std::mem::take(&mut self.handed) {
            self.take_images(images, cx);
        }
        for words in std::mem::take(&mut self.handed_words) {
            self.take_words(words, cx);
        }
        self.ask_waiting(cx);
    }

    fn follow_book(&mut self, ws: &Entity<Workspace>, cx: &mut Context<Self>) {
        if self.beside.is_none() && !ws.read(cx).companion_visible(cx.entity_id()) {
            self.connect.update(cx, |view, cx| view.cancel_login(cx));
        }
        let state = ws.read(cx);
        let navigating = self.navigation.len();
        self.navigation.retain(|_, request| {
            request
                .review_pane
                .is_none_or(|pane| state.review_visible(pane))
        });
        let cancelled = self.navigation.len() != navigating;
        let book = BookId::parse(&state.book_id).ok();
        let changed = self
            .book_view
            .as_ref()
            .is_none_or(|old| !std::rc::Rc::ptr_eq(old, &state.book));
        self.book_view = Some(state.book.clone());
        if book == self.book {
            self.name = state.book.name.clone();
            if self.selected.is_none()
                && !self.fresh
                && state.book_memory_ready()
                && let Some(id) = state
                    .book_memory(MEMORY)
                    .and_then(|v| v.as_str())
                    .and_then(|id| ConversationId::parse(id).ok())
            {
                self.selected = Some(id);
                self.invalidate();
                self.refresh(cx);
            }
            if changed
                && self
                    .snapshot
                    .as_ref()
                    .is_none_or(|snapshot| snapshot.messages.is_empty())
            {
                self.starters = None;
                self.refresh(cx);
            }
            if changed {
                self.refresh_dock(cx);
            }
            if cancelled {
                cx.notify();
            }
            return;
        }
        let name = state.book.name.clone();
        let selected = if self.beside.is_none() {
            state
                .book_memory(MEMORY)
                .and_then(|v| v.as_str())
                .and_then(|id| ConversationId::parse(id).ok())
        } else {
            // A side chat is opened at a conversation before it has followed
            // the book for the first time; another book has other ones.
            self.selected.take().filter(|_| self.book.is_none())
        };
        // So is the turn one not begun yet is asked about.
        let side_at = self.side_at.take().filter(|_| self.book.is_none());
        // And what a page put in the composer of a panel made for it.
        self.offered = self.offered.take().filter(|_| self.book.is_none());
        self.close_memory(cx);
        self.continuity = Default::default();
        self.forget_pages();
        self.unsent.clear();
        self.book = book;
        self.name = name;
        self.selected = selected;
        self.return_to_review = None;
        self.fresh = self.beside.is_some() && self.selected.is_none();
        self.snapshot = None;
        self.conversations.clear();
        self.side_of = None;
        self.side_at = side_at;
        self.asked_again = None;
        self.aside.leave();
        self.drop_tabs(true, cx);
        self.starters = None;
        let words = self.offered.clone().unwrap_or_default();
        self.linked
            .update(cx, |field, cx| field.set_text(words, cx));
        self.clear_attached();
        self.thumbs.clear();
        self.reset_old(cx);
        self.invalidate();
        self.refresh(cx);
        self.read_skills(cx);
    }

    fn bind_controller(&mut self, cx: &mut Context<Self>) {
        self._run_subscription = None;
        self._signal = None;
        self.close_memory(cx);
        self.controller = self.hub.read(cx).controller.clone();
        // Another library may have its own archive (an import switches).
        self.forget_old_list();
        self.invalidate();
        if let Some(controller) = &self.controller {
            let (send, mut receive) = mpsc::unbounded();
            self._run_subscription = Some(controller.subscribe(Arc::new(move || {
                let _ = send.unbounded_send(());
            })));
            self._signal = Some(cx.spawn(async move |this, cx| {
                while receive.next().await.is_some() {
                    if this.update(cx, |panel, cx| panel.refresh(cx)).is_err() {
                        break;
                    }
                }
            }));
        }
        self.refresh(cx);
        cx.notify();
    }

    fn invalidate(&mut self) {
        self.selection.clear();
        self.generation += 1;
        self.navigation.clear();
        self.busy = false;
        self.loading = false;
        self.again = false;
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.load_old(cx);
        if self.loading {
            self.again = true;
            return;
        }
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            // Nothing will be read.
            self.turning.waiting = false;
            cx.notify();
            return;
        };
        if controller.is_closed() {
            self.turning.waiting = false;
            return;
        }
        let selected = self.selected.clone();
        let generation = self.generation;
        // A conversation comes in with its 「引用」.
        let with_rows = self.turning.waiting && self.columns(cx).is_some();
        let need_starters = self.beside.is_none()
            && (self.starters_due || self.starters.is_none())
            && self.snapshot.as_ref().is_none_or(|s| s.messages.is_empty());
        self.loading = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut list = controller.list(&book)?;
                    // A side chat begun and never asked anything.
                    list.retain(|c| {
                        c.message_count > 0
                            || !c.active.is_empty()
                            || !c.origin.as_ref().is_some_and(|o| o.side)
                    });
                    // Deleted elsewhere: in the settings, before the App
                    // was last closed, on another device.
                    let (gone, selected) = match selected {
                        Some(id) if controller.is_deleted(&id) => (Some(id), None),
                        open => (None, open),
                    };
                    let snapshot = selected
                        .as_ref()
                        .map(|id| controller.snapshot(&book, id))
                        .transpose()?;
                    let drafts = snapshot
                        .as_ref()
                        .map(|s| dr_agent::drafts::of(&s.entries))
                        .unwrap_or_default();
                    let rows = snapshot.as_ref().filter(|_| with_rows).and_then(|s| {
                        controller
                            .with_workspace_read(|ws| crate::references::read(ws, book.as_str(), s))
                            .ok()
                    });
                    let starters = if need_starters {
                        controller
                            .with_workspace_read(|lib| data::starters(lib, book.as_str()))
                            .ok()
                    } else {
                        None
                    };
                    let task = snapshot
                        .as_ref()
                        .and_then(|s| s.runs.last())
                        .map(|r| controller.task_view(&r.session))
                        .transpose()?
                        .flatten();
                    Ok::<_, String>((list, gone, snapshot, drafts, rows, starters, task))
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                if panel.generation != generation {
                    return;
                }
                panel.loading = false;
                match result {
                    Ok((list, gone, snapshot, drafts, rows, starters, task)) => {
                        if gone.is_some() && panel.selected == gone {
                            panel.selected = None;
                            panel.fresh = true;
                            panel.starters_due = true;
                            panel.again = true;
                        }
                        panel.continuity.task = task;
                        if let Some(ws) = panel
                            .ws
                            .upgrade()
                            .filter(|ws| ws.read(cx).book_memory_ready())
                        {
                            let remembered = ws
                                .read(cx)
                                .book_memory(MEMORY)
                                .and_then(|value| value.as_str())
                                .is_some_and(|id| list.iter().any(|item| item.id.as_str() == id));
                            onboarding::migrate_existing(cx, remembered);
                        }
                        // Only the transcript's own list says where the author
                        // is reading: `scroll` belongs to the panel's other
                        // pages, 「历史」 among them, and stays where it is.
                        let follow = panel.snapshot.is_none() || panel.transcript_is_near_bottom();
                        panel.conversations = list;
                        panel.snapshot = snapshot.map(Arc::new);
                        if *panel.aside.drafts != drafts {
                            panel.aside.drafts = Rc::new(drafts);
                        }
                        if let Some((rows, from)) = rows.zip(panel.read_from()) {
                            panel.aside.keep_rows(from, rows);
                        }
                        if follow {
                            panel.transcript_pin_bottom = true;
                        }
                        if let Some(starters) = starters {
                            panel.starters_due = false;
                            panel.starters = Some(starters);
                        }
                        if panel.selected.is_none()
                            && !panel.fresh
                            && let Some(first) = panel
                                .conversations
                                .iter()
                                .find(|c| !c.origin.as_ref().is_some_and(|o| o.side))
                        {
                            panel.selected = Some(first.id.clone());
                            panel.again = true;
                        } else {
                            panel.turning.waiting = false;
                        }
                    }
                    Err(error) => {
                        panel.turning.waiting = false;
                        panel.error = Some(error);
                    }
                }
                if std::mem::take(&mut panel.again) {
                    panel.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn remember(&self, cx: &mut App) {
        if self.beside.is_some() {
            return;
        }
        if let (Some(ws), Some(id)) = (self.ws.upgrade(), &self.selected) {
            if self.book.as_ref().map(BookId::as_str) != Some(ws.read(cx).book_id.as_str()) {
                return;
            }
            let value = json!(id.as_str());
            ws.update(cx, |ws, cx| ws.set_book_memory(MEMORY, value, cx));
        }
    }

    pub fn new_conversation(&mut self, cx: &mut Context<Self>) {
        self.keep_unsent(cx);
        self.leave_page();
        // There is nothing of it to read: it is turned to at once, with what
        // the last new one began with until that has been read again.
        self.turning.waiting = false;
        self.starters_due = true;
        self.selected = None;
        self.phone = Default::default();
        self.return_to_review = None;
        self.fresh = true;
        self.snapshot = None;
        self.show_list = false;
        self.show_context_modal = false;
        self.renaming = None;
        self.visible_limit = 40;
        self.old.leave();
        self.error = None;
        self.expanded.clear();
        self.side_of = None;
        self.side_at = None;
        self.asked_again = None;
        self.aside.leave();
        self.drop_tabs(false, cx);
        self.invalidate();
        self.linked.update(cx, |field, cx| field.set_text("", cx));
        self.clear_attached();
        self.restore_unsent(cx);
        self.refresh(cx);
        cx.notify();
    }

    pub fn select_conversation(&mut self, id: ConversationId, cx: &mut Context<Self>) {
        self.return_to_review = None;
        self.select_conversation_keep_return(id, cx);
    }

    fn select_conversation_keep_return(&mut self, id: ConversationId, cx: &mut Context<Self>) {
        let other = self.selected.as_ref() != Some(&id);
        if other {
            self.keep_unsent(cx);
        }
        self.leave_page();
        self.selected = Some(id);
        self.phone = Default::default();
        self.fresh = false;
        self.show_list = false;
        self.show_context_modal = false;
        self.renaming = None;
        self.visible_limit = 40;
        self.old.leave();
        self.snapshot = None;
        self.error = None;
        self.expanded.clear();
        self.side_of = None;
        self.side_at = None;
        self.asked_again = None;
        self.aside.leave();
        self.drop_tabs(false, cx);
        self.invalidate();
        if other {
            self.restore_unsent(cx);
        }
        self.remember(cx);
        self.refresh(cx);
        cx.notify();
    }

    pub(super) fn begin_rename(
        &mut self,
        id: ConversationId,
        current_title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = current_title.clone();
        let field = cx.new(|cx| {
            TextField::new("agent-rename-title", window, cx)
                .small()
                .with_text(current_title)
        });
        let sub = cx.subscribe(&field, |panel, _, event, cx| match event {
            FieldEvent::Submitted(_) | FieldEvent::Blurred => panel.commit_rename(cx),
            FieldEvent::Cancelled => panel.cancel_rename(cx),
            _ => {}
        });
        field.update(cx, |f, cx| f.select_all_text(cx));
        window.focus(&field.focus_handle(cx), cx);
        // The composer stays where it is (the author, 2026-12-27).
        dr_ui::touch::write_at_head(true, cx);
        self.renaming = Some(Renaming {
            id,
            field,
            from,
            _sub: sub,
        });
        cx.notify();
    }

    fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some(Renaming {
            id, field, from, ..
        }) = self.renaming.take()
        else {
            return;
        };
        let title = field.read(cx).text();
        // Looked at and left: it is not the author's name for it.
        if title.trim() == from.trim() {
            cx.notify();
            return;
        }
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            cx.notify();
            return;
        };
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { controller.rename_conversation(&book, &id, &title) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                if let Err(err) = res {
                    panel.error = Some(err);
                }
                panel.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.renaming = None;
        cx.notify();
    }

    pub(super) fn delete_conversation(&mut self, id: ConversationId, cx: &mut Context<Self>) {
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            return;
        };
        self.unsent.retain(|(of, _), _| of.as_ref() != Some(&id));
        let was_selected = self.selected.as_ref() == Some(&id);
        if was_selected {
            self.selected = None;
            self.snapshot = None;
            self.fresh = true;
        }
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { controller.delete_conversation(&book, &id) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                if let Err(err) = res {
                    panel.error = Some(err);
                }
                panel.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn current_title(&self, cx: &App) -> SharedString {
        if let Some(id) = &self.selected
            && let Some(item) = self.conversations.iter().find(|c| &c.id == id)
        {
            let title = shown_title(item, usize::MAX, cx);
            if !title.is_empty() {
                return title;
            }
        }
        t(cx, k::NEW_CONVERSATION)
    }

    /// How much of the conversation the last request went without, if any:
    /// the model does not know of it.
    pub(super) fn left_out(&self, cx: &gpui::App) -> Option<SharedString> {
        let bd = &self.front_snapshot()?.context.as_ref()?.breakdown;
        (bd.compacted_count > 0).then(|| {
            tf(
                cx,
                dr_i18n::keys::agent_context::LEFT_OUT,
                &[
                    ("count", &bd.compacted_count),
                    ("saved", &format_compact_tokens(bd.compacted_tokens_saved)),
                ],
            )
        })
    }

    pub(super) fn context_metrics(&self) -> Option<(u64, u64, u64, u64, u64)> {
        // Its own until the next conversation is read.
        let snapshot = self.front_snapshot()?;
        if let Some(cp) = snapshot.context.as_ref() {
            let bd = &cp.breakdown;
            let window = if bd.window > 0 {
                bd.window
            } else {
                cp.input_budget
            };
            let used = cp.estimated_input_tokens;
            let limit = window.max(1);
            let percent = ((used.saturating_mul(100)) / limit).min(100);
            return Some((used, limit, percent, bd.output_reserve, bd.safety_margin));
        }
        let last = snapshot.runs.last()?;
        let used = last.usage.input_tokens.saturating_add(
            if last
                .config
                .as_ref()
                .is_some_and(|config| config.route.provider == dr_agent::Provider::Anthropic)
            {
                last.usage
                    .cached_input_tokens
                    .saturating_add(last.usage.cache_write_tokens)
            } else {
                0
            },
        );
        let limit = last
            .config
            .as_ref()
            .and_then(|c| c.capabilities.as_ref())
            .and_then(|c| c.context_window)?;
        let percent = ((used.saturating_mul(100)) / limit.max(1)).min(100);
        let output_reserve = last
            .config
            .as_ref()
            .and_then(|c| c.max_output_tokens.map(u64::from))
            .unwrap_or_else(|| (limit / 8).clamp(4_096, 8_192));
        let safety_margin = limit / 10;
        Some((used, limit, percent, output_reserve, safety_margin))
    }

    /// The ring: 「上下文」 in the right column of a
    /// filled panel, the dialog where there is no column.
    pub fn toggle_context(&mut self, cx: &mut Context<Self>) {
        if self.columns(cx).is_some() {
            if self.aside_shown(cx) && self.aside.tab == AsideTab::Context {
                self.toggle_aside(cx);
            } else {
                self.show_aside(AsideTab::Context, cx);
            }
            return;
        }
        self.show_context_modal = !self.show_context_modal;
        cx.notify();
    }

    /// HC: a suggestion card on Project Home opened `id` in `book` of the
    /// workspace `ws`; a panel of that workspace showing that book shows it.
    pub(crate) fn show_card_conversation(
        &mut self,
        ws: &WeakEntity<Workspace>,
        book: &BookId,
        id: ConversationId,
        cx: &mut Context<Self>,
    ) {
        if self.ws.entity_id() == ws.entity_id() && self.book.as_ref() == Some(book) {
            self.select_conversation(id, cx);
        }
    }

    pub fn return_to_review(&self) -> Option<&ReturnToReview> {
        self.return_to_review.as_ref()
    }

    pub(crate) fn is_visibly_showing(
        &self,
        self_id: gpui::EntityId,
        book_id: &str,
        conversation_id: &ConversationId,
        cx: &App,
    ) -> bool {
        self.book.as_ref().map(BookId::as_str) == Some(book_id)
            && self.selected.as_ref() == Some(conversation_id)
            && !self.show_list
            && !self.old.is_open()
            && self
                .ws
                .upgrade()
                .is_some_and(|ws| ws.read(cx).companion_visible(self_id))
    }

    fn consume_pending_review_open(&mut self, cx: &mut Context<Self>) {
        let Some(tracker) = dr_shell::review_agent::tracker(cx) else {
            return;
        };
        let Some(pending) = tracker.read(cx).peek_pending_open().cloned() else {
            return;
        };
        let current_book = self
            .book
            .as_ref()
            .map(|b| b.as_str().to_owned())
            .or_else(|| self.ws.upgrade().map(|ws| ws.read(cx).book_id.clone()));
        if current_book.as_deref() != Some(pending.book_id.as_str()) {
            return;
        }
        let eligible = match self.ws.upgrade() {
            Some(ws) => {
                ws.read(cx).companion_visible(cx.entity_id()) || crate::panels(cx).len() <= 1
            }
            None => true,
        };
        if !eligible {
            return;
        }
        let Some(req) = tracker.update(cx, |t, _| t.take_pending_open(&pending.book_id)) else {
            return;
        };
        if self.book.is_none()
            && let Ok(book) = BookId::parse(&req.book_id)
        {
            self.book = Some(book);
        }
        self.return_to_review = Some(ReturnToReview {
            book_id: req.book_id.clone(),
            comment_id: req.comment_id,
            title: req.return_title,
        });
        dr_shell::review_agent::mark_viewed(&req.book_id, &req.conversation_id, cx);
        self.open_from_review(req.conversation_id, cx);
    }

    pub fn back_to_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ret) = self.return_to_review.take() else {
            return;
        };
        let old_id = self.old.opened_id().map(str::to_owned);
        self.old.leave();
        if let Some(book) = &self.book {
            if let Some(conv) = &old_id {
                dr_shell::review_agent::mark_viewed(book.as_str(), conv, cx);
            } else if let Some(conv) = &self.selected {
                dr_shell::review_agent::mark_viewed(book.as_str(), conv.as_str(), cx);
            }
        }
        if let Some(ws) = self.ws.upgrade() {
            ws.update(cx, |ws, cx| {
                if ws.book_id == ret.book_id {
                    let _ = ws.reveal_comment(&ret.comment_id, None, window, cx);
                }
            });
        }
        cx.notify();
    }

    pub fn set_fill_width(&mut self, width: Option<f32>, cx: &mut Context<Self>) {
        // A phone's filled panel is the same one column, wider.
        let width = width.filter(|_| !dr_ui::touch::is_phone(cx));
        if self.fill_width == width {
            return;
        }
        self.fill_width = width;
        if width.is_some() {
            self.show_context_modal = false;
            // A draft read in the transcript's place has a tab here. The
            // shell says the width while it draws: the tab, whose column is
            // in the book's memory, opens once it is done.
            if self.aside.draft.is_some() {
                let this = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = this.update(cx, |panel, cx| {
                        if panel.docks()
                            && let Some(draft) = panel.aside.draft.take()
                        {
                            panel.open_draft(draft, cx);
                        }
                    });
                });
            }
        }
        cx.notify();
    }

    pub fn fill_width(&self) -> Option<f32> {
        self.fill_width
    }

    pub fn snapshot(&self) -> Option<&Arc<ChatSnapshot>> {
        self.snapshot.as_ref()
    }
    pub fn composer(&self) -> Entity<TextArea> {
        self.composer.clone()
    }
    /// The composer with its `/` list (the Skills it names).
    pub fn composer_links(&self) -> Entity<LinkedArea> {
        self.linked.clone()
    }
    /// Puts a page's words in the composer ([`dr_shell::Workspace::offer_agent_words`]),
    /// or takes them back (`None`), where the author has written and
    /// attached nothing.
    pub fn offer_words(&mut self, words: Option<String>, cx: &mut Context<Self>) {
        let last = std::mem::replace(&mut self.offered, words.clone());
        let field = self.composer.read(cx);
        let text = field.text();
        if field.is_composing()
            || !self.attached.is_empty()
            || !(text.is_empty() || Some(text) == last)
        {
            return;
        }
        let words = words.unwrap_or_default();
        self.linked.update(cx, |f, cx| f.set_text(words, cx));
        cx.notify();
    }
    /// The words the pointer selected in the transcript, if any.
    pub fn selected_words(&self) -> Option<String> {
        self.selection.selected_text()
    }
    /// What the permission card asks for, as it names it.
    pub fn asked_permission(&self, cx: &App) -> Option<String> {
        let permission = self.active()?.permission.as_ref()?;
        failures::external_tool(&permission.call, cx)
            .or_else(|| Some(self.call_line(&permission.call).0))
    }
    pub fn is_settled(&self) -> bool {
        !self.busy
            && !self.loading
            && self.navigation.is_empty()
            && self.active().is_none()
            && self.old.settled()
            && self.attaching == 0
            && self.handed.is_empty()
            && self.handed_words.is_empty()
            && self.aside.settled()
            && !self
                .thumbs
                .values()
                .any(|thumb| matches!(thumb, images::Thumb::Loading))
    }

    /// CM4a: the images waiting in the composer for the next message.
    pub fn attached(&self) -> &[images::Attached] {
        &self.attached
    }

    /// The error line under the transcript, if any.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The picture of `image` as it stands (tests).
    pub fn thumb(&self, image: &dr_agent::ImageRef) -> Option<&images::Thumb> {
        self.thumbs.get(&image.sha256)
    }

    fn clear_attached(&mut self) {
        self.attached.clear();
        self.tray_generation += 1;
    }

    /// The message being written, with its links.
    fn composer_draft(&self, cx: &App) -> Draft {
        let field = self.linked.read(cx);
        let mut draft = field.draft().clone();
        // The field's own words are the source.
        draft.changed(&field.area().read(cx).text());
        draft
    }

    /// Images attached to a message not sent yet, from another composer.
    fn add_attached(&mut self, items: Vec<images::Attached>, cx: &mut Context<Self>) {
        for item in items {
            let known = |a: &images::Attached| a.image.sha256 == item.image.sha256;
            if self.attached.len() < dr_agent::images::MAX_IMAGES_PER_MESSAGE
                && !self.attached.iter().any(known)
            {
                self.attached.push(item);
            }
        }
        cx.notify();
    }

    /// Attach image bytes (pasted) to the next message.
    pub fn attach_bytes(&mut self, items: Vec<Vec<u8>>, cx: &mut Context<Self>) {
        self.attach_with(move || items.into_iter().map(images::check).collect(), cx);
    }

    /// Attach image files (dropped or pasted) to the next message.
    pub fn attach_paths(&mut self, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        self.attach_with(
            move || paths.iter().map(|path| images::check_file(path)).collect(),
            cx,
        );
    }

    /// Reads and checks off the main thread, then adds in order what can be
    /// sent, up to the per-message limit; the same image twice is once. What
    /// cannot be sent is said on the error line.
    fn attach_with(
        &mut self,
        job: impl FnOnce() -> Vec<Result<images::Checked, dr_agent::ImageError>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.old.is_open() {
            return;
        }
        self.attaching += 1;
        let tray = self.tray_generation;
        let checked = cx.background_executor().spawn(async move { job() });
        cx.spawn(async move |this, cx| {
            let checked = checked.await;
            let _ = this.update(cx, |panel, cx| {
                panel.attaching -= 1;
                if panel.tray_generation != tray {
                    cx.notify();
                    return;
                }
                let mut problem = None;
                for result in checked {
                    match result {
                        Ok(checked) => {
                            let sha = checked.attached.image.sha256.clone();
                            if panel.attached.iter().any(|a| a.image.sha256 == sha) {
                                continue;
                            }
                            if panel.attached.len() >= dr_agent::images::MAX_IMAGES_PER_MESSAGE {
                                problem.get_or_insert(dr_agent::ImageError::TooMany);
                                continue;
                            }
                            if let Some(thumb) = checked.thumb {
                                panel.thumbs.insert(sha, images::Thumb::Ready(thumb));
                            }
                            panel.attached.push(checked.attached);
                        }
                        Err(error) => {
                            problem.get_or_insert(error);
                        }
                    }
                }
                panel.error = problem.map(|error| image_error(error, cx));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn remove_attached(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.attached.len() {
            self.attached.remove(index);
            cx.notify();
        }
    }

    /// Images handed over from a page (CW: dropped or pasted on the module
    /// workbench's paper, [`dr_shell::Workspace::give_agent_images`]):
    /// attached as if dropped or pasted here. A panel made to take them
    /// takes them once it has followed its window's book (which empties the
    /// composer).
    pub fn take_images(&mut self, images: dr_shell::pages::AgentImages, cx: &mut Context<Self>) {
        if !self.followed {
            self.handed.push(images);
            return;
        }
        match images {
            dr_shell::pages::AgentImages::Files(paths) => self.attach_paths(paths, cx),
            dr_shell::pages::AgentImages::Bytes(items) => self.attach_bytes(items, cx),
        }
    }

    /// Words handed over from a phone's page (a selection, a name;
    /// [`dr_shell::Workspace::give_agent_words`]): put before what the
    /// composer holds, for the author to go on from.
    pub fn take_words(&mut self, words: String, cx: &mut Context<Self>) {
        if !self.followed {
            self.handed_words.push(words);
            return;
        }
        let mut draft = self.composer_draft(cx);
        let text = format!("{words}{}", draft.text);
        draft.changed(&text);
        self.linked
            .update(cx, |field, cx| field.set_draft(draft, cx));
        cx.notify();
    }

    /// ⌘V in the composer: files on the clipboard, or an image without any
    /// text, are attached; anything with text is pasted as text by the field
    /// itself ([`dr_shell::pages::AgentImages::on_clipboard`], which the
    /// workbench's paper reads the same way). True when it was taken here.
    fn paste_images(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(item) = cx.read_from_clipboard() else {
            return false;
        };
        match dr_shell::pages::AgentImages::on_clipboard(&item) {
            Some(images) => {
                self.take_images(images, cx);
                true
            }
            None => false,
        }
    }

    /// The picture of an image a message in this conversation names: read
    /// from this device in the background the first time.
    fn transcript_thumb(
        &mut self,
        image: &dr_agent::ImageRef,
        cx: &mut Context<Self>,
    ) -> images::Thumb {
        if let Some(thumb) = self.thumbs.get(&image.sha256) {
            return thumb.clone();
        }
        let (Some(controller), Some(conversation)) =
            (self.controller.clone(), self.selected.clone())
        else {
            return images::Thumb::Missing;
        };
        self.thumbs
            .insert(image.sha256.clone(), images::Thumb::Loading);
        let image = image.clone();
        let sha = image.sha256.clone();
        let read = cx.background_executor().spawn(async move {
            controller
                .read_image(&conversation, &image)
                .ok()
                .flatten()
                .and_then(|bytes| images::thumbnail(&bytes))
        });
        cx.spawn(async move |this, cx| {
            let thumb = read.await;
            let _ = this.update(cx, |panel, cx| {
                if matches!(panel.thumbs.get(&sha), Some(images::Thumb::Loading)) {
                    panel.thumbs.insert(
                        sha,
                        thumb.map_or(images::Thumb::Missing, images::Thumb::Ready),
                    );
                    cx.notify();
                }
            });
        })
        .detach();
        images::Thumb::Loading
    }
    pub fn active(&self) -> Option<&RunSnapshot> {
        self.snapshot
            .as_ref()?
            .runs
            .iter()
            .rev()
            .find(|run| !run.state.is_terminal())
    }

    /// Enter or 「发送」: 「/btw 问题」 is asked in a side chat, anything else
    /// is sent.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).text();
        if let Some(question) = text
            .trim_start()
            .strip_prefix(['/', '／', '、'])
            .and_then(skills::side_words)
            && self.can_have_side()
        {
            let question = question.to_owned();
            self.linked.update(cx, |field, cx| field.set_text("", cx));
            self.start_side((!question.is_empty()).then_some(question), window, cx);
            return;
        }
        self.send(cx);
    }

    pub fn send(&mut self, cx: &mut Context<Self>) {
        self.send_after_list(None, false, cx);
    }

    /// [`crate::consent::agreed_or_ask`]; `then` once the author agrees.
    fn agreed_or_ask(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) -> bool {
        let panel = cx.weak_entity();
        crate::consent::agreed_or_ask(&self.connections.clone(), cx, move |cx| {
            let _ = panel.update(cx, then);
        })
    }

    /// `asked`: a question sent in the place of what is being written, which
    /// stays with its images (AGT-061). `waited`: the selected
    /// provider's live list was already fetched for this message's images
    /// (see [`Connections::live_catalog`]).
    fn send_after_list(&mut self, asked: Option<String>, waited: bool, cx: &mut Context<Self>) {
        // A 0.1 conversation is read only: nothing continues it.
        if self.old.is_open() {
            return;
        }
        let written = asked.is_none();
        let (text, attached) = match &asked {
            Some(question) => (question.clone(), Vec::new()),
            None => (self.composer.read(cx).text(), self.attached.clone()),
        };
        if (text.trim().is_empty() && attached.is_empty())
            || self.busy
            || (written && self.attaching > 0)
            || dr_shell::release::is_releasing(cx)
        {
            return;
        }
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            return;
        };
        if let Some(run) = self.active() {
            // Words go into the running turn; images wait for the next
            // message (CM4a).
            if text.trim().is_empty() {
                return;
            }
            if let Some(control) = controller.control(&run.session) {
                let question = run.question.clone();
                self.leave_history(cx);
                let submitted = text.clone();
                self.control(
                    async move {
                        if let Some(question) = question {
                            control.answer(question.request, json!(text)).await
                        } else {
                            control.steer(text).await
                        }
                    }
                    .boxed(),
                    written.then_some(submitted),
                    cx,
                );
            }
            return;
        }
        // Whether the model takes images is what its live list says: fetch
        // it before deciding, once.
        if !attached.is_empty()
            && !waited
            && let Some(ready) = self.connections.update(cx, |c, cx| c.live_catalog(cx))
        {
            self.busy = true;
            let generation = self.generation;
            cx.spawn(async move |this, cx| {
                let _ = ready.await;
                let _ = this.update(cx, |panel, cx| {
                    if panel.generation == generation {
                        panel.busy = false;
                        panel.send_after_list(None, true, cx);
                    }
                });
            })
            .detach();
            cx.notify();
            return;
        }
        let mut config = match self.connections.read(cx).run_config_or_say(cx) {
            Ok(config) => config,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        // Asked over what is written, which stays there until it is sent.
        let again = asked.clone();
        if !self.agreed_or_ask(cx, move |panel, cx| {
            panel.send_after_list(again, waited, cx);
        }) {
            return;
        }
        self.leave_history(cx);
        config.system_prompt = crate::prompt::system_prompt(book.as_str(), &self.name);
        // A side chat begins with its first message, from the conversation
        // as it stands then.
        let begun_from = match (&self.beside, &self.selected) {
            (None, None) => self.side_of.clone(),
            (Some(main), None) => {
                match main
                    .upgrade()
                    .and_then(|main| main.read(cx).selected.clone())
                {
                    Some(from) => Some(from),
                    None => return,
                }
            }
            _ => None,
        };
        let conversation = self.selected.clone().unwrap_or_else(ConversationId::new_v7);
        // Said before it starts: the panel may read it, and turn to it,
        // before the start is answered.
        if self.selected.is_none() {
            self.pills.begun = Some(conversation.clone());
        }
        let generation = self.generation;
        // The Skills its 「/名字」 links still name (a link edited inside
        // is words again).
        let skills = if written {
            skills::named_skills(&self.composer_draft(cx))
        } else {
            Vec::new()
        };
        let mut start = Start {
            config,
            book,
            conversation,
            input: text.clone(),
            skills,
        };
        self.busy = true;
        let sent: Vec<String> = attached.iter().map(|a| a.image.sha256.clone()).collect();
        let images = dr_agent::ImageAttachments {
            images: attached.into_iter().map(|a| a.bytes).collect(),
            unseen_reply: t(cx, dr_i18n::keys::agent_images::UNSEEN).to_string(),
        };
        let at = self.side_at.clone();
        let written_in = self.unsent_in();
        cx.spawn(async move |this, cx| {
            if let Some(from) = begun_from {
                let (owner, book) = (controller.clone(), start.book.clone());
                let begun = cx
                    .background_executor()
                    .spawn(async move {
                        let at = at.as_ref().map(|(session, turn)| (session.as_str(), *turn));
                        owner.begin_branch(&book, &from, at, true)
                    })
                    .await;
                let begun = this.update(cx, |panel, cx| {
                    if panel.generation != generation {
                        return None;
                    }
                    match begun {
                        // Kept when the start below fails: the next try
                        // goes on in it.
                        Ok(id) => {
                            panel.selected = Some(id.clone());
                            panel.fresh = false;
                            Some(id)
                        }
                        Err(error) => {
                            panel.busy = false;
                            panel.error = Some(error);
                            cx.notify();
                            None
                        }
                    }
                });
                let Ok(Some(id)) = begun else {
                    return;
                };
                start.conversation = id;
            }
            let conversation = start.conversation.clone();
            let result = controller.start_job_with_images(start, images).await;
            let _ = this.update(cx, |panel, cx| {
                if panel.generation != generation {
                    if result.is_ok() && written {
                        panel.sent_unseen(&written_in, &text, &sent, cx);
                        panel.sent_unseen(&(Some(conversation), false), &text, &sent, cx);
                    }
                    return;
                }
                panel.busy = false;
                match result {
                    Ok(_) => {
                        panel.selected = Some(conversation);
                        panel.fresh = false;
                        panel.error = None;
                        panel.linked.update(cx, |field, cx| {
                            if written && field.area().read(cx).text() == text {
                                field.set_text("", cx);
                            }
                        });
                        // What was sent leaves the composer; an image
                        // added meanwhile stays.
                        panel.attached.retain(|a| !sent.contains(&a.image.sha256));
                        panel.remember(cx);
                        onboarding::note(cx, onboarding::Event::Sent);
                    }
                    Err(error) => panel.error = Some(error),
                }
                panel.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn control(
        &mut self,
        action: BoxFuture<'static, dr_agent::Result<()>>,
        clear: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = action.await;
            let _ = this.update(cx, |panel, cx| {
                if panel.generation != generation {
                    return;
                }
                panel.busy = false;
                match result {
                    Ok(()) => {
                        panel.error = None;
                        if let Some(submitted) = clear {
                            panel.linked.update(cx, |f, cx| {
                                if f.area().read(cx).text() == submitted {
                                    f.set_text("", cx);
                                }
                            });
                        }
                    }
                    Err(error) => panel.error = Some(error.to_string()),
                }
                panel.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if let (Some(controller), Some(conversation)) = (&self.controller, &self.selected) {
            self.control(controller.stop_conversation(conversation), None, cx);
        }
    }

    fn answer(&mut self, request: RequestId, value: String, cx: &mut Context<Self>) {
        if let Some(control) = self
            .controller
            .as_ref()
            .and_then(|c| c.control(&request.session))
        {
            self.control(
                async move { control.answer(request, json!(value)).await }.boxed(),
                None,
                cx,
            );
        }
    }

    fn permit(&mut self, request: RequestId, allow: bool, cx: &mut Context<Self>) {
        if let Some(control) = self
            .controller
            .as_ref()
            .and_then(|c| c.control(&request.session))
        {
            self.control(
                async move { control.permit(request, allow).await }.boxed(),
                None,
                cx,
            );
        }
    }

    /// 本会话允许 / 本项目允许 on an external tool's question (M32, 作者
    /// 2026-12-17): the grant is stored first, then this call is allowed.
    fn permit_durably(
        &mut self,
        request: RequestId,
        call: dr_agent::ToolCall,
        whole_book: bool,
        cx: &mut Context<Self>,
    ) {
        let (Some(book), Some(conversation)) = (self.book.clone(), self.selected.clone()) else {
            return;
        };
        let Some(manager) = cx
            .try_global::<crate::mcp::McpGlobal>()
            .and_then(|global| global.service.read(cx).manager())
        else {
            self.error = Some("MCP plugins are unavailable".into());
            cx.notify();
            return;
        };
        let Some(control) = self
            .controller
            .as_ref()
            .and_then(|c| c.control(&request.session))
        else {
            return;
        };
        let scope = if whole_book {
            dr_mcp::outbound::GrantScope::Book
        } else {
            dr_mcp::outbound::GrantScope::Conversation {
                id: conversation.to_string(),
            }
        };
        let granted = manager.grant(book.to_string(), scope, call.arguments);
        self.control(
            async move {
                granted.await.map_err(dr_agent::Error::Tool)?;
                control.permit(request, true).await
            }
            .boxed(),
            None,
            cx,
        );
    }

    fn change(
        &mut self,
        change: &data::ChangeTarget,
        history: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(main) = self.beside.as_ref().and_then(WeakEntity::upgrade) {
            main.update(cx, |main, cx| main.change(change, history, window, cx));
            return;
        }
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            return;
        };
        let (generation, change) = (self.generation, change.clone());
        // A later author click owns navigation, including while an earlier
        // target is still resolving on a worker.
        self.navigation.clear();
        self.navigation_serial += 1;
        let navigation = self.navigation_serial;
        let (cancel, cancelled) = oneshot::channel();
        self.navigation.insert(
            navigation,
            Navigation {
                _cancel: cancel,
                review_pane: None,
                project_memory: false,
            },
        );
        cx.spawn_in(window, async move |this, cx| {
            enum Opened {
                Page,
                Review(oneshot::Receiver<bool>, dr_shell::panes::PaneId),
                ProjectMemory(oneshot::Receiver<bool>),
            }
            let (reader, owner) = (controller.clone(), book.clone());
            let resolved = cx
                .background_executor()
                .spawn(async move {
                    reader.with_workspace_read(|ws| {
                        data::resolve_change(ws, owner.as_str(), &change, history)
                    })
                })
                .await;
            let opened = this
                .update_in(cx, |panel, window, cx| {
                    if panel.generation != generation
                        || panel.book.as_ref() != Some(&book)
                        || controller.is_closed()
                        || !panel.navigation.contains_key(&navigation)
                    {
                        return None;
                    }
                    let (Ok(location), Some(ws)) = (resolved, panel.ws.upgrade()) else {
                        return None;
                    };
                    if let data::ChangeLocation::ProjectMemory(id) = location {
                        let same_book = {
                            let ws = ws.read(cx);
                            ws.book_id == book.as_str() && ws.book.id == book.as_str()
                        };
                        if !same_book {
                            return None;
                        }
                        let revealed = panel.reveal_project_memory(id, window, cx)?;
                        if let Some(request) = panel.navigation.get_mut(&navigation) {
                            request.project_memory = true;
                        }
                        return Some(Opened::ProjectMemory(revealed));
                    }
                    // Beside the conversation of a filled panel.
                    let docked = panel.docks()
                        && match &location {
                            data::ChangeLocation::Page(target) => {
                                panel.dock(target, opened::Spot::default(), window, cx)
                            }
                            data::ChangeLocation::Comment {
                                id,
                                target: Some(target),
                            } => {
                                let spot = opened::Spot {
                                    lines: None,
                                    comment: Some(id.clone()),
                                };
                                panel.dock(target, spot, window, cx)
                            }
                            _ => false,
                        };
                    if docked {
                        return Some(Opened::Page);
                    }
                    let opened = ws.update(cx, |ws, cx| {
                        if ws.book_id != book.as_str() || ws.book.id != book.as_str() {
                            return None;
                        }
                        match location {
                            data::ChangeLocation::Home => {
                                ws.open_home(cx);
                                Some(Opened::Page)
                            }
                            data::ChangeLocation::Page(target) => {
                                ws.book.entry(&target)?;

                                ws.open(target, Open::KEEP, cx);
                                Some(Opened::Page)
                            }
                            data::ChangeLocation::Comment { id, target } => {
                                let revealed = ws.reveal_comment(&id, target, window, cx)?;
                                Some(Opened::Review(revealed, ws.right.panes.focused))
                            }
                            data::ChangeLocation::ProjectMemory(_) => unreachable!(),
                            data::ChangeLocation::History { doc, name, target } => {
                                ws.book.entry(&target)?;
                                ws.open_history(doc, &name, window, cx);
                                Some(Opened::Page)
                            }
                        }
                    });
                    if let Some(Opened::Review(_, pane)) = &opened
                        && let Some(request) = panel.navigation.get_mut(&navigation)
                    {
                        request.review_pane = Some(*pane);
                    }
                    opened
                })
                .ok()
                .flatten();
            let opened = match opened {
                Some(Opened::Page) => true,
                Some(Opened::Review(revealed, _) | Opened::ProjectMemory(revealed)) => {
                    matches!(
                        select(revealed, cancelled).await,
                        Either::Left((Ok(true), _))
                    )
                }
                None => false,
            };
            this.update_in(cx, |panel, _, cx| {
                let current = panel.navigation.remove(&navigation);
                cx.notify();
                if let Some(request) = current
                    && opened
                    && panel.generation == generation
                    && panel.book.as_ref() == Some(&book)
                    && !controller.is_closed()
                    && (!request.project_memory || panel.continuity.shown == Some(false))
                    && panel.ws.upgrade().is_some_and(|ws| {
                        let ws = ws.read(cx);
                        ws.book_id == book.as_str()
                            && ws.book.id == book.as_str()
                            && request
                                .review_pane
                                .is_none_or(|pane| ws.review_visible(pane))
                    })
                {
                    onboarding::note(cx, onboarding::Event::ChangeSeen);
                }
            })
            .ok();
        })
        .detach();
    }

    /// A selector of this panel's: a side chat's are its own, as it is
    /// drawn beside its conversation.
    fn sel(&self, name: &str) -> String {
        if self.beside.is_some() {
            format!("side-{name}")
        } else {
            name.to_owned()
        }
    }

    fn toggle(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        cx.notify();
    }
}

use futures::FutureExt as _;

impl AgentPanel {
    /// What the author said: at the right, as wide as its words.
    pub(super) fn user_bubble(
        &self,
        id: impl Into<ElementId>,
        inner: impl IntoElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, r) = (theme.palette, theme.density.rail());
        // At most half of a filled panel's transcript, most of a narrow one.
        let most = if self.beside.is_none() && self.fill_width.is_some() {
            0.5
        } else if theme.touch() {
            0.84
        } else {
            0.9
        };
        let id = id.into();
        let selector = id.to_string();
        let bubble = glass::glass_box(
            id,
            glass::Kind::Still,
            glass::Mode::default(),
            false,
            glass::Spec::new(glass::Tone::Clear, radius::SHEET).filled(p.page),
            window,
            cx,
        )
        .debug_selector(move || selector)
        .max_w(gpui::relative(most))
        .min_w_0()
        .px(px(r.card_pad_x + 2.0))
        .py(px(r.card_pad_y + 2.0))
        .rounded(px(radius::SHEET))
        .bg(p.page.solid())
        .child(glass::surface(glass::Ground::flat(p.page), inner));
        div()
            .w_full()
            .flex()
            .justify_end()
            .child(bubble)
            .into_any_element()
    }

    pub(super) fn panel_card(
        &self,
        id: impl Into<ElementId>,
        waiting: bool,
        inner: impl IntoElement,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = Theme::of(window, cx);
        let (p, r) = (theme.palette, theme.density.rail());
        let (kind, mode, tone) = if waiting {
            (
                glass::Kind::Rest,
                glass::Mode {
                    waiting: true,
                    ..Default::default()
                },
                glass::Tone::Accent,
            )
        } else {
            (
                glass::Kind::Still,
                glass::Mode::default(),
                glass::Tone::Clear,
            )
        };
        glass::glass_box(
            id,
            kind,
            mode,
            false,
            glass::Spec::new(tone, radius::MD).filled(p.paper),
            window,
            cx,
        )
        .w_full()
        .min_w_0()
        .px(px(r.card_pad_x))
        .py(px(r.card_pad_y))
        .rounded(px(radius::MD))
        .bg(p.paper.solid())
        .child(glass::surface(glass::Ground::flat(p.paper), inner))
    }

    fn code_payload(
        &self,
        id: Option<String>,
        content: String,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let el = div()
            .min_w_0()
            .w_full()
            .px(px(8.0))
            .py(px(6.0))
            .rounded(px(radius::SM))
            .bg(p.paper.solid())
            .border(px(surface::HAIRLINE))
            .border_color(p.subtle_hairline())
            .font_role(Role::Code)
            .type_px((s.caption - 0.5).max(11.0), s.line_caption)
            .text_color(p.ink(2).solid())
            .child(text::wrapped(content));
        if let Some(id) = id {
            let selector = id.clone();
            return el
                .id(SharedString::from(id))
                .debug_selector(move || selector.clone())
                .into_any_element();
        }
        el.into_any_element()
    }

    fn disclosure(
        &self,
        key: String,
        label: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let open = self.expanded.contains(&key);
        let click = key.clone();
        let keyboard = key.clone();
        let accessible = key.clone();
        let panel = cx.entity().downgrade();
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        div()
            .id(SharedString::from(key.clone()))
            .debug_selector(|| key)
            .role(gpui::Role::Button)
            .aria_label(label)
            .aria_expanded(open)
            // A row of these on a phone: a finger tells one from the next.
            .when(theme.touch(), |el| el.min_h(px(34.)))
            .tab_index(0)
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(5.))
            .min_w_0()
            .px(px(4.))
            .py(px(2.))
            .rounded(px(radius::SM))
            .hover(move |st| st.bg(p.wash_hover()))
            .focus(|el| el.bg(p.paper.solid()))
            .child(sand::icon(
                if open {
                    sand::Icon::ChevronDown
                } else {
                    sand::Icon::ChevronRight
                },
                11.,
                p.ink(4).solid(),
            ))
            .on_click(cx.listener(move |panel, _, _, cx| panel.toggle(click.clone(), cx)))
            .on_key_down(
                cx.listener(move |panel, event: &gpui::KeyDownEvent, _, cx| {
                    let modifiers = &event.keystroke.modifiers;
                    if modifiers.control
                        || modifiers.alt
                        || modifiers.platform
                        || modifiers.function
                        || modifiers.shift
                    {
                        return;
                    }
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        panel.toggle(keyboard.clone(), cx);
                    }
                }),
            )
            .on_a11y_action(gpui::AccessibleAction::Click, move |_, _, cx| {
                let _ = panel.update(cx, |panel, cx| panel.toggle(accessible.clone(), cx));
            })
    }

    /// What a press on a link in a reply opens ([`Self::follow_link`]).
    fn link_opener(&self, cx: &Context<Self>) -> OpenLinkFn {
        // A side chat's links open where its conversation's do.
        let panel = self.beside.clone().unwrap_or_else(|| cx.weak_entity());
        Rc::new(move |link: DeepLink, window: &mut Window, cx: &mut App| {
            let _ = panel.update(cx, |panel, cx| panel.follow_link(link, window, cx));
        })
    }

    fn assistant(
        &self,
        id: &str,
        message: &AssistantMessage,
        running: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let opener = self.link_opener(cx);
        // The reply's words are one selection group, its text blocks
        // numbered on (a live reply and the stored one share the id).
        let mut pieces = Pieces::new(&self.selection, id.to_owned());
        let mut column = div().flex().flex_col().gap(px(r.card_gap)).min_w_0();
        // Calls one after another stand together.
        let mut calls: Option<gpui::Div> = None;
        for block in &message.blocks {
            if !matches!(block, ContentBlock::ToolCall { .. }) {
                column = column.children(calls.take());
            }
            match block {
                ContentBlock::Text { index, text } => {
                    column = column.child(crate::markdown::render_markdown(
                        &format!("{id}:text:{index}"),
                        text,
                        Some(opener.clone()),
                        Some(&mut pieces),
                        window,
                        cx,
                    ))
                }
                ContentBlock::Thinking { index, text, .. } => {
                    let key = format!("{id}:thinking:{index}");
                    let open = self.expanded.contains(&key);
                    let label = t(
                        cx,
                        if running {
                            k::thinking::STREAMING
                        } else {
                            k::thinking::DONE
                        },
                    );
                    let live_preview = (running && !open)
                        .then(|| {
                            text.lines()
                                .rev()
                                .find(|l| !l.trim().is_empty())
                                .map(|l| l.trim().chars().take(72).collect::<String>())
                        })
                        .flatten();
                    column = column.child(
                        div()
                            .flex()
                            .flex_col()
                            .ml(px(-4.0))
                            .gap(px(r.row_gap))
                            .child(
                                self.disclosure(key.clone(), label.clone(), window, cx)
                                    .text_color(p.ink(3).solid())
                                    .child(sand::thinking(
                                        15.,
                                        p.ink(3).solid(),
                                        running,
                                        window,
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .font_role(Role::Index)
                                            .type_px(s.caption, s.line_caption)
                                            .child(label),
                                    ),
                            )
                            .when_some(live_preview, |el, preview| {
                                el.child(
                                    div()
                                        .pl(px(20.))
                                        .font_role(Role::Index)
                                        .type_px(s.caption, s.line_caption)
                                        .text_color(p.ink(4).solid())
                                        .truncate()
                                        .child(preview),
                                )
                            })
                            .when(open, |el| {
                                el.child(
                                    div()
                                        .id(SharedString::from(format!("{key}:content")))
                                        .debug_selector(|| format!("{key}:content"))
                                        .pl(px(20.))
                                        .type_px(s.caption, s.line_caption)
                                        .text_color(p.ink(3).solid())
                                        .child(text::wrapped(text.clone())),
                                )
                            }),
                    );
                }
                ContentBlock::ToolCall { call } => {
                    let key = format!("{id}:tool:{}", call.id);
                    let open = self.expanded.contains(&key);
                    // A Skill read (by the model, or for it when the author
                    // named one): one line, opening on what was read.
                    let read_skill = call.name == dr_agent::skills::READ_TOOL;
                    let label: SharedString = if read_skill {
                        skills::read_label(&call.arguments).into()
                    } else {
                        match self.call_line(call) {
                            (title, Some(d)) => format!("{title} · {d}").into(),
                            (title, None) => title.into(),
                        }
                    };
                    // One line for the call and what came of it.
                    let answer = self.tool_result(&call.id);
                    let failed = !read_skill
                        && answer.is_some_and(|(s, _)| *s == dr_agent::ToolStatus::Error);
                    let content = if read_skill {
                        answer.map(|(_, output)| skills::read_text(output))
                    } else {
                        Some(data::result_text(&call.arguments))
                    };
                    let answer = answer
                        .filter(|_| open && !read_skill)
                        .map(|(_, output)| data::result_text(output));
                    let label_selector = format!("agent-tool-label-{}", call.id);
                    let group = calls
                        .take()
                        .unwrap_or_else(|| div().flex().flex_col().min_w_0().ml(px(-4.0)));
                    calls = Some(
                        group.child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .gap(px(r.row_gap))
                                .child(
                                    self.disclosure(key.clone(), label.clone(), window, cx)
                                        .font_role(Role::Index)
                                        .type_px(s.caption, s.line_caption)
                                        .text_color(if failed {
                                            p.danger.solid()
                                        } else {
                                            p.ink(3).solid()
                                        })
                                        // One line that ends in an ellipsis at the
                                        // panel's edge, as the thinking preview above.
                                        .child(
                                            div()
                                                .debug_selector(move || label_selector)
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .child(label),
                                        ),
                                )
                                .when_some(content.filter(|_| open), |el, content| {
                                    el.child(self.code_payload(
                                        Some(format!("{key}:content")),
                                        content,
                                        window,
                                        cx,
                                    ))
                                })
                                .when_some(answer, |el, answer| {
                                    el.child(
                                        div()
                                            .pl(px(8.0))
                                            .font_role(Role::Index)
                                            .type_px(s.caption, s.line_caption)
                                            .text_color(p.ink(3).solid())
                                            .child(t(cx, k::tool::RESULT)),
                                    )
                                    .child(self.code_payload(
                                        Some(format!("{key}:result")),
                                        answer,
                                        window,
                                        cx,
                                    ))
                                }),
                        ),
                    );
                }
            }
        }
        column.children(calls).into_any_element()
    }

    fn message(
        &self,
        message: &ChatMessage,
        assistant_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let mut row = div()
            .id(SharedString::from(format!("agent-message-{}", message.id)))
            .debug_selector(|| format!("agent-message-{}", message.id))
            .min_w_0();
        match &message.content {
            MessageContent::User { text, images, .. } if !images.is_empty() => {
                let mut pictures = div().flex().flex_wrap().gap(px(r.item_gap));
                for (index, image) in images.iter().enumerate() {
                    pictures = pictures.child(
                        self.tile(
                            SharedString::from(format!(
                                "agent-message-{}-image-{index}",
                                message.id
                            )),
                            image
                                .as_ref()
                                .and_then(|image| self.thumbs.get(&image.sha256)),
                            64.,
                            window,
                            cx,
                        ),
                    );
                }
                let mut pieces = Pieces::new(&self.selection, format!("user:{}", message.id));
                let words =
                    (!text.is_empty()).then(|| self.user_words(message, &mut pieces, window, cx));
                let inner = div()
                    .flex()
                    .flex_col()
                    .gap(px(r.item_gap))
                    .min_w_0()
                    .child(pictures)
                    .children(words);
                row = row.child(self.user_bubble(
                    SharedString::from(format!("agent-message-bubble-{}", message.id)),
                    inner,
                    window,
                    cx,
                ));
            }
            MessageContent::User { text, .. } => {
                let mut pieces = Pieces::new(&self.selection, format!("user:{}", message.id));
                let inner = if let Some((header, body)) =
                    dr_shell::review_agent::parse_comment_user_message(text)
                {
                    let words = |part: &str| {
                        SharedString::from(format!("agent-message-{part}-{}", message.id))
                    };
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .min_w_0()
                        .child(
                            div()
                                .font_role(Role::Index)
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.ink(4).solid())
                                .child(pieces.place(
                                    selectable(words("header"), header.to_owned()),
                                    Joint::Block,
                                )),
                        )
                        .when(!body.is_empty(), |el| {
                            el.child(
                                pieces
                                    .place(selectable(words("body"), body.to_owned()), Joint::Line),
                            )
                        })
                        .into_any_element()
                } else {
                    self.user_words(message, &mut pieces, window, cx)
                };
                row = row.child(self.user_bubble(
                    SharedString::from(format!("agent-message-bubble-{}", message.id)),
                    inner,
                    window,
                    cx,
                ));
            }
            MessageContent::Assistant { message: assistant } => {
                row = row.child(self.assistant(assistant_id, assistant, false, window, cx));
            }
            // What came of a call shows on the call's line; here only the
            // cards of what it made: the modules it made, changed or put
            // into a template (CM4b's `custom_modules`), 「打开工作台」 (CM3)
            // on each, and a draft it wrote.
            MessageContent::ToolResult {
                call,
                status,
                output,
            } => {
                let cards: Vec<AnyElement> = if *status == dr_agent::ToolStatus::Error {
                    Vec::new()
                } else {
                    self.module_cards(&message.id, output, window, cx)
                        .into_iter()
                        .chain(self.draft_card(&message.id, output, window, cx))
                        .collect()
                };
                let known = self.has_call(call);
                if known && cards.is_empty() {
                    return None;
                }
                row = row.flex().flex_col().gap(px(r.row_gap));
                // Its call is not in what this device has of the record.
                if !known {
                    let key = format!("result:{}", message.id);
                    let open = self.expanded.contains(&key);
                    let label = t(cx, k::tool::RESULT);
                    row = row
                        .text_color(if *status == dr_agent::ToolStatus::Error {
                            p.danger.solid()
                        } else {
                            p.ink(3).solid()
                        })
                        .child(
                            self.disclosure(key.clone(), label.clone(), window, cx)
                                .font_role(Role::Index)
                                .type_px(s.caption, s.line_caption)
                                .child(div().flex_1().min_w_0().truncate().child(label)),
                        )
                        .when(open, |el| {
                            el.child(self.code_payload(
                                Some(format!("{key}:content")),
                                data::result_text(output),
                                window,
                                cx,
                            ))
                        });
                }
                row = row.children(cards);
            }
            MessageContent::Other { payload, .. } => {
                let text = payload["text"]
                    .as_str()
                    .or_else(|| payload["error"].as_str())?;
                row = row.child(text::wrapped(text.to_owned()));
            }
        }
        Some(row.into_any_element())
    }

    /// One card for each module a tool result names (`custom_modules`):
    /// its name, 「我的模块」 and 「打开工作台」 (the module's workbench, a pill
    /// of the project in front; `custom-modules.md` §8 entrances 1 and 2).
    fn module_cards(
        &self,
        message: &str,
        output: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let Some(modules) = output["custom_modules"].as_array() else {
            return Vec::new();
        };
        modules
            .iter()
            .filter_map(|m| {
                let id: dr_model::id::CustomModuleId = m["id"].as_str()?.parse().ok()?;
                let name = m["name"].as_str().unwrap_or_default().to_owned();
                let element = format!("agent-module-card-{message}-{id}");
                let sel = format!("agent-module-card-{id}");
                let open_sel = format!("agent-open-bench-{id}");
                let ws = self.ws.clone();
                let target = dr_shell::nav::Target::Module(id);
                Some(
                    glass::surface(
                        glass::Ground::flat(p.paper),
                        div()
                            .id(SharedString::from(element))
                            .debug_selector(move || sel.clone())
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(r.card_gap))
                            .px(px(r.card_pad_x))
                            .py(px(r.card_pad_y))
                            .rounded(px(radius::MD))
                            .bg(p.paper.solid())
                            .border(px(surface::HAIRLINE))
                            .border_color(p.hairline())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .font_role(Role::Ui)
                                            .type_px(s.secondary, s.line_body)
                                            .text_color(p.ink(1).solid())
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .font_role(Role::Index)
                                            .type_px(s.caption, s.line_caption)
                                            .text_color(p.ink(3).solid())
                                            .child(t(cx, dr_i18n::keys::module_bench::MY_MODULE)),
                                    ),
                            )
                            .child(
                                div().debug_selector(move || open_sel.clone()).child(
                                    Button::new(
                                        SharedString::from(format!(
                                            "agent-open-bench-{message}-{}",
                                            m["id"].as_str().unwrap_or_default()
                                        )),
                                        t(cx, dr_i18n::keys::module_bench::OPEN_BENCH),
                                    )
                                    .small()
                                    .on_click(
                                        move |_, _, cx| {
                                            let target = target.clone();
                                            ws.update(cx, |ws, cx| ws.open(target, Open::KEEP, cx))
                                                .ok();
                                        },
                                    ),
                                ),
                            ),
                    )
                    .into_any_element(),
                )
            })
            .collect()
    }

    fn run(
        &self,
        run: &RunSnapshot,
        turn: u32,
        live_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let mut column = div().flex().flex_col().gap(px(r.card_gap)).min_w_0();
        let latest_finished = self.snapshot.as_ref().and_then(|snapshot| {
            snapshot
                .runs
                .iter()
                .rev()
                .find(|run| run.state.is_terminal())
                .map(|run| (run.session.as_str(), run.turn))
        });
        if turn == run.turn
            && let Some(live) = &run.live_message
        {
            column = column.child(
                div()
                    .id(SharedString::from(format!(
                        "agent-live-{}-{turn}",
                        run.session
                    )))
                    .debug_selector(|| format!("agent-live-{}-{turn}", run.session))
                    .child(self.assistant(live_id, live, !run.state.is_terminal(), window, cx)),
            );
        }
        for activity in run
            .provider_tools
            .iter()
            .filter(|activity| run.provider_tool_turns.get(&activity.id) == Some(&turn))
        {
            let label = activity
                .query
                .as_ref()
                .or(activity.url.as_ref())
                .cloned()
                .unwrap_or_default();
            let url = activity.url.as_deref().and_then(data::web_url);
            let inner = div()
                .flex()
                .items_start()
                .gap(px(r.item_gap))
                .text_color(if activity.status == dr_agent::ProviderToolStatus::Failed {
                    p.danger.solid()
                } else {
                    p.ink(3).solid()
                })
                .child(sand::icon(sand::Icon::Search, 15., p.ink(3).solid()))
                .child(text::wrapped(label));
            column = column.child(
                self.panel_card(
                    SharedString::from(format!("provider-tool-{}-{}", run.session, activity.id)),
                    false,
                    inner,
                    window,
                    cx,
                )
                .debug_selector(|| format!("provider-tool-{}-{}", run.session, activity.id))
                .when_some(url, |el, url| {
                    el.cursor_pointer()
                        .on_click(move |_, _, cx| cx.open_url(&url))
                }),
            );
        }
        if let Some(question) = &run.question
            && question.request.turn == turn
        {
            let mut inner = div()
                .flex()
                .flex_col()
                .gap(px(r.item_gap))
                .min_w_0()
                .child(
                    div()
                        .font_role(Role::Ui)
                        .weight(weight::MEDIUM)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.accent.solid())
                        .child(t(cx, k::control::QUESTION_TITLE)),
                )
                .child(text::wrapped(question.question.prompt.clone()));
            for (index, option) in question.question.options.iter().enumerate() {
                let request = question.request.clone();
                let answer = option.clone();
                inner = inner.child(
                    Button::new(("agent-answer", index), option.clone())
                        .small()
                        .disabled(self.busy)
                        .on_click(cx.listener(move |panel, _, _, cx| {
                            panel.answer(request.clone(), answer.clone(), cx)
                        })),
                );
            }
            column = column.child(self.panel_card("agent-question", true, inner, window, cx));
        }
        for question in run
            .questions
            .iter()
            .filter(|question| question.request.turn == turn)
        {
            if run
                .question
                .as_ref()
                .is_some_and(|pending| pending.request == question.request)
            {
                continue;
            }
            let inner = div()
                .flex()
                .flex_col()
                .gap(px(r.row_gap))
                .min_w_0()
                .child(
                    div()
                        .font_role(Role::Ui)
                        .weight(weight::MEDIUM)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(3).solid())
                        .child(t(cx, k::control::QUESTION_TITLE)),
                )
                .child(text::wrapped(question.question.prompt.clone()))
                .when_some(question.answer.as_ref(), |el, answer| {
                    el.child(text::wrapped(
                        answer
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| data::result_text(answer)),
                    ))
                });
            column = column.child(
                self.panel_card(
                    SharedString::from(format!(
                        "agent-question-history-{}",
                        question.request.nonce
                    )),
                    false,
                    inner,
                    window,
                    cx,
                )
                .debug_selector(|| format!("agent-question-history-{}", question.request.nonce)),
            );
        }
        if let Some(permission) = &run.permission
            && permission.request.turn == turn
        {
            let request = permission.request.clone();
            let deny = request.clone();
            // An external tool's question can be answered for good (0.1's
            // scopes: 本会话允许, 本项目允许; 仅这一次 last, the primary).
            let durable = permission.policy == dr_agent::ToolPolicy::ExternalPlugin
                && permission.call.name == "mcp_call";
            let (session_request, project_request) = (request.clone(), request.clone());
            let (session_call, project_call) = (permission.call.clone(), permission.call.clone());
            // What the author knows it by, and what it is given; the ids and
            // the revision are the App's.
            let external = failures::external_tool(&permission.call, cx);
            let given = if external.is_some() {
                &permission.call.arguments["arguments"]
            } else {
                &permission.call.arguments
            };
            let title = external.unwrap_or_else(|| match self.call_line(&permission.call) {
                (label, Some(preview)) => format!("{label} · {preview}"),
                (label, None) => label,
            });
            let inner = div()
                .flex()
                .flex_col()
                .gap(px(r.item_gap))
                .min_w_0()
                .child(
                    div()
                        .font_role(Role::Ui)
                        .weight(weight::MEDIUM)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.accent.solid())
                        .child(t(cx, k::control::PERMISSION_TITLE)),
                )
                .child(
                    div()
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(1).solid())
                        .child(text::wrapped(title)),
                )
                .child(self.code_payload(None, data::result_text(given), window, cx))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(r.item_gap))
                        .child(
                            Button::new("agent-deny", t(cx, k::control::DENY))
                                .small()
                                .disabled(self.busy)
                                .on_click(cx.listener(move |panel, _, _, cx| {
                                    panel.permit(deny.clone(), false, cx)
                                })),
                        )
                        .when(durable, |row| {
                            row.child(
                                div().debug_selector(|| "agent-allow-session".into()).child(
                                    Button::new(
                                        "agent-allow-session",
                                        t(cx, k::control::allow::SESSION),
                                    )
                                    .small()
                                    .disabled(self.busy)
                                    .on_click(cx.listener(
                                        move |panel, _, _, cx| {
                                            panel.permit_durably(
                                                session_request.clone(),
                                                session_call.clone(),
                                                false,
                                                cx,
                                            )
                                        },
                                    )),
                                ),
                            )
                            .child(
                                div().debug_selector(|| "agent-allow-project".into()).child(
                                    Button::new(
                                        "agent-allow-project",
                                        t(cx, k::control::allow::PROJECT),
                                    )
                                    .small()
                                    .disabled(self.busy)
                                    .on_click(cx.listener(
                                        move |panel, _, _, cx| {
                                            panel.permit_durably(
                                                project_request.clone(),
                                                project_call.clone(),
                                                true,
                                                cx,
                                            )
                                        },
                                    )),
                                ),
                            )
                        })
                        .child(
                            div().debug_selector(|| "agent-allow".into()).child(
                                Button::new("agent-allow", t(cx, k::control::allow::ONCE))
                                    .small()
                                    .primary()
                                    .disabled(self.busy)
                                    .on_click(cx.listener(move |panel, _, _, cx| {
                                        panel.permit(request.clone(), true, cx)
                                    })),
                            ),
                        ),
                );
            column = column.child(self.panel_card("agent-permission", true, inner, window, cx));
        }
        if turn == run.turn && run.state == State::Interrupted {
            column = column.child(
                self.panel_card(
                    SharedString::from(format!("agent-interrupted-{}", run.session)),
                    false,
                    div()
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(2).solid())
                        .child(t(cx, k::control::RECOVERED_TITLE)),
                    window,
                    cx,
                ),
            );
        }
        if turn == run.turn && matches!(run.state, State::Interrupted | State::Stopped) {
            for (ix, activity) in run.tools.iter().enumerate() {
                let (Some(call), Some(result)) = (&activity.call, &activity.result) else {
                    continue;
                };
                if !failures::outcome_unknown(result) {
                    continue;
                }
                let tool = failures::external_tool(call, cx).unwrap_or(call.name.clone());
                let said = tf(
                    cx,
                    dr_i18n::keys::agent_errors::OUTCOME_UNKNOWN,
                    &[("tool", &tool)],
                );
                column = column.child(
                    div()
                        // A screen reader reads each of a conversation's.
                        .id(SharedString::from(format!(
                            "agent-outcome-unknown-{}-{ix}",
                            run.session
                        )))
                        .debug_selector(|| "agent-outcome-unknown".into())
                        .role(gpui::Role::Status)
                        .aria_label(said.clone())
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(2).solid())
                        .child(text::wrapped(said)),
                );
            }
        }
        for steering in run
            .unapplied_steering
            .iter()
            .filter(|steering| steering.turn == turn)
        {
            // A comment handed over again: as its message reads.
            let comment = dr_shell::review_agent::parse_comment_user_message(&steering.text);
            let words = comment.map_or(steering.text.as_str(), |(_, body)| body);
            let inner = div()
                .flex()
                .flex_col()
                .gap(px(r.row_gap))
                .min_w_0()
                .child(
                    div()
                        .font_role(Role::Index)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(3).solid())
                        .child(t(cx, k::composer::STEER)),
                )
                .when_some(comment, |el, (header, _)| {
                    el.child(
                        div()
                            .debug_selector(|| "agent-steering-comment".into())
                            .font_role(Role::Index)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(4).solid())
                            .child(text::wrapped(header.to_owned())),
                    )
                })
                .when(!words.is_empty(), |el| {
                    el.child(text::wrapped(words.to_owned()))
                });
            column = column.child(self.panel_card(
                SharedString::from(format!("agent-steering-{}", steering.id)),
                false,
                inner,
                window,
                cx,
            ));
        }
        if turn == run.turn
            && let Some(error) = &run.error
        {
            let said = failures::run_failure(run, error, cx);
            column = column.child(
                div()
                    .text_color(p.danger.solid())
                    .child(text::wrapped(said)),
            );
        }
        let targets = data::change_targets(run, turn);
        for (index, target) in targets.iter().enumerate() {
            let doc = target.clone();
            let history = target.clone();
            let waiting = onboarding::waits_on_change(onboarding::step(cx), run.changes.len())
                && latest_finished == Some((run.session.as_str(), turn));
            let first_change = index == 0;
            let label = self.change_target_label(target, cx);
            let named = if target.of_library() {
                // No page shows it, so its name presses nothing.
                let key = target.key();
                div()
                    .debug_selector(move || format!("agent-change-{key}"))
                    .py(px(4.))
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(2).solid())
                    .child(label)
                    .into_any_element()
            } else {
                glass::glass_box(
                    SharedString::from(format!(
                        "agent-change-{}-{turn}-{}",
                        run.session,
                        doc.key()
                    )),
                    glass::Kind::Rest,
                    glass::Mode {
                        waiting,
                        ..Default::default()
                    },
                    false,
                    glass::Spec::new(
                        if waiting {
                            glass::Tone::Accent
                        } else {
                            glass::Tone::Clear
                        },
                        radius::SM,
                    ),
                    window,
                    cx,
                )
                .role(gpui::Role::Button)
                .debug_selector(|| format!("agent-change-{}-{turn}-{}", run.session, target.key()))
                .aria_label(label.clone())
                .cursor_pointer()
                .when(theme.touch(), |el| {
                    el.min_h(px(s.control_height)).flex().items_center()
                })
                .px(px(8.))
                .py(px(4.))
                .rounded(px(radius::SM))
                .type_px(s.caption, s.line_caption)
                .child(label)
                .on_click(
                    cx.listener(move |panel, _, window, cx| panel.change(&doc, false, window, cx)),
                )
                .into_any_element()
            };
            column = column.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(r.item_gap))
                    .child(named)
                    .children(self.restore_button(
                        format!("{}-{turn}-{}", run.session, target.key()),
                        target,
                        window,
                        cx,
                    ))
                    .when(waiting && first_change && target.history.is_some(), |el| {
                        el.child(
                            div()
                                .debug_selector(|| {
                                    format!(
                                        "agent-history-{}-{turn}-{}",
                                        run.session,
                                        history.key()
                                    )
                                })
                                .child(
                                    Button::new(
                                        SharedString::from(format!(
                                            "agent-history-{}-{turn}-{}",
                                            run.session,
                                            history.key()
                                        )),
                                        t(cx, k::onboarding::HISTORY),
                                    )
                                    .text()
                                    .small()
                                    .on_click(cx.listener(
                                        move |panel, _, window, cx| {
                                            panel.change(&history, true, window, cx)
                                        },
                                    )),
                                ),
                        )
                    }),
            );
        }
        if self.said_nothing(run, turn) {
            column = column.child(
                div()
                    .debug_selector(|| "agent-no-reply".into())
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(3).solid())
                    .child(t(cx, dr_i18n::keys::agent_aside::NO_REPLY)),
            );
        }
        // The tokens stand on the line where it has room for them, in the
        // filled panel; elsewhere under the pointer.
        let roomy = self.beside.is_none() && self.columns(cx).is_some();
        let took = (turn == run.turn)
            .then(|| self.took(run, roomy, cx))
            .flatten();
        if turn != run.turn || run.state.is_terminal() {
            column = column.child(self.reply_foot(&run.session, turn, took, window, cx));
        }
        column.into_any_element()
    }

    /// What the end of `run` says it took, `None` before it is over. `full_line`:
    /// the tokens stand on the line, not under the pointer.
    fn took(&self, run: &RunSnapshot, full_line: bool, cx: &App) -> Option<reply::Took> {
        if !run.state.is_terminal() {
            return None;
        }
        let u = run.usage;
        let total_in = u.input_tokens.saturating_add(
            if run
                .config
                .as_ref()
                .is_some_and(|c| c.route.provider == dr_agent::Provider::Anthropic)
            {
                u.cached_input_tokens.saturating_add(u.cache_write_tokens)
            } else {
                0
            },
        );
        let duration_label = run
            .started_ms
            .zip(run.finished_ms)
            .filter(|(s, f)| f > s)
            .map(|(s, f)| format_duration_ms((f - s) as u64));
        let has_stats = total_in > 0
            || u.output_tokens > 0
            || duration_label.is_some()
            || !run.tools.is_empty();
        if !has_stats {
            return None;
        }
        let mut parts: Vec<String> = Vec::new();
        if let Some(dur) = duration_label {
            parts.push(tf(cx, k::usage::WORKED_FOR, &[("duration", &dur)]).to_string());
        }
        if !run.tools.is_empty() {
            parts.push(tf(cx, k::usage::TOOLS_COUNT, &[("count", &run.tools.len())]).to_string());
        }
        let brief = parts.join(" · ");
        if total_in > 0 || u.output_tokens > 0 {
            let net = total_in.saturating_sub(u.cached_input_tokens);
            parts.push(
                tf(
                    cx,
                    k::usage::INPUT_DETAIL,
                    &[
                        ("input", &format_compact_tokens(total_in)),
                        ("cacheRead", &format_compact_tokens(u.cached_input_tokens)),
                        ("cacheWrite", &format_compact_tokens(u.cache_write_tokens)),
                        ("net", &format_compact_tokens(net)),
                    ],
                )
                .to_string(),
            );
            parts.push(
                tf(
                    cx,
                    k::usage::OUTPUT_TURNS,
                    &[
                        ("output", &format_compact_tokens(u.output_tokens)),
                        ("turns", &run.rounds.max(1)),
                    ],
                )
                .to_string(),
            );
        }
        let full = parts.join(" · ");
        Some(if full_line || brief.is_empty() || brief == full {
            reply::Took {
                line: full,
                more: None,
            }
        } else {
            reply::Took {
                line: brief,
                more: Some(full),
            }
        })
    }

    fn change_target_label(&self, target: &data::ChangeTarget, cx: &App) -> SharedString {
        // What it is goes before its name: a template is often named like the
        // project it was saved from.
        let of_library = match target.kind.as_str() {
            "project_template" => Some(dr_i18n::keys::project_home::project_template::TITLE),
            "custom_module" => Some(dr_i18n::keys::module_bench::MY_MODULE),
            _ => None,
        };
        if let Some(kind) = of_library {
            let kind = t(cx, kind);
            return match &target.name {
                Some(name) => format!("{kind} · {}", head::cut(name.trim(), 36)).into(),
                None => kind,
            };
        }
        if let Some(book) = &self.book_view {
            let key = match target.kind.as_str() {
                "entry" => Some(format!("entry:{}", target.id)),
                "entry_template" | "template" => Some(format!("template:{}", target.id)),
                "timeline_view" => Some(format!("book-view:{}", target.id)),
                "asset" => Some(format!("material:{}", target.id)),
                _ => None,
            };
            if let Some(key) = key
                && let Some(nav_target) = dr_shell::nav::Target::from_key(&key)
                && let Some(title) = book.title(&nav_target)
                && !title.trim().is_empty()
            {
                return SharedString::from(title.to_owned());
            }
            let trashed = || Some(book.v3()?.trashed_titles.get(&target.id)?.clone());
            if let Some(name) = target.name.clone().or_else(trashed) {
                let name = head::cut(name.trim(), 36);
                return if target.gone {
                    tf(cx, dr_i18n::keys::agent_turn::REMOVED, &[("name", &name)])
                } else {
                    name
                };
            }
            if target.kind == "book" && !book.name.trim().is_empty() {
                return SharedString::from(book.name.clone());
            }
        }
        t(cx, k::TURN_CHANGES)
    }

    /// One image's square: its picture, or an empty place when this device
    /// does not hold it (CM4a). Read as an image named 「图片」.
    fn tile(
        &self,
        id: SharedString,
        thumb: Option<&images::Thumb>,
        size: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        use gpui::StyledImage as _;
        let p = Theme::of(window, cx).palette;
        let selector = id.to_string();
        let tile = div()
            .id(id)
            .debug_selector(move || selector)
            .role(gpui::Role::Image)
            .aria_label(t(cx, dr_i18n::keys::agent_images::IMAGE))
            .size(px(size))
            .flex_none()
            .rounded(px(radius::MD))
            .overflow_hidden()
            .bg(p.page.solid());
        match thumb {
            Some(images::Thumb::Ready(picture)) => tile.child(
                gpui::img(picture.clone())
                    .size_full()
                    .object_fit(gpui::ObjectFit::Cover),
            ),
            Some(images::Thumb::Loading) => tile,
            _ => tile
                .flex()
                .items_center()
                .justify_center()
                .child(sand::icon(sand::Icon::Image, 16., p.ink(4).solid())),
        }
    }

    /// The images waiting for the next message, each with its remove button.
    fn tray(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div().flex().flex_wrap().gap(px(8.));
        for (index, attached) in self.attached.iter().enumerate() {
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(self.tile(
                        SharedString::from(format!("agent-attachment-{index}")),
                        self.thumbs.get(&attached.image.sha256),
                        48.,
                        window,
                        cx,
                    ))
                    .child(
                        dr_ui::components::PanelIconButton::new(
                            ("agent-attachment-remove", index),
                            sand::Icon::Close,
                        )
                        .label(t(cx, dr_i18n::keys::agent_images::REMOVE))
                        .on_click(
                            cx.listener(move |panel, _, _, cx| panel.remove_attached(index, cx)),
                        ),
                    ),
            );
        }
        row.into_any_element()
    }

    fn transcript_is_near_bottom(&self) -> bool {
        if self.transcript_count == 0 {
            return true;
        }
        let max_y = self.transcript_list.max_offset_for_scrollbar().y;
        let offset_y = self.transcript_list.scroll_px_offset_for_scrollbar().y;
        max_y + offset_y < px(30.)
    }

    /// The transcript is about to be laid out in `size`. One read at its end
    /// stays there when its lines break anew in another width, or when a
    /// longer message being written leaves it less height.
    fn size_transcript(&mut self, size: gpui::Size<gpui::Pixels>) {
        let was = std::mem::replace(&mut self.transcript_size, size);
        if was != size && self.transcript_at_end {
            self.transcript_list.scroll_to(ListOffset {
                item_ix: self.transcript_count,
                offset_in_item: px(0.),
            });
        }
    }

    /// Bring one turn of the shown conversation to the top of the
    /// transcript, with as many earlier items as it takes to reach it.
    pub(super) fn go_to_turn(&mut self, session: &str, turn: u32, cx: &mut Context<Self>) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let items = snapshot.transcript();
        let Some(at) = items.iter().position(|item| match item {
            TranscriptItem::Message(m) => m.session == session && m.turn == turn,
            TranscriptItem::Run { run, turn: at } => run.session == session && *at == turn,
        }) else {
            return;
        };
        self.visible_limit = self.visible_limit.max(items.len() - at);
        self.transcript_goto = Some((session.to_owned(), turn));
        self.show_list = false;
        cx.notify();
    }

    fn build_transcript_rows(
        &mut self,
        show_unavailable: bool,
        cx: &mut Context<Self>,
    ) -> Vec<TranscriptRow> {
        let mut rows = Vec::new();
        let Some(snapshot) = self.snapshot.clone() else {
            rows.push(TranscriptRow::Header {
                show_unavailable,
                has_load_earlier: false,
            });
            rows.push(TranscriptRow::Continuation);
            return rows;
        };
        for message in &snapshot.messages {
            if let MessageContent::User { images, .. } = &message.content {
                for image in images.iter().flatten() {
                    self.transcript_thumb(image, cx);
                }
            }
        }
        let mut assistants: HashMap<(&str, u32), usize> = HashMap::new();
        let all_items = snapshot.transcript();
        let total_items = all_items.len();
        let skip = total_items.saturating_sub(self.visible_limit);
        self.transcript_skip = skip;
        rows.push(TranscriptRow::Header {
            show_unavailable,
            has_load_earlier: skip > 0,
        });
        let msg_ptrs: HashMap<*const ChatMessage, usize> = snapshot
            .messages
            .iter()
            .enumerate()
            .map(|(i, m)| (m as *const ChatMessage, i))
            .collect();
        let run_ptrs: HashMap<*const RunSnapshot, usize> = snapshot
            .runs
            .iter()
            .enumerate()
            .map(|(i, r)| (r as *const RunSnapshot, i))
            .collect();
        let mut last: HashMap<(&str, u32), *const ChatMessage> = HashMap::new();
        for message in &snapshot.messages {
            last.insert((&message.session, message.turn), message);
        }
        for (idx, item) in all_items.into_iter().enumerate() {
            match item {
                TranscriptItem::Message(message) => {
                    let ordinal = assistants
                        .entry((&message.session, message.turn))
                        .or_default();
                    let id = format!("assistant:{}:{}:{ordinal}", message.session, message.turn);
                    if matches!(message.content, MessageContent::Assistant { .. }) {
                        *ordinal += 1;
                    }
                    if idx >= skip
                        && let Some(&msg_ix) = msg_ptrs.get(&(message as *const ChatMessage))
                    {
                        let ends = !matches!(message.content, MessageContent::User { .. })
                            && last.get(&(message.session.as_str(), message.turn))
                                == Some(&(message as *const ChatMessage))
                            && !snapshot.runs.iter().any(|r| r.session == message.session);
                        rows.push(TranscriptRow::Message { msg_ix, id, ends });
                    }
                }
                TranscriptItem::Run { run, turn } => {
                    if idx >= skip
                        && let Some(&run_ix) = run_ptrs.get(&(run as *const RunSnapshot))
                    {
                        let ordinal = assistants
                            .get(&(run.session.as_str(), turn))
                            .copied()
                            .unwrap_or(0);
                        let id = format!("assistant:{}:{turn}:{ordinal}", run.session);
                        rows.push(TranscriptRow::Run { run_ix, turn, id });
                    }
                }
            }
        }
        rows.push(TranscriptRow::Continuation);
        rows
    }

    fn render_transcript_row(
        &mut self,
        row: &TranscriptRow,
        snapshot: Option<&ChatSnapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let r = Theme::of(window, cx).density.rail();
        match row {
            TranscriptRow::Header {
                show_unavailable,
                has_load_earlier,
            } => {
                let plan = self.plan_card(window, cx);
                if plan.is_none() && !*show_unavailable && !*has_load_earlier {
                    return div().h(px(r.pad_y)).into_any_element();
                }
                let mut col = div()
                    .flex()
                    .flex_col()
                    .gap(px(r.card_gap))
                    .min_w_0()
                    .pt(px(r.pad_y))
                    .px(px(r.pad_x))
                    .pb(px(r.card_gap));
                if let Some(plan) = plan {
                    col = col.child(plan);
                }
                if *show_unavailable {
                    col = col.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(r.item_gap))
                            .child(t(cx, k::UNAVAILABLE))
                            .child(
                                Button::new("agent-open-settings", t(cx, k::setup::OPEN_SETTINGS))
                                    .text()
                                    .small()
                                    .on_click(|_, window, cx| {
                                        dr_shell::settings::open_section(
                                            dr_shell::settings::registry::Section::Models,
                                            window,
                                            cx,
                                        )
                                    }),
                            ),
                    );
                }
                if *has_load_earlier {
                    col = col.child(
                        div().flex().justify_center().child(
                            Button::new("agent-load-earlier", t(cx, k::history::LOAD_EARLIER))
                                .text()
                                .small()
                                .on_click(cx.listener(|panel, _, _, cx| {
                                    panel.visible_limit = panel.visible_limit.saturating_add(40);
                                    cx.notify();
                                })),
                        ),
                    );
                }
                col.into_any_element()
            }
            TranscriptRow::Message { msg_ix, id, ends } => {
                let Some(message) = snapshot.and_then(|s| s.messages.get(*msg_ix)) else {
                    return div().into_any_element();
                };
                // One round of calls after another reads as one list.
                let gap = match snapshot.is_some_and(|s| calls::go_on(&s.messages, *msg_ix)) {
                    true => 0.0,
                    false if *ends => r.row_gap,
                    false => r.section_gap,
                };
                let foot =
                    ends.then(|| self.reply_foot(&message.session, message.turn, None, window, cx));
                let words = self.message(message, id, window, cx);
                if words.is_none() && foot.is_none() {
                    return div().into_any_element();
                }
                div()
                    .relative()
                    .w_full()
                    .px(px(r.pad_x))
                    .pb(px(gap))
                    .children(words)
                    .children(foot)
                    .children(self.hold_turn(&message.session, message.turn, cx))
                    .into_any_element()
            }
            TranscriptRow::Run { run_ix, turn, id } => {
                let Some(run) = snapshot.and_then(|s| s.runs.get(*run_ix)) else {
                    return div().into_any_element();
                };
                // The room of what shows at a reply's end is the gap too.
                let gap = if *turn != run.turn || run.state.is_terminal() {
                    r.row_gap
                } else {
                    r.section_gap
                };
                div()
                    .relative()
                    .w_full()
                    .px(px(r.pad_x))
                    .pb(px(gap))
                    .child(self.run(run, *turn, id, window, cx))
                    .children(self.hold_turn(&run.session, *turn, cx))
                    .into_any_element()
            }
            TranscriptRow::Continuation => div()
                .w_full()
                .px(px(r.pad_x))
                .pb(px(r.pad_y))
                .children(self.withdrawn_line(window, cx))
                .child(self.continuation_card(window, cx))
                .into_any_element(),
        }
    }

    /// What fills the model's context, for the dialog and the right column.
    fn context_body(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let (used, limit, percent, output_reserve, safety_margin) = self
            .context_metrics()
            .unwrap_or((0, 32_768, 0, 4_096, 3_276));
        let cp = self
            .snapshot
            .as_ref()
            .and_then(|snap| snap.context.as_ref());
        let bd = cp.map(|c| c.breakdown.clone()).unwrap_or_default();
        let window_total = bd.window.max(limit).max(1);
        let out_res = if bd.output_reserve > 0 {
            bd.output_reserve
        } else {
            output_reserve
        };
        let safety = if bd.safety_margin > 0 {
            bd.safety_margin
        } else {
            safety_margin
        };
        let free = window_total
            .saturating_sub(used)
            .saturating_sub(out_res)
            .saturating_sub(safety);
        let frac = |v: u64| (v as f32 / window_total as f32).clamp(0.0, 1.0);
        let summary_text = tf(
            cx,
            k::context::SUMMARY,
            &[
                ("used", &format_compact_tokens(used)),
                ("limit", &format_compact_tokens(window_total)),
                ("percent", &percent),
            ],
        );
        let bar = div()
            .w_full()
            .h(px(10.0))
            .rounded(px(radius::SM))
            .overflow_hidden()
            .bg(p.wash_active())
            .flex()
            .flex_row()
            .child(div().h_full().w(relative(frac(used))).bg(p.accent.solid()))
            .child(
                div()
                    .h_full()
                    .w(relative(frac(out_res)))
                    .bg(p.ink(3).alpha(0.55)),
            )
            .child(
                div()
                    .h_full()
                    .w(relative(frac(safety)))
                    .bg(p.ink(4).alpha(0.35)),
            )
            .child(div().h_full().flex_1());
        let legend_item = |dot_color: gpui::Hsla, label: SharedString, val: u64| {
            div()
                .max_w_full()
                .flex()
                .items_center()
                .gap(px(5.0))
                .font_role(Role::Index)
                .tabular_nums()
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(3).solid())
                .child(div().flex_none().size(px(8.0)).rounded_full().bg(dot_color))
                .child(div().min_w_0().child(text::wrapped(format!(
                    "{label} {}",
                    format_compact_tokens(val)
                ))))
        };
        let categories: &[(dr_i18n::Key, u64)] = &[
            (k::context::categories::SYSTEM_PROMPT, bd.system_prompt),
            (
                k::context::categories::TOOL_DEFINITIONS,
                bd.tool_definitions,
            ),
            (
                k::context::categories::PROVIDER_OVERHEAD,
                bd.provider_overhead,
            ),
            (k::context::categories::TASK_PLAN, bd.task_plan),
            (
                k::context::categories::TASK_CONSTRAINTS,
                bd.task_constraints,
            ),
            (k::context::categories::USER_MESSAGES, bd.user_messages),
            (
                k::context::categories::ASSISTANT_MESSAGES,
                bd.assistant_messages,
            ),
            (k::context::categories::THINKING, bd.thinking),
            (k::context::categories::TOOL_CALLS, bd.tool_calls),
            (k::context::categories::TOOL_RESULTS, bd.tool_results),
            (
                dr_i18n::keys::agent_context::LEFT_OUT_NOTE,
                bd.compaction_summaries,
            ),
        ];
        let mut cat_list = div().flex().flex_col().gap(px(4.0));
        for &(key, tokens) in categories {
            let pct = tokens
                .saturating_mul(100)
                .checked_div(used)
                .unwrap_or(0)
                .min(100);
            cat_list = cat_list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .type_px(s.caption, s.line_caption)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(p.ink(2).solid())
                            .child(text::wrapped(t(cx, key))),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_role(Role::Index)
                            .tabular_nums()
                            .text_color(p.ink(3).solid())
                            .child(format!("{} ({pct}%)", format_compact_tokens(tokens))),
                    ),
            );
        }
        let compaction_text = self
            .left_out(cx)
            .unwrap_or_else(|| t(cx, dr_i18n::keys::agent_context::ALL_SENT));
        // The body takes the card's width (it was a fixed 420 inside the
        // 420 card, its 20px padding pushing every row's end out past the
        // card's edge), and its words wrap there (2026-12-03).
        div()
            .debug_selector(|| "agent-context-body".into())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_role(Role::Structure)
                            .weight(weight::BOLD)
                            .tabular_nums()
                            .text_color(p.ink(1).solid())
                            .child(text::wrapped(summary_text)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_role(Role::Index)
                            .tabular_nums()
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(3).solid())
                            .child(tf(cx, k::context::SOURCES, &[("count", &bd.source_count)])),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "agent-context-description".into())
                    .min_w_0()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(3).solid())
                    .child(text::wrapped(t(cx, k::context::DESCRIPTION))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .weight(weight::MEDIUM)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(2).solid())
                            .child(t(cx, k::context::allocation::TITLE)),
                    )
                    .child(bar)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_x(px(12.0))
                            .gap_y(px(4.0))
                            .child(legend_item(
                                p.accent.solid(),
                                t(cx, k::context::allocation::INPUT),
                                used,
                            ))
                            .child(legend_item(
                                p.ink(3).alpha(0.55),
                                t(cx, k::context::allocation::OUTPUT),
                                out_res,
                            ))
                            .child(legend_item(
                                p.ink(4).alpha(0.35),
                                t(cx, k::context::allocation::SAFETY),
                                safety,
                            ))
                            .child(legend_item(
                                p.hairline(),
                                t(cx, k::context::allocation::FREE),
                                free,
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .pt(px(4.0))
                    .border_t(px(0.5))
                    .border_color(p.hairline())
                    .child(
                        div()
                            .weight(weight::MEDIUM)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(2).solid())
                            .child(t(cx, k::context::BREAKDOWN_TITLE)),
                    )
                    .child(cat_list),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .pt(px(4.0))
                    .border_t(px(0.5))
                    .border_color(p.hairline())
                    .child(
                        div()
                            .weight(weight::MEDIUM)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(2).solid())
                            .child(t(cx, dr_i18n::keys::agent_context::EARLIER)),
                    )
                    .child(
                        div()
                            .when(bd.compacted_count > 0, |el| {
                                el.debug_selector(|| "agent-context-left-out".into())
                            })
                            .min_w_0()
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(3).solid())
                            .child(text::wrapped(compaction_text)),
                    ),
            )
            .into_any_element()
    }

    fn context_modal(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.show_context_modal {
            return None;
        }
        let body = self.context_body(window, cx);
        let dismiss = cx.entity();
        let close = cx.entity();
        let dialog = Dialog::new("agent-context-modal", t(cx, k::context::TITLE))
            // 420 inside the card's 20px padding, as the body was meant.
            .width(460.0)
            .body(body)
            .action(
                Button::new("agent-context-close", t(cx, dr_i18n::keys::common::CLOSE))
                    .small()
                    .on_click(move |_, _, cx| {
                        close.update(cx, |panel, cx| {
                            panel.show_context_modal = false;
                            cx.notify();
                        });
                    }),
            )
            .on_close(move |_, cx| {
                dismiss.update(cx, |panel, cx| {
                    panel.show_context_modal = false;
                    cx.notify();
                });
            });
        Some(float(Place::Center, Layer::Dialog, dialog).into_any_element())
    }
}

impl Render for AgentPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.side_offer.0.set(self.can_have_side());
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let rename_focus = self.renaming.as_ref().map(|r| r.field.focus_handle(cx));
        let root = InlineEdit::wrap_outside_blur(
            div()
                .id("agent-panel")
                .tab_group()
                .on_key_down(|event, window, cx| {
                    let modifiers = &event.keystroke.modifiers;
                    if event.keystroke.key == "tab"
                        && !(modifiers.control
                            || modifiers.alt
                            || modifiers.platform
                            || modifiers.function)
                    {
                        cx.stop_propagation();
                        if modifiers.shift {
                            window.focus_prev(cx);
                        } else {
                            window.focus_next(cx);
                        }
                    }
                })
                // Esc closes the open 「模型与推理」 menu (the composer's own
                // Esc arrives as its `Cancelled`).
                .on_key_down(
                    cx.listener(|panel, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key != "escape" {
                            return;
                        }
                        if panel.config.open {
                            cx.stop_propagation();
                            panel.close_config(cx);
                        } else if panel.continuity.shown.is_some() {
                            cx.stop_propagation();
                            panel.dismiss_memory(window, cx);
                        }
                    }),
                )
                .size_full()
                .flex()
                .flex_col()
                .min_h_0()
                .min_w_0()
                .font_role(Role::Ui)
                .type_px(s.body, s.line_body)
                .text_color(p.ink(1).solid()),
            rename_focus,
        );
        // A 0.1 conversation is read only: no input block at all (四甲).
        if self.old.is_open() {
            return root.child(self.old_transcript(window, cx));
        }
        // Images are dropped anywhere on the Agent column (CM4a;
        // custom-modules.md §8: 「拖进 Agent 那一栏」), the composer included.
        let wash = p.wash_hover();
        let root = root
            .drag_over::<gpui::ExternalPaths>(move |style, _, _, _| style.bg(wash))
            .on_drop(cx.listener(|panel, paths: &gpui::ExternalPaths, _, cx| {
                panel.attach_paths(paths.paths().to_vec(), cx)
            }));
        let active = self.active().cloned();
        let phone = theme.touch();
        let columns = self.columns(cx);
        let filled = columns.is_some();
        self.let_pages_go();
        let error = self
            .error
            .as_ref()
            .or(self.hub.read(cx).error.as_ref())
            .map(|error| failures::failure(error, cx));
        let mut footer = div()
            .id("agent-composer-area")
            .debug_selector({
                let selector = self.sel("agent-composer-area");
                move || selector
            })
            .flex()
            .flex_col()
            .gap(px(r.item_gap))
            .px(px(r.pad_x))
            .py(px(r.pad_y))
            .flex_none();
        if let Some(run) = &active {
            let status_text = match run.state {
                State::Stopping => t(cx, k::pending::CANCELLING),
                State::RunningTools => t(cx, k::pending::COMMITTING),
                State::AwaitingAnswer => t(cx, k::control::QUESTION_TITLE),
                State::AwaitingPermission => t(cx, k::control::PERMISSION_TITLE),
                _ => {
                    if let Some(started) = run.started_ms {
                        let now = chrono::Utc::now().timestamp_millis();
                        let secs = ((now - started).max(0) / 1000) as u64;
                        if secs >= 1 {
                            tf(cx, k::pending::WITH_SECONDS, &[("seconds", &secs)])
                        } else {
                            t(cx, k::pending::NOW)
                        }
                    } else {
                        t(cx, k::pending::NOW)
                    }
                }
            };
            footer = footer.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(r.item_gap))
                    .type_px(s.caption, s.line_caption)
                    .tabular_nums()
                    .text_color(p.ink(3).solid())
                    .child(sand::thinking(
                        15.,
                        p.ink(3).solid(),
                        run.state == State::Streaming,
                        window,
                        cx,
                    ))
                    .child(status_text),
            );
        }
        // Under the composer, one row: the 「模型与推理」 entry at its start,
        // stop, steer and send at its end (2026-12-03; 0.1's composer bar,
        // outside the field now).
        let config_bounds =
            dr_ui::components::overlay::use_bounds(config::ENTRY_BOUNDS, window, cx);
        // A side chat runs with what its conversation is set to; a phone
        // has the entry in its card.
        let config_entry = (self.beside.is_none() && !phone)
            .then(|| self.config_entry(config_bounds.clone(), window, cx))
            .flatten();
        // No entry (no model to choose any more): no menu either.
        let config_menu = if config_entry.is_some() {
            self.config_menu(config_bounds, window, cx)
        } else {
            None
        };
        let question = active.as_ref().is_some_and(|r| r.question.is_some());
        let send_label = t(
            cx,
            if question {
                k::composer::ANSWER
            } else if active.is_some() {
                k::composer::STEER
            } else {
                k::composer::SEND
            },
        );
        // Answering is sending; steering joins the running task (0.1).
        let send = dr_ui::components::IconButton::new(
            SharedString::from(self.sel("agent-send")),
            if active.is_some() && !question {
                sand::Icon::LiftBent
            } else {
                sand::Icon::Lift
            },
        )
        .tone(glass::Tone::Accent)
        .label(send_label.clone())
        .tooltip(if active.is_some() && !question {
            t(cx, k::composer::STEER_TITLE)
        } else {
            send_label
        })
        .disabled(
            self.busy
                || self.book.is_none()
                || self.controller.is_none()
                || dr_shell::release::is_releasing(cx),
        )
        .on_click(cx.listener(|panel, _, window, cx| panel.submit(window, cx)));
        let send = if phone { send.across(HIT) } else { send };
        let stop = active
            .is_some()
            .then(|| {
                dr_ui::components::IconButton::new(
                    SharedString::from(self.sel("agent-stop")),
                    sand::Icon::Stop,
                )
                .label(t(cx, k::composer::STOP))
                .tooltip(t(cx, k::composer::STOP_AFTER_TOOL_TITLE))
                .disabled(self.busy)
                .on_click(cx.listener(|panel, _, _, cx| panel.stop(cx)))
            })
            .map(|stop| if phone { stop.across(HIT) } else { stop });
        // A phone's composer is one row, its buttons beside the field.
        let (stop, send, beside) = if phone {
            (None, None, stop.into_iter().chain([send]).collect())
        } else {
            (stop, Some(send), Vec::new())
        };
        let bar = div()
            .id("agent-composer-bar")
            .debug_selector({
                let selector = self.sel("agent-composer-bar");
                move || selector
            })
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(r.item_gap))
            .child(div().flex().items_center().children(config_entry))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(r.item_gap))
                    .children(stop)
                    .children(send),
            )
            .children(config_menu);
        footer = footer
            .when(!self.attached.is_empty(), |el| {
                el.child(self.tray(window, cx))
            })
            .child({
                let field = div()
                    .debug_selector({
                        let selector = self.sel("agent-composer-field");
                        move || selector
                    })
                    .key_context("DrAgentComposer")
                    // ⌘V with an image or files on the clipboard attaches
                    // them; anything with text is the field's own paste.
                    .capture_action(cx.listener(|panel, _: &dr_ui::input::field::Paste, _, cx| {
                        if panel.paste_images(cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .map(|el| match phone {
                        true => el.child(self.phone_field(window, cx)),
                        false => el.child(self.linked.clone()),
                    });
                match phone {
                    true => div()
                        .flex()
                        .items_end()
                        .gap(px(r.item_gap))
                        .child(field.flex_1().min_w_0())
                        .children(beside)
                        .into_any_element(),
                    false => field.into_any_element(),
                }
            })
            .when(!phone, |el| el.child(bar));
        let context_modal = self.context_modal(window, cx);
        // A phone has the memories in its card.
        let memory = match phone {
            true => self.phone_sheet(window, cx),
            false => self.memory_float(window, cx),
        };
        let title = if self.beside.is_some() {
            self.side_header(window, cx)
        } else if filled || phone {
            // It is in the head.
            None
        } else {
            Some(self.title_row(window, cx))
        };
        let transcript_area = self.transcript_area(filled, window, cx);

        if let Some(columns) = columns {
            let rewind_col = columns
                .history
                .then(|| self.render_rewind_column(window, cx));
            let aside_col = columns
                .aside
                .map(|width| self.render_aside(width, window, cx));
            let chat_col = div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .flex()
                .flex_col()
                .children(title)
                .child(transcript_area)
                .when_some(error, |el, error| {
                    let line = div()
                        .px(px(r.pad_x))
                        .py(px(r.row_gap))
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.danger.solid())
                        .child(text::wrapped(error));
                    el.child(readable(line.into_any_element(), true))
                })
                .child(readable(footer.into_any_element(), true));
            let row = div()
                .id("agent-columns")
                .debug_selector(|| "agent-columns".into())
                .relative()
                .flex_1()
                .w_full()
                .min_h_0()
                .flex()
                .flex_row()
                .on_drag_move(cx.listener(
                    |panel, event: &gpui::DragMoveEvent<SheetResizeDrag>, _, cx| {
                        panel.drag_aside(column_width_from_drag(event), cx);
                    },
                ))
                .children(rewind_col)
                .child(chat_col)
                .children(aside_col);
            return root.child(row).children(context_modal).children(memory);
        }

        root.when(phone, |el| el.relative())
            .children(title)
            .child(transcript_area)
            .when_some(error, |el, error| {
                el.child(
                    div()
                        .px(px(r.pad_x))
                        .py(px(r.row_gap))
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.danger.solid())
                        .child(text::wrapped(error)),
                )
            })
            // A tap in it counts while the conversation still coasts.
            .child(footer.when(phone, |el| el.relative().child(dr_ui::touch::fixed())))
            .children(context_modal)
            .children(memory)
    }
}

/// `el`, no wider than words are read well, in the middle of a filled
/// panel's conversation.
fn readable(el: AnyElement, filled: bool) -> AnyElement {
    if !filled {
        return el;
    }
    div()
        .w_full()
        .flex_none()
        .flex()
        .justify_center()
        .child(div().w_full().min_w_0().max_w(px(aside::READING)).child(el))
        .into_any_element()
}

fn format_compact_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn format_duration_ms(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms}ms")
    } else if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1_000.0)
    } else {
        let secs = ms / 1_000;
        format!("{}m{}s", secs / 60, secs % 60)
    }
}

fn paint_context_ring(percent: u64, track: gpui::Hsla, fill: gpui::Hsla) -> AnyElement {
    let frac = (percent as f32 / 100.0).clamp(0.0, 1.0);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let cx_pt = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy_pt = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let r = (f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.5 - 2.0)
                .max(3.0);
            let steps = 28usize;
            let mut track_path = PathBuilder::stroke(px(2.0));
            for i in 0..=steps {
                let angle =
                    (i as f32 / steps as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                let pt = point(px(cx_pt + r * angle.cos()), px(cy_pt + r * angle.sin()));
                if i == 0 {
                    track_path.move_to(pt);
                } else {
                    track_path.line_to(pt);
                }
            }
            if let Ok(built) = track_path.build() {
                window.paint_path(built, track);
            }
            if frac > 0.005 {
                let arc_steps = ((steps as f32 * frac).ceil() as usize).max(2);
                let mut fill_path = PathBuilder::stroke(px(2.2));
                for i in 0..=arc_steps {
                    let t = (i as f32 / arc_steps as f32) * frac;
                    let angle = t * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                    let pt = point(px(cx_pt + r * angle.cos()), px(cy_pt + r * angle.sin()));
                    if i == 0 {
                        fill_path.move_to(pt);
                    } else {
                        fill_path.line_to(pt);
                    }
                }
                if let Ok(built) = fill_path.build() {
                    window.paint_path(built, fill);
                }
            }
        },
    )
    .size(px(18.0))
    .into_any_element()
}

/// Why an image cannot go with the message, in the author's language.
fn image_error(error: dr_agent::ImageError, cx: &App) -> String {
    use dr_agent::{ImageError, images};
    use dr_i18n::keys::agent_images as k;
    match error {
        ImageError::Unsupported => t(cx, k::UNSUPPORTED).to_string(),
        ImageError::TooLarge => tf(
            cx,
            k::TOO_LARGE,
            &[
                ("size", &(images::MAX_IMAGE_BYTES / 1024 / 1024)),
                ("side", &images::MAX_IMAGE_SIDE),
            ],
        )
        .to_string(),
        ImageError::TooMany => {
            tf(cx, k::TOO_MANY, &[("max", &images::MAX_IMAGES_PER_MESSAGE)]).to_string()
        }
    }
}
