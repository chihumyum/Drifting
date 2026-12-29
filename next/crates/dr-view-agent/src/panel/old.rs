//! 「0.1 的旧对话」 (2026-11-21, the author chose 三甲, 四甲 and 五甲; see
//! `m31-agent-panel.md`): the 0.1 conversations an import archived beside
//! this library, read through `dr_import_v1::agent_archive`.
//!
//! - 「历史」 lists this book's new conversations, then a section headed
//!   「Drifting 0.1」 (the import dialog's eyebrow, never translated) with its
//!   count, folding like the material library's sections, listing the
//!   book's 0.1 conversations newest first. The section is there only when
//!   this library has an archive with conversations of this book; the
//!   archive is beside the library on the device that imported, so the
//!   conversations follow their book and only on that device.
//! - An opened old conversation is read only: the head is the back arrow
//!   and its title, then 「Drifting 0.1 · date」, then its turns; there is no
//!   input block. A tool call is one grey line with the 0.1 tool's name.
//! - One search box at the top of 「历史」, without placeholder text (the
//!   book search has none), searches the titles and what the author and
//!   the Agent wrote, new and old together, off the main thread; a new
//!   query cancels the one before. Pressing a hit opens that conversation;
//!   an old one opens at the turn the hit is in.
//!
//! Nothing of a conversation goes to a log.

use std::{
    ops::Range,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use dr_i18n::keys;
use dr_import_v1::agent_archive::{self as archive, Archive, Conversation, Matches, Speaker, Turn};
use dr_ui::{
    components::{EmptyState, PanelIconButton, SectionHeader},
    fonts::weight,
    input::{FieldEvent, TextField},
    sand::Icon,
    tokens::radius,
};
use gpui::{FocusHandle, HighlightStyle, ListAlignment, ListOffset, ListState, StyledText, list};

use super::*;
use crate::controller::AgentController;

/// The import dialog's eyebrow (`dr-view-import`), never translated.
pub const EYEBROW: &str = "Drifting 0.1";
/// How long typing pauses before a search runs (the book search's).
const DEBOUNCE: Duration = Duration::from_millis(90);
/// The text kept before and after the query in a hit's line.
const BEFORE: usize = 12;
const AFTER: usize = 16;

pub(super) struct Old {
    /// The book `list` is for; set when its reading starts.
    book: Option<BookId>,
    list: Option<std::rc::Rc<Vec<Conversation>>>,
    reading: bool,
    generation: u64,
    collapsed: bool,
    opened: Option<Opened>,
    opening: u64,
    resolving: bool,
    field: Entity<TextField>,
    query: String,
    results: Option<std::rc::Rc<Results>>,
    searching: Option<Task<()>>,
    cancel: Arc<AtomicBool>,
    request: u64,
    pub(super) keyboard: FocusHandle,
}

struct Opened {
    conversation: Conversation,
    /// The page has the keyboard: there is no input block to have it, and
    /// from nothing on the screen no shortcut and no button of the shell
    /// is heard. Not yet taken while `true`.
    waits: bool,
    turns: Option<std::rc::Rc<Vec<Turn>>>,
    list: ListState,
    /// The turn a search hit is in, to open at.
    reveal: Option<usize>,
    serial: u64,
}

/// A search's hits, new conversations first, each group in the list's order.
pub struct Results {
    pub query: String,
    pub new: Vec<(ConversationId, String, Matches)>,
    pub old: Vec<archive::Found>,
}

impl Results {
    fn occurrences(&self) -> usize {
        self.new.iter().map(|(.., m)| m.occurrences).sum::<usize>()
            + self
                .old
                .iter()
                .map(|f| f.matches.occurrences)
                .sum::<usize>()
    }
}

impl Old {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AgentPanel>) -> (Self, Subscription) {
        let field =
            cx.new(|cx| TextField::new("agent-history-search", window, cx).icon(Icon::Search));
        let sub = cx.subscribe(&field, |panel, field, event, cx| match event {
            FieldEvent::Changed(text) => panel.history_query(text.clone(), DEBOUNCE, cx),
            FieldEvent::Cancelled if !field.read(cx).text().is_empty() => {
                field.update(cx, |f, cx| f.set_text("", cx));
                panel.history_query(String::new(), Duration::ZERO, cx);
            }
            _ => {}
        });
        (
            Self {
                book: None,
                list: None,
                reading: false,
                generation: 0,
                collapsed: false,
                opened: None,
                opening: 0,
                resolving: false,
                field,
                query: String::new(),
                results: None,
                searching: None,
                cancel: Arc::default(),
                request: 0,
                keyboard: cx.focus_handle(),
            },
            sub,
        )
    }

    pub(super) fn is_open(&self) -> bool {
        self.opened.is_some()
    }

    pub(super) fn opened_id(&self) -> Option<&str> {
        self.opened.as_ref().map(|o| o.conversation.id.as_str())
    }

    /// Another conversation is shown: the old one closes.
    pub(super) fn leave(&mut self) {
        self.opening += 1;
        self.resolving = false;
        self.opened = None;
    }

    pub(super) fn settled(&self) -> bool {
        !self.reading
            && !self.resolving
            && self.searching.is_none()
            && self.opened.as_ref().is_none_or(|o| o.turns.is_some())
    }
}

