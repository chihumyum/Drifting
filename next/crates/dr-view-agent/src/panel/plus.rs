//! The page of 「＋」 in the filled panel's right column: what there is to go
//! on with. A new side chat and the conversation's side chats that are not
//! open; what the Agent found worth doing in its last look (Project Home's
//! cards, one line each) and a few things to ask of what the author had
//! open last; and those entries themselves. Picking one gives it this tab,
//! except a card: its conversation takes the middle, as from Home.
use super::*;

use dr_agent::proactive::{CardStatus, StoredCard};
use dr_i18n::keys::agent_aside as ka;
use dr_shell::nav::Target;
use dr_ui::components::PanelIconButton;
use dr_workspace::{
    Actor,
    commands::v3::recent::{RecentList, RecentListIn},
};

use super::opened::{Spot, What};

/// How many entries are listed.
const ENTRIES: usize = 8;

#[derive(Default)]
pub(super) struct NewTab {
    read: Rc<Read>,
    /// A card's conversation is being started.
    starting: bool,
}

#[derive(Default)]
struct Read {
    /// The cards of the latest look nothing was made of yet.
    cards: Vec<StoredCard>,
    /// The entries opened last, the newest first.
    recent: Vec<String>,
}

/// A row's place in the page.
#[derive(Clone, Copy, PartialEq)]
enum Lines {
    One,
    All,
}

impl AgentPanel {
    /// The page of 「＋」: a new tab, or the one that is open.
    pub fn open_new(&mut self, cx: &mut Context<Self>) {
        let open = self
            .aside
            .opened
            .iter()
            .find(|o| matches!(o.what, What::New(_)))
            .map(|o| o.serial);
        let serial = match open {
            Some(serial) => {
                self.show_opened(serial, cx);
                serial
            }
            None => self.open_tab(What::New(NewTab::default()), cx),
        };
        self.read_new(serial, cx);
    }

