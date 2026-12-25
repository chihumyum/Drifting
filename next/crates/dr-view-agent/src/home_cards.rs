//! HC: the Agent's suggestion cards on Project Home (`kernel-v5.md` §15
//! #46, #47; `handoff/v5-tracks.md` HC). The app hands this view to
//! `dr_view_home::set_agent_cards`; Home places it below 继续写 and calls
//! [`HomeCards::shown`] when it comes to the front.
//!
//! Everything goes through the controller's existing suggestion API
//! (`suggestions`, `trigger_suggestions`, `open_suggestion`,
//! `dismiss_suggestion`, `set_proactive_enabled`); the controller keeps the
//! 90 minutes per book and device, and runs nothing without a model or with
//! 主动建议 off. Opening a card shows its new conversation in the right
//! sidebar's Agent; the card stays and reads 查看对话.
//!
//! Home shows the cards of the latest look only (at most four, those
//! started included); while the Agent looks they stay, and hold still.

use std::{collections::HashMap, sync::Arc};

use dr_agent::proactive::{CardStatus, CheckinError, CheckinFailure, StoredCard};
use dr_i18n::keys::project_agent as k;
use dr_model::id::{BookId, ConversationId};
use dr_shell::{
    Settings, Workspace,
    settings::registry,
    strings::{t, tf},
};
use dr_ui::{
    Theme,
    components::{Button, PanelIconButton, button::spinner, paper},
    fonts::{Role, weight},
    glass,
    sand::{Icon, KindMark},
    style::DrStyled as _,
    tokens::radius,
    touch,
};
use futures::{StreamExt as _, channel::mpsc};
use gpui::{
    App, Context, ElementId, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    WeakEntity, Window, div, prelude::FluentBuilder as _, px,
};
use serde_json::json;

use crate::{
    AgentViews,
    connection::Connections,
    controller::{
        AgentController, Subscription as RunSubscription,
        proactive::{SuggestionActivity, SuggestionStartError, Suggestions},
    },
    hub::AgentHub,
};

/// 设置 → 智能 → Agent → 主动建议 (on unless turned off; no settings in a
/// module's own tests: on).
pub fn proactive_enabled(cx: &App) -> bool {
    if cx.has_global::<Settings>() {
        Settings::read(cx).bool(registry::AGENT_PROACTIVE)
    } else {
        true
    }
}

pub fn checkin_error(error: &CheckinError, cx: &App) -> SharedString {
    let key = match error {
        CheckinError::Classified { reason } => match reason {
            CheckinFailure::Connection => k::ERROR_CONNECTION,
            CheckinFailure::ContextCapacity => k::ERROR_CONTEXT_CAPACITY,
            CheckinFailure::InvalidResponse => k::ERROR_INVALID_RESPONSE,
            CheckinFailure::NotAgreed | CheckinFailure::Other => k::ERROR_OTHER,
        },
        CheckinError::Legacy(_) => k::ERROR_OTHER,
    };
    t(cx, key)
}

pub(crate) fn start_error(error: &SuggestionStartError, cx: &App) -> SharedString {
    let key = match error {
        SuggestionStartError::CardUnavailable => k::ERROR_CARD_UNAVAILABLE,
        SuggestionStartError::Disabled => k::ERROR_DISABLED,
        SuggestionStartError::Busy => k::ERROR_BUSY,
        SuggestionStartError::Other(_) => k::ERROR_OTHER,
    };
    t(cx, key)
}