/// The library folder the controller's workspace is in.
fn library_root(controller: &AgentController) -> Option<PathBuf> {
    controller
        .with_workspace_read(|ws| Ok(ws.library().paths().root.clone()))
        .ok()
}

/// `None` (no section) when there is no archive or it cannot be read; the
/// log says why, without a word of a conversation.
fn open_archive(controller: &AgentController) -> Option<Archive> {
    match Archive::open(&library_root(controller)?) {
        Ok(archive) => archive,
        Err(error) => {
            log::warn!("the 0.1 Agent conversations could not be read: {error}");
            None
        }
    }
}

/// Where a query is in the new conversations, in the list's order.
fn search_new(
    controller: &AgentController,
    book: &BookId,
    conversations: Vec<(ConversationId, String)>,
    query: &str,
    cancel: &AtomicBool,
) -> Option<Vec<(ConversationId, String, Matches)>> {
    let mut found = Vec::new();
    for (id, title) in conversations {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let Ok(snapshot) = controller.snapshot(book, &id) else {
            continue;
        };
        let mut turns = Vec::new();
        for (i, message) in snapshot.messages.iter().enumerate() {
            match &message.content {
                MessageContent::User { text, .. } => turns.push((i, Speaker::User, text.as_str())),
                MessageContent::Assistant { message } => {
                    for block in &message.blocks {
                        if let ContentBlock::Text { text, .. } = block {
                            turns.push((i, Speaker::Agent, text.as_str()));
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(matches) = archive::find_in(&title, turns, query) {
            found.push((id, title, matches));
        }
    }
    Some(found)
}

/// What a new conversation is called in the list.
fn new_title(item: &ConversationSummary, cx: &App) -> String {
    shown_title(item, usize::MAX, cx).to_string()
}

/// The local date of a 0.1 conversation's last change.
fn date(ms: Option<i64>) -> Option<String> {
    let at = chrono::DateTime::from_timestamp_millis(ms?)?;
    Some(
        at.with_timezone(&chrono::Local)
            .format("%Y-%m-%d")
            .to_string(),
    )
}

/// The line of a hit: some text around the first place the query is, with
/// every place it is in that line.
fn snippet(text: &str, at: &Range<usize>, query: &str) -> (String, Vec<Range<usize>>) {
    let line: String = text
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let start = line[..at.start]
        .char_indices()
        .rev()
        .nth(BEFORE - 1)
        .map_or(0, |(i, _)| i);
    let end = line[at.end..]
        .char_indices()
        .nth(AFTER)
        .map_or(line.len(), |(i, _)| at.end + i);
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    let offset = out.len();
    out.push_str(&line[start..end]);
    if end < line.len() {
        out.push('…');
    }
    let hits = archive::find_all(&out[offset..], query)
        .into_iter()
        .map(|r| r.start + offset..r.end + offset)
        .collect();
    (out, hits)
}

struct Row {
    selector: String,
    title: SharedString,
    hits: Vec<Range<usize>>,
    line: Option<(SharedString, String, Vec<Range<usize>>)>,
}

impl AgentPanel {
    /// Reads this book's 0.1 conversations once per book and library.
    pub(super) fn load_old(&mut self, cx: &mut Context<Self>) {
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            return;
        };
        if self.old.book.as_ref() == Some(&book) || controller.is_closed() {
            return;
        }
        self.old.book = Some(book.clone());
        self.old.list = None;
        self.old.reading = true;
        let generation = self.old.generation;
        cx.spawn(async move |this, cx| {
            let list = cx
                .background_executor()
                .spawn(async move {
                    open_archive(&controller)
                        .and_then(|archive| match archive.conversations(book.as_str()) {
                            Ok(list) => Some(list),
                            Err(error) => {
                                log::warn!(
                                    "the 0.1 Agent conversations could not be listed: {error}"
                                );
                                None
                            }
                        })
                        .unwrap_or_default()
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                if panel.old.generation != generation {
                    return;
                }
                panel.old.reading = false;
                panel.old.list = Some(std::rc::Rc::new(list));
                cx.notify();
            });
        })
        .detach();
    }

    /// Forgets the list read for a book (another book or library).
    pub(super) fn forget_old_list(&mut self) {
        self.old.generation += 1;
        self.old.book = None;
        self.old.list = None;
        self.old.reading = false;
    }

    /// Another book: nothing of the last one's history stays.
    pub(super) fn reset_old(&mut self, cx: &mut Context<Self>) {
        self.forget_old_list();
        self.old.leave();
        self.old.collapsed = false;
        self.old.field.update(cx, |f, cx| {
            f.set_text("", cx);
            f.set_meta(None, cx);
        });
        self.history_query(String::new(), Duration::ZERO, cx);
    }

    /// The keyboard of the page an old conversation is read on.
    pub fn old_keyboard(&self) -> FocusHandle {
        self.old.keyboard.clone()
    }

    /// This book's 0.1 conversations, newest first; `None` until read.
    pub fn old_conversations(&self) -> Option<&[Conversation]> {
        self.old.list.as_deref().map(Vec::as_slice)
    }

    /// The 0.1 conversation shown read only, and its turns once read.
    pub fn old_conversation(&self) -> Option<(&Conversation, Option<&[Turn]>)> {
        self.old
            .opened
            .as_ref()
            .map(|o| (&o.conversation, o.turns.as_deref().map(Vec::as_slice)))
    }

    /// The first item the opened old conversation's list shows (0 is
    /// 「Drifting 0.1 · date」, then one per turn).
    pub fn old_scroll_top(&self) -> Option<usize> {
        self.old
            .opened
            .as_ref()
            .map(|o| o.list.logical_scroll_top().item_ix)
    }

    /// The search box at the top of 「历史」.
    pub fn history_search(&self) -> Entity<TextField> {
        self.old.field.clone()
    }

    /// The hits of the last search that finished.
    pub fn history_results(&self) -> Option<&Results> {
        self.old.results.as_deref()
    }

    pub fn history_shown(&self) -> bool {
        self.show_list && self.old.opened.is_none()
    }

    /// 「历史」, as its button opens and closes it.
    pub fn show_history(&mut self, show: bool, cx: &mut Context<Self>) {
        self.show_list = show;
        if dr_ui::touch::is_phone(cx) {
            self.phone_history(show);
        }
        self.old.opened = None;
        if show {
            // At its search box and the latest ones.
            self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        }
        self.refresh(cx);
        cx.notify();
    }

    /// Types `text` into the search box and searches at once.
    pub fn set_history_query(&mut self, text: &str, cx: &mut Context<Self>) {
        self.old.field.update(cx, |f, cx| f.set_text(text, cx));
        self.history_query(text.to_owned(), Duration::ZERO, cx);
    }

    /// Opens the listed 0.1 conversation `id`; `false` when it is not listed.
    pub fn open_old_conversation(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(conversation) = self
            .old
            .list
            .as_ref()
            .and_then(|list| list.iter().find(|c| c.id == id).cloned())
        else {
            return false;
        };
        self.return_to_review = None;
        self.open_old(conversation, None, cx);
        true
    }

    /// Open a conversation referenced by a comment's 「打开对话」: handles both
    /// live v2 conversations and archived 0.1 conversations (whether their id
    /// is a UUID or a legacy string), preserving `self.return_to_review`.
    pub(super) fn open_from_review(&mut self, id: String, cx: &mut Context<Self>) {
        let parsed = ConversationId::parse(&id).ok();
        if let Some(conv_id) = &parsed
            && self.conversations.iter().any(|c| c.id == *conv_id)
        {
            self.select_conversation_keep_return(conv_id.clone(), cx);
            return;
        }
        if let Some(conversation) = self
            .old
            .list
            .as_ref()
            .and_then(|list| list.iter().find(|c| c.id == id).cloned())
        {
            self.show_list = false;
            self.open_old(conversation, None, cx);
            return;
        }
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            if let Some(conv_id) = parsed {
                self.select_conversation_keep_return(conv_id, cx);
            }
            return;
        };
        if let Some(conv_id) = &parsed
            && controller
                .active_control_for_conversation(conv_id)
                .is_some()
        {
            self.select_conversation_keep_return(conv_id.clone(), cx);
            return;
        }
        self.old.opening += 1;
        let serial = self.old.opening;
        self.old.resolving = true;
        enum Found {
            Live(ConversationId),
            Old(Conversation),
            Fallback(ConversationId),
            Missing,
        }
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    if let Some(conv_id) = &parsed {
                        let doc_id = dr_model::DocId::Conversation(conv_id.clone()).to_string();
                        let live = controller
                            .with_workspace_read(|ws| {
                                Ok(ws.library().doc_info(&doc_id).ok().flatten().is_some())
                            })
                            .unwrap_or(false);
                        if live {
                            return Found::Live(conv_id.clone());
                        }
                    }
                    if let Some(archive) = open_archive(&controller)
                        && let Ok(Some(conv)) = archive.conversation(book.as_str(), &id)
                    {
                        return Found::Old(conv);
                    }
                    match parsed {
                        Some(conv_id) => Found::Fallback(conv_id),
                        None => Found::Missing,
                    }
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                if panel.old.opening != serial {
                    return;
                }
                panel.old.resolving = false;
                match found {
                    Found::Live(conv_id) | Found::Fallback(conv_id) => {
                        panel.select_conversation_keep_return(conv_id, cx);
                    }
                    Found::Old(conv) => {
                        panel.show_list = false;
                        panel.open_old(conv, None, cx);
                    }
                    Found::Missing => {
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn open_old(
        &mut self,
        conversation: Conversation,
        reveal: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            return;
        };
        self.old.opening += 1;
        let serial = self.old.opening;
        self.phone = Default::default();
        self.expanded.retain(|key| !key.starts_with("old:"));
        self.old.opened = Some(Opened {
            conversation: conversation.clone(),
            waits: true,
            turns: None,
            list: ListState::new(1, ListAlignment::Top, px(600.)),
            reveal,
            serial,
        });
        cx.spawn(async move |this, cx| {
            let turns = cx
                .background_executor()
                .spawn(async move {
                    let archive = open_archive(&controller)?;
                    match archive.turns(book.as_str(), &conversation) {
                        Ok(turns) => turns,
                        Err(error) => {
                            log::warn!("a 0.1 Agent conversation could not be read: {error}");
                            None
                        }
                    }
                })
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |panel, cx| {
                let Some(opened) = panel.old.opened.as_mut().filter(|o| o.serial == serial) else {
                    return;
                };
                opened.list.reset(turns.len() + 1);
                if let Some(turn) = opened.reveal.filter(|t| *t < turns.len()) {
                    opened.list.scroll_to(ListOffset {
                        item_ix: turn + 1,
                        offset_in_item: px(0.),
                    });
                }
                opened.turns = Some(std::rc::Rc::new(turns));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Back from an old conversation to 「历史」 as it was.
    pub fn close_old(&mut self, cx: &mut Context<Self>) {
        self.old.opened = None;
        self.show_list = true;
        if dr_ui::touch::is_phone(cx) {
            self.phone_history(true);
        }
        cx.notify();
    }

    fn history_query(&mut self, text: String, wait: Duration, cx: &mut Context<Self>) {
        self.old.request += 1;
        let request = self.old.request;
        self.old.cancel.store(true, Ordering::Relaxed);
        self.old.cancel = Arc::default();
        self.old.query = text.trim().to_owned();
        if self.old.query.is_empty() {
            self.old.searching = None;
            self.old.results = None;
            self.old.field.update(cx, |f, cx| f.set_meta(None, cx));
            cx.notify();
            return;
        }
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            self.old.searching = None;
            return;
        };
        let news: Vec<(ConversationId, String)> = self
            .conversations
            .iter()
            .map(|item| (item.id.clone(), new_title(item, cx)))
            .collect();
        let (query, cancel) = (self.old.query.clone(), self.old.cancel.clone());
        // A newer query drops this one, waiting or running.
        self.old.searching = Some(cx.spawn(async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let asked = query.clone();
            let results = cx
                .background_executor()
                .spawn(async move {
                    let new = search_new(&controller, &book, news, &query, &cancel)?;
                    let old = match open_archive(&controller)
                        .map(|archive| archive.search(book.as_str(), &query, &cancel))
                    {
                        None => Vec::new(),
                        Some(Ok(found)) => found,
                        Some(Err(archive::Error::Cancelled)) => return None,
                        Some(Err(error)) => {
                            log::warn!(
                                "the 0.1 Agent conversations could not be searched: {error}"
                            );
                            Vec::new()
                        }
                    };
                    Some(Results { query, new, old })
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                if panel.old.request != request || panel.old.query != asked {
                    return;
                }
                panel.old.searching = None;
                let Some(results) = results else {
                    return;
                };
                let groups = results.new.len() + results.old.len();
                let meta = (groups > 0).then(|| {
                    tf(
                        cx,
                        keys::global_search::STATS,
                        &[("groups", &groups), ("occurrences", &results.occurrences())],
                    )
                });
                panel.old.field.update(cx, |f, cx| f.set_meta(meta, cx));
                panel.old.results = Some(std::rc::Rc::new(results));
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn hit_style(&self, window: &Window, cx: &App) -> HighlightStyle {
        HighlightStyle {
            font_weight: Some(weight::SEMIBOLD),
            color: Some(Theme::of(window, cx).palette.ink(1).solid()),
            ..Default::default()
        }
    }

    fn row(
        &self,
        row: Row,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let hit = self.hit_style(window, cx);
        let lit = |hits: Vec<Range<usize>>| hits.into_iter().map(move |r| (r, hit));
        let selector = row.selector.clone();
        div()
            .id(SharedString::from(row.selector))
            .debug_selector(move || selector)
            .role(gpui::Role::Button)
            .aria_label(row.title.clone())
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            // Its words on the line of the panel's; the wash hangs over it.
            .mx(px(-6.))
            .px(px(6.))
            .py(px(5.))
            .rounded(px(radius::SM))
            .cursor_pointer()
            .text_color(p.ink(2).solid())
            .hover(move |st| st.bg(p.wash_hover()).text_color(p.ink(1).solid()))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(StyledText::new(row.title).with_highlights(lit(row.hits))),
            )
            .when_some(row.line, |el, (who, text, hits)| {
                el.child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .min_w_0()
                        .type_px(s.caption, s.line_caption)
                        .child(
                            div()
                                .flex_none()
                                .font_role(Role::Index)
                                .text_color(p.ink(4).solid())
                                .child(who),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_color(p.ink(3).solid())
                                .child(StyledText::new(text).with_highlights(lit(hits))),
                        ),
                )
            })
            .on_click(cx.listener(move |panel, _, window, cx| on_click(panel, window, cx)))
            .into_any_element()
    }

    /// The section's head: 「Drifting 0.1」 and its count; it folds the
    /// listing (as the material library's sections do), a search's is still.
    fn section(
        &self,
        count: usize,
        folds: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let collapsed = self.old.collapsed;
        let mut header = SectionHeader::new(EYEBROW).count(count.to_string());
        if folds {
            header = header.trailing(sand::icon(
                if collapsed {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                },
                11.,
                p.ink(4).solid(),
            ));
        }
        div()
            .id("agent-history-old")
            .debug_selector(|| "agent-history-old".into())
            .role(if folds {
                gpui::Role::Button
            } else {
                gpui::Role::Heading
            })
            .aria_label(EYEBROW)
            .when(folds, |el| el.aria_expanded(!collapsed))
            .mt(px(10.))
            .min_h(px(24.))
            .mx(px(-6.))
            .px(px(6.))
            .rounded(px(radius::SM))
            .flex()
            .items_center()
            .child(header)
            .when(folds, |el| {
                el.cursor_pointer()
                    .hover(move |st| st.bg(p.wash_hover()))
                    .on_click(cx.listener(|panel, _, _, cx| {
                        panel.old.collapsed = !panel.old.collapsed;
                        cx.notify();
                    }))
            })
            .into_any_element()
    }

    /// 「历史」: the search box, the new conversations, the 0.1 section.
    pub(super) fn history(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let mut column = div().flex().flex_col().gap(px(2.)).min_w_0().child(
            div()
                .debug_selector(|| "agent-history-search".into())
                .mb(px(r.item_gap))
                .child(self.old.field.clone()),
        );
        let untitled = t(cx, k::history::UNTITLED);
        let who = |speaker: Speaker, cx: &App| {
            t(
                cx,
                match speaker {
                    Speaker::User => k::working_memory::AUTHOR,
                    Speaker::Agent => k::working_memory::AGENT,
                },
            )
        };
        let line = |m: &Matches, query: &str, cx: &App| {
            m.first.as_ref().map(|hit| {
                let (text, hits) = snippet(&hit.text, &hit.at, query);
                (who(hit.speaker, cx), text, hits)
            })
        };
        if let Some(results) = self
            .old
            .results
            .clone()
            .filter(|_| !self.old.query.is_empty())
        {
            if results.new.is_empty() && results.old.is_empty() {
                return column
                    .child(
                        div()
                            .debug_selector(|| "agent-history-none".into())
                            .w_full()
                            .child(
                                EmptyState::new(
                                    "agent-history-none-state",
                                    t(cx, keys::global_search::NO_RESULTS),
                                )
                                .icon(Icon::Search),
                            ),
                    )
                    .into_any_element();
            }
            for (id, title, matches) in &results.new {
                let (title, hits) = if title.is_empty() {
                    (untitled.clone(), Vec::new())
                } else {
                    (title.clone().into(), matches.title.clone())
                };
                let id = id.clone();
                let row = Row {
                    selector: format!("agent-history-new-{id}"),
                    title,
                    hits,
                    line: line(matches, &results.query, cx),
                };
                column = column.child(self.row(
                    row,
                    move |panel, _, cx| panel.select_conversation(id.clone(), cx),
                    window,
                    cx,
                ));
            }
            if !results.old.is_empty() {
                column = column.child(self.section(results.old.len(), false, window, cx));
                for found in &results.old {
                    let (title, hits) = if found.conversation.title.is_empty() {
                        (untitled.clone(), Vec::new())
                    } else {
                        (
                            found.conversation.title.clone().into(),
                            found.matches.title.clone(),
                        )
                    };
                    let conversation = found.conversation.clone();
                    let reveal = found.matches.first.as_ref().map(|hit| hit.turn);
                    let row = Row {
                        selector: format!("agent-history-old-{}", conversation.id),
                        title,
                        hits,
                        line: line(&found.matches, &results.query, cx),
                    };
                    column = column.child(self.row(
                        row,
                        move |panel, _, cx| {
                            panel.return_to_review = None;
                            panel.open_old(conversation.clone(), reveal, cx);
                        },
                        window,
                        cx,
                    ));
                }
            }
            return column.into_any_element();
        }
        let old = self.old.list.clone().unwrap_or_default();
        if self.conversations.is_empty() && old.is_empty() {
            return column
                .child(
                    EmptyState::new("agent-history-empty", t(cx, k::history::EMPTY))
                        .icon(Icon::Comment),
                )
                .into_any_element();
        }
        let items: Vec<(ConversationId, String, bool, bool, i64, Option<bool>)> = self
            .conversations
            .iter()
            .map(|item| {
                (
                    item.id.clone(),
                    new_title(item, cx),
                    self.selected.as_ref() == Some(&item.id),
                    !item.active.is_empty(),
                    item.last_created_ms,
                    item.origin
                        .as_ref()
                        .filter(|origin| origin.side || origin.is_branch())
                        .map(|origin| origin.side),
                )
            })
            .collect();
        for (id, title, is_current, is_running, last_ms, side) in items {
            let display_title: SharedString = if title.is_empty() {
                untitled.clone()
            } else {
                title.clone().into()
            };
            // When, and what it is when it was begun from another one.
            let begun = side.map(|side| {
                let key = if side {
                    keys::agent_aside::SIDE
                } else {
                    keys::agent_aside::BRANCH
                };
                t(cx, key).to_string()
            });
            let when = (last_ms > 0).then(|| date(Some(last_ms))).flatten();
            // Two pieces: in one, the date takes the face of the words.
            let begun = begun.map(|kind| match when {
                Some(_) => format!("· {kind}"),
                None => kind,
            });
            let date_label: Vec<String> = when.into_iter().chain(begun).collect();
            let open_id = id.clone();
            let rename_id = id.clone();
            let rename_title = title.clone();
            let delete_id = id.clone();
            let selector = format!("agent-history-new-{id}");
            let row_group = SharedString::from(format!("agent-history-row-{id}"));
            let rename_sel = format!("agent-history-rename-{id}");
            let delete_sel = format!("agent-history-delete-{id}");
            column = column.child(
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .group(row_group.clone())
                    .min_w_0()
                    .mx(px(-r.item_gap))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(r.row_gap))
                    .px(px(r.item_gap))
                    .py(px(r.row_gap + 1.0))
                    .rounded(px(radius::SM))
                    .when(is_current, |el| el.bg(p.wash_accent()))
                    .hover(move |st| st.bg(p.wash_hover()))
                    .child(
                        div()
                            .id(SharedString::from(format!("agent-history-open-{id}")))
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .role(gpui::Role::Button)
                            .aria_label(display_title.clone())
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .on_click(cx.listener(move |panel, _, _, cx| {
                                panel.select_conversation(open_id.clone(), cx)
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .min_w_0()
                                    .when(is_running, |el| {
                                        el.child(
                                            div()
                                                .flex_none()
                                                .size(px(6.0))
                                                .rounded_full()
                                                .bg(p.accent.solid()),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .type_px(s.secondary, s.line_body)
                                            .text_color(if is_current {
                                                p.ink(1).solid()
                                            } else {
                                                p.ink(2).solid()
                                            })
                                            .child(display_title),
                                    ),
                            )
                            .when(!date_label.is_empty(), |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .gap(px(4.0))
                                        .font_role(Role::Index)
                                        .type_px(s.caption, s.line_caption)
                                        .text_color(p.ink(4).solid())
                                        .children(date_label),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            // No pointer rests on a row of a phone's.
                            .when(!theme.touch(), |el| {
                                el.opacity(0.0).group_hover(row_group, |st| st.opacity(1.0))
                            })
                            .child(
                                div().debug_selector(move || rename_sel.clone()).child(
                                    PanelIconButton::new(
                                        SharedString::from(format!("agent-history-rename-{id}")),
                                        Icon::Edit,
                                    )
                                    .label(t(cx, k::history::RENAME))
                                    .on_click(cx.listener(
                                        move |panel, _, window, cx| {
                                            panel.begin_rename(
                                                rename_id.clone(),
                                                rename_title.clone(),
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                                ),
                            )
                            .child(
                                div().debug_selector(move || delete_sel.clone()).child(
                                    PanelIconButton::new(
                                        SharedString::from(format!("agent-history-delete-{id}")),
                                        Icon::Trash,
                                    )
                                    .danger()
                                    .label(t(cx, k::history::DELETE))
                                    .on_click(cx.listener(
                                        move |_, _, window, cx| {
                                            let (panel, id) = (cx.entity(), delete_id.clone());
                                            crate::delete_dialog::ask(window, cx, move |cx| {
                                                panel.update(cx, |panel, cx| {
                                                    panel.delete_conversation(id, cx)
                                                });
                                            });
                                        },
                                    )),
                                ),
                            ),
                    ),
            );
        }
        if !old.is_empty() {
            column = column.child(self.section(old.len(), true, window, cx));
            if !self.old.collapsed {
                for conversation in old.iter() {
                    let row = Row {
                        selector: format!("agent-history-old-{}", conversation.id),
                        title: if conversation.title.is_empty() {
                            untitled.clone()
                        } else {
                            conversation.title.clone().into()
                        },
                        hits: Vec::new(),
                        line: None,
                    };
                    let conversation = conversation.clone();
                    column = column.child(self.row(
                        row,
                        move |panel, _, cx| {
                            panel.return_to_review = None;
                            panel.open_old(conversation.clone(), None, cx);
                        },
                        window,
                        cx,
                    ));
                }
            }
        }
        column.into_any_element()
    }

    /// An opened 0.1 conversation: 「Drifting 0.1 · date」, then its turns,
    /// in a list that lays out only what is on screen.
    pub(super) fn old_transcript(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let keyboard = self.old.keyboard.clone();
        let Some(opened) = &mut self.old.opened else {
            return div().into_any_element();
        };
        if std::mem::take(&mut opened.waits) {
            let keyboard = keyboard.clone();
            window.defer(cx, move |window, cx| keyboard.focus(window, cx));
        }
        let state = opened.list.clone();
        let panel = cx.entity().downgrade();
        div()
            .id("agent-old-transcript")
            .debug_selector(|| "agent-old-transcript".into())
            .track_focus(&keyboard)
            .flex_1()
            .min_h_0()
            .child(
                list(state, move |ix, window, cx| {
                    panel
                        .upgrade()
                        .map(|panel| panel.update(cx, |panel, cx| panel.old_item(ix, window, cx)))
                        .unwrap_or_else(|| div().into_any_element())
                })
                .size_full(),
            )
            .into_any_element()
    }

    fn old_item(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let Some(opened) = &self.old.opened else {
            return div().into_any_element();
        };
        let item = div().px(px(r.pad_x)).pb(px(r.section_gap)).min_w_0();
        if ix == 0 {
            let eyebrow = match date(opened.conversation.updated_ms) {
                Some(date) => format!("{EYEBROW} · {date}"),
                None => EYEBROW.to_owned(),
            };
            return item
                .pt(px(r.pad_y))
                .debug_selector(|| "agent-old-eyebrow".into())
                .font_role(Role::Index)
                .tabular_nums()
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(3).solid())
                .child(eyebrow)
                .into_any_element();
        }
        let Some(turn) = opened.turns.as_ref().and_then(|t| t.get(ix - 1)).cloned() else {
            return item.into_any_element();
        };
        let id = format!("agent-old-turn-{}", ix - 1);
        let item = item.id(SharedString::from(id.clone())).debug_selector({
            let id = id.clone();
            move || id
        });
        match turn {
            Turn::User(text) => item
                .child(self.user_bubble(
                    SharedString::from(format!("agent-old-bubble-{}", ix - 1)),
                    text::wrapped(text),
                    window,
                    cx,
                ))
                .into_any_element(),
            Turn::Agent(text) => item.child(text::wrapped(text)).into_any_element(),
            // One grey line with the 0.1 tool's name: no result, no
            // 「本轮改动」, nothing to press (what it touched may be gone).
            Turn::Tool(name) => item
                .font_role(Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(3).solid())
                .child(name)
                .into_any_element(),
            Turn::Thinking(text) => {
                let key = format!("old:{}:thinking:{}", opened.conversation.id, ix - 1);
                let open = self.expanded.contains(&key);
                let label = t(cx, k::thinking::DONE);
                item.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(r.item_gap))
                        .child(
                            self.disclosure(key.clone(), label.clone(), window, cx)
                                .text_color(p.ink(3).solid())
                                .child(sand::thinking(16., p.ink(3).solid(), false, window, cx))
                                .child(label),
                        )
                        .when(open, |el| {
                            el.child(
                                div()
                                    .pl(px(16.0))
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.ink(3).solid())
                                    .child(text::wrapped(text)),
                            )
                        }),
                )
                .into_any_element()
            }
            Turn::Error(text) => item
                .text_color(p.danger.solid())
                .child(text::wrapped(text))
                .into_any_element(),
        }
    }
}

/// The head of an opened old conversation: the back arrow and its title.
/// When opened from a comment's 「打开对话」, the back button returns to Review.
pub(super) fn head(
    panel: &Entity<AgentPanel>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let (title, ret) = {
        let state = panel.read(cx);
        let opened = state.old.opened.as_ref()?;
        (
            opened.conversation.title.clone(),
            state.return_to_review().cloned(),
        )
    };
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let rail = theme.density.rail();
    let title: SharedString = if !title.is_empty() {
        title.into()
    } else if let Some(ret) = &ret
        && !ret.title.is_empty()
    {
        ret.title.clone().into()
    } else {
        t(cx, k::history::UNTITLED)
    };
    let back = panel.clone();
    let back_button = if ret.is_some() {
        div()
            .debug_selector(|| "agent-back-to-review".into())
            .child(
                PanelIconButton::new("agent-back-to-review", Icon::ArrowBack)
                    .label(t(cx, dr_i18n::keys::v3_review::BACK_TO_REVIEW))
                    .on_click(move |_, window, cx| {
                        back.update(cx, |p, cx| p.back_to_review(window, cx))
                    }),
            )
    } else {
        div().debug_selector(|| "agent-old-back".into()).child(
            PanelIconButton::new("agent-old-back", Icon::ArrowBack)
                .label(t(cx, keys::auth::BACK))
                .on_click(move |_, _, cx| back.update(cx, |p, cx| p.close_old(cx))),
        )
    };
    Some(
        div()
            .debug_selector(|| "agent-panel-head".into())
            .size_full()
            .flex()
            .items_center()
            .gap(px(rail.item_gap))
            .min_w_0()
            .child(back_button)
            .child(
                div()
                    .debug_selector(|| "agent-old-title".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_body)
                    .weight(weight::MEDIUM)
                    .text_color(p.ink(1).solid())
                    .child(title),
            )
            .into_any_element(),
    )
}
