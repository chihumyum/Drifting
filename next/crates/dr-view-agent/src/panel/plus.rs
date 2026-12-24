//! The page of 「＋」 in the filled panel's right column: what can be opened
//! there by hand. A new side chat, the conversation's side chats that are
//! not open, and the book's entries, found by name. Picking one gives it
//! this tab.
use super::*;

use dr_editor::entity_links::EntrySearch;
use dr_i18n::keys::agent_aside as ka;
use dr_shell::nav::Target;
use dr_workspace::{
    Actor,
    commands::v3::recent::{RecentList, RecentListIn},
};

use super::{
    aside::padded,
    opened::{Spot, What},
};

/// How many entries are listed: the first ones found, or the pages last
/// opened when nothing is typed.
const ROWS: usize = 40;

pub(super) struct NewTab {
    field: Entity<TextField>,
    /// The book's names, read when the page opened.
    index: Rc<Index>,
    _sub: Subscription,
}

#[derive(Default)]
struct Index {
    search: EntrySearch,
    /// The entries opened last, the newest first.
    recent: Vec<String>,
}

impl AgentPanel {
    /// The page of 「＋」: a new tab, or the one that is open.
    pub fn open_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self
            .aside
            .opened
            .iter()
            .find(|o| matches!(o.what, What::New(_)))
            .map(|o| o.serial);
        if let Some(serial) = open {
            self.show_opened(serial, cx);
            return;
        }
        let field = cx
            .new(|cx| TextField::new("agent-new-tab-search", window, cx).icon(sand::Icon::Search));
        let sub = cx.subscribe_in(&field, window, |panel, _, event, window, cx| match event {
            FieldEvent::Changed(_) => cx.notify(),
            FieldEvent::Submitted(_) => {
                if let Some(id) = panel.new_tab_entries(cx).into_iter().next() {
                    panel.open_entry(&id, window, cx);
                }
            }
            FieldEvent::Cancelled => {
                panel.close_dock(cx);
            }
            _ => {}
        });
        field.update(cx, |field, cx| {
            let focus = field.focus_handle(cx);
            window.focus(&focus, cx);
        });
        let serial = self.open_tab(
            What::New(NewTab {
                field,
                index: Rc::default(),
                _sub: sub,
            }),
            cx,
        );
        let (Some(controller), Some(book), Some(view)) = (
            self.controller.clone(),
            self.book.clone(),
            self.book_view.clone(),
        ) else {
            return;
        };
        let names: Vec<(String, String, [String; 0])> = view
            .v3()
            .map(|v3| {
                v3.entries
                    .iter()
                    .filter(|e| !e.title.trim().is_empty())
                    .map(|e| (e.id.clone(), e.title.clone(), []))
                    .collect()
            })
            .unwrap_or_default();
        let read = cx.background_executor().spawn(async move {
            let recent = controller
                .with_workspace_read(|ws| {
                    ws.run::<RecentList>(
                        &Actor::User,
                        RecentListIn {
                            book: book.to_string(),
                            limit: Some(ROWS),
                        },
                    )
                    .map_err(|error| error.to_string())
                })
                .map(|out| out.output)
                .unwrap_or_default();
            let mut ids: Vec<String> = Vec::new();
            for page in recent {
                if page.target.kind == "entry" && !ids.contains(&page.target.id) {
                    ids.push(page.target.id);
                }
            }
            Index {
                search: EntrySearch::new(names),
                recent: ids,
            }
        });
        cx.spawn(async move |this, cx| {
            let index = Rc::new(read.await);
            let _ = this.update(cx, |panel, cx| {
                if let Some(opened) = panel.aside.opened.iter_mut().find(|o| o.serial == serial)
                    && let What::New(new) = &mut opened.what
                {
                    new.index = index;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The entries the page lists now.
    fn new_tab_entries(&self, cx: &App) -> Vec<String> {
        let (Some(What::New(new)), Some(view)) =
            (self.opened_now().map(|o| &o.what), &self.book_view)
        else {
            return Vec::new();
        };
        let Some(v3) = view.v3() else {
            return Vec::new();
        };
        let query = new.field.read(cx).text();
        if query.trim().is_empty() {
            return new
                .index
                .recent
                .iter()
                .filter(|id| {
                    v3.entry(id)
                        .is_some_and(|entry| !entry.title.trim().is_empty())
                })
                .cloned()
                .collect();
        }
        new.index
            .search
            .search(&query, v3.entries.iter().map(|e| e.id.as_str()))
            .into_iter()
            .take(ROWS)
            .map(str::to_owned)
            .collect()
    }

    fn open_entry(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(target) = Target::from_key(&format!("entry:{id}")) {
            self.dock(&target, Spot::default(), window, cx);
        }
    }

    pub(super) fn render_new(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let Some(What::New(new)) = self.opened_now().map(|o| &o.what) else {
            return div().flex_1().into_any_element();
        };
        let field = new.field.clone();
        let row =
            |id: String, mark: AnyElement, name: SharedString, detail: Option<SharedString>| {
                let selector = id.clone();
                div()
                    .id(SharedString::from(id))
                    .debug_selector(move || selector)
                    .role(gpui::Role::Button)
                    .aria_label(name.clone())
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(r.item_gap))
                    .px(px(r.item_gap))
                    .py(px(r.row_gap + 2.0))
                    .rounded(px(radius::SM))
                    .cursor_pointer()
                    .hover(move |st| st.bg(p.wash_hover()))
                    .child(mark)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.ink(1).solid())
                            .child(name),
                    )
                    .when_some(detail, |el, detail| {
                        el.child(
                            div()
                                .flex_none()
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.ink(4).solid())
                                .child(detail),
                        )
                    })
            };
        let comment = || sand::icon(sand::Icon::Comment, 13.0, p.ink(3).solid()).into_any_element();
        let mut chats = div().flex().flex_col().gap(px(2.0)).min_w_0();
        if self.can_have_side() {
            chats = chats.child(
                row(
                    "agent-new-tab-side".into(),
                    sand::icon(sand::Icon::CommentPlus, 13.0, p.ink(3).solid()).into_any_element(),
                    t(cx, ka::NEW_SIDE),
                    None,
                )
                .on_click(cx.listener(|panel, _, window, cx| {
                    panel.start_side(None, window, cx);
                })),
            );
        }
        let open: Vec<ConversationId> = self
            .aside
            .opened
            .iter()
            .filter_map(|o| match &o.what {
                What::Side(side) => side.read(cx).selected.clone(),
                _ => None,
            })
            .collect();
        for side in self.side_chats().filter(|side| !open.contains(&side.id)) {
            let id = side.id.clone();
            let name = dr_shell::review_agent::clean_conversation_title(&side.title).trim();
            let name = if name.is_empty() {
                t(cx, ka::SIDE)
            } else {
                name.to_owned().into()
            };
            chats = chats.child(
                row(format!("agent-new-tab-side-{id}"), comment(), name, None).on_click(
                    cx.listener(move |panel, _, window, cx| {
                        panel.open_side(id.clone(), window, cx);
                    }),
                ),
            );
        }
        let mut entries = div().flex().flex_col().gap(px(2.0)).min_w_0();
        let found = self.new_tab_entries(cx);
        let none = found.is_empty() && !field.read(cx).text().trim().is_empty();
        if let Some(view) = self.book_view.clone()
            && let Some(v3) = view.v3()
        {
            for id in found {
                let Some((entry, target)) =
                    v3.entry(&id).zip(Target::from_key(&format!("entry:{id}")))
                else {
                    continue;
                };
                let (mark, color) = view.mark(&target);
                let mark = sand::KindMark::new(
                    SharedString::from(format!("agent-new-tab-mark-{id}")),
                    mark,
                )
                .color(color.unwrap_or(p.ink(3)))
                .scale(13.0 / 14.0)
                .into_any_element();
                entries = entries.child(
                    row(
                        format!("agent-new-tab-entry-{id}"),
                        mark,
                        entry.title.clone().into(),
                        v3.template_of(&id).map(|t| t.name.clone().into()),
                    )
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        panel.open_entry(&id, window, cx);
                    })),
                );
            }
        }
        scroll_y("agent-new-tab")
            .debug_selector(|| "agent-new-tab".into())
            .flex_1()
            .min_h_0()
            .px(px(r.pad_x))
            .py(px(r.pad_y))
            .flex()
            .flex_col()
            .gap(px(r.card_gap))
            .child(chats)
            .child(field)
            .child(if none {
                padded(
                    EmptyState::new(
                        "agent-new-tab-none",
                        t(cx, dr_i18n::keys::global_search::NO_RESULTS),
                    )
                    .icon(sand::Icon::Search),
                    r.pad_x,
                )
            } else {
                entries.into_any_element()
            })
            .into_any_element()
    }
}
