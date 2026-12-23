//! The filled panel's right column: what the conversation points at
//! (「引用」), its side chats (「旁聊」) and what fills the model's context
//! (「上下文」). It stands beside the conversation, never over it, and gives
//! its place to the sheet of what is opened from it ([`super::dock`]).
use super::*;
use std::rc::Rc;

use dr_i18n::keys::agent_aside as ka;
use dr_ui::components::{SectionHeader, Segmented};

use crate::references::{self, Kind, Row, Section, Subject};

/// Whether the author keeps the column open in this book (its book memory).
const MEMORY: &str = "agent.aside";
/// Below this the filled panel is one column, as unfilled.
pub(super) const COLUMNS_MIN: f32 = 640.0;
/// From here the history and this column stand on both sides.
const BOTH_MIN: f32 = 1100.0;
/// The conversation beside a sheet, with the history still shown.
const HISTORY_BESIDE_SHEET: f32 = 760.0;
/// The conversation's own lines are never longer than this.
pub(super) const READING: f32 = 760.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    References,
    Side,
    Context,
}

const TABS: [Tab; 3] = [Tab::References, Tab::Side, Tab::Context];

/// The columns of a filled panel `width` wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Columns {
    pub history: bool,
    pub aside: Option<f32>,
}

/// `open`: the author's choice; `sheet`: the open sheet's width.
pub(super) fn columns(width: f32, open: Option<bool>, sheet: Option<f32>) -> Columns {
    if let Some(sheet) = sheet {
        return Columns {
            history: width - sheet >= HISTORY_BESIDE_SHEET,
            aside: None,
        };
    }
    let both = width >= BOTH_MIN;
    let aside = width >= COLUMNS_MIN && open.unwrap_or(both);
    Columns {
        history: width >= COLUMNS_MIN && (!aside || both),
        aside: aside.then_some(if width < 780.0 { 300.0 } else { 340.0 }),
    }
}

/// What the rows were read from; anything else and they are read again.
#[derive(Clone, PartialEq)]
struct ReadFrom {
    conversation: ConversationId,
    entries: usize,
    changes: usize,
    book: usize,
}

pub(super) struct Aside {
    pub tab: Tab,
    /// The conversation's drafts, oldest first.
    pub drafts: Rc<Vec<dr_agent::drafts::Draft>>,
    /// The draft open in the column, or in place of the transcript where
    /// there is no column.
    pub draft: Option<String>,
    pub selection: TextSelection,
    pub save_menu: bool,
    pub saving: bool,
    rows: Option<Rc<Vec<Row>>>,
    read: Option<ReadFrom>,
    reading: bool,
    side: Option<Entity<AgentPanel>>,
}

impl Aside {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            tab: Tab::default(),
            drafts: Rc::default(),
            draft: None,
            selection: TextSelection::new(cx.focus_handle()),
            save_menu: false,
            saving: false,
            rows: None,
            read: None,
            reading: false,
            side: None,
        }
    }

    /// Another conversation is shown: nothing here is its.
    pub(super) fn leave(&mut self) {
        self.drafts = Rc::default();
        self.draft = None;
        self.selection.clear();
        self.save_menu = false;
        self.rows = None;
        self.read = None;
        self.side = None;
    }

    pub(super) fn settled(&self) -> bool {
        !self.reading && !self.saving
    }
}

impl AgentPanel {
    /// The columns now; `None` where the panel is one column.
    pub(super) fn columns(&self, cx: &App) -> Option<Columns> {
        let width = self.fill_width.filter(|w| *w >= COLUMNS_MIN)?;
        if self.continuity.shown.is_some() || self.old.is_open() {
            return None;
        }
        let open = self.ws.upgrade().and_then(|ws| {
            ws.read(cx)
                .book_memory(MEMORY)
                .and_then(serde_json::Value::as_bool)
        });
        Some(columns(width, open, self.dock.width(width)))
    }

