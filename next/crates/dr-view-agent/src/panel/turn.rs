//! Another conversation is shown the way the workspace turns to another
//! page (`PageTurn`, 180 ms, in place). The one left keeps its page until
//! the other has been read; then the other's comes in over it.
//!
//! What a page draws is a conversation's [`Parts`]. The panel's own fields
//! are the parts of the conversation it is on; those of a page left are
//! kept in [`Turning`] and stand in for them while they are drawn
//! ([`AgentPanel::in_page`]).
use super::*;
use std::time::Instant;

use dr_ui::{anim, tokens::motion, transitions::PageTurn};

use super::aside::{ReadFrom, Tab};

/// The most kept: the page in front, and the one a turn broken off midway
/// still shows under it.
const KEPT: usize = 2;

/// What of the panel belongs to the conversation it is on and is drawn.
struct Parts {
    selected: Option<ConversationId>,
    snapshot: Option<Arc<ChatSnapshot>>,
    task: Option<crate::controller::TaskView>,
    side_of: Option<ConversationId>,
    show_list: bool,
    expanded: HashSet<String>,
    visible_limit: usize,
    scroll: ScrollHandle,
    list: ListState,
    list_of: Option<ConversationId>,
    list_count: usize,
    list_skip: usize,
    tab: Tab,
    drafts: Rc<Vec<dr_agent::drafts::Draft>>,
    draft: Option<String>,
    rows: Option<Rc<Vec<crate::references::Row>>>,
    read: Option<ReadFrom>,
}

impl Parts {
    /// Those of a conversation not read yet.
    fn blank(tab: Tab) -> Self {
        Self {
            selected: None,
            snapshot: None,
            task: None,
            side_of: None,
            show_list: false,
            expanded: HashSet::new(),
            visible_limit: 40,
            scroll: ScrollHandle::new(),
            list: transcript_list(),
            list_of: None,
            list_count: 0,
            list_skip: 0,
            tab,
            drafts: Rc::default(),
            draft: None,
            rows: None,
            read: None,
        }
    }
}

pub(super) fn transcript_list() -> ListState {
    ListState::new(0, ListAlignment::Top, px(180.0))
}

#[derive(Default)]
pub(super) struct Turning {
    /// The conversations left, the last one in front until the next is read.
    left: Vec<Parts>,
    /// The conversation the panel is on has not been read yet.
    pub waiting: bool,
    /// When the turn away from the last page left began.
    since: Option<Instant>,
}

/// The page 「历史」 is, whichever conversation the panel is on.
const LIST: &str = "list";

fn key_of(conversation: Option<&ConversationId>) -> SharedString {
    conversation.map_or("new".into(), |id| id.to_string().into())
}

impl AgentPanel {
    /// The conversation shown is left for another one, which the caller
    /// sets: its page stays until that one is read.
    pub(super) fn leave_page(&mut self) {
        let mut parts = Parts::blank(self.aside.tab);
        self.exchange(&mut parts);
        // One that was never shown leaves nothing.
        if !std::mem::replace(&mut self.turning.waiting, true) {
            (self.turning.left).retain(|left| left.selected != parts.selected);
            self.turning.left.push(parts);
            let extra = self.turning.left.len().saturating_sub(KEPT);
            self.turning.left.drain(..extra);
        }
        self.turning.since = None;
    }

    /// Another book: nothing of the last one's stays.
    pub(super) fn forget_pages(&mut self) {
        self.turning = Turning {
            waiting: true,
            ..Default::default()
        };
    }

    fn exchange(&mut self, parts: &mut Parts) {
        use std::mem::swap;
        swap(&mut self.selected, &mut parts.selected);
        swap(&mut self.snapshot, &mut parts.snapshot);
        swap(&mut self.continuity.task, &mut parts.task);
        swap(&mut self.side_of, &mut parts.side_of);
        swap(&mut self.show_list, &mut parts.show_list);
        swap(&mut self.expanded, &mut parts.expanded);
        swap(&mut self.visible_limit, &mut parts.visible_limit);
        swap(&mut self.scroll, &mut parts.scroll);
        swap(&mut self.transcript_list, &mut parts.list);
        swap(&mut self.transcript_conv, &mut parts.list_of);
        swap(&mut self.transcript_count, &mut parts.list_count);
        swap(&mut self.transcript_skip, &mut parts.list_skip);
        swap(&mut self.aside.tab, &mut parts.tab);
        swap(&mut self.aside.drafts, &mut parts.drafts);
        swap(&mut self.aside.draft, &mut parts.draft);
        swap(&mut self.aside.rows, &mut parts.rows);
        swap(&mut self.aside.read, &mut parts.read);
    }