pub struct HomeCards {
    ws: WeakEntity<Workspace>,
    hub: Option<Entity<AgentHub>>,
    connections: Option<Entity<Connections>>,
    controller: Option<AgentController>,
    book: Option<BookId>,
    suggestions: Option<Suggestions>,
    /// A card clicked here is starting its conversation.
    starting: bool,
    /// 没能开始: why a card's conversation did not start.
    failed: HashMap<String, SuggestionStartError>,
    /// 主动建议 as last handed to the controller.
    enabled: Option<bool>,
    /// A look asked of the controller here has not finished: it holds the
    /// book's one suggestion operation, so a card or × waits for it.
    looking: bool,
    /// Home asked for a look before the controller or the model's
    /// connection was ready (the app opening on Project Home): it is made
    /// once they are.
    wants_look: bool,
    loading: bool,
    again: bool,
    generation: u64,
    _run_subscription: Option<RunSubscription>,
    _signal: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl HomeCards {
    pub fn new(ws: WeakEntity<Workspace>, cx: &mut Context<Self>) -> Self {
        let (hub, connections) = cx
            .try_global::<AgentViews>()
            .map(|v| (v.hub.clone(), v.connections.clone()))
            .unzip();
        let mut this = Self {
            ws: ws.clone(),
            hub: hub.clone(),
            connections: connections.clone(),
            controller: None,
            book: None,
            suggestions: None,
            starting: false,
            failed: HashMap::new(),
            enabled: None,
            looking: false,
            wants_look: false,
            loading: false,
            again: false,
            generation: 0,
            _run_subscription: None,
            _signal: None,
            _subs: Vec::new(),
        };
        if let Some(hub) = &hub {
            this._subs
                .push(cx.observe(hub, |cards, _, cx| cards.bind_controller(cx)));
        }
        if let Some(connections) = &connections {
            this._subs.push(cx.observe(connections, |cards, _, cx| {
                cards.look(cx);
                cx.notify();
            }));
        }
        if let Some(ws) = ws.upgrade() {
            this._subs
                .push(cx.observe(&ws, |cards, _, cx| cards.follow_book(cx)));
        }
        // Every settings write lands here; the controller (and through it
        // every Agent view) hears only of 主动建议 changing.
        this._subs.push(cx.observe_global::<Settings>(|cards, cx| {
            cards.hand_enabled(cx);
            cx.notify();
        }));
        this.follow_book(cx);
        this.bind_controller(cx);
        this
    }

    /// Whether there is anything to draw: 主动建议 on, a model connected, and
    /// a check-in under way, the last one failed, or cards.
    pub fn drawn(&self, cx: &App) -> bool {
        self.visible(self.checking(self.activity()), cx)
    }

    fn visible(&self, checking: bool, cx: &App) -> bool {
        proactive_enabled(cx)
            && self.connected(cx)
            && self.controller.is_some()
            && (checking
                || self
                    .suggestions
                    .as_ref()
                    .is_some_and(|s| s.state.error.is_some() || !s.state.cards.is_empty()))
    }

    /// Home came to the front, or the window came back with Home in front:
    /// the controller looks unless it looked in the last 90 minutes, has no
    /// model, or 主动建议 is off.
    pub fn shown(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.follow_book(cx);
        self.wants_look = true;
        self.look(cx);
    }

    /// The look Home asked for, once the controller is there and the
    /// model's connection is known.
    fn look(&mut self, cx: &mut Context<Self>) {
        if !self.wants_look {
            return;
        }
        if self.looking {
            self.wants_look = false;
            return;
        }
        let (Some(controller), Some(book)) = (&self.controller, &self.book) else {
            return;
        };
        let on = proactive_enabled(cx);
        // Handed over before every look, whatever was handed last.
        controller.set_proactive_enabled(on);
        self.enabled = Some(on);
        let Some(connections) = self.connections.as_ref().filter(|_| on) else {
            self.wants_look = false;
            return;
        };
        if connections.read(cx).usable().is_none() {
            return;
        }
        self.wants_look = false;
        // It sends what was written without being asked to: not before the
        // author has agreed to the provider, and it does not ask either.
        let config = connections.read(cx).agreed_run_config();
        // The controller accepts and owns the operation before returning;
        // the cards only wait for it to finish.
        let task = controller.trigger_suggestions(
            book.clone(),
            config,
            chrono::Utc::now().timestamp_millis(),
        );
        self.looking = true;
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            if let Err(error) = task.await {
                log::debug!("the Agent did not look: {error}");
            }
            let _ = this.update(cx, |cards, cx| {
                if cards.generation == generation {
                    cards.looking = false;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Hands 主动建议 to the controller when it changed since last handed.
    fn hand_enabled(&mut self, cx: &App) {
        let on = proactive_enabled(cx);
        if let Some(controller) = &self.controller
            && self.enabled != Some(on)
        {
            self.enabled = Some(on);
            controller.set_proactive_enabled(on);
        }
    }

    /// The suggestion state last read: the latest look's cards only (tests).
    pub fn suggestions(&self) -> Option<&Suggestions> {
        self.suggestions.as_ref()
    }

    /// Whether a look asked here is still under way (tests).
    pub fn looking(&self) -> bool {
        self.looking
    }

    /// Whether a card clicked here is starting its conversation (tests).
    pub fn any_starting(&self) -> bool {
        self.starting
    }

    /// Nothing asked here is under way: no look, no read of the cards, no
    /// card starting (tests).
    pub fn settled(&self) -> bool {
        !self.looking && !self.loading && !self.again && !self.starting
    }

    fn activity(&self) -> Option<SuggestionActivity> {
        self.controller
            .as_ref()?
            .suggestion_activity(self.book.as_ref()?)
    }

    fn checking(&self, activity: Option<SuggestionActivity>) -> bool {
        activity == Some(SuggestionActivity::Checking)
            || self
                .suggestions
                .as_ref()
                .is_some_and(|s| s.state.active.is_some())
    }

    fn cards_locked(&self, activity: Option<SuggestionActivity>) -> bool {
        self.checking(activity)
            || self.starting
            || activity == Some(SuggestionActivity::Starting)
            || self.suggestions.as_ref().is_some_and(|s| {
                s.state
                    .cards
                    .iter()
                    .any(|c| matches!(c.status, CardStatus::Starting { .. }))
            })
    }

    fn connected(&self, cx: &App) -> bool {
        self.connections
            .as_ref()
            .is_some_and(|c| c.read(cx).run_config().is_ok())
    }

    fn follow_book(&mut self, cx: &mut Context<Self>) {
        let book = self
            .ws
            .upgrade()
            .and_then(|ws| BookId::parse(&ws.read(cx).book_id).ok());
        if book == self.book {
            return;
        }
        self.book = book;
        // A look asked for another book is not this one's.
        self.wants_look = false;
        self.reset();
        self.refresh(cx);
    }

    fn bind_controller(&mut self, cx: &mut Context<Self>) {
        let controller = self
            .hub
            .as_ref()
            .and_then(|h| h.read(cx).controller.clone());
        self._run_subscription = None;
        self._signal = None;
        self.controller = controller;
        self.reset();
        self.enabled = None;
        self.hand_enabled(cx);
        if let Some(controller) = &self.controller {
            let (send, mut receive) = mpsc::unbounded();
            self._run_subscription = Some(controller.subscribe(Arc::new(move || {
                let _ = send.unbounded_send(());
            })));
            self._signal = Some(cx.spawn(async move |this, cx| {
                while receive.next().await.is_some() {
                    if this
                        .update(cx, |cards, cx| {
                            cards.refresh(cx);
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        }
        self.look(cx);
        self.refresh(cx);
        cx.notify();
    }

    fn reset(&mut self) {
        self.generation += 1;
        self.suggestions = None;
        self.starting = false;
        self.failed.clear();
        self.looking = false;
        self.loading = false;
        self.again = false;
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            self.again = true;
            return;
        }
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            cx.notify();
            return;
        };
        if controller.is_closed() {
            return;
        }
        self.loading = true;
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    controller.suggestions(&book, chrono::Utc::now().timestamp_millis())
                })
                .await;
            let _ = this.update(cx, |cards, cx| {
                if cards.generation != generation {
                    return;
                }
                cards.loading = false;
                match result {
                    Ok(mut suggestions) => {
                        // The latest look's cards only (at most four, those
                        // started included): a card started from an earlier
                        // look goes once a newer look is done. The store
                        // keeps it (HC).
                        let latest = suggestions.state.last_checkin_ms;
                        suggestions
                            .state
                            .cards
                            .retain(|card| Some(card.created_ms) == latest);
                        cards.failed.retain(|id, _| {
                            suggestions.state.cards.iter().any(|c| &c.card.id == id)
                        });
                        cards.suggestions = Some(suggestions);
                    }
                    Err(error) => log::warn!("suggestion cards could not be read: {error}"),
                }
                if std::mem::take(&mut cards.again) {
                    cards.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open(&mut self, card: &StoredCard, window: &mut Window, cx: &mut Context<Self>) {
        if self.cards_locked(self.activity()) {
            return;
        }
        match &card.status {
            CardStatus::Started { conversation } => {
                self.view_conversation(ConversationId::parse(conversation).ok(), window, cx)
            }
            CardStatus::Starting { .. } => {}
            CardStatus::Open => self.start(card.card.id.clone(), window, cx),
        }
    }

    /// 查看对话: the card's conversation, if it is still there; if it is
    /// gone, the right sidebar opens on Agent with nothing chosen and the
    /// card stays as it is.
    fn view_conversation(
        &mut self,
        id: Option<ConversationId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(controller), Some(book), Some(id)) =
            (self.controller.clone(), self.book.clone(), id)
        else {
            self.reveal(None, window, cx);
            return;
        };
        let generation = self.generation;
        cx.spawn_in(window, async move |this, cx| {
            let there = cx
                .background_executor()
                .spawn({
                    let id = id.clone();
                    async move { controller.has_conversation(&book, &id) }
                })
                .await
                .unwrap_or_else(|error| {
                    log::warn!("a card's conversation could not be read: {error}");
                    false
                });
            let _ = this.update_in(cx, |cards, window, cx| {
                if cards.generation == generation {
                    cards.reveal(there.then_some(id), window, cx);
                }
            });
        })
        .detach();
    }

    fn start(&mut self, card: String, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(controller), Some(book), Some(connections)) = (
            self.controller.clone(),
            self.book.clone(),
            self.connections.clone(),
        ) else {
            return;
        };
        let mut config = match connections.read(cx).run_config_or_say(cx) {
            Ok(config) => config,
            Err(error) => {
                self.failed.insert(card, error.into());
                cx.notify();
                return;
            }
        };
        let (this, again, handle) = (cx.weak_entity(), card.clone(), window.window_handle());
        if !crate::consent::agreed_or_ask(&connections, cx, move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                this.update(cx, |cards, cx| cards.start(again, window, cx))
            });
        }) {
            return;
        }
        let name = self
            .ws
            .upgrade()
            .map(|ws| ws.read(cx).book.name.clone())
            .unwrap_or_default();
        config.system_prompt = crate::prompt::system_prompt(book.as_str(), &name);
        self.failed.remove(&card);
        self.starting = true;
        let task = controller.open_suggestion(
            book,
            card.clone(),
            config,
            chrono::Utc::now().timestamp_millis(),
        );
        let generation = self.generation;
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |cards, window, cx| {
                if cards.generation != generation {
                    return;
                }
                cards.starting = false;
                match result {
                    Ok(id) => cards.reveal(Some(id), window, cx),
                    Err(error) => {
                        cards.failed.insert(card, error);
                    }
                }
                cards.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The right sidebar opens on Agent, on `id` (on whatever it shows
    /// without one); Home does not move.
    fn reveal(&mut self, id: Option<ConversationId>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(ws), Some(book)) = (self.ws.upgrade(), self.book.clone()) else {
            return;
        };
        if ws.read(cx).book_id != book.as_str() {
            return;
        }
        ws.update(cx, |ws, cx| {
            // A panel made for this reveal starts on the conversation the
            // book remembers.
            if let Some(id) = &id {
                ws.set_book_memory(crate::panel::MEMORY, json!(id.as_str()), cx);
            }
            ws.reveal_companion(window, cx);
        });
        let Some(id) = id else {
            return;
        };
        for panel in crate::panels(cx) {
            panel.update(cx, |panel, cx| {
                panel.show_card_conversation(&self.ws, &book, id.clone(), cx)
            });
        }
    }

    fn dismiss(&mut self, card: String, cx: &mut Context<Self>) {
        if self.cards_locked(self.activity()) {
            return;
        }
        let (Some(controller), Some(book)) = (self.controller.clone(), self.book.clone()) else {
            return;
        };
        // The controller's change signal refreshes the cards after the write.
        // Removing a card before the write was accepted could bring it back.
        let task = controller.dismiss_suggestion(book, card);
        cx.spawn(async move |_, _| {
            if let Err(error) = task.await {
                log::warn!("a suggestion card could not be dismissed: {error}");
            }
        })
        .detach();
        cx.notify();
    }

    fn card(
        &self,
        index: usize,
        stored: &StoredCard,
        window: &mut Window,
        cx: &mut Context<Self>,
        locked: bool,
    ) -> gpui::AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let id = stored.card.id.clone();
        let started = matches!(stored.status, CardStatus::Started { .. });
        // Its entry: the entry's own mark, grey, and its name.
        let target = stored.card.target.as_ref().and_then(|target| {
            let ws = self.ws.upgrade()?;
            let book = ws.read(cx).book.clone();
            let v3 = book.v3()?;
            let entry = v3.entry(&target.id)?;
            let mark = v3
                .appearance(&target.id)
                .map(|a| a.sand)
                .unwrap_or(dr_ui::sand::Kind::Element);
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_caption)
                    .text_color(p.ink(3).solid())
                    .child(KindMark::new(
                        ElementId::Name(format!("home-agent-card-mark-{index}").into()),
                        mark,
                    ))
                    .child(entry.title.clone()),
            )
        });
        let (go, go_selector) = if started {
            (
                t(cx, k::OPEN_CONVERSATION),
                format!("home-agent-card-open-conversation-{index}"),
            )
        } else {
            (t(cx, k::START), format!("home-agent-card-start-{index}"))
        };
        if touch::is_phone(cx) {
            return self.phone_card(index, stored, target, (go, go_selector), locked, &theme, cx);
        }
        let stored_card = stored.clone();
        let label = tf(
            cx,
            k::CARD_ACTION_LABEL,
            &[("title", &stored.card.title), ("action", &go)],
        );
        let body = glass::glass_box(
            SharedString::from(format!("home-agent-card-{index}")),
            glass::Kind::Rest,
            glass::Mode {
                disabled: locked,
                ..Default::default()
            },
            false,
            glass::Spec::new(glass::Tone::Clear, radius::SM),
            window,
            cx,
        )
        .debug_selector(move || format!("home-agent-card-{index}"))
        .role(gpui::Role::Button)
        .aria_label(label)
        .w_full()
        .h_full()
        .rounded(px(radius::SM))
        .when(!locked, |el| el.cursor_pointer())
        .pt(px(12.0))
        .pb(px(12.0))
        .pl(px(14.0))
        .pr(px(34.0))
        .flex()
        .flex_col()
        .items_start()
        .gap(px(6.0))
        .children(target)
        .child(
            div()
                .font_role(Role::Ui)
                .type_px(s.emphasis, s.emphasis * 1.5)
                .text_color(p.ink(1).solid())
                .child(stored.card.title.clone()),
        )
        .when(!stored.card.detail.is_empty(), |el| {
            el.child(
                div()
                    .font_role(Role::Ui)
                    .type_px(s.body, s.body * 1.5)
                    .text_color(p.ink(3).solid())
                    .child(stored.card.detail.clone()),
            )
        })
        .child(
            div()
                .debug_selector(move || go_selector)
                .mt_auto()
                .pt(px(2.0))
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_caption)
                .weight(weight::MEDIUM)
                .text_color(p.ink(2).solid())
                .child(go),
        )
        .when(!locked, |el| {
            el.on_click(
                cx.listener(move |cards, _, window, cx| cards.open(&stored_card, window, cx)),
            )
        });
        let dismiss = id.clone();
        let close = div()
            .absolute()
            .top(px(6.0))
            .right(px(6.0))
            .occlude()
            .child(
                PanelIconButton::new(
                    ElementId::Name(format!("home-agent-card-dismiss-{index}").into()),
                    Icon::Close,
                )
                .label(t(cx, k::DISMISS))
                .disabled(locked)
                .on_click(cx.listener(move |cards, _, _, cx| cards.dismiss(dismiss.clone(), cx))),
            );
        let failed = self.failed_start(index, &id, &theme, cx);
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .child(div().relative().flex_1().child(body).child(close))
            .children(failed)
            .into_any_element()
    }

    /// Why the card did not start, under it.
    fn failed_start(
        &self,
        index: usize,
        card: &str,
        theme: &Theme,
        cx: &App,
    ) -> Option<gpui::AnyElement> {
        let (p, s) = (theme.palette, theme.scale);
        self.failed.get(card).map(|error| {
            let text = tf(cx, k::START_FAILED, &[("error", &start_error(error, cx))]);
            div()
                .id(ElementId::Name(
                    format!("home-agent-card-failed-{index}").into(),
                ))
                .debug_selector(move || format!("home-agent-card-failed-{index}"))
                .role(gpui::Role::Label)
                .aria_label(text.clone())
                .pt(px(6.0))
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_caption)
                .text_color(p.ink(3).solid())
                .child(text)
                .into_any_element()
        })
    }

    /// On a phone a card is a slip to read, and what the desktop's card and
    /// its corner do are two buttons under the words: 忽略, and 交给 Agent
    /// (or 查看对话, once it was).
    #[allow(clippy::too_many_arguments)]
    fn phone_card(
        &self,
        index: usize,
        stored: &StoredCard,
        target: Option<gpui::Div>,
        (go, go_selector): (SharedString, String),
        locked: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let id = stored.card.id.clone();
        let started = matches!(stored.status, CardStatus::Started { .. });
        let failed = self.failed_start(index, &id, theme, cx);
        let card = stored.clone();
        let open = Button::new(SharedString::from(go_selector), go)
            .disabled(locked)
            .on_click(cx.listener(move |cards, _, window, cx| cards.open(&card, window, cx)));
        let open = if started {
            open
        } else {
            open.icon(Icon::Shikigami)
        };
        glass::surface(
            glass::Ground::flat(p.paper),
            paper::slip_box(SharedString::from(format!("home-agent-card-{index}")), p)
                .debug_selector(move || format!("home-agent-card-{index}"))
                .gap(px(6.0))
                .px(px(16.0))
                .py(px(14.0))
                .children(target)
                .child(
                    div()
                        .font_role(Role::Ui)
                        .type_px(s.emphasis, s.line_body + 1.0)
                        .text_color(p.ink(1).solid())
                        .child(stored.card.title.clone()),
                )
                .when(!stored.card.detail.is_empty(), |el| {
                    el.child(
                        div()
                            .font_role(Role::Ui)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.ink(3).solid())
                            .child(stored.card.detail.clone()),
                    )
                })
                .child(
                    div()
                        .pt(px(4.0))
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(
                            Button::new(
                                SharedString::from(format!("home-agent-card-dismiss-{index}")),
                                t(cx, k::DISMISS),
                            )
                            .disabled(locked)
                            .on_click(
                                cx.listener(move |cards, _, _, cx| cards.dismiss(id.clone(), cx)),
                            ),
                        )
                        .child(open),
                )
                .children(failed),
        )
        .into_any_element()
    }
}

impl Render for HomeCards {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut column = div()
            .id("home-agent-cards")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0));
        let activity = self.activity();
        let checking = self.checking(activity);
        if !self.visible(checking, cx) {
            return column;
        }
        let state = self
            .suggestions
            .as_ref()
            .map(|suggestions| &suggestions.state);
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let line = |id: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex()
                .items_center()
                .gap(px(8.0))
                .font_role(Role::Ui)
                .type_px(s.body, s.line_body)
                .text_color(p.ink(3).solid())
        };
        if checking {
            let text = t(cx, k::CHECKIN_RUNNING);
            column = column.child(
                line("home-agent-checking")
                    .role(gpui::Role::Label)
                    .aria_label(text.clone())
                    .child(spinner(13.0, p.ink(3).solid(), window))
                    .child(text),
            );
        } else if let Some(error) = state.and_then(|s| s.error.as_ref()) {
            let error = checkin_error(error, cx);
            let text = tf(cx, k::CHECKIN_FAILED, &[("error", &error)]);
            column = column.child(
                line("home-agent-check-failed")
                    .role(gpui::Role::Label)
                    .aria_label(text.clone())
                    .child(text),
            );
        }
        if let Some(state) = state.filter(|s| !s.cards.is_empty()) {
            // One to a row: Home's slips are two columns and the cards are
            // in the left one (r1204 H, the 「桌面分区」 prototype).
            let mut list = div().w_full().flex().flex_col().gap(px(10.0));
            let locked = self.cards_locked(activity);
            for (index, stored) in state.cards.iter().enumerate() {
                list = list.child(self.card(index, stored, window, cx, locked));
            }
            column = column.child(list);
        }
        column
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn a_failed_card_start_uses_the_localized_reason(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
            for (error, text) in [
                (SuggestionStartError::CardUnavailable, "这张卡已经不在了"),
                (SuggestionStartError::Disabled, "主动建议关着"),
                (SuggestionStartError::Busy, "另一张卡正在开始"),
                (
                    SuggestionStartError::Other("internal error".into()),
                    "出错了",
                ),
            ] {
                let error = start_error(&error, cx);
                assert_eq!(error.as_ref(), text);
            }
        });
    }
}