    pub fn aside_shown(&self, cx: &App) -> bool {
        self.columns(cx).is_some_and(|c| c.aside.is_some())
    }

    pub fn aside_tab(&self) -> Tab {
        self.aside.tab
    }

    /// The rows of 「引用」 as last read.
    pub fn reference_rows(&self) -> Option<&[Row]> {
        self.aside.rows.as_ref().map(|rows| rows.as_slice())
    }

    /// The side chat in the column, if one was opened.
    pub fn side_chat(&self) -> Option<&Entity<AgentPanel>> {
        self.aside.side.as_ref()
    }

    fn keep_aside(&self, open: bool, cx: &mut Context<Self>) {
        if let Some(ws) = self.ws.upgrade() {
            ws.update(cx, |ws, cx| ws.set_book_memory(MEMORY, json!(open), cx));
        }
        cx.notify();
    }

    /// The head's button.
    pub fn toggle_aside(&mut self, cx: &mut Context<Self>) {
        let open = !self.aside_shown(cx);
        if open {
            self.close_dock(cx);
        } else {
            self.aside.draft = None;
        }
        self.keep_aside(open, cx);
    }

    /// Shows `tab`, opening the column.
    pub fn show_aside(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.aside.tab = tab;
        self.aside.save_menu = false;
        if tab == Tab::Side {
            self.ready_side(window, cx);
        }
        if !self.aside_shown(cx) {
            self.close_dock(cx);
            self.keep_aside(true, cx);
        }
        cx.notify();
    }