    fn read_new(&mut self, serial: u64, cx: &mut Context<Self>) {
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            return;
        };
        let read = cx.background_executor().spawn(async move {
            let recent = controller
                .with_workspace_read(|ws| {
                    ws.run::<RecentList>(
                        &Actor::User,
                        RecentListIn {
                            book: book.to_string(),
                            limit: None,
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
            let cards = controller
                .suggestions(&book, chrono::Utc::now().timestamp_millis())
                .ok()
                .filter(|suggestions| suggestions.enabled)
                .map(|suggestions| {
                    let latest = suggestions.state.last_checkin_ms;
                    (suggestions.state.cards.into_iter())
                        .filter(|card| {
                            Some(card.created_ms) == latest
                                && matches!(card.status, CardStatus::Open)
                        })
                        .collect()
                })
                .unwrap_or_default();
            Read { cards, recent: ids }
        });
        cx.spawn(async move |this, cx| {
            let read = Rc::new(read.await);
            let _ = this.update(cx, |panel, cx| {
                if let Some(new) = panel.new_tab(serial) {
                    new.read = read;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn new_tab(&mut self, serial: u64) -> Option<&mut NewTab> {
        (self.aside.opened.iter_mut())
            .find(|o| o.serial == serial)
            .and_then(|o| match &mut o.what {
                What::New(new) => Some(new),
                _ => None,
            })
    }

    /// What can be asked of the entries opened last, or of a project
    /// nothing was opened in yet.
    fn new_tab_questions(
        &self,
        recent: &[&dr_workspace::commands::v3::types::Entry],
        cx: &App,
    ) -> Vec<SharedString> {
        let Some(first) = recent.first() else {
            return vec![t(cx, ka::INTERVIEW)];
        };
        let v3 = self.book_view.as_ref().and_then(|view| view.v3());
        let mut asked = vec![tf(cx, ka::LACKS, &[("name", &first.title)])];
        if v3.is_some_and(|v3| v3.entry_words(&first.id) > 0) {
            asked.push(tf(cx, ka::COMMENTS, &[("name", &first.title)]));
        }
        // How two parts of the manuscript are related is no question.
        let told = |id: &str| v3.is_some_and(|v3| v3.manuscript.iter().any(|m| m.entry == id));
        let mut others = recent.iter().filter(|entry| !told(&entry.id));
        if let Some((first, second)) = others.next().zip(others.next()) {
            asked.push(tf(
                cx,
                ka::RELATE,
                &[("first", &first.title), ("second", &second.title)],
            ));
        }
        asked
    }

    /// Asked on the side, where there is a conversation to be beside.
    fn ask_from_new(&mut self, question: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_have_side() {
            self.start_side(Some(question), window, cx);
        } else {
            self.ask(question, cx);
        }
    }

    /// Hands a card to the Agent: its conversation is the one shown.
    fn start_card(&mut self, serial: u64, card: String, cx: &mut Context<Self>) {
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            return;
        };
        let mut config = match self.connections.read(cx).run_config_or_say(cx) {
            Ok(config) => config,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let again = card.clone();
        if !self.agreed_or_ask(cx, move |panel, cx| panel.start_card(serial, again, cx)) {
            return;
        }
        match self.new_tab(serial) {
            Some(new) if !new.starting => new.starting = true,
            _ => return,
        }
        config.system_prompt = crate::prompt::system_prompt(book.as_str(), &self.name);
        let now = chrono::Utc::now().timestamp_millis();
        let started = controller.open_suggestion(book, card, config, now);
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let started = started.await;
            let _ = this.update(cx, |panel, cx| {
                if let Some(new) = panel.new_tab(serial) {
                    new.starting = false;
                }
                if panel.generation != generation {
                    return;
                }
                match started {
                    Ok(id) => panel.select_conversation(id, cx),
                    Err(error) => {
                        panel.error = Some(crate::home_cards::start_error(&error, cx).into());
                        panel.read_new(serial, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn dismiss_card(&mut self, serial: u64, card: String, cx: &mut Context<Self>) {
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            return;
        };
        let gone = controller.dismiss_suggestion(book, card);
        cx.spawn(async move |this, cx| {
            if let Err(error) = gone.await {
                log::warn!("a suggestion card could not be dismissed: {error}");
            }
            let _ = this.update(cx, |panel, cx| panel.read_new(serial, cx));
        })
        .detach();
    }

    fn open_entry(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(target) = Target::from_key(&format!("entry:{id}")) {
            self.dock(&target, Spot::default(), window, cx);
        }
    }

    pub(super) fn render_new(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let Some((serial, read, starting)) = self.opened_now().and_then(|o| match &o.what {
            What::New(new) => Some((o.serial, new.read.clone(), new.starting)),
            _ => None,
        }) else {
            return div().flex_1().into_any_element();
        };
        let row = |id: String, mark: AnyElement, name: SharedString, lines: Lines| {
            let selector = id.clone();
            div()
                .id(SharedString::from(id))
                .debug_selector(move || selector)
                .role(gpui::Role::Button)
                .aria_label(name.clone())
                .w_full()
                .min_w_0()
                .flex()
                .items_start()
                .gap(px(r.item_gap))
                .px(px(r.item_gap))
                .py(px(r.row_gap + 2.0))
                .rounded(px(radius::SM))
                .cursor_pointer()
                .hover(move |st| st.bg(p.wash_hover()))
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
                        .when(lines == Lines::One, |el| el.truncate())
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(1).solid())
                        .child(name),
                )
        };
        let faint = |words: SharedString| {
            div()
                .flex_none()
                .type_px(s.caption, s.line_body)
                .text_color(p.ink(4).solid())
                .child(words)
        };
        let icon = |icon| sand::icon(icon, 13.0, p.ink(3).solid()).into_any_element();
        let group = || div().flex().flex_col().gap(px(2.0)).min_w_0();
        let mut chats = group();
        if self.can_have_side() {
            chats = chats.child(
                row(
                    "agent-new-tab-side".into(),
                    icon(sand::Icon::CommentPlus),
                    t(cx, ka::NEW_SIDE),
                    Lines::One,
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
                row(
                    format!("agent-new-tab-side-{id}"),
                    icon(sand::Icon::Comment),
                    name,
                    Lines::One,
                )
                .on_click(cx.listener(move |panel, _, window, cx| {
                    panel.open_side(id.clone(), window, cx);
                })),
            );
        }
        let view = self.book_view.clone();
        let v3 = view.as_ref().and_then(|view| view.v3());
        let recent: Vec<_> = (read.recent.iter())
            .filter_map(|id| v3?.entry(id))
            .filter(|entry| !entry.title.trim().is_empty())
            .take(ENTRIES)
            .collect();
        let mut todo = group();
        for (index, stored) in read.cards.iter().enumerate() {
            let (open, gone) = (stored.card.id.clone(), stored.card.id.clone());
            let detail = stored.card.detail.trim().to_owned();
            let name: SharedString = stored.card.title.clone().into();
            let of = SharedString::from(format!("agent-new-tab-card-group-{index}"));
            todo = todo.child(
                row(
                    format!("agent-new-tab-card-{index}"),
                    icon(sand::Icon::Shikigami),
                    name,
                    Lines::All,
                )
                .group(of.clone())
                .when(!detail.is_empty(), |el| el.tooltip(tooltip(detail)))
                .when(starting, |el| el.opacity(0.5))
                .child(
                    div()
                        .flex_none()
                        .occlude()
                        .opacity(0.0)
                        .group_hover(of, |st| st.opacity(1.0))
                        .child(
                            PanelIconButton::new(
                                ("agent-new-tab-dismiss", index),
                                sand::Icon::Close,
                            )
                            .label(t(cx, dr_i18n::keys::project_agent::DISMISS))
                            .on_click(cx.listener(
                                move |panel, _, _, cx| {
                                    cx.stop_propagation();
                                    panel.dismiss_card(serial, gone.clone(), cx);
                                },
                            )),
                        ),
                )
                .on_click(cx.listener(move |panel, _, _, cx| {
                    panel.start_card(serial, open.clone(), cx);
                })),
            );
        }
        for (index, words) in self.new_tab_questions(&recent, cx).into_iter().enumerate() {
            let question = words.to_string();
            todo = todo.child(
                row(
                    format!("agent-new-tab-ask-{index}"),
                    icon(sand::Icon::Shikigami),
                    words,
                    Lines::All,
                )
                .on_click(cx.listener(move |panel, _, window, cx| {
                    panel.ask_from_new(question.clone(), window, cx);
                })),
            );
        }
        let mut entries = group();
        for entry in &recent {
            let id = entry.id.clone();
            let Some((view, target)) = view.as_ref().zip(Target::from_key(&format!("entry:{id}")))
            else {
                continue;
            };
            let (mark, color) = view.mark(&target);
            let mark =
                sand::KindMark::new(SharedString::from(format!("agent-new-tab-mark-{id}")), mark)
                    .color(color.unwrap_or(p.ink(3)))
                    .scale(13.0 / 14.0)
                    .into_any_element();
            let kind = v3
                .and_then(|v3| v3.template_of(&id))
                .map(|t| t.name.clone());
            entries = entries.child(
                row(
                    format!("agent-new-tab-entry-{id}"),
                    mark,
                    entry.title.clone().into(),
                    Lines::One,
                )
                .children(kind.map(|kind| faint(kind.into())))
                .on_click(cx.listener(move |panel, _, window, cx| {
                    panel.open_entry(&id, window, cx);
                })),
            );
        }
        let headed = |words, rows: gpui::Div| {
            div()
                .flex()
                .flex_col()
                .gap(px(r.row_gap))
                .child(
                    div()
                        .px(px(r.item_gap))
                        .font_role(Role::Ui)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(4).solid())
                        .child(words),
                )
                .child(rows)
        };
        scroll_y("agent-new-tab")
            .debug_selector(|| "agent-new-tab".into())
            .flex_1()
            .min_h_0()
            .px(px(r.pad_x))
            .py(px(r.pad_y))
            .flex()
            .flex_col()
            .gap(px(r.section_gap))
            .child(chats)
            .child(headed(t(cx, k::onboarding::TRY), todo))
            .when(!recent.is_empty(), |el| {
                el.child(headed(
                    t(cx, dr_i18n::keys::right_sidebar::stats::RECENT),
                    entries,
                ))
            })
            .into_any_element()
    }
}