    /// The page the panel's middle is turned to: 「历史」, or a conversation.
    fn front(&self) -> SharedString {
        let list = |parts: &Parts| parts.show_list;
        if self.show_list || self.turning.waiting && self.turning.left.last().is_some_and(list) {
            return LIST.into();
        }
        self.front_conversation()
    }

    /// The conversation the panel's columns are turned to.
    fn front_conversation(&self) -> SharedString {
        if !self.turning.waiting {
            return key_of(self.selected.as_ref());
        }
        // The very first one: nothing until it is read.
        (self.turning.left.last()).map_or("".into(), |parts| key_of(parts.selected.as_ref()))
    }

    /// Runs `f` with what the page `key` shows in the panel's place; `None`
    /// when there is no such page (any more).
    pub(super) fn in_page<R>(&mut self, key: &str, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let list = key == LIST;
        let live = if list {
            self.show_list
        } else {
            !self.turning.waiting && key_of(self.selected.as_ref()) == *key
        };
        let at = (self.turning.left.iter()).rposition(|parts| match list {
            true => parts.show_list,
            false => key_of(parts.selected.as_ref()) == *key,
        });
        let mut other = match at {
            Some(at) if !live => Some((at, self.turning.left.remove(at))),
            None if !live && !list => return None,
            _ => None,
        };
        if let Some((_, parts)) = &mut other {
            self.exchange(parts);
        }
        let shown = std::mem::replace(&mut self.show_list, list);
        let done = f(self);
        self.show_list = shown;
        if let Some((at, mut parts)) = other {
            self.exchange(&mut parts);
            self.turning.left.insert(at, parts);
        }
        Some(done)
    }

    /// Whether what is drawn now is the page in front, not one under it.
    pub(super) fn is_live(&self, key: &str) -> bool {
        key == LIST || !self.turning.waiting && key_of(self.selected.as_ref()) == *key
    }

    /// The snapshot of the conversation in front.
    pub(super) fn front_snapshot(&self) -> Option<&ChatSnapshot> {
        if self.turning.waiting {
            return self.turning.left.last()?.snapshot.as_deref();
        }
        self.snapshot.as_deref()
    }

    /// Lets the pages left go once nothing of them shows. Every render.
    pub(super) fn let_pages_go(&mut self) {
        if self.turning.waiting || self.turning.left.is_empty() {
            return;
        }
        let since = *self.turning.since.get_or_insert_with(anim::now);
        // A turn begins when it is first drawn, a little after this.
        if anim::now().saturating_duration_since(since) > motion::PAGE_BLEND.duration * 2 {
            self.turning.left.clear();
        }
    }

    /// The panel's middle (`columns` false) or one of its columns, turned to
    /// the page in front; `draw` draws one page.
    pub(super) fn turned(
        &self,
        id: &'static str,
        column: bool,
        draw: impl Fn(&mut Self, &SharedString, &mut Window, &mut Context<Self>) -> AnyElement + 'static,
        cx: &mut Context<Self>,
    ) -> PageTurn {
        let panel = cx.weak_entity();
        let front = if column {
            self.front_conversation()
        } else {
            self.front()
        };
        PageTurn::new(id, front, move |key, window, cx| {
            let desk = Theme::of(window, cx).palette.desk;
            let page = panel
                .update(cx, |panel, cx| {
                    panel.in_page(key, |panel| draw(panel, key, window, cx))
                })
                .ok()
                .flatten();
            div()
                .id(SharedString::from(format!("{id}-{key}")))
                .size_full()
                .flex()
                .flex_col()
                .bg(desk.solid())
                .children(page)
                .into_any_element()
        })
    }
}