    /// The conversation has a turn to hang a side chat on.
    fn has_turns(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|s| !s.messages.is_empty() || !s.runs.is_empty())
    }

    /// The side chats of the conversation shown, the newest first.
    pub(super) fn side_chats(&self) -> impl Iterator<Item = &ConversationSummary> {
        self.conversations.iter().filter(|c| {
            c.origin
                .as_ref()
                .is_some_and(|o| o.side && Some(&o.conversation) == self.selected.as_ref())
        })
    }

    /// Goes on with the newest side chat, or a new one, unless one is open.
    fn ready_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.aside.side.is_some() || !self.has_turns() {
            return;
        }
        let newest = self.side_chats().next().map(|c| c.id.clone());
        self.put_side(newest, window, cx);
    }

    fn put_side(
        &mut self,
        id: Option<ConversationId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = match &self.aside.side {
            Some(side) => side.clone(),
            None => {
                let (ws, hub, connections) =
                    (self.ws.clone(), self.hub.clone(), self.connections.clone());
                let main = cx.weak_entity();
                let side =
                    cx.new(|cx| AgentPanel::build(ws, hub, connections, Some(main), window, cx));
                self.aside.side = Some(side.clone());
                side
            }
        };
        side.update(cx, |side, cx| match id {
            Some(id) => side.select_conversation(id, cx),
            None => side.new_conversation(cx),
        });
        cx.notify();
    }

    /// A side chat under a turn of the history: it opens in the column.
    pub(super) fn open_side(
        &mut self,
        id: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.put_side(Some(id), window, cx);
        self.show_aside(Tab::Side, window, cx);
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

    /// 「放进输入框」 on a side chat's reply: its words go into the
    /// conversation's composer, after what is there.
    pub(super) fn put_in_composer(&mut self, words: &str, cx: &mut Context<Self>) {
        let words = crate::markdown::without_links(words.trim());
        self.linked.update(cx, |field, cx| {
            let before = field.area().read(cx).text();
            let text = if before.trim().is_empty() {
                words
            } else {
                format!("{}\n\n{words}", before.trim_end())
            };
            field.set_text(text, cx);
        });
        cx.notify();
    }

    /// Reads 「引用」 off the main thread when what it was read from moved on.
    fn want_references(&mut self, cx: &mut Context<Self>) {
        let (Some(controller), Some(book), Some(snapshot), Some(view)) = (
            &self.controller,
            &self.book,
            &self.snapshot,
            &self.book_view,
        ) else {
            return;
        };
        let from = ReadFrom {
            conversation: snapshot.conversation.clone(),
            entries: snapshot.entries.len(),
            changes: snapshot.runs.iter().map(|run| run.changes.len()).sum(),
            book: Rc::as_ptr(view) as usize,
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
        match &row.subject {
            Subject::Draft(id) => self.open_draft(id.clone(), window, cx),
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
        if tab == Tab::Side {
            // The conversation got its first turn, or another one is shown.
            self.ready_side(window, cx);
        }
        let labels = [ka::REFERENCES, ka::SIDE, ka::CONTEXT].map(|key| t(cx, key));
        let selected = TABS.iter().position(|t| *t == tab).unwrap_or(0);
        let panel = cx.weak_entity();
        let new_side = self
            .aside
            .side
            .as_ref()
            .filter(|side| tab == Tab::Side && side.read(cx).selected.is_some())
            .map(|_| {
                PanelIconButton::new("agent-side-new", sand::Icon::Plus)
                    .label(t(cx, ka::NEW_SIDE))
                    .on_click(cx.listener(|panel, _, window, cx| panel.put_side(None, window, cx)))
            });
        let head = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(r.item_gap))
            .px(px(r.pad_x))
            .py(px(r.pad_y))
            .border_b(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .child(
                Segmented::new("agent-aside-tabs", labels, selected)
                    .panel_tabs()
                    .text_size(s.label)
                    .on_change(move |index, window, cx| {
                        let _ = panel.update(cx, |panel, cx| {
                            panel.show_aside(TABS[index], window, cx);
                        });
                    }),
            )
            .children(new_side);
        let body = match tab {
            Tab::References => match self.open_draft_page(window, cx) {
                Some(page) => page,
                None => self.render_references(window, cx),
            },
            Tab::Side => match &self.aside.side {
                Some(side) => div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(side.clone())
                    .into_any_element(),
                None => padded(
                    EmptyState::new("agent-side-empty", t(cx, k::empty::START))
                        .icon(sand::Icon::Comment),
                    r.pad_x,
                ),
            },
            // Nothing was sent to the model yet.
            Tab::Context if self.context_metrics().is_none() => padded(
                EmptyState::new("agent-context-empty", t(cx, ka::NO_CONTEXT))
                    .icon(sand::Icon::OpenBook),
                r.pad_x,
            ),
            Tab::Context => scroll_y("agent-aside-context")
                .flex_1()
                .min_h_0()
                .px(px(r.pad_x))
                .py(px(r.pad_y))
                .child(self.context_body(window, cx))
                .into_any_element(),
        };
        div()
            .id("agent-aside")
            .debug_selector(|| "agent-aside".into())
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
            .into_any_element()
    }

    fn render_references(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
        let mut list = scroll_y("agent-references")
            .flex_1()
            .min_h_0()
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

fn padded(inner: impl IntoElement, pad: f32) -> AnyElement {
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
        let of = |width, open, sheet| {
            let c = columns(width, open, sheet);
            (c.history, c.aside)
        };
        // A wide panel opens with both, and keeps what the author chose.
        assert_eq!(of(1400.0, None, None), (true, Some(340.0)));
        assert_eq!(of(1400.0, Some(false), None), (true, None));
        // A narrower one keeps to the history until the column is asked for,
        // and has room for one of them.
        assert_eq!(of(900.0, None, None), (true, None));
        assert_eq!(of(900.0, Some(true), None), (false, Some(340.0)));
        assert_eq!(of(700.0, Some(true), None), (false, Some(300.0)));
        assert_eq!(of(600.0, Some(true), None), (false, None));
        // A sheet takes the column's place, and the history's when the
        // conversation would be left too narrow.
        assert_eq!(of(1500.0, Some(true), Some(600.0)), (true, None));
        assert_eq!(of(1200.0, Some(true), Some(560.0)), (false, None));
    }
}
